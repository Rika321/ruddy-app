import assert from "node:assert/strict";
import { beforeEach, test } from "node:test";

const store = new Map();
globalThis.window = {};
globalThis.localStorage = {
  getItem: (k) => (store.has(k) ? store.get(k) : null),
  setItem: (k, v) => store.set(k, String(v)),
  removeItem: (k) => store.delete(k),
};

const p = await import("../src/lib/pinnedManagers.ts");
beforeEach(() => store.clear());

const opus = { agent: "claude", model: "opus", effort: "xhigh" };
const gem = { agent: "agy", model: "gemini-4-neon", effort: "high" };

test("add, toggle and remove keep the pins in prefs, in order", () => {
  assert.deepEqual(p.pinnedManagers(), []);
  assert.deepEqual(p.addPinnedManager(opus), [opus]);
  assert.deepEqual(p.addPinnedManager(gem), [opus, gem]);
  assert.deepEqual(p.addPinnedManager({ ...opus }), [opus, gem], "a pin already there is not added twice");
  assert.deepEqual(JSON.parse(store.get(p.PINNED_MANAGERS_KEY)), [opus, gem]);
  assert.deepEqual(p.togglePinnedManager(opus), [gem]);
  assert.deepEqual(p.togglePinnedManager(opus), [gem, opus], "pinned again at the end");
  assert.deepEqual(p.removePinnedManager(gem), [opus]);
  assert.deepEqual(p.removePinnedManager(gem), [opus], "removing what is not there changes nothing");
});

test("the same model at another level is another pin", () => {
  p.addPinnedManager(opus);
  p.addPinnedManager({ ...opus, effort: "high" });
  p.addPinnedManager({ ...opus, effort: null });
  assert.equal(p.pinnedManagers().length, 3);
  assert.ok(p.isPinned(p.pinnedManagers(), { agent: "claude", model: "opus", effort: null }));
  assert.ok(!p.isPinned(p.pinnedManagers(), { agent: "codex", model: "opus", effort: null }));
});

test("samePin and pinIndex treat null and missing alike", () => {
  assert.ok(p.samePin({ agent: "a", model: null, effort: null }, { agent: "a" }));
  assert.ok(!p.samePin({ agent: "a", model: "m", effort: null }, { agent: "a", model: "m", effort: "low" }));
  assert.equal(p.pinIndex([opus, gem], { ...gem }), 1);
  assert.equal(p.pinIndex([opus, gem], { ...gem, effort: "low" }), -1);
});

test("broken or odd entries are left out on read", () => {
  store.set(p.PINNED_MANAGERS_KEY, JSON.stringify([
    null, 3, [], { model: "x" }, { agent: "" }, { agent: 5 },
    { agent: "codex", model: 7, effort: "" },
    { agent: "codex", model: null, effort: null },
    opus,
  ]));
  assert.deepEqual(p.pinnedManagers(), [{ agent: "codex", model: null, effort: null }, opus]);
  store.set(p.PINNED_MANAGERS_KEY, "{not json");
  assert.deepEqual(p.pinnedManagers(), []);
  store.set(p.PINNED_MANAGERS_KEY, JSON.stringify({ agent: "claude" }));
  assert.deepEqual(p.pinnedManagers(), []);
});

test("a pin with no agent is not kept", () => {
  assert.deepEqual(p.addPinnedManager({ agent: "", model: "m", effort: null }), []);
  assert.equal(store.has(p.PINNED_MANAGERS_KEY), false);
});
