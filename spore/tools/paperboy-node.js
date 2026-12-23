#!/usr/bin/env node
// dev.fpl.paperboy 0.2.0 — node adapter. Owns the source so the
// widget never talks to Feedly or feed servers (spotify pattern).
//
// It runs the paperboy binary (host-placed, bob-built for fleet
// arch; PAPERBOY_BIN, default `paperboy` on PATH) with state under
// PAPERBOY_DATA_DIR, publishes a tier-3 projection JSON
// (status/latest/topics/health, staleness explicit) and
// Unibus-shaped paperboy.article.new events (deduped by stable
// article id) as files. Live Unibus/Records wiring is blocked on
// the host side; these files are the records-shaped seam, named
// honestly — a host publisher can lift them verbatim.
//
// Writes (refresh, mark-read, feedly-sync) are leader-only: a lease
// file in the data dir carries {holder, fencing_token, expires_at}.
// This local file is the shadow stand-in for the host leader lease;
// fencing semantics are the real ones (monotonic token, stale
// token rejected, idempotency keys on events). Feedly token arrives
// via FEEDLY_ACCESS_TOKEN (Geode lease geode://fungos/<person>/
// feedly at exec) and is passed through to the binary's env only —
// never written to state, projection, events, or logs.
//
// Usage:
//   paperboy-node.js health|status|latest|topics|search <term>
//                    [--audience private|tv-private|shared|guest|tv-shared]
//                    [--topic <t>] [--unread] [--limit <n>]
//   paperboy-node.js refresh|mark-read <ids>|feedly-sync [--dry-run]
//   paperboy-node.js surf-import <capture-file>
//     Leader-only import of a Surf-produced OPML/observation capture
//     (paperboy.surf-import@1). Surf owns the browser session
//     (surf_open/observe/read/act, revision-bound, credential fill
//     via host broker only, peek media.video_stream.v1 to Canvas;
//     viewing != control); paperboy consumes the capture with
//     provenance and refuses credential material in it.
//   paperboy-node.js projection        rebuild projection from state
//   paperboy-node.js loop              Pulse-style refresh loop (leader)
// Default audience is shared: tier-3 data absent incl. counts.
"use strict";
const { execFileSync } = require("node:child_process");
const crypto = require("node:crypto");
const placement = require("./paperboy-placement.js");
const fs = require("node:fs");
const path = require("node:path");

const BIN = process.env.PAPERBOY_BIN || "paperboy";
const DATA_DIR =
  process.env.PAPERBOY_DATA_DIR ||
  path.join(process.env.HOME || ".", ".local", "share", "paperboy");
const STATE = path.join(DATA_DIR, "state.json");
const PROJECTION = process.env.PAPERBOY_PROJECTION_STATE || path.join(DATA_DIR, "projection.json");
const EVENTS = path.join(DATA_DIR, "events.jsonl");
const LEASE = path.join(DATA_DIR, "leader.json");
const FIXTURE = path.join(__dirname, "..", "fixtures", "projection.json");
const REFRESH_INTERVAL_S = Number(process.env.PAPERBOY_REFRESH_INTERVAL_SECONDS || 900);
const LEASE_TTL_S = Number(process.env.PAPERBOY_LEASE_TTL_SECONDS || 300);
const HOLDER = process.env.PAPERBOY_NODE_ID || require("node:os").hostname();

function isPrivate(audience) {
  return audience === "private" || audience === "tv-private";
}

function readJson(file) {
  try {
    return JSON.parse(fs.readFileSync(file, "utf8"));
  } catch {
    return null;
  }
}

function writeJsonAtomic(file, obj) {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  const tmp = file + ".tmp";
  fs.writeFileSync(tmp, JSON.stringify(obj, null, 2) + "\n", { mode: 0o600 });
  fs.renameSync(tmp, file);
}

function runBinary(args, { passFeedlyToken = false } = {}) {
  const env = { ...process.env };
  if (!passFeedlyToken) delete env.FEEDLY_ACCESS_TOKEN;
  const out = execFileSync(BIN, ["--state-file", STATE, "--format", "json", ...args], {
    encoding: "utf8",
    env,
    timeout: 120000,
  });
  return out.trim() ? JSON.parse(out) : null;
}

function binaryAvailable() {
  try {
    execFileSync(BIN, ["--version"], { encoding: "utf8", timeout: 10000 });
    return true;
  } catch {
    return false;
  }
}

