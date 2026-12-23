// Adapter tests: audience gating, staleness, fencing, event dedupe,
// Surf import. Fixtures + a temp data dir + the real binary if
// PAPERBOY_BIN points at one; binary-dependent tests skip cleanly.
"use strict";
const { test } = require("node:test");
const assert = require("node:assert");
const { execFileSync } = require("node:child_process");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");

const ADAPTER = path.join(__dirname, "paperboy-node.js");
const BIN = process.env.PAPERBOY_BIN;
const haveBin = BIN && fs.existsSync(BIN);

function run(args, env = {}) {
  const out = execFileSync("node", [ADAPTER, ...args], {
    encoding: "utf8",
    env: { ...process.env, ...env },
  });
  return JSON.parse(out);
}

function tempDir() {
  return fs.mkdtempSync(path.join(os.tmpdir(), "paperboy-node-test-"));
}

test("shared audience: tier-3 absent incl. counts", () => {
  const dir = tempDir();
  for (const op of ["status", "latest", "topics"]) {
    const r = run([op], { PAPERBOY_DATA_DIR: dir });
    assert.strictEqual(r.present, false, op);
    assert.ok(!("articles" in r) && !("status" in r) && !("topics" in r), op);
  }
  const health = run(["health"], { PAPERBOY_DATA_DIR: dir });
  assert.strictEqual(health.ok, true);
  assert.ok(!("status" in health), "health carries no counts outside private");
  assert.strictEqual(typeof health.staleness_seconds, "number");
});

test("private audience serves fixture projection labelled stale", () => {
  const dir = tempDir();
  const r = run(["latest", "--audience", "private"], { PAPERBOY_DATA_DIR: dir });
  assert.strictEqual(r.present, true);
  assert.strictEqual(r.articles.length, 1);
  assert.ok(r.staleness_seconds > 0);
});

test("fencing: stale token rejected, other holder rejected", { skip: !haveBin }, () => {
  const dir = tempDir();
  const env = { PAPERBOY_DATA_DIR: dir, PAPERBOY_BIN: BIN, PAPERBOY_NODE_ID: "node-a" };
  // Seed state via surf import (leader write).
  const capture = path.join(__dirname, "..", "..", "tests", "fixtures", "surf-feedly-import.json");
  const imported = run(["surf-import", capture], env);
  assert.strictEqual(imported.imported, 2);
  assert.strictEqual(imported.source, "feedly");
  assert.ok(fs.existsSync(path.join(dir, "imports.jsonl")));

  // Another holder while lease is live.
  assert.throws(
    () => run(["surf-import", capture], { ...env, PAPERBOY_NODE_ID: "node-b" }),
    /not leader/
  );
  // Stale fencing token from the right holder.
  assert.throws(
    () => run(["surf-import", capture], { ...env, PAPERBOY_FENCING_TOKEN: "0" }),
    /fenced out/
  );
});

test("projection rebuild + latest from real state", { skip: !haveBin }, () => {
  const dir = tempDir();
  const env = { PAPERBOY_DATA_DIR: dir, PAPERBOY_BIN: BIN };
  const opml = path.join(__dirname, "..", "fixtures", "public-feeds.opml");
  execFileSync(BIN, ["--state-file", path.join(dir, "state.json"), "import", opml], {
    encoding: "utf8",
  });
  const status = run(["status", "--audience", "private"], env);
  assert.strictEqual(status.source, "paperboy-binary");
  assert.strictEqual(status.status.total_feeds, 2);
  assert.strictEqual(status.stale, false);
  const topics = run(["topics", "--audience", "private"], env);
  assert.deepStrictEqual(topics.topics.map((t) => t.name), ["news", "tech"]);
});
