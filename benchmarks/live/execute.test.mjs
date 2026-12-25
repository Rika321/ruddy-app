import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { afterEach, beforeEach, test } from "node:test";
import { fileURLToPath } from "node:url";

import {
  buildPrompt,
  parseArgs,
  prepareLaunch,
  resolveModel,
  resolvePythonWithPil,
  shuffle,
  syncBackWorkspace,
  taskNeedsPil,
} from "./execute.mjs";

const EXECUTE = fileURLToPath(new URL("./execute.mjs", import.meta.url));
const PROMPT = "do the task";
const PROMPT_FILE = "BENCHMARK_PROMPT.md";

let root;
let savedEnv;
let codexHome;
let folder;

// Every test gets its own HOME, CODEX_HOME and TMPDIR, and no API keys.
beforeEach(() => {
  savedEnv = { ...process.env };
  root = fs.mkdtempSync(path.join(os.tmpdir(), "execute-test-"));
  codexHome = path.join(root, "real-codex");
  const dirs = { HOME: path.join(root, "home"), CODEX_HOME: codexHome, TMPDIR: path.join(root, "tmp") };
  for (const [name, dir] of Object.entries(dirs)) {
    fs.mkdirSync(dir);
    process.env[name] = dir;
  }
  for (const name of ["ANTHROPIC_API_KEY", "GEMINI_API_KEY", "CODEX_API_KEY", "CLAUDE_CODE_DISABLE_AUTO_MEMORY"]) {
    delete process.env[name];
  }
  folder = path.join(root, "worktrees", "game__v0");
  write(path.join(folder, PROMPT_FILE), "original prompt");
});

afterEach(() => {
  for (const name of Object.keys(process.env)) if (!(name in savedEnv)) delete process.env[name];
  Object.assign(process.env, savedEnv);
  fs.rmSync(root, { recursive: true, force: true });
});

function write(file, text) {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, text);
}

const read = (...parts) => fs.readFileSync(path.join(...parts), "utf8");
const worktree = () => ({ type: "git-worktree", dir: folder });
const folderEntry = () => ({ type: "folder", dir: folder });

function launch(provider, entry = worktree(), opts = {}) {
  return prepareLaunch(provider, entry, PROMPT, { run: "t", isolate: true, dryRun: false, model: null, ...opts });
}

function assertFlags(args, flags) {
  for (const flag of flags) assert.ok(args.includes(flag), `expected ${flag} in ${args.join(" ")}`);
}

const valueAfter = (args, flag) => args[args.indexOf(flag) + 1];

test("codex: ephemeral CODEX_HOME holds only a link to auth.json, and cleanup keeps the real one", () => {
  write(path.join(codexHome, "auth.json"), "{}");
  write(path.join(codexHome, "AGENTS.md"), "personal memory");
  const l = launch("codex");
  assertFlags(l.cmdArgs, ["--ephemeral", "--no-read-memories", "--ignore-user-config", "--ignore-rules"]);
  assert.equal(valueAfter(l.cmdArgs, "-C"), folder);
  assert.equal(l.cmdArgs.at(-1), "-");
  assert.equal(l.stdinPayload, PROMPT);
  assert.notEqual(l.env.CODEX_HOME, codexHome);
  assert.deepEqual(fs.readdirSync(l.env.CODEX_HOME), ["auth.json"]);
  assert.equal(fs.statSync(l.env.CODEX_HOME).mode & 0o777, 0o700);
  assert.deepEqual(l.cleanupPaths, [l.env.CODEX_HOME]);

  // An in-place write (a refreshed token) reaches the real login.
  fs.writeFileSync(path.join(l.env.CODEX_HOME, "auth.json"), '{"refreshed":true}');
  fs.rmSync(l.env.CODEX_HOME, { recursive: true, force: true });
  assert.equal(read(codexHome, "auth.json"), '{"refreshed":true}');
});

test("codex: warns without auth.json, but not when CODEX_API_KEY is set", () => {
  const bare = launch("codex");
  assert.match(bare.memoryMode, /WARNING: auth\.json not found/);
  assert.deepEqual(fs.readdirSync(bare.env.CODEX_HOME), []);

  process.env.CODEX_API_KEY = "test-key";
  const keyed = launch("codex");
  assert.doesNotMatch(keyed.memoryMode, /WARNING/);
  assert.equal(keyed.env.CODEX_API_KEY, "test-key");
});