// ---- projection -------------------------------------------------------------
// Rebuild from the binary when state exists; otherwise serve the
// last projection file; otherwise the bundled fictional fixture,
// labelled as such. Staleness is computed at read time, never faked.
function buildProjection() {
  if (fs.existsSync(STATE) && binaryAvailable()) {
    const projection = {
      schema: "paperboy.projection@1",
      tier: 3,
      source: "paperboy-binary",
      generated_at: new Date().toISOString(),
      status: runBinary(["status"]),
      latest: runBinary(["latest", "--no-refresh", "-n", "50"]),
      topics: runBinary(["topics"]),
      health: runBinary(["health"]),
    };
    writeJsonAtomic(PROJECTION, projection);
    return projection;
  }
  const existing = readJson(PROJECTION);
  if (existing) return existing;
  const fixture = readJson(FIXTURE);
  if (fixture) return { ...fixture, source: "fixture" };
  return {
    schema: "paperboy.projection@1",
    tier: 3,
    source: "empty",
    generated_at: null,
    status: null,
    latest: [],
    topics: [],
    health: null,
  };
}

function withStaleness(projection) {
  const generated = projection.generated_at ? Date.parse(projection.generated_at) : NaN;
  const staleness = Number.isNaN(generated)
    ? null
    : Math.max(0, Math.round((Date.now() - generated) / 1000));
  return { ...projection, staleness_seconds: staleness, stale: staleness === null || staleness > REFRESH_INTERVAL_S * 2 };
}

// ---- leader lease / fencing -------------------------------------------------
function acquireOrVerifyLeader() {
  fs.mkdirSync(DATA_DIR, { recursive: true });
  const now = Date.now();
  const lease = readJson(LEASE);
  const presented = process.env.PAPERBOY_FENCING_TOKEN
    ? Number(process.env.PAPERBOY_FENCING_TOKEN)
    : null;
  if (lease && lease.expires_at > now && lease.holder !== HOLDER) {
    throw new Error(
      `not leader: lease held by ${lease.holder} until ${new Date(lease.expires_at).toISOString()}`
    );
  }
  if (lease && presented !== null && presented < lease.fencing_token) {
    throw new Error(
      `fenced out: presented token ${presented} < current ${lease.fencing_token}`
    );
  }
  const fencing =
    lease && lease.holder === HOLDER && lease.expires_at > now
      ? lease.fencing_token
      : (lease ? lease.fencing_token : 0) + 1;
  const next = {
    holder: HOLDER,
    fencing_token: fencing,
    expires_at: now + LEASE_TTL_S * 1000,
    run_id: crypto.randomUUID(),
  };
  writeJsonAtomic(LEASE, next);
  return next;
}

// ---- events -----------------------------------------------------------------
function appendNewArticleEvents(articleIds, fencingToken) {
  if (!articleIds.length) return 0;
  fs.mkdirSync(DATA_DIR, { recursive: true });
  const seen = new Set();
  if (fs.existsSync(EVENTS)) {
    for (const line of fs.readFileSync(EVENTS, "utf8").split("\n")) {
      if (!line.trim()) continue;
      try {
        seen.add(JSON.parse(line).idempotency_key);
      } catch {}
    }
  }
  const latest = runBinary(["latest", "--no-refresh", "-n", "200"]) || [];
  const byId = new Map(latest.map((a) => [a.id, a]));
  let appended = 0;
  for (const id of articleIds) {
    const key = `paperboy.article.new:${id}`;
    if (seen.has(key)) continue;
    const event = {
      schema: "paperboy.article.new@1",
      type: "paperboy.article.new",
      tier: 3,
      idempotency_key: key,
      fencing_token: fencingToken,
      occurred_at: new Date().toISOString(),
      article: byId.get(id) || { id },
    };
    fs.appendFileSync(EVENTS, JSON.stringify(event) + "\n", { mode: 0o600 });
    appended += 1;
  }
  return appended;
}

// ---- operations -------------------------------------------------------------
function absent(op) {
  // Tier 3 outside private audience: absent, incl. counts.
  return { schema: `paperboy.${op}@1`, tier: 3, audience: "shared", present: false };
}

function opHealth(audience) {
  const projection = withStaleness(buildProjection());
  const base = {
    schema: "paperboy.health@1",
    ok: projection.source !== "empty",
    source: projection.source,
    generated_at: projection.generated_at,
    staleness_seconds: projection.staleness_seconds,
    stale: projection.stale,
  };
  if (!isPrivate(audience)) return base; // no counts, no feed names
  return {
    ...base,
    present: true,
    status: projection.status,
    health: projection.health,
  };
}

