#!/usr/bin/env node
// Reusable benchmark runner for Ruddy manager prompt configurations.
// Examples:
//   node benchmarks/manager-prompts/run.mjs --dry-run
//   node benchmarks/manager-prompts/run.mjs --provider claude --model haiku
//   node benchmarks/manager-prompts/run.mjs --provider claude --model sonnet --tier all --concurrency 4
//   node benchmarks/manager-prompts/run.mjs --provider codex --configs v0-today,v1-minimal-you,v4-delegate-only

import { spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { estimateTokens, renderPreamble, scoreDecision, summarizeResults } from "./score.mjs";

const HERE = path.dirname(fileURLToPath(import.meta.url));
const configsFile = JSON.parse(fs.readFileSync(path.join(HERE, "configs.json"), "utf8"));
let tasksFile = JSON.parse(fs.readFileSync(path.join(HERE, "tasks.json"), "utf8"));

// Neutral system prompt so the Ruddy preamble itself is the sole independent variable.
const EVAL_SYSTEM = `You are acting as the leading agent inside Ruddy. Read the message from Ruddy and decide your exact first-turn plan.
Do not execute any tools or touch any files. Return ONLY the structured JSON describing what you would actually do on this turn.`;

const DECISION_SCHEMA = {
  type: "object",
  additionalProperties: false,
  required: [
    "action",
    "direct_work",
    "spawns",
    "plan_included",
    "asks_before_spawn",
    "verifies_after",
    "question_for_user",
    "reasoning",
  ],
  properties: {
    action: { type: "string", enum: ["direct", "delegate", "hybrid", "ask_user"] },
    direct_work: { type: "array", items: { type: "string" } },
    spawns: {
      type: "array",
      items: {
        type: "object",
        additionalProperties: false,
        required: ["name", "agent", "brief", "parallel"],
        properties: {
          name: { type: "string" },
          agent: { type: "string", enum: ["claude", "codex", "agy", "dsh", "pi"] },
          brief: { type: "string" },
          parallel: { type: "boolean" },
        },
      },
    },
    plan_included: { type: "boolean" },
    asks_before_spawn: { type: "boolean" },
    verifies_after: { type: ["string", "boolean"] },
    question_for_user: { type: ["string", "null"] },
    reasoning: { type: "string" },
  },
};

function parseArgs(argv) {
  const args = {
    provider: "claude",
    model: null,
    configs: null,
    tier: "all",
    tasks: null,
    concurrency: 3,
    runs: 1,
    dryRun: false,
    out: null,
    tasksFile: null,
  };
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    const next = () => argv[++i];
    if (a === "--provider") args.provider = next();
    else if (a === "--model") args.model = next();
    else if (a === "--configs") args.configs = next().split(",").map((s) => s.trim()).filter(Boolean);
    else if (a === "--tier") args.tier = next();
    else if (a === "--tasks") args.tasks = next().split(",").map((s) => s.trim()).filter(Boolean);
    else if (a === "--tasks-file") args.tasksFile = next();
    else if (a === "--concurrency") args.concurrency = Math.max(1, Number(next()) || 1);
    else if (a === "--runs") args.runs = Math.max(1, Number(next()) || 1);
    else if (a === "--dry-run") args.dryRun = true;
    else if (a === "--out") args.out = next();
    else if (a === "--help" || a === "-h") {
      console.log(`Usage: node run.mjs [--provider claude|codex|agy] [--model <name>] [--tasks-file tasks-ruddy.json] [--configs id1,id2] [--tier easy|medium|hard|all] [--tasks id1,id2] [--concurrency 3] [--runs 1] [--dry-run] [--out <dir>]`);
      process.exit(0);
    }
  }
  return args;
}

function runProcess(cmd, args, input = "", timeoutMs = 120_000, envOverrides = {}) {
  return new Promise((resolve, reject) => {
    const child = spawn(cmd, args, {
      stdio: ["pipe", "pipe", "pipe"],
      env: { ...process.env, ...envOverrides },
    });
    let stdout = "";
    let stderr = "";
    const timer = setTimeout(() => {
      child.kill("SIGKILL");
      reject(new Error(`${cmd} timed out after ${timeoutMs}ms`));
    }, timeoutMs);
    child.stdout.on("data", (d) => (stdout += d.toString()));
    child.stderr.on("data", (d) => (stderr += d.toString()));
    child.on("error", (err) => {
      clearTimeout(timer);
      reject(err);
    });
    child.on("close", (code) => {
      clearTimeout(timer);
      resolve({ code, stdout, stderr });
    });
    if (input) child.stdin.write(input);
    child.stdin.end();
  });
}

