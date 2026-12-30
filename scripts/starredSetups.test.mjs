import assert from "node:assert/strict";
import { beforeEach, test } from "node:test";

const store = new Map();
globalThis.window = {};
globalThis.localStorage = {
  getItem: (k) => (store.has(k) ? store.get(k) : null),
  setItem: (k, v) => store.set(k, String(v)),
  removeItem: (k) => store.delete(k),
};

const s = await import("../src/lib/starredSetups.ts");
beforeEach(() => store.clear());

const lead = { agent: "claude", model: "opus", effort: "max", speed: null, mode: "auto" };
const team = {
  members: { codex: { on: true, tags: ["writes code"], model: "gpt", effort: "high" }, pi: { on: false, tags: ["old"] } },
  answers: false,
};

test("add, rename and remove keep the list in prefs", () => {
  const { setups, added } = s.addStarredSetup({ name: "Opus + 1", lead, team });
  assert.equal(setups.length, 1);
  assert.ok(added.id);
  assert.deepEqual(s.starredSetups()[0].lead, lead);
  assert.equal(s.starredSetups()[0].team.answers, false);
  team.members.codex.effort = "low";
  assert.equal(s.starredSetups()[0].team.members.codex.effort, "high", "kept as a copy");
  team.members.codex.effort = "high";
  assert.equal(s.renameStarredSetup(added.id, "  Crew  ")[0].name, "Crew");
  assert.equal(s.renameStarredSetup(added.id, "   ")[0].name, "Crew");
  assert.deepEqual(s.removeStarredSetup(added.id), []);
  assert.deepEqual(s.starredSetups(), []);
});

test("broken or odd entries are left out on read", () => {
  store.set(s.STARRED_SETUPS_KEY, JSON.stringify([
    null, 3, { id: "a" }, { id: "b", name: "x", lead: { agent: 5 }, team: { members: {} } },
    { id: "c", name: "ok", lead: { agent: "codex", speed: "slow", effort: 2 }, team: { members: { claude: { on: "yes", tags: [1, "t"] } } } },
    { id: "c", name: "dup", lead: { agent: "codex" }, team: { members: {} } },
  ]));
  const got = s.starredSetups();
  assert.equal(got.length, 1);
  assert.deepEqual(got[0].lead, { agent: "codex", model: null, effort: null, speed: null, mode: null });
  assert.deepEqual(got[0].team.members.claude, { on: false, tags: ["t"] });
  store.set(s.STARRED_SETUPS_KEY, "{not json");
  assert.deepEqual(s.starredSetups(), []);
});

test("default names count workers and avoid names taken", () => {
  assert.equal(s.defaultSetupName("Opus 5.5", 0, []), "Opus 5.5");
  assert.equal(s.defaultSetupName("Opus 5.5", 3, []), "Opus 5.5 + 3");
  const existing = [{ name: "Opus 5.5 + 3" }, { name: "Opus 5.5 + 3 2" }];
  assert.equal(s.defaultSetupName("Opus 5.5", 3, existing), "Opus 5.5 + 3 3");
});

test("sameSetup compares the lead and the workers asked", () => {
  const { added } = s.addStarredSetup({ name: "n", lead, team });
  const ids = ["claude", "codex", "pi"];
  assert.ok(s.sameSetup(added, { ...lead }, structuredClone(team), ids));
  assert.ok(s.sameSetup(added, lead, { ...team, members: { ...team.members, pi: { on: false, tags: ["other"] } } }, ids), "off members ignored");
  assert.ok(!s.sameSetup(added, { ...lead, effort: "high" }, team, ids));
  assert.ok(!s.sameSetup(added, { ...lead, speed: "fast" }, team, ids));
  assert.ok(!s.sameSetup(added, { ...lead, mode: null }, team, ids));
  assert.ok(!s.sameSetup(added, lead, { ...team, answers: undefined }, ids));
  assert.ok(!s.sameSetup(added, lead, { ...team, instructions: "do it" }, ids));
  assert.ok(!s.sameSetup(added, lead, { ...team, members: { ...team.members, claude: { on: true, tags: [] } } }, ids));
});

test("a setup keeps the texts of its own", () => {
  const texts = { instructions: "i", answering: "a", assembleSystem: "s", forkNote: "f" };
  const { added } = s.addStarredSetup({ name: "n", lead, team: { ...team, ...texts } });
  const kept = s.starredSetups()[0].team;
  for (const [key, text] of Object.entries(texts)) {
    assert.equal(kept[key], text);
    assert.ok(!s.sameSetup(added, lead, { ...team, ...texts, [key]: null }, ["codex"]), `${key} is looked at`);
  }
  assert.ok(s.sameSetup(added, lead, { ...team, ...texts }, ["codex"]));
});
