#!/usr/bin/env node
// Creates isolated git worktrees (for Ruddy/Mallard) or fresh folders (for Movie/Game)
// under benchmarks/live/worktrees/<runId>/<taskId>__<configId>/.
//
// Usage:
//   node benchmarks/live/setup.mjs [--run my-eval] [--round 3] [--tier hard] [--tasks id1,id2] [--configs v0-today,v1-minimal-you,v3-efficiency-nudge]

import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const HERE = path.dirname(fileURLToPath(import.meta.url));
const configsFile = JSON.parse(fs.readFileSync(path.join(HERE, "configs.json"), "utf8"));
const tasksFile = JSON.parse(fs.readFileSync(path.join(HERE, "tasks.json"), "utf8"));

function parseArgs(argv) {
  const args = {
    run: new Date().toISOString().replace(/[:.]/g, "-").slice(0, 19),
    tasks: null,
    round: null,
    tier: null,
    configs: ["v0-today", "v1-minimal-you", "v3-efficiency-nudge"],
  };
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    if (a === "--run") args.run = argv[++i];
    else if (a === "--tasks") args.tasks = argv[++i].split(",").map((s) => s.trim()).filter(Boolean);
    else if (a === "--round") args.round = Number(argv[++i]);
    else if (a === "--tier") args.tier = argv[++i];
    else if (a === "--configs") args.configs = argv[++i].split(",").map((s) => s.trim()).filter(Boolean);
  }
  return args;
}

function renderTaskPrompt(config, task) {
  const lines = [config.instructionsOverride || configsFile.instructions_default];
  if (config.extraRules?.trim()) lines.push(config.extraRules.trim());
  const managerNote = config.includeManagerLine
    ? "\n\n(Note: when opening this folder in Ruddy, configure the Manager row tags to match the lead capabilities you want to test.)"
    : "";
  return `[Benchmark prompt config: ${config.id}]\n\n${lines.join("\n")}${managerNote}\n\n---\n\nTask:\n${task.prompt}\n`;
}

function main() {
  const args = parseArgs(process.argv.slice(2));
  let selectedTasks = tasksFile.tasks;
  if (args.tasks) selectedTasks = selectedTasks.filter((t) => args.tasks.includes(t.id));
  if (args.round != null && !Number.isNaN(args.round)) selectedTasks = selectedTasks.filter((t) => t.round === args.round);
  if (args.tier) selectedTasks = selectedTasks.filter((t) => t.tier === args.tier);
  const selectedConfigs = configsFile.configs.filter((c) => args.configs.includes(c.id));

  if (!selectedTasks.length || !selectedConfigs.length) {
    console.error("No matching tasks or configs.");
    process.exit(1);
  }

  const runRoot = path.join(HERE, "worktrees", args.run);
  const manifestPath = path.join(runRoot, "manifest.json");
  fs.mkdirSync(runRoot, { recursive: true });
  const wtPkg = path.join(HERE, "worktrees", "package.json");
  if (!fs.existsSync(wtPkg)) {
    fs.writeFileSync(wtPkg, JSON.stringify({ private: true, type: "commonjs" }, null, 2) + "\n");
  }

  const entries = [];
  for (const task of selectedTasks) {
    for (const config of selectedConfigs) {
      const slug = `${task.id}__${config.id}`;
      const dir = path.join(runRoot, slug);
      const branch = `bench/${args.run}/${slug}`;

      if (fs.existsSync(dir)) {
        console.log(`SKIP (exists): ${dir}`);
      } else if (task.type === "git-worktree") {
        execFileSync("git", ["-C", task.repo, "worktree", "add", "-b", branch, dir, "HEAD"], { stdio: "inherit" });
        // Symlink node_modules for fast local tests without duplicating packages.
        const srcModules = path.join(task.repo, "node_modules");
        const dstModules = path.join(dir, "node_modules");
        if (fs.existsSync(srcModules) && !fs.existsSync(dstModules)) {
          fs.symlinkSync(srcModules, dstModules, "dir");
        }
      } else {
        fs.mkdirSync(dir, { recursive: true });
      }

      const promptFile = path.join(dir, "BENCHMARK_PROMPT.md");
      fs.writeFileSync(promptFile, renderTaskPrompt(config, task));
      entries.push({
        taskId: task.id,
        domain: task.domain,
        type: task.type,
        repo: task.repo || null,
        branch: task.type === "git-worktree" ? branch : null,
        configId: config.id,
        dir,
        promptFile,
      });
      console.log(`READY: ${task.id} × ${config.id} -> ${dir}`);
    }
  }

  fs.writeFileSync(manifestPath, JSON.stringify({ run: args.run, createdAt: new Date().toISOString(), entries }, null, 2));
  console.log(`\nManifest saved: ${manifestPath}`);
  console.log(`Next:\n  1. Run each workspace directory in Ruddy (or with your agent CLI) using its BENCHMARK_PROMPT.md.\n  2. Collect objective checks & blind A/B bundles:\n     node benchmarks/live/collect.mjs --run ${args.run}\n  3. Generate the Codex evaluator brief:\n     node benchmarks/live/judge-brief.mjs --run ${args.run}`);
}

main();