for (const [key, mode, otherMode] of [
  [null, "--safe-mode", "--bare"],
  ["test-key", "--bare", "--safe-mode"],
]) {
  test(`claude: ${mode} ${key ? "with" : "without"} ANTHROPIC_API_KEY`, () => {
    if (key) process.env.ANTHROPIC_API_KEY = key;
    const l = launch("claude", worktree(), { model: "opus" });
    assertFlags(l.cmdArgs, [
      mode,
      "--dangerously-skip-permissions",
      "--no-session-persistence",
      "--strict-mcp-config",
      "--disable-slash-commands",
    ]);
    assert.ok(!l.cmdArgs.includes(otherMode));
    assert.equal(valueAfter(l.cmdArgs, "--setting-sources"), "");
    assert.equal(valueAfter(l.cmdArgs, "--model"), "opus");
    assert.deepEqual(l.cmdArgs.slice(-2), ["--", PROMPT]);
    assert.equal(l.env.CLAUDE_CODE_DISABLE_AUTO_MEMORY, "1");
    assert.equal(l.stdinPayload, null);
    assert.deepEqual(l.cleanupPaths, []);
  });
}

test("agy: keeps HOME for its sign-in without GEMINI_API_KEY", () => {
  const l = launch("agy");
  assertFlags(l.cmdArgs, ["--new-project", "--no-server", "--disable-slash-commands"]);
  assert.equal(valueAfter(l.cmdArgs, "-p"), PROMPT);
  assert.deepEqual(JSON.parse(valueAfter(l.cmdArgs, "--settings")), { historySize: 0 });
  assert.equal(l.env.HOME, process.env.HOME);
  assert.match(l.memoryMode, /^oauth-isolated/);
  assert.deepEqual(l.cleanupPaths, []);
});

test("agy: gets an empty HOME with GEMINI_API_KEY", () => {
  process.env.GEMINI_API_KEY = "test-key";
  const l = launch("agy");
  assert.deepEqual(JSON.parse(valueAfter(l.cmdArgs, "--settings")), { modelProvider: "gemini", historySize: 0 });
  assert.notEqual(l.env.HOME, process.env.HOME);
  assert.deepEqual(fs.readdirSync(l.env.HOME), []);
  assert.deepEqual(l.cleanupPaths, [l.env.HOME]);
});

test("isolation drops the parent session and repo path from env, but keeps auth", () => {
  process.env.CLAUDECODE = "1";
  process.env.CLAUDE_CODE_SESSION_ID = "parent";
  process.env.CLAUDE_CODE_OAUTH_TOKEN = "token";
  process.env.OLDPWD = "/repo";
  const { env, workDir } = launch("claude", folderEntry());
  for (const name of ["CLAUDECODE", "CLAUDE_CODE_SESSION_ID", "OLDPWD"]) assert.ok(!(name in env), name);
  assert.equal(env.PWD, workDir);
  assert.equal(env.CLAUDE_CODE_OAUTH_TOKEN, "token");
});

for (const provider of ["codex", "claude", "agy"]) {
  test(`--no-isolation: ${provider} runs in place with the user's own env`, () => {
    process.env.ANTHROPIC_API_KEY = process.env.GEMINI_API_KEY = "test-key";
    const l = launch(provider, folderEntry(), { isolate: false });
    assert.equal(l.workDir, folder);
    assert.equal(l.stagedOutOfRepo, false);
    assert.deepEqual(l.env, { ...process.env });
    assert.deepEqual(l.cleanupPaths, []);
    assert.match(l.memoryMode, /unisolated/);
    for (const flag of ["--ignore-user-config", "--safe-mode", "--bare", "--setting-sources", "--new-project", "--settings"]) {
      assert.ok(!l.cmdArgs.includes(flag), flag);
    }
  });

  test(`staging: ${provider} gets a folder task outside the repo, without the prompt file`, () => {
    write(path.join(folder, "seed", "a.txt"), "seed");
    const l = launch(provider, folderEntry());
    assert.equal(l.stagedOutOfRepo, true);
    assert.ok(l.workDir.startsWith(path.join(process.env.TMPDIR, "ruddy-bench-stage") + path.sep));
    assert.doesNotMatch(l.workDir, /game__v0/);
    assert.deepEqual(fs.readdirSync(l.workDir), ["seed"]);
    assert.equal(read(l.workDir, "seed", "a.txt"), "seed");
    assert.ok(l.cleanupPaths.includes(l.workDir));
    if (provider === "codex") assert.equal(valueAfter(l.cmdArgs, "-C"), l.workDir);
    if (provider === "agy") assert.equal(valueAfter(l.cmdArgs, "--add-dir"), l.workDir);
  });
}

