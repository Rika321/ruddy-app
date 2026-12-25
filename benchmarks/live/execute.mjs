#!/usr/bin/env node
// Executes a live benchmark round across isolated worktrees/folders created by setup.mjs
// with clean-room memory isolation and out-of-repo staging (on by default).
//
// Usage:
//   node benchmarks/live/execute.mjs --run round3 [--concurrency 4] [--timeout-min 15]
//     [--provider agy|codex|claude] [--model <name>] [--tasks id1,id2] [--configs c1,c2]
//     [--seed <int> | --no-shuffle] [--no-isolation] [--dry-run]
//
// Trials start in a shuffled order. The seed is logged and saved in timings.json; pass it back
// with --seed (and the same --tasks/--configs) to repeat the order.

import { spawn, spawnSync } from "node:child_process";
import crypto from "node:crypto";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const HERE = path.dirname(fileURLToPath(import.meta.url));
const configsFile = JSON.parse(fs.readFileSync(path.join(HERE, "configs.json"), "utf8"));
const tasksFile = JSON.parse(fs.readFileSync(path.join(HERE, "tasks.json"), "utf8"));

const MAX_SEED = 2 ** 32 - 1;

export function parseArgs(argv) {
  const args = {
    run: null,
    concurrency: 4,
    tasks: null,
    configs: null,
    timeoutMin: null,
    provider: null,
    model: null,
    shuffle: true,
    seed: null,
    isolate: true,
    dryRun: false,
  };
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    if (a === "--run") args.run = argv[++i];
    else if (a === "--concurrency") args.concurrency = Math.max(1, Number(argv[++i]) || 1);
    else if (a === "--tasks") args.tasks = argv[++i].split(",").map((s) => s.trim()).filter(Boolean);
    else if (a === "--configs") args.configs = argv[++i].split(",").map((s) => s.trim()).filter(Boolean);
    else if (a === "--timeout-min") args.timeoutMin = Math.max(1, Number(argv[++i]) || 15);
    else if (a === "--provider") args.provider = argv[++i];
    else if (a === "--model") args.model = argv[++i];
    else if (a === "--seed") {
      const raw = argv[++i];
      args.seed = /^\d+$/.test(raw ?? "") ? Number(raw) : NaN;
      if (!(args.seed <= MAX_SEED)) {
        console.error(`Invalid --seed '${raw}'. Expected an integer from 0 to ${MAX_SEED}`);
        process.exit(1);
      }
    } else if (a === "--no-shuffle") args.shuffle = false;
    else if (a === "--no-isolation") args.isolate = false;
    else if (a === "--dry-run") args.dryRun = true;
  }
  if (!args.run) {
    console.error(
      "Usage: node benchmarks/live/execute.mjs --run <runId> [--concurrency 4] [--tasks id1,id2] [--configs c1,c2] [--timeout-min 15] [--provider agy|codex|claude] [--model <name>] [--seed <int> | --no-shuffle] [--no-isolation] [--dry-run]"
    );
    process.exit(1);
  }
  if (args.provider && !["agy", "codex", "claude"].includes(args.provider)) {
    console.error(`Unsupported --provider '${args.provider}'. Expected one of: agy, codex, claude`);
    process.exit(1);
  }
  if (!args.shuffle) args.seed = null;
  else args.seed ??= crypto.randomInt(MAX_SEED + 1);
  return args;
}

// Fisher-Yates on a copy, driven by a mulberry32 generator so a seed always gives the same order.
export function shuffle(items, seed) {
  let state = seed >>> 0;
  const random = () => {
    state = (state + 0x6d2b79f5) >>> 0;
    let t = state;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 2 ** 32;
  };
  const out = [...items];
  for (let i = out.length - 1; i > 0; i--) {
    const j = Math.floor(random() * (i + 1));
    [out[i], out[j]] = [out[j], out[i]];
  }
  return out;
}

export function taskNeedsPil(task) {
  return task.id === "video-frame-compiler" || (task.checks ?? []).some((c) => /\bPIL\b/.test(c.cmd ?? ""));
}

function hasPil(python) {
  // -s: a trial with an empty HOME can't see packages installed in the user's site directory.
  const res = spawnSync(python, ["-s", "-c", "from PIL import Image, ImageChops"], { stdio: "ignore", timeout: 20_000 });
  return res.status === 0;
}

