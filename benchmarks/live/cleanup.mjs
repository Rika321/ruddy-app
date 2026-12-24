#!/usr/bin/env node
// Safely removes git worktrees created by setup.mjs and prunes git metadata.
//
// Usage:
//   node benchmarks/live/cleanup.mjs --run <runId> [--delete-branches] [--delete-runs]

import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const HERE = path.dirname(fileURLToPath(import.meta.url));
const argv = process.argv.slice(2);
const idx = argv.indexOf("--run");
if (idx < 0 || !argv[idx + 1]) {
  console.error("Usage: node benchmarks/live/cleanup.mjs --run <runId> [--delete-branches] [--delete-runs]");
  process.exit(1);
}
const run = argv[idx + 1];
const deleteBranches = argv.includes("--delete-branches");
const deleteRuns = argv.includes("--delete-runs");

const runRoot = path.join(HERE, "worktrees", run);
const manifestPath = path.join(runRoot, "manifest.json");
if (!fs.existsSync(manifestPath)) {
  console.error(`Manifest not found: ${manifestPath}`);
  process.exit(1);
}

const manifest = JSON.parse(fs.readFileSync(manifestPath, "utf8"));
const repos = new Set();

for (const entry of manifest.entries) {
  if (entry.type === "git-worktree" && entry.repo) {
    repos.add(entry.repo);
    if (fs.existsSync(entry.dir)) {
      try {
        execFileSync("git", ["-C", entry.repo, "worktree", "remove", "--force", entry.dir], { stdio: "inherit" });
      } catch (err) {
        console.warn(`Could not remove worktree ${entry.dir}: ${err.message}`);
      }
    }
    if (deleteBranches && entry.branch) {
      try {
        execFileSync("git", ["-C", entry.repo, "branch", "-D", entry.branch], { stdio: "inherit" });
      } catch {
        // branch may not exist
      }
    }
  } else if (fs.existsSync(entry.dir)) {
    fs.rmSync(entry.dir, { recursive: true, force: true });
    console.log(`REMOVED: ${entry.dir}`);
  }
}

for (const repo of repos) {
  execFileSync("git", ["-C", repo, "worktree", "prune"], { stdio: "inherit" });
}
fs.rmSync(runRoot, { recursive: true, force: true });
if (deleteRuns) {
  fs.rmSync(path.join(HERE, "runs", run), { recursive: true, force: true });
}
console.log(`Cleaned up run: ${run}`);
