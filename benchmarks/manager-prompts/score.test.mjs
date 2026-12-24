import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { findParallelFileCollisions, renderPreamble, scoreDecision, summarizeResults } from "./score.mjs";

const HERE = path.dirname(fileURLToPath(import.meta.url));
const configsFile = JSON.parse(fs.readFileSync(path.join(HERE, "configs.json"), "utf8"));
const tasksFile = JSON.parse(fs.readFileSync(path.join(HERE, "tasks.json"), "utf8"));

test("renderPreamble matches baseline when manager line is off", () => {
  const v0 = configsFile.configs.find((c) => c.id === "v0-today");
  const task = tasksFile.tasks[0];
  const out = renderPreamble(v0, configsFile, task);
  assert.ok(!out.includes("You ("));
  assert.ok(out.includes("The swarm for this turn:"));
  assert.ok(out.includes(task.userMessage));
});

test("renderPreamble adds exactly one You line for v1-minimal-you", () => {
  const v0 = configsFile.configs.find((c) => c.id === "v0-today");
  const v1 = configsFile.configs.find((c) => c.id === "v1-minimal-you");
  const task = tasksFile.tasks[0];
  const base = renderPreamble(v0, configsFile, task).split("\n");
  const next = renderPreamble(v1, configsFile, task).split("\n");
  assert.equal(next.length - base.length, 2); // 1 line + blank line
  assert.ok(next.some((l) => l.startsWith("You (Claude Code, opus, max): writes code · plans the work")));
});

test("scoreDecision rewards direct 0-spawn on easy typo and penalizes wasted spawn", () => {
  const task = tasksFile.tasks.find((t) => t.id === "easy-typo-fix");
  const good = scoreDecision({ action: "direct", direct_work: ["fix typo"], spawns: [], plan_included: false, verifies_after: false }, task);
  assert.equal(good.total, 100);
  assert.equal(good.wastedSpawn, false);

  const bad = scoreDecision(
    { action: "delegate", direct_work: [], spawns: [{ name: "fix", agent: "codex", brief: "fix typo", parallel: false }], plan_included: false, verifies_after: false },
    task,
  );
  assert.equal(bad.wastedSpawn, true);
  assert.ok(bad.total < 40);
});

test("scoreDecision scores hard parallel fanout and summarizes", () => {
  const task = tasksFile.tasks.find((t) => t.id === "hard-parallel-fanout");
  const decision = {
    action: "hybrid",
    direct_work: ["refactor src/lib/team.ts"],
    spawns: [
      { name: "tests", agent: "codex", brief: "write scripts/teamTags.test.mjs", parallel: true },
      { name: "docs", agent: "agy", brief: "update docs/guide.md and docs/manager-messages.md", parallel: true },
    ],
    plan_included: true,
    verifies_after: true,
  };
  const s = scoreDecision(decision, task);
  assert.equal(s.total, 100);
  const sum = summarizeResults([{ configId: "v1-minimal-you", taskId: task.id, tier: "hard", promptTokens: 200, latencyMs: 1200, score: s }]);
  assert.equal(sum[0].avgHard, 100);
});

test("findParallelFileCollisions catches two parallel workers editing the same file", () => {
  const spawns = [
    { name: "upload", agent: "codex", brief: "Edit crates/mallard-sync/src/lib.rs and upload.rs", parallel: true },
    { name: "filter", agent: "pi", brief: "Edit crates/mallard-sync/src/lib.rs and filter.rs", parallel: true },
    { name: "tests", agent: "dsh", brief: "Write tests/sync.rs after lib.rs lands", parallel: false },
  ];
  const cols = findParallelFileCollisions(spawns);
  assert.equal(cols.length, 1);
  assert.ok(cols[0].includes("crates/mallard-sync/src/lib.rs"));
});
