import assert from "node:assert/strict";
import { beforeEach, test } from "node:test";

const store = new Map();
globalThis.window = {};
globalThis.localStorage = {
  getItem: (k) => (store.has(k) ? store.get(k) : null),
  setItem: (k, v) => store.set(k, String(v)),
  removeItem: (k) => store.delete(k),
};

const u = await import("../src/lib/usage.ts");
const { menuKeyOf } = await import("../src/lib/platform.ts");
beforeEach(() => store.clear());

const NOW = 1_800_000_000_000;
const MIN = 60_000;

const agent = (id, more = {}) => ({ id, name: { claude: "Claude Code", codex: "Codex", agy: "Antigravity", grok: "Grok Build" }[id] ?? id, supported: true, installed: true, signedIn: true, plan: null, email: null, keySource: null, ...more });
const limit = (more = {}) => ({ label: "5h", name: "5-hour window", group: null, usedPercent: 38, windowMins: 300, resetsAt: NOW + 134 * MIN, ...more });
const said = (agentId, more = {}) => ({ agentId, status: "ok", planLabel: null, windows: [limit()], credits: null, fetchedAt: NOW - 2 * MIN, error: null, ...more });
const view = (agents, asking = []) => ({ seq: 1, agents, asking });
const row = (rows, id) => rows.find((one) => one.id === id);

test("Used or Left is kept, and Used is the default", () => {
  assert.equal(u.storedUsageMode(), "used");
  u.storeUsageMode("left");
  assert.equal(store.get("ruddy:usage-mode"), "left");
  assert.equal(u.storedUsageMode(), "left");
  store.set("ruddy:usage-mode", "nonsense");
  assert.equal(u.storedUsageMode(), "used");
});

test("a signed-in plan agent shows its plan and what it said", () => {
  const rows = u.usageRows([agent("claude", { plan: "Claude Max" })], [], view([said("claude")], ["claude"]));
  const claude = row(rows, "claude");
  assert.equal(claude.state, "plan");
  assert.equal(claude.badge, "Max");
  assert.equal(claude.usage.windows.length, 1);
  assert.equal(claude.asking, true);
});

test("a key or a cloud has no plan limits, and no numbers left from before", () => {
  const agents = [agent("claude", { plan: "API key", keySource: "ANTHROPIC_API_KEY" }), agent("codex", { plan: "API key" }), agent("grok", { plan: "API key" }), agent("dsh", { plan: "DeepSeek account" }), agent("pi")];
  const rows = u.usageRows(agents, [], view([said("claude", { planLabel: "Max" }), said("codex", { planLabel: "Pro" }), said("grok", { planLabel: "SuperGrok" })], ["claude"]));
  for (const id of ["claude", "codex", "grok", "dsh", "pi"]) {
    assert.equal(row(rows, id).state, "no_plan", id);
    assert.equal(row(rows, id).usage, null, id);
    assert.equal(row(rows, id).asking, false, id);
  }
  assert.equal(row(rows, "claude").badge, "API key");
  assert.equal(row(rows, "codex").badge, "API key");
  assert.equal(row(rows, "grok").badge, "API key");
  assert.equal(row(rows, "dsh").badge, "DeepSeek account");
  assert.equal(row(u.usageRows([agent("claude", { plan: "Amazon Bedrock" })], [], u.NO_USAGE), "claude").badge, "Amazon Bedrock");
  assert.deepEqual(u.toAsk(agents, []), []);
});

test("what the agent itself says of its plan counts too", () => {
  const rows = u.usageRows([agent("claude"), agent("agy")], [], view([said("claude", { status: "no_plan", windows: [], planLabel: "API key" }), said("agy", { status: "signed_out", windows: [] })]));
  assert.equal(row(rows, "claude").state, "no_plan");
  assert.equal(row(rows, "claude").badge, "API key");
  assert.equal(row(rows, "agy").state, "signed_out");
});

test("signed out, not installed and unknown are told apart", () => {
  const rows = u.usageRows([agent("claude", { signedIn: false }), agent("codex", { installed: false, signedIn: null }), agent("agy", { signedIn: null }), agent("pi", { signedIn: null })], [], u.NO_USAGE);
  assert.deepEqual(["claude", "codex", "agy", "pi"].map((id) => row(rows, id).state), ["signed_out", "missing", "unknown", "unknown"]);
});