test("staging: git worktrees stay in place", () => {
  const l = launch("codex", worktree());
  assert.equal(l.stagedOutOfRepo, false);
  assert.equal(l.workDir, folder);
});

test("dry run creates nothing", () => {
  process.env.GEMINI_API_KEY = "test-key";
  for (const provider of ["codex", "claude", "agy"]) {
    assert.deepEqual(launch(provider, folderEntry(), { dryRun: true }).cleanupPaths, []);
  }
  assert.deepEqual(fs.readdirSync(process.env.TMPDIR), []);
});

test("a failed setup leaves no stage behind", () => {
  const notADir = path.join(root, "file");
  write(notADir, "");
  assert.throws(() => launch("codex", { type: "folder", dir: notADir }));
  assert.deepEqual(fs.readdirSync(path.join(process.env.TMPDIR, "ruddy-bench-stage", "t")), []);
});

test("syncBackWorkspace keeps BENCHMARK_PROMPT.md and replaces everything else", () => {
  const stage = path.join(root, "stage");
  write(path.join(folder, "stale.txt"), "old");
  write(path.join(stage, PROMPT_FILE), "changed by the agent");
  write(path.join(stage, ".DS_Store"), "");
  write(path.join(stage, "game", "index.html"), "new");
  fs.symlinkSync("index.html", path.join(stage, "game", "link.html"));
  syncBackWorkspace(stage, folder);
  assert.deepEqual(fs.readdirSync(folder).sort(), [PROMPT_FILE, "game"]);
  assert.equal(read(folder, PROMPT_FILE), "original prompt");
  // Still readable once the stage is gone.
  fs.rmSync(stage, { recursive: true });
  assert.equal(fs.readlinkSync(path.join(folder, "game", "link.html")), "index.html");
  assert.equal(read(folder, "game", "link.html"), "new");
});

test("syncBackWorkspace creates a missing target", () => {
  const stage = path.join(root, "stage");
  write(path.join(stage, "a.txt"), "a");
  syncBackWorkspace(stage, path.join(root, "new", "target"));
  assert.equal(read(root, "new", "target", "a.txt"), "a");
});

test("syncBackWorkspace leaves the target alone when the stage is missing", () => {
  write(path.join(folder, "work.txt"), "keep");
  assert.throws(() => syncBackWorkspace(path.join(root, "gone"), folder), /missing/);
  assert.equal(read(folder, "work.txt"), "keep");
});