function opRead(op, audience, opts) {
  if (!isPrivate(audience)) return absent(op);
  const projection = withStaleness(buildProjection());
  if (op === "status") {
    return {
      schema: "paperboy.status@1",
      present: true,
      source: projection.source,
      generated_at: projection.generated_at,
      staleness_seconds: projection.staleness_seconds,
      stale: projection.stale,
      status: projection.status,
    };
  }
  if (op === "topics") {
    return { schema: "paperboy.topics@1", present: true, topics: projection.topics };
  }
  if (op === "latest") {
    let items = projection.latest || [];
    if (opts.topic) items = items.filter((a) => (a.topics || []).includes(opts.topic));
    if (opts.unread) items = items.filter((a) => !a.seen);
    if (opts.limit) items = items.slice(0, opts.limit);
    return {
      schema: "paperboy.latest@1",
      present: true,
      staleness_seconds: projection.staleness_seconds,
      articles: items,
    };
  }
  if (op === "search") {
    // Search goes to the binary (full state), not the 50-item projection.
    if (!fs.existsSync(STATE) || !binaryAvailable()) {
      return { schema: "paperboy.latest@1", present: true, articles: [], note: "no state/binary; fixture projection is not searched" };
    }
    const args = ["search", opts.term];
    if (opts.topic) args.push("--topic", opts.topic);
    if (opts.limit) args.push("-n", String(opts.limit));
    return { schema: "paperboy.latest@1", present: true, articles: runBinary(args) || [] };
  }
  throw new Error(`unknown read op ${op}`);
}

function opRefresh() {
  const lease = acquireOrVerifyLeader();
  const report = runBinary(["refresh", "all"]);
  const events = appendNewArticleEvents(report.new_article_ids || [], lease.fencing_token);
  const projection = withStaleness(buildProjection());
  return {
    schema: "paperboy.refresh@1",
    fencing_token: lease.fencing_token,
    new_count: report.new_count,
    events_appended: events,
    feeds: report.feeds,
    staleness_seconds: projection.staleness_seconds,
  };
}

function opMarkRead(ids) {
  const lease = acquireOrVerifyLeader();
  // Binary prints human lines for read; state change is the contract.
  execFileSync(BIN, ["--state-file", STATE, "read", ids], { encoding: "utf8", timeout: 30000 });
  buildProjection();
  return { schema: "paperboy.status@1", fencing_token: lease.fencing_token, marked_read: ids.split(",").map((s) => s.trim()) };
}

function opSurfImport(file) {
  const lease = acquireOrVerifyLeader();
  const report = runBinary(["surf", "import", file]);
  // Provenance log: source/origin/session/revision only, no content.
  fs.mkdirSync(DATA_DIR, { recursive: true });
  fs.appendFileSync(
    path.join(DATA_DIR, "imports.jsonl"),
    JSON.stringify({ at: new Date().toISOString(), fencing_token: lease.fencing_token, ...report }) + "\n",
    { mode: 0o600 }
  );
  buildProjection();
  return { schema: "paperboy.surf-import@1", fencing_token: lease.fencing_token, ...report };
}

function opFeedlySync(dryRun) {
  const lease = acquireOrVerifyLeader();
  const args = ["feedly", "sync"];
  if (dryRun) args.push("--dry-run");
  const report = runBinary(args, { passFeedlyToken: true });
  if (!dryRun) buildProjection();
  return { schema: "paperboy.feedly-sync@1", fencing_token: lease.fencing_token, ...report };
}

// Placement is Mycelium-owned: desired state (Soil/Records,
// REPL-edited) arrives over the Loam IPC seam as desired.json;
// this loop only executes its assignment and reports observed.
// Editing desired state needs no systemd or file edit here: the
// loop re-reads it every poll and reconciles interval/role.
function assignmentFor(desired) {
  if (desired.assignment && typeof desired.assignment === "object")
    return desired.assignment[HOLDER] || "standby";
  return process.env.PAPERBOY_ROLE || "leader";
}

function observe(desired, source, extra = {}) {
  const projection = withStaleness(buildProjection());
  const observed = {
    schema: "paperboy.placement.observed@1",
    node: HOLDER,
    role: assignmentFor(desired),
    desired_revision: desired.revision,
    desired_source: source,
    refresh_interval_seconds: desired.refresh_interval_seconds,
    desired_replicas: desired.desired_replicas,
    projection_generated_at: projection.generated_at,
    staleness_seconds: projection.staleness_seconds,
    freshness: placement.freshness(projection.staleness_seconds, desired.refresh_interval_seconds),
    next_check_seconds: Math.min(15, desired.refresh_interval_seconds),
    provenance: "paperboy-node adapter; desired authority soil/records personal:paperboy",
    observed_at: new Date().toISOString(),
    ...extra,
  };
  placement.writeObserved(DATA_DIR, observed);
  return observed;
}