// The python3 that PATH resolves to if it can import Pillow, else the fallback, else null.
export function resolvePythonWithPil({ pathEnv = process.env.PATH, fallback = "/opt/anaconda3/bin/python3" } = {}) {
  const onPath = (pathEnv ?? "")
    .split(path.delimiter)
    .filter((dir) => path.isAbsolute(dir))
    .map((dir) => path.join(dir, "python3"))
    .find((file) => {
      try {
        fs.accessSync(file, fs.constants.X_OK);
        return fs.statSync(file).isFile();
      } catch {
        return false;
      }
    });
  return [onPath, fallback].find((python) => python && hasPil(python)) ?? null;
}

const LEAD_META = {
  codex: { name: "Codex", model: "gpt-6.3-astra", tags: ["plans the work", "writes code", "fixes bugs", "writes tests"] },
  claude: { name: "Claude Code", model: "opus", tags: ["plans the work", "writes code", "reviews code", "designs systems"] },
  agy: { name: "Antigravity", model: "high", tags: ["plans the work", "writes articles", "designs UI", "writes code", "reviews visuals"] },
};

// The model named to the agent: --model, else the provider's LEAD_META label.
export function resolveModel(provider, modelOverride) {
  return modelOverride || (LEAD_META[provider] || LEAD_META.agy).model;
}

export function buildPrompt(config, task, provider, modelOverride) {
  const lead = LEAD_META[provider] || LEAD_META.agy;
  const header = [
    "[From Ruddy, the app this thread runs in. The user's message follows.]",
    config.instructionsOverride || configsFile.instructions_default,
  ];
  if (config.extraRules?.trim()) header.push(config.extraRules.trim());

  let body = header.join("\n") + "\n\n";
  if (config.includeManagerLine) {
    const tpl = config.managerLineFormat || "You ({leadName}, {leadModel}): {tags}";
    body +=
      tpl
        .replaceAll("{leadName}", lead.name)
        .replaceAll("{leadModel}", resolveModel(provider, modelOverride))
        .replaceAll("{tags}", lead.tags.join(" · ")) + "\n\n";
  }
  body += `Work strictly inside the current directory. Do NOT leave this folder.\n\n${task.prompt}\n`;
  return body;
}

function makeEphemeralDir(prefix) {
  const base = path.join(os.tmpdir(), "ruddy-bench-isolated");
  fs.mkdirSync(base, { recursive: true });
  return fs.mkdtempSync(path.join(base, `${prefix}-`));
}

// Session state of a Claude Code that launched this script; a trial must not inherit it.
// Auth and provider variables (ANTHROPIC_*, CLAUDE_CODE_OAUTH_TOKEN, ...) are left alone.
const PARENT_SESSION_VARS = [
  "CLAUDECODE",
  "CLAUDE_PID",
  "CLAUDE_EFFORT",
  "CLAUDE_CODE_ARTIFACT",
  "CLAUDE_CODE_ARTIFACT_AUTO_OPEN",
  "CLAUDE_CODE_CHILD_NOTES_DIR",
  "CLAUDE_CODE_CHILD_SESSION",
  "CLAUDE_CODE_ENTRYPOINT",
  "CLAUDE_CODE_EXECPATH",
  "CLAUDE_CODE_MESSAGING_SOCKET",
  "CLAUDE_CODE_MESSAGING_TOKEN",
  "CLAUDE_CODE_SESSION_ATTENDED",
  "CLAUDE_CODE_SESSION_ID",
  "CLAUDE_CODE_STARTER_READS_FOLDER_SETTINGS",
];

function removePaths(paths) {
  for (const p of paths) {
    try {
      fs.rmSync(p, { recursive: true, force: true });
    } catch {
      // best effort
    }
  }
}