test("buildPrompt adds rules and a filled-in manager line only when configured", () => {
  const task = { prompt: "Build a pond." };
  const plain = buildPrompt({ instructionsOverride: "Rules." }, task, "codex");
  assert.match(plain, /Rules\.\n\nWork strictly inside the current directory/);
  assert.ok(plain.endsWith("Build a pond.\n"));

  const full = buildPrompt({ instructionsOverride: "Rules.", extraRules: " Extra. ", includeManagerLine: true }, task, "claude");
  assert.match(full, /Rules\.\nExtra\.\n\nYou \(Claude Code, opus\): plans the work · /);
  assert.doesNotMatch(full, /\{lead|\{tags/);
});

test("importing does not run the CLI; running it does", () => {
  const opts = { encoding: "utf8", stdio: "pipe" };
  const script = `await import(${JSON.stringify(new URL("./execute.mjs", import.meta.url).href)}); console.log("imported")`;
  assert.equal(execFileSync(process.execPath, ["--input-type=module", "-e", script], opts), "imported\n");
  assert.throws(() => execFileSync(process.execPath, [EXECUTE], opts), /Usage:/);
});

test("shuffle: a seed fixes the order, and the input is left alone", () => {
  const items = Array.from({ length: 30 }, (_, i) => i);
  const once = shuffle(items, 7);
  assert.deepEqual(items, Array.from({ length: 30 }, (_, i) => i));
  assert.deepEqual(shuffle(items, 7), once);
  assert.notDeepEqual(once, items);
  assert.notDeepEqual(shuffle(items, 8), once);
  assert.deepEqual([...once].sort((a, b) => a - b), items);
  assert.deepEqual(shuffle([], 7), []);
});

test("shuffle: every order of three items comes up about equally often", () => {
  const counts = {};
  for (let seed = 0; seed < 6000; seed++) {
    const key = shuffle(["a", "b", "c"], seed).join("");
    counts[key] = (counts[key] ?? 0) + 1;
  }
  assert.equal(Object.keys(counts).length, 6);
  for (const [key, n] of Object.entries(counts)) assert.ok(n > 800 && n < 1200, `${key}: ${n}`);
});

test("parseArgs: shuffles with a fresh seed by default; --seed and --no-shuffle override it", () => {
  const auto = parseArgs(["--run", "t"]);
  assert.equal(auto.shuffle, true);
  assert.ok(Number.isInteger(auto.seed) && auto.seed >= 0);
  assert.equal(parseArgs(["--run", "t", "--seed", "0"]).seed, 0);
  const off = parseArgs(["--run", "t", "--seed", "5", "--no-shuffle"]);
  assert.deepEqual([off.shuffle, off.seed], [false, null]);
});

test("an invalid --seed is refused", () => {
  for (const value of [["abc"], ["1.5"], ["-1"], ["4294967296"], []]) {
    const res = spawnSync(process.execPath, [EXECUTE, "--run", "t", "--seed", ...value], { encoding: "utf8" });
    assert.equal(res.status, 1);
    assert.match(res.stderr, /Invalid --seed/);
  }
});

test("buildPrompt names the --model override, else the provider's default", () => {
  const config = { instructionsOverride: "Rules.", includeManagerLine: true };
  const task = { prompt: "Build a pond." };
  assert.match(buildPrompt(config, task, "claude", "sonnet"), /You \(Claude Code, sonnet\)/);
  assert.match(buildPrompt(config, task, "claude", null), /You \(Claude Code, opus\)/);
  assert.equal(resolveModel("claude", "sonnet"), "sonnet");
  assert.equal(resolveModel("claude", null), "opus");
});

// Stand-in python3 that can or can't import Pillow. Returns its path.
function fakePython(dir, withPil) {
  const file = path.join(root, dir, "python3");
  write(file, `#!/bin/sh\nexit ${withPil ? 0 : 1}\n`);
  fs.chmodSync(file, 0o755);
  return file;
}

test("resolvePythonWithPil: PATH first, then the fallback, else null", () => {
  const good = fakePython("good", true);
  const bad = fakePython("bad", false);
  const fallback = fakePython("fallback", true);
  const missing = path.join(root, "missing", "python3");
  const pathOf = (...files) => files.map((f) => path.dirname(f)).join(path.delimiter);
  assert.equal(resolvePythonWithPil({ pathEnv: pathOf(missing, good), fallback }), good);
  assert.equal(resolvePythonWithPil({ pathEnv: pathOf(bad, good), fallback }), fallback);
  assert.equal(resolvePythonWithPil({ pathEnv: "", fallback }), fallback);
  assert.equal(resolvePythonWithPil({ pathEnv: pathOf(bad), fallback: missing }), null);
});

test("taskNeedsPil: by id or by a check that uses PIL", () => {
  assert.equal(taskNeedsPil({ id: "video-frame-compiler" }), true);
  assert.equal(taskNeedsPil({ id: "x", checks: [{ cmd: "python3 -c 'from PIL import Image'" }] }), true);
  assert.equal(taskNeedsPil({ id: "x", checks: [{ cmd: "python3 -c 'print(1)' # PILOT" }] }), false);
});

test("pythonPath goes first on the trial's PATH, once", () => {
  process.env.PATH = "/usr/bin:/py/bin";
  const pathWith = (pythonPath) => launch("codex", worktree(), { pythonPath }).env.PATH;
  assert.equal(pathWith("/py/bin/python3"), "/py/bin:/usr/bin:/py/bin");
  assert.equal(pathWith("/usr/bin/python3"), "/usr/bin:/py/bin");
  assert.equal(pathWith(undefined), "/usr/bin:/py/bin");
});

// The CLI finds everything next to itself, so a copy runs without touching the real worktrees/ and
// runs/. A stub codex records the PATH and prompt it was given.
function sandboxCli(taskIds) {
  const bench = path.join(root, "bench");
  fs.mkdirSync(bench);
  for (const name of ["execute.mjs", "configs.json", "tasks.json"]) {
    fs.copyFileSync(new URL(`./${name}`, import.meta.url), path.join(bench, name));
  }
  const { configs } = JSON.parse(read(bench, "configs.json"));
  const configId = configs.find((c) => c.includeManagerLine).id;
  const entries = taskIds.map((taskId) => {
    const dir = path.join(bench, "worktrees", "t", taskId);
    fs.mkdirSync(dir, { recursive: true });
    return { taskId, configId, type: "folder", dir };
  });
  write(path.join(bench, "worktrees", "t", "manifest.json"), JSON.stringify({ entries }));
  const codex = path.join(root, "bin", "codex");
  write(codex, '#!/bin/sh\necho "$PATH" > path.txt\n/bin/cat > prompt.txt\n');
  fs.chmodSync(codex, 0o755);
  const run = (...args) =>
    spawnSync(process.execPath, [path.join(bench, "execute.mjs"), "--run", "t", "--provider", "codex", ...args], {
      encoding: "utf8",
    });
  return { bench, run };
}

test("a run records order, seed and model, and pins python3 only for tasks that need Pillow", () => {
  const { tasks } = JSON.parse(fs.readFileSync(new URL("./tasks.json", import.meta.url), "utf8"));
  const others = tasks.filter((t) => !taskNeedsPil(t)).slice(0, 4).map((t) => t.id);
  const ids = ["video-frame-compiler", ...others];
  const { bench, run } = sandboxCli(ids);
  const python = fakePython("py", true);
  const bin = path.join(root, "bin");
  process.env.PATH = [bin, path.dirname(python)].join(path.delimiter);

  const dry = run("--seed", "3", "--dry-run");
  assert.equal(dry.status, 0, dry.stderr);
  assert.match(dry.stdout, /seed=3/);
  assert.ok(dry.stdout.includes(`python3: ${python}`));
  assert.ok(!fs.existsSync(path.join(bench, "runs")));

  const res = run("--seed", "3", "--model", "test-model");
  assert.equal(res.status, 0, res.stderr);
  const timings = JSON.parse(read(bench, "runs", "t", "timings.json"));
  assert.deepEqual(timings.map((t) => t.taskId), shuffle(ids, 3));
  assert.deepEqual(timings.map((t) => t.executionOrder), [1, 2, 3, 4, 5]);
  for (const t of timings) {
    assert.deepEqual([t.code, t.seed, t.model], [0, 3, "test-model"]);
    const dir = path.join(bench, "worktrees", "t", t.taskId);
    assert.match(read(dir, "prompt.txt"), /test-model/);
    const first = read(dir, "path.txt").split(path.delimiter)[0];
    assert.equal(first, t.taskId === "video-frame-compiler" ? path.dirname(python) : bin);
  }

  assert.equal(run("--no-shuffle").status, 0);
  const plain = JSON.parse(read(bench, "runs", "t", "timings.json"));
  assert.deepEqual(plain.map((t) => t.taskId), ids);
  assert.equal(plain[0].seed, null);
  assert.equal(plain[0].model, resolveModel("codex", null));
});

test("a run stops before any trial when no python3 has Pillow", () => {
  const { bench, run } = sandboxCli(["video-frame-compiler"]);
  // Point the copy's fallback at nothing, so this machine's own Python doesn't matter.
  const cli = path.join(bench, "execute.mjs");
  fs.writeFileSync(cli, read(cli).replaceAll("/opt/anaconda3/bin", path.join(root, "none")));
  process.env.PATH = [path.join(root, "bin"), path.dirname(fakePython("bad", false))].join(path.delimiter);
  const res = run();
  assert.equal(res.status, 1);
  assert.match(res.stderr, /Pillow.*video-frame-compiler/);
  assert.ok(!fs.existsSync(path.join(bench, "runs")));
});