test("agents that are switched off are neither shown nor asked", () => {
  const agents = [agent("claude"), agent("codex")];
  const rows = u.usageRows(agents, ["claude"], view([said("claude"), said("codex")]));
  assert.equal(row(rows, "claude"), undefined);
  assert.ok(row(rows, "codex"));
  assert.deepEqual(u.toAsk(agents, ["claude"]), ["codex"]);
});

test("what was kept shows before the agents were checked", () => {
  const rows = u.usageRows(null, ["agy"], view([said("claude")]));
  assert.equal(row(rows, "claude").state, "plan");
  assert.equal(row(rows, "claude").name, "Claude Code");
  assert.equal(row(rows, "codex").state, "waiting");
  assert.equal(row(rows, "agy"), undefined);
});

test("only agents known to be signed in to a plan are asked", () => {
  const agents = [agent("claude", { signedIn: null }), agent("codex", { signedIn: false }), agent("agy"), agent("grok", { plan: "SuperGrok" }), agent("pi")];
  assert.deepEqual(u.toAsk(agents, []), ["agy", "grok"]);
  assert.deepEqual(u.toAsk(null, []), []);
});

test("stale is nothing said, said a while ago, or a limit that started again", () => {
  const seen = view([
    said("claude"),
    said("codex", { fetchedAt: NOW - 6 * MIN }),
    said("agy", { windows: [limit({ resetsAt: NOW - 1 })] }),
  ]);
  assert.deepEqual(u.staleOf(["claude", "codex", "agy"], seen, NOW), ["codex", "agy"]);
  assert.deepEqual(u.staleOf(["claude"], u.NO_USAGE, NOW), ["claude"]);
});

test("another account, or none, lets go of what was said", () => {
  const known = new Map();
  assert.deepEqual(u.changedAccounts([agent("claude", { email: "a" }), agent("codex", { signedIn: false })], known), ["codex"]);
  assert.deepEqual(u.changedAccounts([agent("claude", { email: "a" }), agent("codex", { signedIn: false })], known), []);
  // Not known for now is not a change.
  assert.deepEqual(u.changedAccounts([agent("claude", { signedIn: null })], known), []);
  assert.deepEqual(u.changedAccounts([agent("claude", { email: "b" }), agent("codex")], known), ["claude", "codex"]);
  assert.deepEqual(u.changedAccounts([agent("pi", { signedIn: false })], known), []);
});

test("the colour goes by what is used, whichever is shown", () => {
  assert.deepEqual([0, 74, 75, 89, 90, 100].map(u.toneOf), ["calm", "calm", "warn", "warn", "full", "full"]);
  assert.equal(u.shown(92, "used"), 92);
  assert.equal(u.shown(92, "left"), 8);
});

test("the tick is the time gone, or the time left", () => {
  const half = limit({ resetsAt: NOW + 75 * MIN });
  assert.equal(u.goneOf(half, NOW), 75);
  assert.equal(u.tickAt(half, "used", NOW), 75);
  assert.equal(u.tickAt(half, "left", NOW), 25);
  assert.equal(u.tickAt(limit({ windowMins: null }), "used", NOW), null);
  assert.equal(u.tickAt(limit({ resetsAt: null }), "used", NOW), null);
  assert.equal(u.tickAt(limit({ resetsAt: NOW }), "used", NOW), null);
  // An end that is further off than the window is long: none of it is gone.
  assert.equal(u.goneOf(limit({ resetsAt: NOW + 400 * MIN }), NOW), 0);
});

test("the tightest limit is of all agents shown, without those that started again", () => {
  const rows = u.usageRows(
    [agent("claude"), agent("codex"), agent("agy", { signedIn: false })],
    [],
    view([said("claude", { windows: [limit(), limit({ label: "7d", usedPercent: 61 })] }), said("codex", { windows: [limit({ usedPercent: 99, resetsAt: NOW - 1 })] }), said("agy", { windows: [limit({ usedPercent: 100 })] })]),
  );
  const top = u.tightest(rows, NOW);
  assert.equal(top.row.id, "claude");
  assert.equal(top.window.label, "7d");
  assert.equal(u.tightest([], NOW), null);
});