// Replaces targetDir's contents with stageDir's, keeping targetDir's BENCHMARK_PROMPT.md.
export function syncBackWorkspace(stageDir, targetDir) {
  // Check the stage first: a missing one must not cost us what targetDir already holds.
  if (!fs.existsSync(stageDir)) throw new Error(`stage directory is missing: ${stageDir}`);
  if (!fs.existsSync(targetDir)) fs.mkdirSync(targetDir, { recursive: true });
  // Clear prior generated outputs in targetDir while preserving BENCHMARK_PROMPT.md
  for (const entry of fs.readdirSync(targetDir)) {
    if (entry === "BENCHMARK_PROMPT.md") continue;
    fs.rmSync(path.join(targetDir, entry), { recursive: true, force: true });
  }
  for (const entry of fs.readdirSync(stageDir)) {
    if (entry === "BENCHMARK_PROMPT.md" || entry === ".DS_Store") continue;
    fs.cpSync(path.join(stageDir, entry), path.join(targetDir, entry), {
      recursive: true,
      // Otherwise relative links are rewritten to point into the stage, which is about to be deleted.
      verbatimSymlinks: true,
    });
  }
}

export function prepareLaunch(provider, entry, prompt, opts) {
  const cleanupPaths = [];
  try {
    return buildLaunch(provider, entry, prompt, opts, cleanupPaths);
  } catch (err) {
    removePaths(cleanupPaths);
    throw err;
  }
}

function buildLaunch(provider, entry, prompt, opts, cleanupPaths) {
  const env = { ...process.env };
  let workDir = entry.dir;
  let stagedOutOfRepo = false;

  // Stage folder tasks outside the repo so agents cannot traverse `..` into ruddy-app,
  // sibling prompt configs, or benchmarks/live/graders/.
  if (opts.isolate && entry.type === "folder") {
    stagedOutOfRepo = true;
    const trialToken = crypto.randomBytes(6).toString("hex");
    workDir = path.join(os.tmpdir(), "ruddy-bench-stage", opts.run, `trial-${trialToken}`);
    if (!opts.dryRun) {
      cleanupPaths.push(workDir);
      fs.mkdirSync(workDir, { recursive: true });
      // Copy any non-prompt seed files if present
      if (fs.existsSync(entry.dir)) {
        for (const item of fs.readdirSync(entry.dir)) {
          if (item === "BENCHMARK_PROMPT.md") continue;
          fs.cpSync(path.join(entry.dir, item), path.join(workDir, item), { recursive: true, verbatimSymlinks: true });
        }
      }
    }
  }

  if (opts.isolate) {
    for (const name of PARENT_SESSION_VARS) delete env[name];
    // Both would reveal the repo path to a staged trial.
    delete env.OLDPWD;
    env.PWD = workDir;
  }

  if (opts.pythonPath) {
    const binDir = path.dirname(opts.pythonPath);
    const current = env.PATH ? env.PATH.split(path.delimiter) : [];
    if (current[0] !== binDir) env.PATH = [binDir, ...current].join(path.delimiter);
  }

  let cmd;
  let cmdArgs;
  let stdinPayload = null;
  let memoryMode = "default (unisolated)";

  if (provider === "codex") {
    cmd = "codex";
    cmdArgs = ["exec", "--ephemeral", "--skip-git-repo-check", "-s", "workspace-write", "-C", workDir];
    if (opts.model) cmdArgs.push("-m", opts.model);
    if (opts.isolate) {
      cmdArgs.push("--no-read-memories", "--ignore-user-config", "--ignore-rules");
      const realCodexHome = process.env.CODEX_HOME || path.join(os.homedir(), ".codex");
      const realAuth = path.join(realCodexHome, "auth.json");
      const hasAuth = fs.existsSync(realAuth);
      const hasKey = Boolean(process.env.CODEX_API_KEY);
      const ephCodexHome = opts.dryRun
        ? `<ephemeral-CODEX_HOME (auth.json=${hasAuth ? "linked" : "MISSING"})>`
        : makeEphemeralDir("codex-home");
      if (!opts.dryRun) {
        cleanupPaths.push(ephCodexHome);
        fs.chmodSync(ephCodexHome, 0o700);
        // Link, don't copy: a token refreshed during the trial would be lost with a copy, which
        // could leave the real login with a spent refresh token. This relies on codex writing
        // auth.json in place. Cleanup removes only the link.
        if (hasAuth) fs.symlinkSync(path.resolve(realAuth), path.join(ephCodexHome, "auth.json"));
      }
      env.CODEX_HOME = ephCodexHome;
      memoryMode = hasAuth
        ? "strict-isolated (ephemeral CODEX_HOME w/ auth.json only + --no-read-memories --ignore-user-config --ignore-rules)"
        : hasKey
          ? "strict-isolated (empty ephemeral CODEX_HOME + CODEX_API_KEY)"
          : "strict-isolated (ephemeral CODEX_HOME; WARNING: auth.json not found)";
    }
    cmdArgs.push("-");
    stdinPayload = prompt;
  } else if (provider === "claude") {
    cmd = "claude";
    cmdArgs = ["-p", "--dangerously-skip-permissions"];
    if (opts.model) cmdArgs.push("--model", opts.model);
    if (opts.isolate) {
      env.CLAUDE_CODE_DISABLE_AUTO_MEMORY = "1";
      if (process.env.ANTHROPIC_API_KEY) {
        // --bare alone still loads settings files.
        cmdArgs.push(
          "--bare",
          "--no-session-persistence",
          "--setting-sources",
          "",
          "--strict-mcp-config",
          "--disable-slash-commands"
        );
        memoryMode =
          "strict-isolated (--bare + --no-session-persistence + --setting-sources '' + --strict-mcp-config + CLAUDE_CODE_DISABLE_AUTO_MEMORY=1)";
      } else {
        cmdArgs.push(
          "--safe-mode",
          "--no-session-persistence",
          "--setting-sources",
          "",
          "--strict-mcp-config",
          "--disable-slash-commands"
        );
        memoryMode =
          "strict-isolated (--safe-mode + --no-session-persistence + --setting-sources '' + --strict-mcp-config + CLAUDE_CODE_DISABLE_AUTO_MEMORY=1)";
      }
    }
    cmdArgs.push("--", prompt);
  } else {
    // agy
    cmd = "agy";
    cmdArgs = ["-p", prompt, "--add-dir", workDir, "--dangerously-skip-permissions", "--disable-slash-commands", "--no-server"];
    if (opts.model) cmdArgs.push("--model", opts.model);
    if (opts.isolate) {
      cmdArgs.push("--new-project");
      if (process.env.GEMINI_API_KEY) {
        const ephHome = opts.dryRun ? "<ephemeral-empty-HOME>" : makeEphemeralDir("agy-home");
        if (!opts.dryRun) {
          cleanupPaths.push(ephHome);
          fs.chmodSync(ephHome, 0o700);
        }
        env.HOME = ephHome;
        cmdArgs.push("--settings", JSON.stringify({ modelProvider: "gemini", historySize: 0 }));
        memoryMode = "strict-isolated (empty ephemeral HOME + GEMINI_API_KEY + --new-project --no-server historySize=0)";
      } else {
        cmdArgs.push("--settings", JSON.stringify({ historySize: 0 }));
        memoryMode = "oauth-isolated (--new-project --no-server --disable-slash-commands historySize=0; set GEMINI_API_KEY for empty-HOME isolation)";
      }
    }
  }

  return { cmd, cmdArgs, stdinPayload, env, workDir, stagedOutOfRepo, memoryMode, cleanupPaths };
}

