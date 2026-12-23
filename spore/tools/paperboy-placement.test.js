// Placement tests: desired validation, deterministic plan,
// freshness TTL, adapter desired/observed reconcile seam.
"use strict";
const { test } = require("node:test");
const assert = require("node:assert");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { execFileSync } = require("node:child_process");
const placement = require("./paperboy-placement.js");

const ADAPTER = path.join(__dirname, "paperboy-node.js");

function desired(over = {}) {
  return placement.validateDesired({
    schema: "paperboy.spore.selection@1",
    tier: 3,
    revision: 7,
    desired_replicas: 3,
    refresh_interval_seconds: 600,
    eligible_nodes: ["batty", "pris", "agora-one"],
    ...over,
  });
}

test("desired validation rejects bad schema/tier/interval", () => {
  assert.throws(() => placement.validateDesired({ schema: "x", tier: 3 }));
  assert.throws(() => desired({ tier: 1 }));
  assert.throws(() => desired({ refresh_interval_seconds: 5 }));
  assert.strictEqual(desired().refresh_interval_seconds, 600);
});

test("plan: current leader preferred, anti-affinity, health-qualify", () => {
  const plan = placement.planPlacement(desired(), [
    { node: "batty", healthy: true, role: "leader" },
    { node: "pris", healthy: true, role: "replica" },
    { node: "agora-one", healthy: false, role: "replica" },
  ]);
  assert.strictEqual(plan.leader, "batty");
  assert.deepStrictEqual(plan.replicas.map((r) => r.node), ["batty", "pris"]);
  assert.ok(plan.blockers.some((b) => b.includes("2/3")));
});

test("plan: leader loss elects first healthy eligible, no churn blocker", () => {
  const plan = placement.planPlacement(desired(), [
    { node: "batty", healthy: false, role: "leader" },
    { node: "pris", healthy: true, role: "replica" },
    { node: "agora-one", healthy: true, role: "replica" },
  ]);
  assert.strictEqual(plan.leader, "pris");
  const none = placement.planPlacement(desired(), [
    { node: "batty", healthy: false, role: "leader" },
  ]);
  assert.strictEqual(none.leader, null);
  assert.ok(none.blockers[0].includes("waits"));
});

test("freshness TTL bands", () => {
  assert.strictEqual(placement.freshness(600, 600), "fresh");
  assert.strictEqual(placement.freshness(601, 600), "aging");
  assert.strictEqual(placement.freshness(3600, 600), "stale");
  assert.strictEqual(placement.freshness(3601, 600), "expired");
  assert.strictEqual(placement.freshness(null, 600), "expired");
});

test("adapter: REPL-style desired edit reconciles to observed, no restart", () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "paperboy-placement-"));
  const env = { ...process.env, PAPERBOY_DATA_DIR: dir, PAPERBOY_NODE_ID: "batty" };
  const run = (args) =>
    JSON.parse(execFileSync("node", [ADAPTER, ...args], { encoding: "utf8", env }));
  // Default desired (no file): 900s, revision 0.
  let observed = run(["observed"]);
  assert.strictEqual(observed.refresh_interval_seconds, 900);
  assert.strictEqual(observed.desired_revision, 0);
  // Simulate the Soil REPL edit landing over the IPC seam.
  fs.writeFileSync(
    path.join(dir, "desired.json"),
    JSON.stringify({ ...desired(), assignment: { batty: "leader", pris: "replica" } })
  );
  observed = run(["observed"]);
  assert.strictEqual(observed.refresh_interval_seconds, 600);
  assert.strictEqual(observed.desired_revision, 7);
  assert.strictEqual(observed.role, "leader");
  assert.ok(fs.existsSync(path.join(dir, "observed.json")));
  const planFile = path.join(dir, "nodes.json");
  fs.writeFileSync(planFile, JSON.stringify([
    { node: "batty", healthy: true, role: "leader" },
    { node: "pris", healthy: true, role: "replica" },
    { node: "agora-one", healthy: true, role: "replica" },
  ]));
  const plan = run(["plan", planFile]);
  assert.strictEqual(plan.leader, "batty");
  assert.strictEqual(plan.replicas.length, 3);
  assert.deepStrictEqual(plan.blockers, []);
});
