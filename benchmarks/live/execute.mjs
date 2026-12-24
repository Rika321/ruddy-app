#!/usr/bin/env node
// Executes a live benchmark round across isolated worktrees/folders created by setup.mjs.
// Uses codex for Ruddy/Mallard code tasks and agy for Movie/Game tasks (zero repeated Claude prompts).
//
// Usage:
//   node benchmarks/live/execute.mjs --run round1 [--concurrency 4]

import { spawn } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const HERE = path.dirname(fileURLToPath(import.meta.url));
const configsFile = JSON.parse(fs.readFileSync(path.join(HERE, "configs.json"), "utf8"));
const tasksFile = JSON.parse(fs.readFileSync(path.join(HERE, "tasks.json"), "utf8"));

function parseArgs(argv) {
  const args = { run: null, concurrency: 4, tasks: null };
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    if (a === "--run") args.run = argv[++i];
    else if (a === "--concurrency") args.concurrency = Math.max(1, Number(argv[++i]) || 1);
    else if (a === "--tasks") args.tasks = argv[++i].split(",").map((s) => s.trim()).filter(Boolean);
  }
  if (!args.run) {
    console.error("Usage: node benchmarks/live/execute.mjs --run <runId> [--concurrency 4] [--tasks id1,id2]");
    process.exit(1);
  }
  return args;
}

const LEAD_META = {
  codex: { name: "Codex", model: "gpt-6.3-astra", tags: ["plans the work", "writes code", "fixes bugs", "writes tests"] },
  agy: { name: "Antigravity", model: "high", tags: ["plans the work", "writes articles", "designs UI", "writes code", "reviews visuals"] },
};

function buildPrompt(config, task, provider) {
  const lead = LEAD_META[provider];
  const header = [
    "[From Ruddy, the app this thread runs in. The user's message follows.]",
    config.instructionsOverride || configsFile.instructions_default,
  ];
  if (config.extraRules?.trim()) header.push(config.extraRules.trim());

  let body = header.join("\n") + "\n\n";
  if (config.includeManagerLine) {
    const tpl = config.managerLineFormat || "You ({leadName}, {leadModel}): {tags}";
    body += tpl
      .replaceAll("{leadName}", lead.name)
      .replaceAll("{leadModel}", lead.model)
      .replaceAll("{tags}", lead.tags.join(" · ")) + "\n\n";
  }
  body += `Work strictly inside the current directory. Do NOT leave this folder.\n\n${task.prompt}\n`;
  return body;
}

function runOne(entry, task, config, provider, logDir) {
  const started = Date.now();
  const slug = `${entry.taskId}__${entry.configId}`;
  const logPath = path.join(logDir, `${slug}.log`);
  const prompt = buildPrompt(config, task, provider);

  return new Promise((resolve) => {
    let child;
    if (provider === "codex") {
      child = spawn(
        "codex",
        ["exec", "--ephemeral", "--skip-git-repo-check", "-s", "workspace-write", "-C", entry.dir, "-"],
        { cwd: entry.dir, stdio: ["pipe", "pipe", "pipe"] }
      );
      child.stdin.write(prompt);
      child.stdin.end();
    } else {
      child = spawn(
        "agy",
        ["-p", prompt, "--add-dir", entry.dir, "--dangerously-skip-permissions", "--disable-slash-commands", "--no-server"],
        { cwd: entry.dir, stdio: ["ignore", "pipe", "pipe"] }
      );
    }

    const log = fs.createWriteStream(logPath);
    log.write(`=== ${slug} (${provider}) started ${new Date().toISOString()} ===\n`);
    child.stdout.on("data", (d) => log.write(d));
    child.stderr.on("data", (d) => log.write(d));

    const timer = setTimeout(() => {
      log.write("\n=== TIMED OUT (12m) ===\n");
      child.kill("SIGKILL");
    }, 12 * 60 * 1000);

    child.on("close", (code) => {
      clearTimeout(timer);
      const ms = Date.now() - started;
      log.write(`\n=== EXIT ${code} after ${(ms / 1000).toFixed(1)}s ===\n`);
      log.end();
      resolve({ slug, taskId: entry.taskId, configId: entry.configId, provider, code, ms, logPath });
    });
    child.on("error", (err) => {
      clearTimeout(timer);
      const ms = Date.now() - started;
      log.write(`\n=== ERROR ${err.message} ===\n`);
      log.end();
      resolve({ slug, taskId: entry.taskId, configId: entry.configId, provider, code: -1, ms, error: err.message, logPath });
    });
  });
}

async function runPool(items, concurrency, fn) {
  const out = new Array(items.length);
  let idx = 0;
  async function worker() {
    while (idx < items.length) {
      const i = idx++;
      out[i] = await fn(items[i], i);
    }
  }
  await Promise.all(Array.from({ length: Math.min(concurrency, items.length) }, worker));
  return out;
}

async function main() {
  const args = parseArgs(process.argv.slice(2));
  const runRoot = path.join(HERE, "worktrees", args.run);
  const manifestPath = path.join(runRoot, "manifest.json");
  if (!fs.existsSync(manifestPath)) {
    console.error(`Manifest not found: ${manifestPath}`);
    process.exit(1);
  }
  const manifest = JSON.parse(fs.readFileSync(manifestPath, "utf8"));
  const logDir = path.join(HERE, "runs", args.run, "exec-logs");
  fs.mkdirSync(logDir, { recursive: true });

  const entries = manifest.entries.filter((e) => !args.tasks || args.tasks.includes(e.taskId));
  console.log(`Executing ${entries.length} live workspaces for run '${args.run}' (concurrency=${args.concurrency})...`);

  const timings = await runPool(entries, args.concurrency, async (entry, i) => {
    const task = tasksFile.tasks.find((t) => t.id === entry.taskId);
    const config = configsFile.configs.find((c) => c.id === entry.configId);
    const provider = task.domain === "document" ? "codex" : task.type === "git-worktree" ? "codex" : "agy";
    console.log(`[${i + 1}/${entries.length}] START ${entry.taskId} × ${entry.configId} (${provider})`);
    const res = await runOne(entry, task, config, provider, logDir);
    console.log(`[${i + 1}/${entries.length}] DONE  ${entry.taskId} × ${entry.configId} -> exit ${res.code} (${(res.ms / 1000).toFixed(1)}s)`);
    return res;
  });

  fs.writeFileSync(path.join(HERE, "runs", args.run, "timings.json"), JSON.stringify(timings, null, 2));
  console.log(`\nDone! Logs + timings saved in ${path.join(HERE, "runs", args.run)}`);
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
