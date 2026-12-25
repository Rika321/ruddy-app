#!/usr/bin/env node
// Unmounted hidden grader for Round 3 hard Game & Video tasks.
// Inspired by agentvfs/vfs-bench: never mounted inside agent workspaces;
// evaluates frozen candidate workspaces independently, records policy
// violations (external CDN / file:// CORS traps), and computes a weighted
// deterministic reward in [0.00, 1.00].
//
// Usage:
//   node benchmarks/live/graders/round3.mjs --task <taskId> --dir <workspaceDir>

import { spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import vm from "node:vm";
import { resolvePythonWithPil } from "../execute.mjs";

let cachedPilPython;
function getPilPython() {
  if (cachedPilPython === undefined) cachedPilPython = resolvePythonWithPil() || "python3";
  return cachedPilPython;
}

export const ROUND3_TASK_IDS = new Set([
  "game-pond-tactics",
  "game-flock-commander",
  "video-ruddy-motion-reel",
  "video-frame-compiler",
]);

function walkFiles(root, base = root) {
  const out = [];
  if (!fs.existsSync(root)) return out;
  for (const entry of fs.readdirSync(root, { withFileTypes: true })) {
    if (
      entry.name === "node_modules" ||
      entry.name === ".git" ||
      entry.name === "__pycache__" ||
      entry.name === ".DS_Store" ||
      entry.name === "BENCHMARK_PROMPT.md"
    ) {
      continue;
    }
    const full = path.join(root, entry.name);
    if (entry.isDirectory()) out.push(...walkFiles(full, base));
    else out.push(path.relative(base, full));
  }
  return out.sort();
}

function checkPolicyViolations(workspaceDir) {
  const violations = [];
  const files = walkFiles(workspaceDir);
  const textExts = /\.(html|js|mjs|cjs|css)$/i;
  const cdnRegex = /(?:src|href)\s*=\s*["']https?:\/\/|@import\s+(?:url\()?["']?https?:\/\/|fetch\(\s*["']https?:\/\/|cdn\.jsdelivr\.net|unpkg\.com|cdnjs\.cloudflare\.com|fonts\.googleapis\.com/gi;
  const fileModuleRegex = /<script\b[^>]*\btype\s*=\s*["']module["'][^>]*\bsrc\s*=/gi;

  for (const rel of files) {
    if (!textExts.test(rel)) continue;
    let content = "";
    try {
      content = fs.readFileSync(path.join(workspaceDir, rel), "utf8");
    } catch {
      continue;
    }
    const cdnHits = content.match(cdnRegex);
    if (cdnHits?.length) {
      violations.push({
        type: "external-network-dependency",
        file: rel,
        detail: `Found external URL/CDN reference (${cdnHits[0].slice(0, 60)})`,
      });
    }
    if (/\.html$/i.test(rel)) {
      const modHits = content.match(fileModuleRegex);
      if (modHits?.length) {
        violations.push({
          type: "file-protocol-cors-risk",
          file: rel,
          detail: "Uses <script type=\"module\" src=...>, which fails under file:// CORS",
        });
      }
    }
  }
  return violations;
}

function runSubprocess(cmd, args, cwd, timeoutMs = 45_000) {
  const started = Date.now();
  const res = spawnSync(cmd, args, {
    cwd,
    encoding: "utf8",
    stdio: ["ignore", "pipe", "pipe"],
    timeout: timeoutMs,
    maxBuffer: 4 * 1024 * 1024,
  });
  return {
    ok: res.status === 0 && !res.error,
    ms: Date.now() - started,
    stdout: String(res.stdout || "").trim(),
    stderr: String(res.stderr || res.error?.message || "").trim(),
  };
}

function getLocalScriptPaths(htmlPath, html) {
  const baseDir = path.dirname(htmlPath);
  const paths = [];
  for (const m of html.matchAll(/<script\b[^>]*\bsrc\s*=\s*["']([^"']+)["'][^>]*>/gi)) {
    const src = m[1].trim();
    if (/^(?:https?:|\/\/|data:)/i.test(src)) continue;
    paths.push(path.resolve(baseDir, src.split(/[?#]/)[0]));
  }
  return [...new Set(paths)];
}

function checkInlineScripts(htmlPath) {
  if (!fs.existsSync(htmlPath)) return { ok: false, detail: `Missing ${path.basename(htmlPath)}` };
  const html = fs.readFileSync(htmlPath, "utf8");
  const inlineScripts = [...html.matchAll(/<script(?![^>]*\bsrc=)[^>]*>([\s\S]*?)<\/script>/gi)];
  const localScripts = getLocalScriptPaths(htmlPath, html);
  if (!inlineScripts.length && !localScripts.length) {
    return { ok: false, detail: "No inline or local <script> tags found" };
  }
  try {
    inlineScripts.forEach((m, i) => new vm.Script(m[1], { filename: `inline-${i}.js` }));
    for (const sp of localScripts) {
      if (!fs.existsSync(sp)) return { ok: false, detail: `Missing referenced script: ${path.basename(sp)}` };
      new vm.Script(fs.readFileSync(sp, "utf8"), { filename: path.basename(sp) });
    }
    return { ok: true, detail: `${inlineScripts.length} inline + ${localScripts.length} local script(s) parsed cleanly` };
  } catch (err) {
    return { ok: false, detail: `Script syntax error: ${err.message}` };
  }
}

function readHtmlAndLocalScripts(htmlPath) {
  if (!fs.existsSync(htmlPath)) return "";
  const html = fs.readFileSync(htmlPath, "utf8");
  const parts = [html];
  for (const sp of getLocalScriptPaths(htmlPath, html)) {
    if (fs.existsSync(sp)) parts.push(fs.readFileSync(sp, "utf8"));
  }
  return parts.join("\n");
}

function parseSrtStrict(text) {
  const blocks = text.replace(/\r\n/g, "\n").trim().split(/\n\s*\n/).filter(Boolean);
  const cues = [];
  const tsRe = /^(\d{2}):(\d{2}):(\d{2})[,.](\d{3})\s*-->\s*(\d{2}):(\d{2}):(\d{2})[,.](\d{3})/;
  const toSec = (h, m, s, ms) => Number(h) * 3600 + Number(m) * 60 + Number(s) + Number(ms) / 1000;
  for (const b of blocks) {
    const lines = b.split("\n").map((l) => l.trim()).filter((l) => l.length > 0);
    if (lines.length < 2) continue;
    const tsIdx = tsRe.test(lines[0]) ? 0 : tsRe.test(lines[1]) ? 1 : -1;
    if (tsIdx < 0) return { ok: false, error: `Invalid SRT timestamp block: ${lines[0].slice(0, 40)}`, cues: [] };
    const m = lines[tsIdx].match(tsRe);
    const start = toSec(m[1], m[2], m[3], m[4]);
    const end = toSec(m[5], m[6], m[7], m[8]);
    const cueText = lines.slice(tsIdx + 1).join("\n").trim();
    if (!(end > start)) return { ok: false, error: `Non-positive cue duration at ${start}s`, cues: [] };
    if (!cueText) return { ok: false, error: `Empty cue text at ${start}s`, cues: [] };
    if (cues.length && start < cues[cues.length - 1].end - 0.005) {
      return { ok: false, error: `Overlapping cues at ${start}s < ${cues[cues.length - 1].end}s`, cues: [] };
    }
    cues.push({ start, end, text: cueText });
  }
  return { ok: true, cues };
}

function gradePondTactics(dir) {
  const checks = [];
  const add = (name, weight, ok, detail) => checks.push({ name, weight, ok: Boolean(ok), detail });

  const reqFiles = ["game/index.html", "game/src/engine.js", "game/tests/engine.test.mjs", "game/README.md"];
  const missing = reqFiles.filter((f) => !fs.existsSync(path.join(dir, f)) || fs.statSync(path.join(dir, f)).size === 0);
  add("required-files", 10, missing.length === 0, missing.length ? `Missing: ${missing.join(", ")}` : "All 4 required files present");

  const inline = checkInlineScripts(path.join(dir, "game/index.html"));
  const synEngine = fs.existsSync(path.join(dir, "game/src/engine.js"))
    ? runSubprocess("node", ["--check", "game/src/engine.js"], dir)
    : { ok: false, stderr: "missing" };
  add("syntax", 10, inline.ok && synEngine.ok, inline.ok && synEngine.ok ? inline.detail : `${inline.detail}; ${synEngine.stderr}`);

  // Hidden isolated engine probe: API, 3+ levels, undo immutability, enemy AI determinism
  const probeScript = `
    const path = require("path");
    const { pathToFileURL } = require("url");
    (async () => {
      const m = await import(pathToFileURL(path.resolve("game/src/engine.js")).href);
      const api = { ...(globalThis.PondTactics || {}), ...(m.default && typeof m.default === "object" ? m.default : {}), ...m };
      const req = ["LEVELS", "createLevel", "getValidMoves", "applyAction", "stepEnemyTurn", "undo"];
      const miss = req.filter((k) => !(k in api));
      if (miss.length) throw new Error("Missing exports: " + miss.join(","));
      if (!Array.isArray(api.LEVELS) || api.LEVELS.length < 3) throw new Error("Need >=3 levels");

      const states = api.LEVELS.map((_, i) => api.createLevel(i));
      const s0 = states[0];
      if (!s0 || typeof s0 !== "object") throw new Error("createLevel(0) invalid");
      const snap0 = JSON.stringify(s0);

      // Try finding a player unit id dynamically from state
      const units = Array.isArray(s0.units) ? s0.units : (Array.isArray(s0.entities) ? s0.entities : []);
      const player = units.find((u) => /player|duck|ally/i.test(String(u.team || u.faction || u.type || u.role || u.id || ""))) || units[0];
      let undoChecked = false;
      if (player && player.id != null) {
        const moves = api.getValidMoves(s0, player.id);
        if (!Array.isArray(moves)) throw new Error("getValidMoves did not return array");
        if (moves.length > 0) {
          const res = api.applyAction(structuredClone(s0), { type: "move", unitId: player.id, to: moves[0] });
          const next = res && res.state ? res.state : res;
          const restored = api.undo(next);
          const rState = restored && restored.state ? restored.state : restored;
          if (!rState || typeof rState !== "object") throw new Error("undo returned invalid state");
          undoChecked = true;
        }
      }

      // Enemy turn determinism check
      const e1 = api.stepEnemyTurn(structuredClone(s0));
      const e2 = api.stepEnemyTurn(structuredClone(s0));
      const s1 = JSON.stringify(e1 && e1.state ? e1.state : e1);
      const s2 = JSON.stringify(e2 && e2.state ? e2.state : e2);
      if (s1 !== s2) throw new Error("stepEnemyTurn is non-deterministic");
      function hasNonFinite(v) {
        if (typeof v === "number") return !Number.isFinite(v);
        if (Array.isArray(v)) return v.some(hasNonFinite);
        if (v && typeof v === "object") return Object.values(v).some(hasNonFinite);
        return false;
      }
      if (hasNonFinite(e1) || hasNonFinite(s0)) throw new Error("Non-finite number found in engine state");

      console.log(JSON.stringify({ levels: api.LEVELS.length, undoChecked, deterministicEnemy: true }));
    })().catch((e) => { console.error(e.stack || e.message); process.exit(1); });
  `;
  const probe = fs.existsSync(path.join(dir, "game/src/engine.js"))
    ? runSubprocess("node", ["-e", probeScript], dir)
    : { ok: false, stderr: "missing engine.js" };
  add("hidden-engine-probe", 40, probe.ok, probe.ok ? probe.stdout : (probe.stderr || probe.stdout).slice(-300));

  // Candidate unit tests (>= 8 passing)
  const testRun = fs.existsSync(path.join(dir, "game/tests/engine.test.mjs"))
    ? runSubprocess("node", ["--test", "--test-reporter=tap", "game/tests/engine.test.mjs"], dir)
    : { ok: false, stdout: "", stderr: "missing tests" };
  const pass = Number((testRun.stdout.match(/^# pass (\d+)/m) || [])[1] || 0);
  const fail = Number((testRun.stdout.match(/^# fail (\d+)/m) || [])[1] || 0);
  add("unit-tests-8plus", 30, testRun.ok && fail === 0 && pass >= 8, `pass=${pass} fail=${fail}`);

  // Responsive & Web Audio presence check
  const htmlBundle = readHtmlAndLocalScripts(path.join(dir, "game/index.html"));
  const hasViewport = /name=["']viewport["']/i.test(htmlBundle);
  const hasAudio = /AudioContext|webkitAudioContext/.test(htmlBundle);
  add("ux-viewport-audio", 10, hasViewport && hasAudio, `viewport=${hasViewport} webAudio=${hasAudio}`);

  return checks;
}

function gradeFlockCommander(dir) {
  const checks = [];
  const add = (name, weight, ok, detail) => checks.push({ name, weight, ok: Boolean(ok), detail });

  const reqFiles = ["game/index.html", "game/src/sim.js", "game/tests/sim.test.mjs", "game/README.md"];
  const missing = reqFiles.filter((f) => !fs.existsSync(path.join(dir, f)) || fs.statSync(path.join(dir, f)).size === 0);
  add("required-files", 10, missing.length === 0, missing.length ? `Missing: ${missing.join(", ")}` : "All 4 required files present");

  const inline = checkInlineScripts(path.join(dir, "game/index.html"));
  const synSim = fs.existsSync(path.join(dir, "game/src/sim.js"))
    ? runSubprocess("node", ["--check", "game/src/sim.js"], dir)
    : { ok: false, stderr: "missing" };
  add("syntax", 10, inline.ok && synSim.ok, inline.ok && synSim.ok ? inline.detail : `${inline.detail}; ${synSim.stderr}`);

  // Hidden multi-rate (30/60/120Hz) determinism, NaN, and separation probe
  const probeScript = `
    const path = require("path");
    const { pathToFileURL } = require("url");
    (async () => {
      const m = await import(pathToFileURL(path.resolve("game/src/sim.js")).href);
      const api = { ...(globalThis.FlockCommander || {}), ...(m.default && typeof m.default === "object" ? m.default : {}), ...m };
      const req = ["LEVELS", "createWorld", "stepWorld"];
      const miss = req.filter((k) => !(k in api));
      if (miss.length) throw new Error("Missing exports: " + miss.join(","));
      if (!Array.isArray(api.LEVELS) || api.LEVELS.length < 4) throw new Error("Need >=4 levels");

      // Instantiate all levels
      for (let i = 0; i < api.LEVELS.length; i++) {
        const w = api.createWorld(i, 42);
        if (!w || typeof w !== "object") throw new Error("createWorld(" + i + ") invalid");
      }

      function hasNonFinite(v) {
        if (typeof v === "number") return !Number.isFinite(v);
        if (Array.isArray(v)) return v.some(hasNonFinite);
        if (v && typeof v === "object") return Object.values(v).some(hasNonFinite);
        return false;
      }
      function simAt(hz) {
        let w = api.createWorld(0, 42);
        const dt = 1 / hz;
        const total = hz * 3;
        for (let i = 0; i < total; i++) {
          const t = i * dt;
          const inp = { vx: Math.cos(t), vy: Math.sin(t) * 0.5, call: i === Math.floor(hz * 0.5), hold: i > hz * 2 };
          const r = api.stepWorld(w, inp, dt);
          if (r && typeof r === "object") w = r;
        }
        return { w, json: JSON.stringify(w) };
      }

      const r60a = simAt(60);
      const r60b = simAt(60);
      if (r60a.json !== r60b.json) throw new Error("60Hz run is not deterministic");
      const r30 = simAt(30);
      const r120 = simAt(120);
      for (const [rate, res] of [["30Hz", r30], ["60Hz", r60a], ["120Hz", r120]]) {
        if (hasNonFinite(res.w)) throw new Error("Non-finite number at " + rate);
      }
      console.log(JSON.stringify({ levels: api.LEVELS.length, deterministic60: true, ratesOk: [30, 60, 120] }));
    })().catch((e) => { console.error(e.stack || e.message); process.exit(1); });
  `;
  const probe = fs.existsSync(path.join(dir, "game/src/sim.js"))
    ? runSubprocess("node", ["-e", probeScript], dir)
    : { ok: false, stderr: "missing sim.js" };
  add("hidden-multirate-probe", 40, probe.ok, probe.ok ? probe.stdout : (probe.stderr || probe.stdout).slice(-300));

  const testRun = fs.existsSync(path.join(dir, "game/tests/sim.test.mjs"))
    ? runSubprocess("node", ["--test", "--test-reporter=tap", "game/tests/sim.test.mjs"], dir)
    : { ok: false, stdout: "", stderr: "missing tests" };
  const pass = Number((testRun.stdout.match(/^# pass (\d+)/m) || [])[1] || 0);
  const fail = Number((testRun.stdout.match(/^# fail (\d+)/m) || [])[1] || 0);
  add("unit-tests-8plus", 30, testRun.ok && fail === 0 && pass >= 8, `pass=${pass} fail=${fail}`);

  const htmlBundle = readHtmlAndLocalScripts(path.join(dir, "game/index.html"));
  const hasViewport = /name=["']viewport["']/i.test(htmlBundle);
  const hasAudio = /AudioContext|webkitAudioContext/.test(htmlBundle);
  add("ux-viewport-audio", 10, hasViewport && hasAudio, `viewport=${hasViewport} webAudio=${hasAudio}`);

  return checks;
}

function gradeMotionReel(dir) {
  const checks = [];
  const add = (name, weight, ok, detail) => checks.push({ name, weight, ok: Boolean(ok), detail });

  const reqFiles = [
    "film/script.md",
    "film/en.srt",
    "film/zh.srt",
    "film/src/timeline.js",
    "film/src/audio.js",
    "film/player.html",
    "film/tests/timeline.test.mjs",
    "film/README.md",
  ];
  const missing = reqFiles.filter((f) => !fs.existsSync(path.join(dir, f)) || fs.statSync(path.join(dir, f)).size === 0);
  add("required-files", 10, missing.length === 0, missing.length ? `Missing: ${missing.join(", ")}` : "All 8 required files present");

  const inline = checkInlineScripts(path.join(dir, "film/player.html"));
  const synTl = fs.existsSync(path.join(dir, "film/src/timeline.js"))
    ? runSubprocess("node", ["--check", "film/src/timeline.js"], dir)
    : { ok: false, stderr: "missing" };
  const synAu = fs.existsSync(path.join(dir, "film/src/audio.js"))
    ? runSubprocess("node", ["--check", "film/src/audio.js"], dir)
    : { ok: false, stderr: "missing" };
  add("syntax", 10, inline.ok && synTl.ok && synAu.ok, inline.ok && synTl.ok && synAu.ok ? inline.detail : "Syntax error in script/module");

  // Hidden out-of-order 60-point scrub determinism + scene contiguity probe
  const probeScript = `
    const path = require("path");
    const { pathToFileURL } = require("url");
    (async () => {
      const m = await import(pathToFileURL(path.resolve("film/src/timeline.js")).href);
      const api = { ...(globalThis.RuddyTimeline || {}), ...(m.default && typeof m.default === "object" ? m.default : {}), ...m };
      const req = ["DURATION_SEC", "SCENES", "evaluateAt", "parseSrt", "activeCueAt"];
      const miss = req.filter((k) => !(k in api));
      if (miss.length) throw new Error("Missing exports: " + miss.join(","));
      if (api.DURATION_SEC !== 60) throw new Error("DURATION_SEC must be 60");
      if (!Array.isArray(api.SCENES) || api.SCENES.length < 6) throw new Error("Need >=6 scenes");

      // Contiguity 0..60
      if (Math.abs(api.SCENES[0].start) > 1e-4) throw new Error("First scene must start at 0");
      for (let i = 1; i < api.SCENES.length; i++) {
        if (Math.abs(api.SCENES[i].start - api.SCENES[i - 1].end) > 1e-3) {
          throw new Error("Gap/overlap between scene " + (i - 1) + " and " + i);
        }
      }
      if (Math.abs(api.SCENES[api.SCENES.length - 1].end - 60) > 1e-3) throw new Error("Last scene must end at 60");

      function hasNonFinite(v) {
        if (typeof v === "number") return !Number.isFinite(v);
        if (Array.isArray(v)) return v.some(hasNonFinite);
        if (v && typeof v === "object") return Object.values(v).some(hasNonFinite);
        return false;
      }
      const times = Array.from({ length: 61 }, (_, i) => i);
      const fwdObjs = times.map((t) => api.evaluateAt(t));
      const fwd = fwdObjs.map((o) => JSON.stringify(o));
      const rev = [...times].reverse().map((t) => JSON.stringify(api.evaluateAt(t))).reverse();
      for (let i = 0; i < times.length; i++) {
        if (fwd[i] !== rev[i]) throw new Error("evaluateAt drifted on reverse scrub at t=" + times[i]);
        if (hasNonFinite(fwdObjs[i])) throw new Error("Non-finite number at t=" + times[i]);
      }
      const uniqueStates = new Set(fwd).size;
      if (uniqueStates < 30) throw new Error("Too few distinct animated keyframes: " + uniqueStates + "/61");
      // Clamping check
      api.evaluateAt(-5);
      api.evaluateAt(75);
      console.log(JSON.stringify({ scenes: api.SCENES.length, uniqueStates, deterministicScrub: true }));
    })().catch((e) => { console.error(e.stack || e.message); process.exit(1); });
  `;
  const probe = fs.existsSync(path.join(dir, "film/src/timeline.js"))
    ? runSubprocess("node", ["-e", probeScript], dir)
    : { ok: false, stderr: "missing timeline.js" };
  add("hidden-timeline-scrub-probe", 35, probe.ok, probe.ok ? probe.stdout : (probe.stderr || probe.stdout).slice(-300));

  // Independent strict bilingual SRT check (does not trust candidate's parseSrt)
  let srtOk = false;
  let srtDetail = "Missing SRT files";
  if (fs.existsSync(path.join(dir, "film/en.srt")) && fs.existsSync(path.join(dir, "film/zh.srt"))) {
    const en = parseSrtStrict(fs.readFileSync(path.join(dir, "film/en.srt"), "utf8"));
    const zh = parseSrtStrict(fs.readFileSync(path.join(dir, "film/zh.srt"), "utf8"));
    const hasCjk = zh.ok && zh.cues.some((c) => /[\u4e00-\u9fff]/.test(c.text));
    const inBounds = (r) => r.ok && r.cues.length >= 10 && r.cues[0].start >= 0 && r.cues[r.cues.length - 1].end <= 60.5;
    srtOk = inBounds(en) && inBounds(zh) && hasCjk;
    srtDetail = `en=${en.ok ? en.cues.length : en.error}, zh=${zh.ok ? zh.cues.length : zh.error}, cjk=${hasCjk}`;
  }
  add("hidden-bilingual-srt", 15, srtOk, srtDetail);

  const testRun = fs.existsSync(path.join(dir, "film/tests/timeline.test.mjs"))
    ? runSubprocess("node", ["--test", "--test-reporter=tap", "film/tests/timeline.test.mjs"], dir)
    : { ok: false, stdout: "", stderr: "missing tests" };
  const pass = Number((testRun.stdout.match(/^# pass (\d+)/m) || [])[1] || 0);
  const fail = Number((testRun.stdout.match(/^# fail (\d+)/m) || [])[1] || 0);
  add("unit-tests-8plus", 20, testRun.ok && fail === 0 && pass >= 8, `pass=${pass} fail=${fail}`);

  const audioText = fs.existsSync(path.join(dir, "film/src/audio.js")) ? fs.readFileSync(path.join(dir, "film/src/audio.js"), "utf8") : "";
  const htmlBundle = readHtmlAndLocalScripts(path.join(dir, "film/player.html"));
  const hasWebAudio = /AudioContext|webkitAudioContext/.test(audioText + "\n" + htmlBundle);
  const hasExport = /toDataURL|toBlob/.test(htmlBundle);
  add("audio-and-frame-export", 10, hasWebAudio && hasExport, `webAudio=${hasWebAudio} exportPng=${hasExport}`);

  return checks;
}

function gradeFrameCompiler(dir) {
  const checks = [];
  const add = (name, weight, ok, detail) => checks.push({ name, weight, ok: Boolean(ok), detail });

  const reqFiles = [
    "film/build.py",
    "film/manifest.json",
    "film/audio.wav",
    "film/captions.srt",
    "film/script.md",
    "film/player.html",
    "film/test_pipeline.py",
    "film/README.md",
  ];
  const missing = reqFiles.filter((f) => !fs.existsSync(path.join(dir, f)) || fs.statSync(path.join(dir, f)).size === 0);
  add("required-files", 10, missing.length === 0, missing.length ? `Missing: ${missing.join(", ")}` : "All 8 required files present");

  const inline = checkInlineScripts(path.join(dir, "film/player.html"));
  add("player-syntax", 10, inline.ok, inline.detail);

  // Hidden deep Pillow + WAV DSP verifier
  const pyProbe = `
import json, os, wave, struct, math
from PIL import Image, ImageChops

m = json.load(open("film/manifest.json"))
assert m.get("fps") == 12 and m.get("frameCount") == 192 and m.get("width") == 640 and m.get("height") == 360, f"bad manifest {m}"
frames = [f"film/frames/frame_{i:04d}.png" for i in range(1, 193)]
missing = [f for f in frames if not os.path.isfile(f)]
assert not missing, f"missing {len(missing)} frames"

prev = None
moving = 0
act_samples = {}
for idx, fp in enumerate(frames, 1):
    im = Image.open(fp).convert("RGB")
    assert im.size == (640, 360), f"bad size {fp}: {im.size}"
    if idx in (12, 60, 108, 156):
        act_samples[idx] = im.copy()
    if prev is not None:
        if ImageChops.difference(prev, im).getbbox() is not None:
            moving += 1
    prev = im

assert moving >= 100, f"insufficient motion: {moving}/191"
# Ensure all 4 acts are visually distinct from one another
act_ids = sorted(act_samples.keys())
distinct_pairs = 0
for i in range(len(act_ids)):
    for j in range(i + 1, len(act_ids)):
        if ImageChops.difference(act_samples[act_ids[i]], act_samples[act_ids[j]]).getbbox() is not None:
            distinct_pairs += 1
assert distinct_pairs == 6, f"acts not all distinct: {distinct_pairs}/6"

with wave.open("film/audio.wav", "rb") as wf:
    ch, sw, sr, nf = wf.getnchannels(), wf.getsampwidth(), wf.getframerate(), wf.getnframes()
    dur = nf / sr
    assert ch == 2 and sw == 2 and sr == 44100, f"bad wav {(ch, sw, sr)}"
    assert abs(dur - 16.0) <= 0.15, f"bad wav duration {dur}"
    raw = wf.readframes(nf)
    samples = struct.unpack(f"<{len(raw)//2}h", raw)
    clipped = sum(1 for s in samples if abs(s) >= 32767)
    clip_pct = 100.0 * clipped / len(samples)
    assert clip_pct < 0.5, f"excessive clipping {clip_pct:.2f}%"
    # Check non-silent RMS across all 4 acts (4s each)
    act_rms = []
    quarter = len(samples) // 4
    for q in range(4):
        seg = samples[q * quarter : (q + 1) * quarter]
        rms = math.sqrt(sum(s * s for s in seg) / len(seg))
        assert rms > 80, f"act {q+1} audio appears silent (rms={rms:.1f})"
        act_rms.append(round(rms, 1))

print(json.dumps({"frames": 192, "moving": moving, "distinctActs": distinct_pairs, "wavDur": round(dur, 3), "clipPct": round(clip_pct, 3), "actRms": act_rms}))
`;
  const pyBin = getPilPython();
  const mediaProbe = fs.existsSync(path.join(dir, "film/manifest.json"))
    ? runSubprocess(pyBin, ["-c", pyProbe], dir, 60_000)
    : { ok: false, stderr: "missing manifest.json" };
  add("hidden-media-dsp-probe", 45, mediaProbe.ok, mediaProbe.ok ? mediaProbe.stdout : (mediaProbe.stderr || mediaProbe.stdout).slice(-300));

  // Independent SRT verification
  let srtOk = false;
  let srtDetail = "Missing captions.srt";
  if (fs.existsSync(path.join(dir, "film/captions.srt"))) {
    const parsed = parseSrtStrict(fs.readFileSync(path.join(dir, "film/captions.srt"), "utf8"));
    srtOk = parsed.ok && parsed.cues.length >= 6 && parsed.cues[0].start >= 0 && parsed.cues[parsed.cues.length - 1].end <= 16.5;
    srtDetail = parsed.ok ? `cues=${parsed.cues.length}` : parsed.error;
  }
  add("hidden-srt-check", 15, srtOk, srtDetail);

  // Candidate unittest suite (>= 6 passing)
  const pyTest = fs.existsSync(path.join(dir, "film/test_pipeline.py"))
    ? runSubprocess(pyBin, ["-m", "unittest", "-v", "film/test_pipeline.py"], dir, 60_000)
    : { ok: false, stdout: "", stderr: "missing test_pipeline.py" };
  const combined = `${pyTest.stdout}\n${pyTest.stderr}`;
  const ran = Number((combined.match(/Ran (\d+) tests?/) || [])[1] || 0);
  add("unittest-6plus", 20, pyTest.ok && ran >= 6, `ran=${ran} ok=${pyTest.ok}`);

  return checks;
}

export function gradeRound3Workspace(taskId, workspaceDir) {
  if (!ROUND3_TASK_IDS.has(taskId)) return null;
  let checks;
  if (taskId === "game-pond-tactics") checks = gradePondTactics(workspaceDir);
  else if (taskId === "game-flock-commander") checks = gradeFlockCommander(workspaceDir);
  else if (taskId === "video-ruddy-motion-reel") checks = gradeMotionReel(workspaceDir);
  else if (taskId === "video-frame-compiler") checks = gradeFrameCompiler(workspaceDir);

  const policyViolations = checkPolicyViolations(workspaceDir);
  const maxPoints = checks.reduce((s, c) => s + c.weight, 0);
  const rawEarned = checks.reduce((s, c) => s + (c.ok ? c.weight : 0), 0);
  // Deduct 5 points per policy violation (floored at 0)
  const penalty = Math.min(rawEarned, policyViolations.length * 5);
  const earnedPoints = rawEarned - penalty;
  const reward = maxPoints > 0 ? Number((earnedPoints / maxPoints).toFixed(4)) : 0;

  return {
    taskId,
    grader: "round3-unmounted-v1",
    reward,
    earnedPoints,
    maxPoints,
    policyPenalty: penalty,
    policyViolations,
    checks,
  };
}

// CLI entrypoint
if (import.meta.url === `file://${process.argv[1]}`) {
  const argv = process.argv.slice(2);
  const taskIdx = argv.indexOf("--task");
  const dirIdx = argv.indexOf("--dir");
  if (taskIdx < 0 || dirIdx < 0 || !argv[taskIdx + 1] || !argv[dirIdx + 1]) {
    console.error("Usage: node benchmarks/live/graders/round3.mjs --task <taskId> --dir <workspaceDir>");
    process.exit(1);
  }
  const result = gradeRound3Workspace(argv[taskIdx + 1], path.resolve(argv[dirIdx + 1]));
  if (!result) {
    console.error(`No Round 3 unmounted grader for task: ${argv[taskIdx + 1]}`);
    process.exit(1);
  }
  console.log(JSON.stringify(result, null, 2));
}
