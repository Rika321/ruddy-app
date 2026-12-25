#!/usr/bin/env node
// Prints a ready-to-send blind evaluation brief for a Codex worker.
// Does NOT reveal sealed/key.json!
//
// Usage:
//   node benchmarks/live/judge-brief.mjs --run <runId>

import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const HERE = path.dirname(fileURLToPath(import.meta.url));
const tasksFile = JSON.parse(fs.readFileSync(path.join(HERE, "tasks.json"), "utf8"));
const idx = process.argv.indexOf("--run");
const evalIdx = process.argv.indexOf("--evaluator");
const evaluator = evalIdx >= 0 && process.argv[evalIdx + 1] ? process.argv[evalIdx + 1] : "all";
if (idx < 0 || !process.argv[idx + 1]) {
  console.error("Usage: node benchmarks/live/judge-brief.mjs --run <runId> [--evaluator gemini|codex|all]");
  process.exit(1);
}
const run = process.argv[idx + 1];
const runOut = path.join(HERE, "runs", run);
const summaryPath = path.join(runOut, "summary.json");
if (!fs.existsSync(summaryPath)) {
  console.error(`Run summary not found: ${summaryPath}. Run collect.mjs first.`);
  process.exit(1);
}
const allSummary = JSON.parse(fs.readFileSync(summaryPath, "utf8"));
const summary = allSummary.filter((t) => {
  const def = tasksFile.tasks.find((x) => x.id === t.taskId);
  const owner = def?.evaluator || (def?.domain === "document" ? "gemini" : "codex");
  return evaluator === "all" || owner === evaluator;
});
const evalOut = path.join(runOut, evaluator === "all" ? "codex-eval.md" : `${evaluator}-eval.md`);

const taskBlocks = summary.map((t) => {
  const cands = t.candidates
    .map((c) => {
      const verifierNote = c.verifierReward != null
        ? `, unmounted verifier ${c.verifierPoints} (reward=${c.verifierReward.toFixed(2)}, policyViolations=${c.policyViolations})`
        : "";
      return `  - Candidate ${c.label}: ${c.passed}/${c.total} checks passed${verifierNote} (${c.artifactSummary}) | inspect: ${path.join(runOut, "blind", t.taskId, c.label)}`;
    })
    .join("\n");
  const focus = (t.judgeFocus || []).map((f) => `  - ${f}`).join("\n");
  return `### Task: ${t.taskId} — ${t.title}\nCandidates:\n${cands}\nJudge strictly on:\n${focus}`;
}).join("\n\n");

const hasHard = summary.some((t) => tasksFile.tasks.find((x) => x.id === t.taskId)?.tier === "hard");
const hardGuidance = hasHard
  ? `\nFor hard Game & Video tasks, also inspect each candidate's verifier.json (unmounted hidden grader results + policy violations) and verify offline browser execution over file:// (zero CORS/console errors) at both desktop and 390px mobile widths.\n`
  : "";

const brief = `Evaluate the anonymized benchmark outputs in ${path.join(runOut, "blind")}.
DO NOT read ${path.join(runOut, "sealed", "key.json")} and DO NOT guess which prompt config produced which label.
Do NOT edit any source files in the candidate workspaces.

For each task below, inspect the candidate checks.json, verifier.json (when present), diff.patch/files.txt, and actual generated files in each source dir, then score ONLY FINAL OUTCOME QUALITY (ignore how work was delegated or how many workers were used):
- Correctness / Checks (0-40)
- Craft & Completeness (0-30)
- Cleanliness / Minimal Scope / Maintainability (0-20)
- Edge Cases & Verification (0-10)
${hardGuidance}
${taskBlocks}

Write your complete blind ranking, score table, concrete pros/cons per candidate, and winner per task to:
${evalOut}
End with a short summary of which candidate labels won overall.`;

console.log(brief);
