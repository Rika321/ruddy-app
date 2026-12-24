#!/usr/bin/env node
// Runs objective checks on every workspace in a live benchmark run, collects diffs/files,
// and creates anonymized blind evaluation bundles (A, B, C...) with a sealed key.
//
// Usage:
//   node benchmarks/live/collect.mjs --run <runId>

import { execSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const HERE = path.dirname(fileURLToPath(import.meta.url));
const tasksFile = JSON.parse(fs.readFileSync(path.join(HERE, "tasks.json"), "utf8"));
const LABELS = "ABCDEFGHIJKLMN".split("");

function parseArgs(argv) {
  const idx = argv.indexOf("--run");
  if (idx < 0 || !argv[idx + 1]) {
    console.error("Usage: node benchmarks/live/collect.mjs --run <runId>");
    process.exit(1);
  }
  return { run: argv[idx + 1] };
}

function shuffle(arr) {
  const out = [...arr];
  for (let i = out.length - 1; i > 0; i--) {
    const j = Math.floor(Math.random() * (i + 1));
    [out[i], out[j]] = [out[j], out[i]];
  }
  return out;
}

function scrubPaths(text, entryDir, runRoot) {
  if (!text) return text;
  return text
    .replaceAll(entryDir, "<WORKSPACE>")
    .replaceAll(runRoot, "<RUN_ROOT>")
    .replace(/\b[\w-]+__(?:v0-today|v1-minimal-you|v3-efficiency-nudge|v4-partial-ask|v5-ledger)\b/g, "<WORKSPACE>");
}

function runCheck(cmd, cwd, runRoot) {
  const started = Date.now();
  try {
    const output = execSync(cmd, { cwd, stdio: ["ignore", "pipe", "pipe"], timeout: 120_000, encoding: "utf8" });
    return { ok: true, ms: Date.now() - started, output: scrubPaths(output.trim().slice(-1500), cwd, runRoot) };
  } catch (err) {
    const out = `${err.stdout || ""}\n${err.stderr || ""}`.trim().slice(-1500);
    return { ok: false, ms: Date.now() - started, output: scrubPaths(out, cwd, runRoot) };
  }
}

function listFiles(root, base = root) {
  const results = [];
  if (!fs.existsSync(root)) return results;
  for (const entry of fs.readdirSync(root, { withFileTypes: true })) {
    if (entry.name === "node_modules" || entry.name === ".git" || entry.name === "BENCHMARK_PROMPT.md") continue;
    const full = path.join(root, entry.name);
    if (entry.isDirectory()) results.push(...listFiles(full, base));
    else results.push(path.relative(base, full));
  }
  return results.sort();
}

function main() {
  const { run } = parseArgs(process.argv.slice(2));
  const manifestPath = path.join(HERE, "worktrees", run, "manifest.json");
  if (!fs.existsSync(manifestPath)) {
    console.error(`Manifest not found: ${manifestPath}`);
    process.exit(1);
  }
  const manifest = JSON.parse(fs.readFileSync(manifestPath, "utf8"));
  const runOut = path.join(HERE, "runs", run);
  const blindDir = path.join(runOut, "blind");
  const sealedDir = path.join(runOut, "sealed");
  fs.mkdirSync(blindDir, { recursive: true });
  fs.mkdirSync(sealedDir, { recursive: true });

  const key = {};
  const summary = [];
  const byTask = new Map();
  for (const e of manifest.entries) {
    const list = byTask.get(e.taskId) || [];
    list.push(e);
    byTask.set(e.taskId, list);
  }

  for (const [taskId, entries] of byTask.entries()) {
    const task = tasksFile.tasks.find((t) => t.id === taskId);
    if (!task) continue;
    const taskBlindDir = path.join(blindDir, taskId);
    fs.mkdirSync(taskBlindDir, { recursive: true });
    const randomized = shuffle(entries);
    key[taskId] = {};

    const taskSummary = { taskId, title: task.title, domain: task.domain, judgeFocus: task.judgeFocus, candidates: [] };

    for (let i = 0; i < randomized.length; i++) {
      const entry = randomized[i];
      const label = LABELS[i] || `C${i + 1}`;
      key[taskId][label] = { configId: entry.configId, dir: entry.dir };

      const runRoot = path.join(HERE, "worktrees", run);
      const checks = (task.checks || []).map((c) => ({ name: c.name, cmd: c.cmd, ...runCheck(c.cmd, entry.dir, runRoot) }));
      const allPass = checks.every((c) => c.ok);
      const candDir = path.join(taskBlindDir, label);
      fs.mkdirSync(candDir, { recursive: true });

      let artifactSummary = "";
      if (task.type === "git-worktree") {
        let diff = "";
        let stat = "";
        try {
          stat = execSync("git status --short", { cwd: entry.dir, encoding: "utf8" }).trim();
          diff = execSync("git diff HEAD", { cwd: entry.dir, encoding: "utf8", maxBuffer: 5 * 1024 * 1024 });
        } catch {
          // ignore
        }
        fs.writeFileSync(path.join(candDir, "diff.patch"), diff || "(no tracked diff)");
        fs.writeFileSync(path.join(candDir, "status.txt"), stat || "(clean)");
        // Copy newly created untracked files so the judge never needs the real worktree path.
        const untrackedOut = path.join(candDir, "new-files");
        for (const line of stat ? stat.split("\n") : []) {
          if (!line.startsWith("?? ")) continue;
          const rel = line.slice(3).trim();
          if (rel === "BENCHMARK_PROMPT.md" || rel === "node_modules") continue;
          const src = path.join(entry.dir, rel);
          const dst = path.join(untrackedOut, rel);
          if (fs.existsSync(src)) {
            fs.mkdirSync(path.dirname(dst), { recursive: true });
            fs.cpSync(src, dst, { recursive: true });
          }
        }
        artifactSummary = `status lines: ${stat ? stat.split("\n").length : 0}, diff bytes: ${diff.length}`;
      } else {
        const files = listFiles(entry.dir);
        fs.writeFileSync(path.join(candDir, "files.txt"), files.join("\n") || "(no files)");
        const filesOut = path.join(candDir, "workspace");
        for (const rel of files) {
          const src = path.join(entry.dir, rel);
          const dst = path.join(filesOut, rel);
          fs.mkdirSync(path.dirname(dst), { recursive: true });
          fs.copyFileSync(src, dst);
        }
        artifactSummary = `files: ${files.length} (${files.slice(0, 8).join(", ")})`;
      }

      // Omit sourceDir/configId so blind evaluation cannot leak which config produced this label.
      const checkReport = { label, allPass, checks, artifactSummary };
      fs.writeFileSync(path.join(candDir, "checks.json"), JSON.stringify(checkReport, null, 2));
      taskSummary.candidates.push({ label, allPass, passed: checks.filter((c) => c.ok).length, total: checks.length, artifactSummary });
      console.log(`${taskId} [${label}] (${entry.configId}): ${checks.filter((c) => c.ok).length}/${checks.length} checks passed`);
    }

    fs.writeFileSync(path.join(taskBlindDir, "task.json"), JSON.stringify(taskSummary, null, 2));
    summary.push(taskSummary);
  }

  fs.writeFileSync(path.join(sealedDir, "key.json"), JSON.stringify(key, null, 2));
  fs.writeFileSync(path.join(runOut, "summary.json"), JSON.stringify(summary, null, 2));
  console.log(`\nBlind bundles saved: ${blindDir}`);
  console.log(`Sealed mapping (do NOT show to judge): ${path.join(sealedDir, "key.json")}`);
}

main();
