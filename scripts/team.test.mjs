import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { registerHooks } from "node:module";
import { test } from "node:test";

// The app's files import each other without an extension, as Vite reads them.
registerHooks({
  resolve(specifier, context, next) {
    try {
      return next(specifier, context);
    } catch (err) {
      if (err?.code === "ERR_MODULE_NOT_FOUND" && /^\.\.?\//.test(specifier)) return next(`${specifier}.ts`, context);
      throw err;
    }
  },
});
globalThis.window ??= {};
globalThis.localStorage ??= { getItem: () => null, setItem() {}, removeItem() {} };

const { CAPABILITIES, PRESETS, isPreset, presetModel, withPreset } = await import("../src/lib/team.ts");

const read = (path) => readFileSync(new URL(`../${path}`, import.meta.url), "utf8");
/** The text from `start` to the first `end` after it. */
function between(text, start, end) {
  const from = text.indexOf(start);
  assert.ok(from >= 0, `${start} is there`);
  const to = text.indexOf(end, from + start.length);
  assert.ok(to >= 0, `${start} ends`);
  return text.slice(from + start.length, to);
}

const caps = CAPABILITIES.flatMap((group) => group.caps);
const model = (value, efforts) => ({ value, name: value ?? "Default", description: "", resolved: value, efforts, autoMode: true, fast: false });
const offers = (...models) => ({ models, modes: [], defaultMode: "auto", commands: [] });

test("every capability is listed once, has an icon, and is the one the manager is told", () => {
  assert.equal(new Set(caps).size, caps.length);
  const shapes = between(read("src/components/CapIcon.tsx"), "const SHAPES: Record<string, ReactNode> = {", "\n};");
  const drawn = [...shapes.matchAll(/^ {2}(?:"([^"]+)"|(\w+)): [(<]/gm)].map((m) => m[1] ?? m[2]);
  assert.equal(new Set(drawn).size, drawn.length);
  for (const cap of caps) assert.ok(drawn.includes(cap), `${cap} has an icon`);
  const listed = [...between(read("src-tauri/src/assemble.rs"), "const LISTED: &[&str] = &[", "];").matchAll(/"([^"]+)"/g)].map((m) => m[1]);
  assert.deepEqual(listed, caps);
  assert.ok(CAPABILITIES.find((group) => group.name === "Check").caps.includes("spots sabotage"));
  for (const names of [caps, listed, drawn]) assert.ok(!names.includes("spots poison"));
});

test("a preset's model is the first it names that the agent lists", () => {
  const wants = { tags: [], model: ["new", "old"], effort: "high" };
  const levels = ["low", "high"];
  // By the preset's order, not the agent's.
  assert.deepEqual(presetModel(wants, offers(model(null, levels), model("old", levels), model("new", levels))), { model: "new", effort: "high" });
  assert.deepEqual(presetModel(wants, offers(model("old", levels))), { model: "old", effort: "high" });
  // The agent has not said yet.
  assert.deepEqual(presetModel(wants, null), { model: "new", effort: "high" });
  assert.deepEqual(presetModel(wants, undefined), { model: "new", effort: "high" });
  // One name alone.
  assert.deepEqual(presetModel({ ...wants, model: "old" }, offers(model("new", levels), model("old", levels))), { model: "old", effort: "high" });
  // None listed, or none named: the agent keeps its own.
  assert.deepEqual(presetModel(wants, offers(model("other", levels))), {});
  assert.deepEqual(presetModel({ tags: [] }, null), {});
  assert.deepEqual(presetModel({ tags: [], model: [] }, null), {});
});

test("a level the model lacks comes down to the nearest one it takes", () => {
  const at = (effort, levels) => presetModel({ tags: [], model: ["m"], effort }, offers(model("m", levels))).effort;
  assert.equal(at("xhigh", ["low", "medium", "high"]), "high");
  assert.equal(at("max", ["low", "medium", "high", "xhigh"]), "xhigh");
  assert.equal(at("xhigh", ["off", "low", "high", "max"]), "high");
  // Whatever order the agent lists them in.
  assert.equal(at("max", ["high", "low", "medium"]), "high");
  // None lower: its first. None at all: nothing.
  assert.equal(at("low", ["high", "max"]), "high");
  assert.equal(at("high", []), null);
  assert.equal(at(undefined, ["low"]), null);
});

test("every preset has its own id, listed tags, an icon and a colour", () => {
  assert.deepEqual(PRESETS.map((p) => p.id), ["code", "svg", "ui", "game", "animation", "movie", "slides", "writing", "research", "data", "qa", "review"]);
  assert.equal(new Set(PRESETS.map((p) => p.name)).size, PRESETS.length);
  const css = read("src/team.css");
  for (const { id, icon, members } of PRESETS) {
    assert.match(icon, /^M[\d\sa-zA-Z.-]+$/, id);
    assert.ok(Object.keys(members).length, id);
    for (const [agent, wants] of Object.entries(members)) {
      assert.ok(wants.tags.length >= 1 && wants.tags.length <= 4, `${id} ${agent}`);
      assert.equal(new Set(wants.tags).size, wants.tags.length, `${id} ${agent}`);
      for (const tag of wants.tags) assert.ok(caps.includes(tag), `${id} ${agent}: ${tag}`);
      assert.ok(wants.model?.length && wants.effort, `${id} ${agent}`);
    }
    assert.ok(css.includes(`[data-preset="${id}"] {\n  --preset: var(--preset-${id});\n}`), `${id} has its rule`);
    // Light and dark.
    assert.equal(css.match(new RegExp(`^\\s+--preset-${id}: #[0-9a-f]{6};$`, "gm"))?.length, 2, `${id} has its colours`);
  }
});

test("a team made a preset is that preset and no other", () => {
  const ids = ["claude", "codex", "agy", "dsh"];
  for (const preset of PRESETS) {
    const team = withPreset({ members: {} }, preset, ids);
    assert.deepEqual(PRESETS.filter((p) => isPreset(team, p, ids)).map((p) => p.id), [preset.id]);
    // On older models it is still that one.
    const older = { codex: offers(model("gpt-6.2-astra", ["low", "medium", "high"])) };
    assert.ok(isPreset(withPreset({ members: {} }, preset, ids, older), preset, ids, older), preset.id);
  }
});

test("a question asked in passing is with Ruddy or needs you, whatever the thread is on", async () => {
  const { needsYou, withRuddy } = await import("../src/lib/team.ts");
  const stands = (status, wants) => {
    const thread = { status, wants: wants && { id: "q", title: "Codex asks", detail: "Which?", canAlways: false, ...wants } };
    return withRuddy(thread) ? "ruddy" : needsYou(thread) ? "you" : null;
  };
  for (const status of ["working", "idle", "waiting"]) {
    assert.equal(stands(status, { asyncAsk: true, with: "ruddy" }), "ruddy", status);
    assert.equal(stands(status, { asyncAsk: true, with: "left" }), "you", status);
    assert.equal(stands(status, { asyncAsk: true }), "you", status);
  }
  // One it waits on counts only while it does.
  assert.equal(stands("waiting", { with: "ruddy" }), "ruddy");
  assert.equal(stands("waiting", {}), "you");
  assert.equal(stands("working", { with: "ruddy" }), null);
  assert.equal(stands("idle", null), null);
});