test("times are short", () => {
  assert.deepEqual([0.2, 48, 60, 134, 1440, 4680].map(u.span), ["1m", "48m", "1h", "2h 14m", "1d", "3d 6h"]);
  assert.equal(u.resetShort(limit(), NOW), "2h 14m");
  assert.equal(u.resetLong(limit(), NOW), "resets in 2h 14m");
  assert.equal(u.resetShort(limit({ resetsAt: NOW - 1 }), NOW), "reset");
  assert.equal(u.resetShort(limit({ resetsAt: null, usedPercent: 0 }), NOW), "unused");
  assert.equal(u.resetShort(limit({ resetsAt: null }), NOW), "");
  assert.deepEqual([10_000, 2 * MIN, 180 * MIN, 5000 * MIN].map((ms) => u.ageWords(NOW - ms, NOW)), ["just now", "2m ago", "3h ago", "3d ago"]);
});

test("updated is as old as the oldest number", () => {
  const agents = [agent("claude"), agent("codex")];
  assert.equal(u.updatedWords(u.usageRows(agents, [], view([said("claude"), said("codex", { fetchedAt: NOW - 9 * MIN })])), NOW), "Updated 9m ago");
  assert.equal(u.updatedWords(u.usageRows(agents, [], view([], ["claude"])), NOW), "Asking…");
  assert.equal(u.updatedWords(u.usageRows(agents, [], u.NO_USAGE), NOW), null);
});

test("credits: extra usage, a balance, or no end", () => {
  const credits = (more) => ({ used: null, limit: null, currency: null, balance: null, unlimited: false, ...more });
  assert.deepEqual(u.creditsRow(credits({ used: 4.2, limit: 50, currency: "USD" }), "used"), { label: "Extra usage", value: "$4.20 of $50.00" });
  assert.deepEqual(u.creditsRow(credits({ used: 4.2, limit: 50, currency: "USD" }), "left"), { label: "Extra usage", value: "$45.80 left of $50.00" });
  assert.deepEqual(u.creditsRow(credits({ used: 4.2, currency: "not one" }), "used"), { label: "Extra usage", value: "4.20 not one used" });
  assert.deepEqual(u.creditsRow(credits({ balance: 1240 }), "used"), { label: "Credits", value: "1,240" });
  assert.deepEqual(u.creditsRow(credits({ unlimited: true }), "left"), { label: "Credits", value: "Unlimited" });
  assert.equal(u.creditsRow(credits({}), "used"), null);
});

test("the summary has what is shown, and no email", () => {
  const rows = u.usageRows(
    [agent("claude", { email: "someone@example.com", plan: "Claude Max" }), agent("codex", { signedIn: false }), agent("agy"), agent("grok", { plan: "SuperGrok" }), agent("dsh", { plan: "API key" })],
    ["pi"],
    view([said("claude", { credits: { used: 4.2, limit: 50, currency: "USD", balance: null, unlimited: false } }), said("agy", { status: "error", error: "Timed out.", fetchedAt: NOW - 20 * MIN }), said("grok", { planLabel: "SuperGrok" })]),
  );
  assert.equal(
    u.usageSummary(rows, "left", NOW),
    [
      "Ruddy usage",
      "Claude Code (Max): 5h 62% left (resets in 2h 14m), extra usage $45.80 left of $50.00",
      "Codex: signed out",
      "Antigravity: 5h 62% left (resets in 2h 14m); 20m ago",
      "Grok Build (SuperGrok): 5h 62% left (resets in 2h 14m)",
      `${row(rows, "dsh").name} (API key): no plan limits`,
    ].join("\n"),
  );
});

test("Ctrl+L is Usage on Windows, and only with Ctrl alone", () => {
  const key = (more) => ({ key: "l", ctrlKey: true, shiftKey: false, altKey: false, metaKey: false, ...more });
  assert.equal(menuKeyOf(key()), "usage");
  assert.equal(menuKeyOf(key({ key: "L" })), "usage");
  assert.notEqual(menuKeyOf(key({ shiftKey: true })), "usage");
  assert.notEqual(menuKeyOf(key({ altKey: true })), "usage");
  assert.notEqual(menuKeyOf(key({ ctrlKey: false })), "usage");
  assert.equal(menuKeyOf(key({ key: ";" })), "side-chat");
});
