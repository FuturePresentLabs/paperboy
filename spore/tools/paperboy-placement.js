// Mycelium-owned placement seam for dev.fpl.paperboy.
//
// Desired state authority is Soil/Records (spore/soil/paperboy.soil,
// collection personal:paperboy, schema paperboy.spore.selection@1),
// edited by one REPL form. This module is the node-side executor:
// it validates a desired-state document delivered over Loam IPC
// (today: desired.json in the data dir, written by the host
// publisher that lifts the Records entry; the typed operations in
// spore.toml are the IPC contract), computes the deterministic
// placement plan Mycelium owns, and writes an observed receipt.
// Adapters never decide placement and never edit systemd units or
// selection.json by hand; rollback is removing desired.json, which
// returns the adapter to env/systemd defaults exactly.
"use strict";
const fs = require("node:fs");
const path = require("node:path");

const DEFAULT_DESIRED = {
  schema: "paperboy.spore.selection@1",
  spore: "dev.fpl.paperboy",
  desktop: "personal",
  tier: 3,
  revision: 0,
  desired_replicas: 3,
  refresh_interval_seconds: 900,
  eligible_nodes: ["batty", "pris", "agora-one"],
  preferred_leader: null,
  audience: "private",
  source_ref: "surf-capture:feedly",
  auto_populate: false,
};

function validateDesired(doc) {
  if (!doc || typeof doc !== "object") throw new Error("desired: not an object");
  if (doc.schema !== "paperboy.spore.selection@1")
    throw new Error(`desired: bad schema ${doc.schema}`);
  if (doc.tier !== 3) throw new Error("desired: tier must be 3");
  const interval = Number(doc.refresh_interval_seconds);
  if (!Number.isFinite(interval) || interval < 60 || interval > 86400)
    throw new Error("desired: refresh_interval_seconds out of range 60..86400");
  const replicas = Number(doc.desired_replicas);
  if (!Number.isInteger(replicas) || replicas < 1 || replicas > 9)
    throw new Error("desired: desired_replicas out of range 1..9");
  if (!Array.isArray(doc.eligible_nodes) || !doc.eligible_nodes.length)
    throw new Error("desired: eligible_nodes empty");
  return {
    ...DEFAULT_DESIRED,
    ...doc,
    refresh_interval_seconds: interval,
    desired_replicas: replicas,
    revision: Number(doc.revision || 0),
  };
}

function readDesired(dataDir) {
  const file = process.env.PAPERBOY_DESIRED_STATE || path.join(dataDir, "desired.json");
  try {
    return { desired: validateDesired(JSON.parse(fs.readFileSync(file, "utf8"))), source: file };
  } catch (e) {
    if (e.code === "ENOENT") return { desired: { ...DEFAULT_DESIRED }, source: "default" };
    throw e;
  }
}

// Deterministic placement decision (mirror of paperboy/plan in Soil;
// keep the two in lockstep, tests pin both shapes). nodes:
// [{node, healthy, role, digest, staleness_seconds}]
function planPlacement(desired, nodes) {
  const eligible = new Set(desired.eligible_nodes);
  const healthy = nodes.filter((n) => n.healthy && eligible.has(n.node));
  const byName = new Map(nodes.map((n) => [n.node, n]));
  const currentLeader = (nodes.find((n) => n.role === "leader") || {}).node || null;
  const preferred = desired.preferred_leader || currentLeader;
  let leader = null;
  if (preferred && byName.has(preferred) && byName.get(preferred).healthy && eligible.has(preferred)) {
    leader = preferred;
  } else {
    leader = desired.eligible_nodes.find((name) => {
      const n = byName.get(name);
      return n && n.healthy;
    }) || null;
  }
  const replicas = [];
  if (leader) replicas.push({ node: leader, role: "leader" });
  for (const name of desired.eligible_nodes) {
    if (replicas.length >= desired.desired_replicas) break;
    if (name === leader) continue;
    const n = byName.get(name);
    if (n && n.healthy) replicas.push({ node: name, role: "replica" });
  }
  const blockers = [];
  if (!leader) blockers.push("no healthy eligible node; placement waits, no churn");
  if (replicas.length < desired.desired_replicas)
    blockers.push(
      `replicas ${replicas.length}/${desired.desired_replicas} health-qualified; blocked placement waits and reconciles`
    );
  return {
    schema: "paperboy.placement.plan@1",
    revision: desired.revision,
    refresh_interval_seconds: desired.refresh_interval_seconds,
    leader,
    desired_replicas: desired.desired_replicas,
    replicas,
    healthy_eligible: healthy.map((n) => n.node),
    blockers,
  };
}

function freshness(ageSeconds, intervalSeconds) {
  if (ageSeconds == null) return "expired";
  if (ageSeconds <= intervalSeconds) return "fresh";
  if (ageSeconds <= 2 * intervalSeconds) return "aging";
  if (ageSeconds <= 6 * intervalSeconds) return "stale";
  return "expired";
}

function writeObserved(dataDir, observed) {
  fs.mkdirSync(dataDir, { recursive: true });
  const file = path.join(dataDir, "observed.json");
  const tmp = file + ".tmp";
  fs.writeFileSync(tmp, JSON.stringify(observed, null, 2) + "\n", { mode: 0o600 });
  fs.renameSync(tmp, file);
  return file;
}

module.exports = { DEFAULT_DESIRED, validateDesired, readDesired, planPlacement, freshness, writeObserved };