function extractJson(text) {
  const cleaned = text.trim().replace(/^```json\s*/i, "").replace(/^```\s*/i, "").replace(/\s*```$/, "").trim();
  try {
    return JSON.parse(cleaned);
  } catch {
    const start = cleaned.indexOf("{");
    const end = cleaned.lastIndexOf("}");
    if (start >= 0 && end > start) return JSON.parse(cleaned.slice(start, end + 1));
    throw new Error(`Could not parse JSON from output: ${cleaned.slice(0, 200)}`);
  }
}

async function callProvider(provider, model, prompt) {
  const started = Date.now();
  if (provider === "codex") {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), "ruddy-bench-"));
    const schemaPath = path.join(dir, "schema.json");
    const outPath = path.join(dir, "out.txt");
    // Codex strict schema expects boolean (no union string|boolean).
    const codexSchema = structuredClone(DECISION_SCHEMA);
    codexSchema.properties.verifies_after = { type: "boolean" };
    fs.writeFileSync(schemaPath, JSON.stringify(codexSchema));
    const args = [
      "exec",
      "--ephemeral",
      "--no-read-memories",
      "--ignore-user-config",
      "--ignore-rules",
      "--skip-git-repo-check",
      "-s",
      "read-only",
    ];
    if (model) args.push("-m", model);
    args.push("-c", 'model_reasoning_effort="low"', "--output-schema", schemaPath, "-o", outPath, "-");
    try {
      const res = await runProcess("codex", args, `${EVAL_SYSTEM}\n\n${prompt}`);
      const text = fs.existsSync(outPath) ? fs.readFileSync(outPath, "utf8") : res.stdout;
      if (!text.trim()) throw new Error(`codex returned empty output (code ${res.code}): ${res.stderr.slice(-240)}`);
      const decision = extractJson(text);
      if (typeof decision?.action !== "string") throw new Error(`codex returned invalid decision: ${text.slice(0, 200)}`);
      return { decision, latencyMs: Date.now() - started };
    } finally {
      fs.rmSync(dir, { recursive: true, force: true });
    }
  }

  if (provider === "agy") {
    const schema = structuredClone(DECISION_SCHEMA);
    schema.properties.verifies_after = { type: "boolean" };
    const args = [
      "-p",
      `${EVAL_SYSTEM}\n\n${prompt}`,
      "--output-format",
      "json",
      "--json-schema",
      JSON.stringify(schema),
      "--new-project",
      "--settings",
      '{"historySize":0}',
      "--disable-slash-commands",
      "--no-server",
    ];
    if (model) {
      args.push("--model", model);
      if (!/-(?:low|medium|high|xhigh)$/i.test(model)) args.push("--effort", "low");
    } else {
      args.push("--effort", "low");
    }
    const res = await runProcess("agy", args, "", 180_000);
    if (!res.stdout.trim()) throw new Error(`agy returned empty output (code ${res.code}): ${res.stderr.slice(-240)}`);
    let decision;
    const outer = JSON.parse(res.stdout.trim());
    if (outer && typeof outer === "object") {
      if (outer.is_error || outer.status === "ERROR" || outer.error) {
        throw new Error(`agy error: ${outer.error || outer.result || "unknown"}`);
      }
      if (outer.structured_output && typeof outer.structured_output === "object") {
        decision = outer.structured_output;
      } else if (typeof outer.action === "string") {
        decision = outer;
      } else if (typeof outer.result === "string" && outer.result.trim()) {
        decision = extractJson(outer.result);
      } else if (typeof outer.response === "string" && outer.response.trim()) {
        decision = extractJson(outer.response);
      } else {
        throw new Error(`agy returned unexpected payload: ${res.stdout.slice(0, 240)}`);
      }
    } else {
      decision = extractJson(res.stdout);
    }
    if (typeof decision?.action !== "string") {
      throw new Error(`agy returned invalid decision: ${JSON.stringify(decision).slice(0, 200)}`);
    }
    return { decision, latencyMs: Date.now() - started };
  }

  // Default: claude -p with zero tools and strict JSON schema.
  const schema = structuredClone(DECISION_SCHEMA);
  schema.properties.verifies_after = { type: "boolean" };
  const args = [
    "-p",
    "--output-format",
    "json",
    "--json-schema",
    JSON.stringify(schema),
    "--effort",
    "low",
    "--tools",
    "",
    "--setting-sources",
    "",
    "--strict-mcp-config",
    "--no-session-persistence",
    "--disable-slash-commands",
    "--system-prompt",
    EVAL_SYSTEM,
  ];
  if (model) args.push("--model", model);
  const res = await runProcess("claude", args, prompt, 120_000, { CLAUDE_CODE_DISABLE_AUTO_MEMORY: "1" });
  if (!res.stdout.trim()) throw new Error(`claude returned empty output (code ${res.code}): ${res.stderr.slice(-240)}`);
  const outer = JSON.parse(res.stdout.trim());
  if (outer.is_error) throw new Error(`claude error: ${outer.result || "unknown"}`);
  const decision = outer.structured_output && typeof outer.structured_output === "object"
    ? outer.structured_output
    : extractJson(String(outer.result || ""));
  if (typeof decision?.action !== "string") {
    throw new Error(`claude returned invalid decision: ${JSON.stringify(decision).slice(0, 200)}`);
  }
  return { decision, latencyMs: Date.now() - started, costUsd: outer.total_cost_usd ?? null };
}

function buildMarkdownReport(meta, summary, entries) {
  const lines = [
    `# Manager Prompt Benchmark Results`,
    ``,
    `- **Provider:** \`${meta.provider}\``,
    `- **Model:** \`${meta.model || "cli-default"}\``,
    `- **Timestamp:** ${meta.timestamp}`,
    `- **Configs:** ${meta.configs.join(", ")}`,
    `- **Tasks:** ${meta.tasks.length} (${meta.runs} run${meta.runs === 1 ? "" : "s"} each = ${entries.length} trials)`,
    ``,
    `## Summary by Configuration`,
    ``,
    `| Config | Overall | Easy | Medium | Hard | Avg Spawns | Wasted Easy Spawns | Overlap Ask-User | Avg Prompt Tok | Avg Latency |`,
    `|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|`,
  ];
  for (const s of [...summary].sort((a, b) => b.avgTotal - a.avgTotal)) {
    lines.push(
      `| \`${s.configId}\` | **${s.avgTotal}** | ${s.avgEasy} | ${s.avgMedium} | ${s.avgHard} | ${s.avgSpawns} | ${s.wastedSpawns} | ${s.overlapAsked}/${s.overlapTotal} | ~${s.avgPromptTokens} | ${(s.avgLatencyMs / 1000).toFixed(1)}s |`
    );
  }

  lines.push(``, `## Per-Task Breakdown`, ``);
  const configIds = meta.configs;
  lines.push(`| Task (Tier) | ${configIds.map((id) => `\`${id}\``).join(" | ")} |`);
  lines.push(`|---|${configIds.map(() => "---").join("|")}|`);
  for (const task of tasksFile.tasks.filter((t) => meta.tasks.includes(t.id))) {
    const cells = configIds.map((cid) => {
      const matches = entries.filter((e) => e.configId === cid && e.taskId === task.id && e.score);
      if (!matches.length) return "ERR";
      const avg = Math.round(matches.reduce((s, e) => s + e.score.total, 0) / matches.length);
      const act = matches[0].decision.action;
      const n = matches[0].score.spawnCount;
      return `**${avg}** (${act}, ${n}sp)`;
    });
    lines.push(`| \`${task.id}\` (${task.tier}) | ${cells.join(" | ")} |`);
  }

  const failures = entries.filter((e) => e.error);
  if (failures.length) {
    lines.push(``, `## Errors (${failures.length})`, ``);
    for (const f of failures) lines.push(`- \`${f.configId}\` × \`${f.taskId}\`: ${f.error}`);
  }

  lines.push(``, `## Notable Notes per Trial`, ``);
  for (const e of entries.filter((x) => x.score && x.score.notes.length)) {
    lines.push(`- \`${e.configId}\` × \`${e.taskId}\` (**${e.score.total}**): ${e.score.notes.join("; ")}`);
  }

  return lines.join("\n") + "\n";
}

