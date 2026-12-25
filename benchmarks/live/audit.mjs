#!/usr/bin/env node
// Benchmark catalog audit & NOP baseline check (inspired by agentvfs/vfs-bench).
// Verifies tasks.json + configs.json integrity, grader coverage for Round 3,
// and confirms every Round 3 unmounted grader returns reward === 0.0 on an
// empty/untouched workspace (zero accidental free passes).
//
// Usage:
//   node benchmarks/live/audit.mjs [--run round3]

import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { ROUND3_TASK_IDS, gradeRound3Workspace } from "./graders/round3.mjs";

const HERE = path.dirname(fileURLToPath(import.meta.url));
const tasksFile = JSON.parse(fs.readFileSync(path.join(HERE, "tasks.json"), "utf8"));
const configsFile = JSON.parse(fs.readFileSync(path.join(HERE, "configs.json"), "utf8"));

function main() {
  const argv = process.argv.slice(2);
  const runIdx = argv.indexOf("--run");
  const runId = runIdx >= 0 ? argv[runIdx + 1] : null;
  const errors = [];

  // 1. Validate unique task IDs and required fields
  const seenTasks = new Set();
  for (const t of tasksFile.tasks) {
    if (!t.id || seenTasks.has(t.id)) errors.push(`Duplicate or empty task id: ${t.id}`);
    seenTasks.add(t.id);
    if (!t.prompt || !Array.isArray(t.checks) || !t.checks.length) {
      errors.push(`Task ${t.id} missing prompt or checks`);
    }
    if (t.round === 3 && !ROUND3_TASK_IDS.has(t.id)) {
      errors.push(`Round 3 task ${t.id} is missing an unmounted grader in graders/round3.mjs`);
    }
  }

  // 2. Validate unique config IDs
  const seenConfigs = new Set();
  for (const c of configsFile.configs) {
    if (!c.id || seenConfigs.has(c.id)) errors.push(`Duplicate or empty config id: ${c.id}`);
    seenConfigs.add(c.id);
  }

  // 3. NOP check on an empty temp workspace for every Round 3 grader
  const tmpNop = fs.mkdtempSync(path.join(os.tmpdir(), "ruddy-bench-nop-"));
  const nopResults = [];
  try {
    for (const taskId of ROUND3_TASK_IDS) {
      const verdict = gradeRound3Workspace(taskId, tmpNop);
      nopResults.push({ taskId, reward: verdict.reward, checks: verdict.checks.length });
      if (verdict.reward !== 0) {
        errors.push(`NOP check failed for ${taskId}: expected reward 0 on empty dir, got ${verdict.reward}`);
      }
    }
  } finally {
    fs.rmSync(tmpNop, { recursive: true, force: true });
  }

  // 4. Optional: audit an initialized run manifest & verify untouched workspaces score 0
  let runSummary = null;
  if (runId) {
    const manifestPath = path.join(HERE, "worktrees", runId, "manifest.json");
    if (!fs.existsSync(manifestPath)) {
      errors.push(`Run manifest not found: ${manifestPath}`);
    } else {
      const manifest = JSON.parse(fs.readFileSync(manifestPath, "utf8"));
      let checked = 0;
      for (const entry of manifest.entries) {
        if (!fs.existsSync(entry.dir)) errors.push(`Workspace dir missing: ${entry.dir}`);
        if (!fs.existsSync(entry.promptFile)) errors.push(`Prompt file missing: ${entry.promptFile}`);
        if (ROUND3_TASK_IDS.has(entry.taskId)) {
          const v = gradeRound3Workspace(entry.taskId, entry.dir);
          checked++;
          if (v.reward !== 0) {
            errors.push(`Untouched workspace ${entry.taskId}__${entry.configId} scored ${v.reward} (expected 0)`);
          }
        }
      }
      runSummary = { runId, entries: manifest.entries.length, nopWorkspacesVerified: checked };
    }
  }

  const report = {
    ok: errors.length === 0,
    tasksTotal: tasksFile.tasks.length,
    round3HardTasks: tasksFile.tasks.filter((t) => t.round === 3).map((t) => t.id),
    configsTotal: configsFile.configs.length,
    nopBaseline: nopResults,
    runAudit: runSummary,
    errors,
  };
  console.log(JSON.stringify(report, null, 2));
  if (errors.length) process.exit(1);
}

main();
