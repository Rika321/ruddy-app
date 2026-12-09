import assert from "node:assert/strict";
import { test } from "node:test";
import { toTurns } from "../src/lib/turns.ts";

const prompt = { kind: "user", id: "prompt", at: 1, text: "Keep checking" };
const step = { kind: "tool", id: "check", at: 2, name: "Bash", summary: "Ran the check", state: "ok" };
const update = { kind: "text", id: "progress", at: 3, text: "The first check passed. I’ll keep going." };
const followUp = { kind: "user", id: "follow-up", at: 4, text: "Check again later" };

function running(items, settings = {}) {
  return toTurns({ id: "chat", agent: "codex", createdAt: 1, lastActiveAt: 4, status: "working", items, ...settings });
}

test("a Codex follow-up keeps the earlier steps visible after a progress update", () => {
  const [earlier, latest] = running([prompt, step, update, { ...followUp, steered: true }]);
  assert.equal(earlier.live, true);
  assert.deepEqual(earlier.work, [step, update]);
  assert.equal(latest.since, earlier.startedAt);
});

test("saved Codex messages with the same preceding turn keep their steps visible", () => {
  const after = "previous-turn";
  const [earlier, latest] = running([{ ...prompt, after }, step, update, { ...followUp, after }]);
  assert.equal(earlier.live, true);
  assert.deepEqual(earlier.work, [step, update]);
  assert.equal(latest.since, earlier.startedAt);
});

test("starting a new Codex turn folds the prior work under its own reply", () => {
  const [earlier, latest] = running([{ ...prompt, after: "previous-turn" }, step, update, { ...followUp, after: "completed-turn" }]);
  assert.equal(earlier.live, false);
  assert.deepEqual(earlier.work, [step]);
  assert.deepEqual(earlier.closing, [update]);
  assert.equal(latest.since, followUp.at);
});

test("a carried Codex turn stays separate from a fork’s own first message", () => {
  const after = "previous-turn";
  const [earlier, latest] = running([{ ...prompt, after }, step, update, { ...followUp, after }], { carried: 3 });
  assert.equal(earlier.live, false);
  assert.equal(latest.since, followUp.at);
});

test("a Claude follow-up after a step keeps that step visible", () => {
  const [earlier, latest] = running([prompt, step, followUp], { agent: "claude" });
  assert.equal(earlier.live, true);
  assert.deepEqual(earlier.work, [step]);
  assert.equal(latest.since, earlier.startedAt);
});