async function loop() {
  let lastRefresh = 0;
  let lastRevision = null;
  for (;;) {
    try {
      const { desired, source } = placement.readDesired(DATA_DIR);
      const role = assignmentFor(desired);
      const due = Date.now() - lastRefresh >= desired.refresh_interval_seconds * 1000;
      let extra = {};
      if (role === "leader" && (due || lastRevision === null)) {
        const result = opRefresh();
        lastRefresh = Date.now();
        extra = { last_refresh: { at: new Date().toISOString(), new_count: result.new_count, fencing_token: result.fencing_token } };
        console.log(JSON.stringify({ at: new Date().toISOString(), ...result }));
      }
      if (desired.revision !== lastRevision) {
        console.log(JSON.stringify({ at: new Date().toISOString(), event: "paperboy.desired.applied", revision: desired.revision, refresh_interval_seconds: desired.refresh_interval_seconds, role }));
        lastRevision = desired.revision;
      }
      observe(desired, source, extra);
    } catch (e) {
      console.error(`paperboy loop: ${e.message}`);
    }
    await new Promise((r) => setTimeout(r, 15000));
  }
}

function parseArgs(argv) {
  const opts = { audience: "shared", unread: false, dryRun: false };
  const positional = [];
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    if (a === "--audience") opts.audience = argv[++i];
    else if (a === "--topic") opts.topic = argv[++i];
    else if (a === "--limit" || a === "-n") opts.limit = Number(argv[++i]);
    else if (a === "--unread") opts.unread = true;
    else if (a === "--dry-run") opts.dryRun = true;
    else positional.push(a);
  }
  return { opts, positional };
}

async function main() {
  const { opts, positional } = parseArgs(process.argv.slice(2));
  const [cmd, arg] = positional;
  let result;
  switch (cmd) {
    case "health":
      result = opHealth(opts.audience);
      break;
    case "status":
    case "latest":
    case "topics":
      result = opRead(cmd, opts.audience, opts);
      break;
    case "search":
      if (!arg) throw new Error("usage: paperboy-node.js search <term>");
      result = opRead("search", opts.audience, { ...opts, term: arg });
      break;
    case "refresh":
      result = opRefresh();
      break;
    case "mark-read":
      if (!arg) throw new Error("usage: paperboy-node.js mark-read <id[,id...]>");
      result = opMarkRead(arg);
      break;
    case "surf-import":
      if (!arg) throw new Error("usage: paperboy-node.js surf-import <capture-file>");
      result = opSurfImport(arg);
      break;
    case "feedly-sync":
      result = opFeedlySync(opts.dryRun);
      break;
    case "projection": {
      const p = withStaleness(buildProjection());
      result = { schema: p.schema, source: p.source, generated_at: p.generated_at, staleness_seconds: p.staleness_seconds, path: PROJECTION };
      break;
    }
    case "desired": {
      const { desired, source } = placement.readDesired(DATA_DIR);
      result = { schema: desired.schema, source, node: HOLDER, role: assignmentFor(desired), desired };
      break;
    }
    case "observed": {
      const { desired, source } = placement.readDesired(DATA_DIR);
      result = observe(desired, source);
      break;
    }
    case "plan": {
      const { desired } = placement.readDesired(DATA_DIR);
      const nodes = arg ? JSON.parse(fs.readFileSync(arg, "utf8")) : [];
      result = placement.planPlacement(desired, nodes);
      break;
    }
    case "loop":
      await loop();
      return;
    default:
      console.error(
        "usage: paperboy-node.js health|status|latest|topics|search <term>|refresh|mark-read <ids>|feedly-sync|surf-import <file>|projection|loop [--audience private|shared|guest] [--topic t] [--unread] [--limit n] [--dry-run]"
      );
      process.exit(2);
  }
  console.log(JSON.stringify(result, null, 2));
}

if (require.main === module) {
  main().catch((e) => {
    console.error(`paperboy-node: ${e.message}`);
    process.exit(1);
  });
}

module.exports = { isPrivate, withStaleness, absent, assignmentFor, observe };
