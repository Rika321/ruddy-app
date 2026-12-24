import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import test from "node:test";
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";

const HERE = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.resolve(HERE, "..");
const require = createRequire(import.meta.url);
const ts = require("typescript");

// Lightweight in-memory TS loader for pure src/lib modules (no Vite/Tauri runtime needed).
const cache = new Map();
function loadTs(relPath) {
  const full = path.resolve(ROOT, relPath);
  if (cache.has(full)) return cache.get(full);
  const source = fs.readFileSync(full, "utf8");
  const { outputText } = ts.transpileModule(source, {
    compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 },
  });
  const mod = { exports: {} };
  cache.set(full, mod.exports);
  const localRequire = (spec) => {
    if (spec.startsWith(".")) {
      const target = path.resolve(path.dirname(full), spec);
      if (fs.existsSync(target + ".ts")) return loadTs(path.relative(ROOT, target + ".ts"));
      if (fs.existsSync(target)) return loadTs(path.relative(ROOT, target));
    }
    if (spec === "@tauri-apps/api/core") return { isTauri: () => false, invoke: async () => null };
    return {};
  };
  new Function("exports", "require", "module", outputText)(mod.exports, localRequire, mod);
  cache.set(full, mod.exports);
  return mod.exports;
}

const team = loadTs("src/lib/team.ts");
const teamNote = loadTs("src/lib/teamNote.ts");

const base = { members: { claude: { on: true, tags: ["writes code"] } } };

test("cleanTags trims, collapses whitespace, deduplicates, and omits empty", () => {
  assert.deepEqual(team.cleanTags(["  plans   the work ", "plans the work", "", "   ", "reviews code"]), ["plans the work", "reviews code"]);
  assert.deepEqual(team.managerTagsOf(base), []);
  const cleared = team.withManagerTags(team.withManagerTags(base, ["plans the work"]), []);
  assert.equal(cleared.tags, undefined);
});

test("sameTeam treats omitted and empty tags equally and ignores order", () => {
  assert.equal(team.sameTeam(base, { ...base, tags: [] }), true);
  assert.equal(
    team.sameTeam(
      { ...base, tags: ["plans the work", "reviews code"] },
      { ...base, tags: ["reviews code", "plans the work"] },
    ),
    true,
  );
  assert.equal(team.sameTeam(base, { ...base, tags: ["plans the work"] }), false);
});

test("changeCount and teamNote track manager tag additions and removals", () => {
  const next = team.withManagerTags(base, ["plans the work", "reviews code"]);
  assert.equal(team.changeCount(next, base, ["claude"]), 1);
  const notes = team.teamNote(next, base, ["claude"], {});
  assert.deepEqual(notes, ["ruddy:+ plans the work", "ruddy:+ reviews code"]);

  const removed = team.withManagerTags(next, ["reviews code"]);
  assert.deepEqual(team.teamNote(removed, next, ["claude"], {}), ["ruddy:− plans the work"]);

  const parsed = teamNote.readNote(["ruddy:+ plans the work", "ruddy:− writes code"]);
  assert.equal(parsed.groups.length, 1);
  assert.equal(parsed.groups[0].id, "ruddy");
  assert.equal(parsed.groups[0].changes[0].look, "words");
  assert.equal(parsed.groups[0].changes[1].look, "gone");

  const whole = teamNote.readWhole([{ agent: "claude", on: true, tags: ["writes code"] }], notes);
  assert.equal(whole.groups[0].id, "ruddy");
  assert.deepEqual(whole.groups[0].chips.map((c) => c.text), ["plans the work", "reviews code"]);
});