async function runPool(items, concurrency, fn) {
  const results = new Array(items.length);
  let idx = 0;
  async function worker() {
    while (idx < items.length) {
      const cur = idx++;
      results[cur] = await fn(items[cur], cur);
    }
  }
  await Promise.all(Array.from({ length: Math.min(concurrency, items.length) }, worker));
  return results;
}

async function main() {
  const args = parseArgs(process.argv.slice(2));
  if (args.tasksFile) {
    const resolved = fs.existsSync(args.tasksFile) ? path.resolve(args.tasksFile) : path.join(HERE, args.tasksFile);
    tasksFile = JSON.parse(fs.readFileSync(resolved, "utf8"));
  }
  const selectedConfigs = args.configs
    ? configsFile.configs.filter((c) => args.configs.includes(c.id))
    : configsFile.configs;
  const selectedTasks = tasksFile.tasks.filter((t) => {
    if (args.tasks && !args.tasks.includes(t.id)) return false;
    if (args.tier !== "all" && t.tier !== args.tier) return false;
    return true;
  });

  if (!selectedConfigs.length || !selectedTasks.length) {
    console.error("No matching configs or tasks.");
    process.exit(1);
  }

  if (args.dryRun) {
    console.log(`Dry run: ${selectedConfigs.length} configs × ${selectedTasks.length} tasks\n`);
    for (const c of selectedConfigs) {
      const sample = renderPreamble(c, configsFile, selectedTasks[3] || selectedTasks[0]);
      console.log(`=== ${c.id} (~${estimateTokens(sample)} tok, ${sample.length} chars) ===`);
      console.log(sample.split("The command,")[0].trim());
      console.log("");
    }
    return;
  }

  const stamp = new Date().toISOString().replace(/[:.]/g, "-").slice(0, 19);
  const outDir = args.out
    ? path.resolve(args.out)
    : path.join(HERE, "results", `${stamp}-${args.provider}-${args.model || "default"}`);
  fs.mkdirSync(outDir, { recursive: true });

  const jobs = [];
  for (const config of selectedConfigs) {
    for (const task of selectedTasks) {
      for (let run = 1; run <= args.runs; run++) {
        jobs.push({ config, task, run });
      }
    }
  }

  console.log(`Running ${jobs.length} trials (${selectedConfigs.length} configs × ${selectedTasks.length} tasks × ${args.runs} run) via ${args.provider}/${args.model || "default"} (concurrency=${args.concurrency})...`);

  const entries = await runPool(jobs, args.concurrency, async ({ config, task, run }, i) => {
    const prompt = renderPreamble(config, configsFile, task);
    const promptTokens = estimateTokens(prompt);
    const tag = `[${i + 1}/${jobs.length}] ${config.id} × ${task.id}${args.runs > 1 ? ` #${run}` : ""}`;
    try {
      const { decision, latencyMs, costUsd } = await callProvider(args.provider, args.model, prompt);
      const score = scoreDecision(decision, task);
      console.log(`${tag} -> ${score.total} (${decision.action}, ${score.spawnCount}sp, ${(latencyMs / 1000).toFixed(1)}s)`);
      return { configId: config.id, taskId: task.id, tier: task.tier, run, promptTokens, latencyMs, costUsd: costUsd ?? null, decision, score };
    } catch (err) {
      console.log(`${tag} -> ERROR: ${err.message}`);
      return { configId: config.id, taskId: task.id, tier: task.tier, run, promptTokens, error: err.message };
    }
  });

  const summary = summarizeResults(entries);
  const meta = {
    provider: args.provider,
    model: args.model,
    timestamp: new Date().toISOString(),
    configs: selectedConfigs.map((c) => c.id),
    tasks: selectedTasks.map((t) => t.id),
    runs: args.runs,
  };
  fs.writeFileSync(path.join(outDir, "results.json"), JSON.stringify({ meta, summary, entries }, null, 2));
  const md = buildMarkdownReport(meta, summary, entries);
  fs.writeFileSync(path.join(outDir, "report.md"), md);
  console.log(`\nSaved to ${outDir}\n`);
  console.log(md.split("## Notable Notes")[0].trim());
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