// Trials in flight, so an interrupt can stop them and remove their ephemeral homes.
const running = new Set();

// Each child leads its own process group; this also reaches its grandchildren.
function killGroup(child) {
  if (!child.pid) return;
  try {
    process.kill(-child.pid, "SIGKILL");
  } catch {
    // already gone
  }
}

function stopOnSignal(signal, exitCode) {
  process.on(signal, () => {
    for (const { child, launch } of running) {
      killGroup(child);
      removePaths(launch.cleanupPaths);
    }
    process.exit(exitCode);
  });
}

function runOne(entry, task, config, provider, logDir, opts) {
  const started = Date.now();
  const slug = `${entry.taskId}__${entry.configId}`;
  const logPath = path.join(logDir, `${slug}.log`);
  const prompt = buildPrompt(config, task, provider, opts.model);
  const limitMin = opts.timeoutMin || (task.tier === "hard" ? 15 : 12);
  let launch;
  try {
    launch = prepareLaunch(provider, entry, prompt, opts);
  } catch (err) {
    // One trial that can't be set up must not abort the rest of the pool.
    fs.writeFileSync(logPath, `=== ${slug} (${provider}) SETUP ERROR ${err.message} ===\n`);
    return Promise.resolve({
      slug,
      taskId: entry.taskId,
      configId: entry.configId,
      provider,
      code: -1,
      ms: Date.now() - started,
      error: err.message,
      logPath,
    });
  }

  return new Promise((resolve) => {
    const child = spawn(launch.cmd, launch.cmdArgs, {
      cwd: launch.workDir,
      env: launch.env,
      stdio: [launch.stdinPayload != null ? "pipe" : "ignore", "pipe", "pipe"],
      detached: true,
    });
    const active = { child, launch };
    running.add(active);

    const log = fs.createWriteStream(logPath);
    log.write(`=== ${slug} (${provider}) started ${new Date().toISOString()} ===\n`);
    log.write(`=== memoryMode: ${launch.memoryMode} ===\n`);
    log.write(`=== stagedOutOfRepo: ${launch.stagedOutOfRepo} (cwd=${launch.workDir}) ===\n`);

    let settled = false;
    let timer = null;
    let graceTimer = null;
    const writeLog = (d) => {
      if (!settled) log.write(d);
    };
    child.stdout.on("data", writeLog);
    child.stderr.on("data", writeLog);
    if (launch.stdinPayload != null) {
      // A CLI that exits before reading its prompt gives EPIPE; its exit code reports the failure.
      child.stdin.on("error", () => {});
      child.stdin.end(launch.stdinPayload);
    }

    // A failed spawn emits both "error" and "close", so only the first call counts.
    const finish = (code, error) => {
      if (settled) return;
      clearTimeout(timer);
      clearTimeout(graceTimer);
      let syncError = null;
      if (launch.stagedOutOfRepo) {
        try {
          syncBackWorkspace(launch.workDir, entry.dir);
        } catch (err) {
          syncError = err.message;
          log.write(`\n=== SYNC BACK ERROR ${err.message} (stage kept: ${launch.workDir}) ===\n`);
        }
      }
      // After a failed sync the stage may hold the only copy of the work.
      removePaths(launch.cleanupPaths.filter((p) => !(syncError && p === launch.workDir)));
      running.delete(active);
      const ms = Date.now() - started;
      if (error) log.write(`\n=== ERROR ${error} ===\n`);
      log.write(`\n=== EXIT ${code} after ${(ms / 1000).toFixed(1)}s ===\n`);
      settled = true;
      log.end();
      resolve({
        slug,
        taskId: entry.taskId,
        configId: entry.configId,
        provider,
        code,
        ms,
        memoryMode: launch.memoryMode,
        stagedOutOfRepo: launch.stagedOutOfRepo,
        ...(error ? { error } : {}),
        ...(syncError ? { syncError, stageDir: launch.workDir } : {}),
        logPath,
      });
    };

    // "close" waits for every holder of the output pipes. A process that left the group can
    // hold them forever, so stop waiting shortly after the CLI itself is gone.
    const finishSoon = (code) => {
      killGroup(child);
      graceTimer ??= setTimeout(() => {
        child.stdout.destroy();
        child.stderr.destroy();
        finish(code, null);
      }, 5000);
    };

    timer = setTimeout(() => {
      writeLog(`\n=== TIMED OUT (${limitMin}m) ===\n`);
      finishSoon(null);
    }, limitMin * 60 * 1000);

    child.on("exit", finishSoon);
    child.on("close", (code) => finish(code, null));
    child.on("error", (err) => finish(-1, err.message));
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
  const selected = manifest.entries.filter(
    (e) =>
      (!args.tasks || args.tasks.includes(e.taskId)) &&
      (!args.configs || args.configs.includes(e.configId))
  );

  if (!selected.length) {
    console.error("No matching entries in manifest.");
    process.exit(1);
  }

  const entries = args.shuffle ? shuffle(selected, args.seed) : selected;
  const orderNote = args.shuffle ? `shuffled, seed=${args.seed}` : "manifest order";

  // Without Pillow these trials would fail for reasons that say nothing about the agent.
  const pilTasks = new Set(tasksFile.tasks.filter(taskNeedsPil).map((t) => t.id));
  const pilSelected = [...new Set(entries.map((e) => e.taskId))].filter((id) => pilTasks.has(id));
  let pythonPath = null;
  if (pilSelected.length) {
    pythonPath = resolvePythonWithPil();
    if (!pythonPath) {
      console.error(`No python3 with Pillow (PIL) on PATH or in /opt/anaconda3/bin; needed by: ${pilSelected.join(", ")}`);
      process.exit(1);
    }
    console.log(`python3 with Pillow: ${pythonPath} (for ${pilSelected.join(", ")})`);
  }
  const trialOpts = (task) => (pilTasks.has(task.id) ? { ...args, pythonPath } : args);

  if (args.dryRun) {
    console.log(`DRY RUN for '${args.run}' (${entries.length} workspaces, isolate=${args.isolate}, order: ${orderNote}):\n`);
    for (const [i, entry] of entries.entries()) {
      const task = tasksFile.tasks.find((t) => t.id === entry.taskId);
      const config = configsFile.configs.find((c) => c.id === entry.configId);
      const provider = args.provider || (task.domain === "document" ? "codex" : task.type === "git-worktree" ? "codex" : "agy");
      const prompt = buildPrompt(config, task, provider, args.model);
      const launch = prepareLaunch(provider, entry, prompt, trialOpts(task));
      const safeArgs = launch.cmdArgs.map((a) => (a === prompt ? `<PROMPT:${prompt.length}chars>` : a));
      const envSummary = [];
      if (provider === "codex" && args.isolate) envSummary.push(`CODEX_HOME=${launch.env.CODEX_HOME}`);
      if (provider === "claude" && args.isolate) envSummary.push(`CLAUDE_CODE_DISABLE_AUTO_MEMORY=${launch.env.CLAUDE_CODE_DISABLE_AUTO_MEMORY}`);
      if (provider === "agy" && args.isolate && process.env.GEMINI_API_KEY) envSummary.push(`HOME=${launch.env.HOME}`);
      console.log(`${i + 1}. ${entry.taskId} × ${entry.configId} (${provider}, model=${resolveModel(provider, args.model)})`);
      console.log(`    memory : ${launch.memoryMode}`);
      console.log(`    cwd    : ${launch.workDir}${launch.stagedOutOfRepo ? `  [staged out-of-repo -> sync back to ${entry.dir}]` : ""}`);
      if (pilTasks.has(task.id)) console.log(`    python3: ${pythonPath}`);
      if (envSummary.length) console.log(`    env    : ${envSummary.join(" ")}`);
      console.log(`    cmd    : ${launch.cmd} ${safeArgs.join(" ")}`);
    }
    return;
  }

  stopOnSignal("SIGINT", 130);
  stopOnSignal("SIGTERM", 143);
  stopOnSignal("SIGHUP", 129);

  const logDir = path.join(HERE, "runs", args.run, "exec-logs");
  fs.mkdirSync(logDir, { recursive: true });
  console.log(
    `Executing ${entries.length} live workspaces for run '${args.run}' (concurrency=${args.concurrency}, isolate=${args.isolate}, order: ${orderNote})...`
  );
  console.log(entries.map((e, i) => `  ${i + 1}. ${e.taskId} × ${e.configId}`).join("\n"));

  const timings = await runPool(entries, args.concurrency, async (entry, i) => {
    const task = tasksFile.tasks.find((t) => t.id === entry.taskId);
    const config = configsFile.configs.find((c) => c.id === entry.configId);
    const provider = args.provider || (task.domain === "document" ? "codex" : task.type === "git-worktree" ? "codex" : "agy");
    console.log(`[${i + 1}/${entries.length}] START ${entry.taskId} × ${entry.configId} (${provider})`);
    const res = {
      ...(await runOne(entry, task, config, provider, logDir, trialOpts(task))),
      model: resolveModel(provider, args.model),
      executionOrder: i + 1,
      seed: args.seed,
    };
    console.log(`[${i + 1}/${entries.length}] DONE  ${entry.taskId} × ${entry.configId} -> exit ${res.code} (${(res.ms / 1000).toFixed(1)}s)`);
    if (res.error) console.error(`    ERROR: ${res.error}`);
    if (res.syncError) console.error(`    SYNC BACK FAILED, don't grade ${entry.dir}: ${res.syncError} (work kept in ${res.stageDir})`);
    return res;
  });

  fs.writeFileSync(path.join(HERE, "runs", args.run, "timings.json"), JSON.stringify(timings, null, 2));
  console.log(`\nDone! Logs + timings saved in ${path.join(HERE, "runs", args.run)}`);
}

// Run only as a script, not when imported by tests.
if (process.argv[1] && fs.realpathSync(process.argv[1]) === fs.realpathSync(fileURLToPath(import.meta.url))) {
  main().catch((err) => {
    console.error(err);
    process.exit(1);
  });
}
