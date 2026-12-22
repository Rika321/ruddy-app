import assert from "node:assert/strict";
import { test } from "node:test";
import { liveChecklist, partsOf, toTurns } from "../src/lib/turns.ts";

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

test("an Antigravity follow-up mid-turn keeps the checklist of the turn over the box", () => {
  const checklist = { kind: "checklist", id: "steps", at: 2, steps: [{ text: "Squash the sprite", status: "in_progress" }] };
  const turns = running([prompt, checklist, { ...followUp, at: 3, steered: true }], { agent: "agy" });
  const [earlier, latest] = turns;
  assert.equal(earlier.live, true);
  assert.equal(latest.live, true);
  assert.deepEqual(earlier.work, [checklist]);
  assert.equal(latest.since, earlier.startedAt);
  assert.equal(liveChecklist(turns), checklist);
});

test("a message after a checklist alone counts as read mid-turn", () => {
  const checklist = { kind: "checklist", id: "steps", at: 2, steps: [] };
  const [earlier, latest] = running([prompt, checklist, { ...followUp, at: 3 }], { agent: "agy" });
  assert.equal(earlier.live, true);
  assert.equal(latest.since, earlier.startedAt);
});

test("a finished turn's checklist is not over the box", () => {
  const checklist = { kind: "checklist", id: "steps", at: 2, steps: [] };
  const turns = toTurns({ id: "chat", agent: "agy", createdAt: 1, lastActiveAt: 4, status: "idle", items: [prompt, checklist, update] });
  assert.equal(liveChecklist(turns), undefined);
});

test("each note keeps the steps after it, and other items keep their place", () => {
  const read = { kind: "tool", id: "read", at: 1, name: "Read", summary: "Read a.ts", state: "ok" };
  const note = { kind: "text", id: "note", at: 2, text: "Now the tests." };
  const run = { kind: "tool", id: "run", at: 3, name: "Bash", summary: "Ran npm test", state: "ok" };
  const ask = { kind: "approval", id: "ask", at: 4, tool: "Bash", title: "Run?", detail: "rm x", canAlways: false, plan: false, state: "allowed" };
  const after = { kind: "tool", id: "after", at: 5, name: "Bash", summary: "Ran rm x", state: "ok" };
  const parts = partsOf([read, note, run, ask, after]);
  assert.deepEqual(
    parts.map((part) => (part.kind === "note" ? [part.note?.id ?? null, part.tools.map((tool) => tool.id)] : part.item.id)),
    [[null, ["read"]], ["note", ["run"]], "ask", [null, ["after"]]],
  );
});

test("what the agent thought sits among a note's lines, and is not one of its steps", () => {
  const thought = { kind: "thought", id: "first", at: 1, text: "Read the shop first.", ms: 6000 };
  const note = { kind: "text", id: "note", at: 2, text: "Reading the shop." };
  const read = { kind: "tool", id: "read", at: 3, name: "Read", summary: "Read shop.ts", state: "ok" };
  const again = { kind: "thought", id: "again", at: 4, text: "Now the engine." };
  const parts = partsOf([thought, note, read, again]);
  assert.deepEqual(
    parts.map((part) => [part.note?.id ?? null, part.lines.map((line) => line.id), part.tools.map((tool) => tool.id)]),
    [[null, ["first"], []], ["note", ["read", "again"], ["read"]]],
  );
});

test("a stopped turn keeps what it said before its last step among its work", () => {
  const said = { kind: "text", id: "said", at: 2, text: "I need one answer before I go on." };
  const ask = { kind: "tool", id: "ask", at: 3, name: "AskUserQuestion", summary: "Used ask_question", state: "error" };
  const stopped = { kind: "notice", id: "stopped", at: 4, text: "Stopped." };
  const [turn] = toTurns({ id: "chat", agent: "claude", createdAt: 1, lastActiveAt: 4, status: "idle", items: [prompt, said, ask, stopped] });
  assert.equal(turn.live, false);
  assert.deepEqual(turn.work, [said, ask]);
  assert.deepEqual(turn.closing, []);
  assert.deepEqual(turn.tail, [stopped]);
  assert.deepEqual(
    partsOf(turn.work).map((part) => [part.note?.id ?? null, part.tools.map((tool) => tool.id)]),
    [["said", ["ask"]]],
  );
});

test("a finished turn's last words leave its work for the reply", () => {
  const said = { kind: "text", id: "said", at: 3, text: "Done." };
  const [turn] = toTurns({ id: "chat", agent: "claude", createdAt: 1, lastActiveAt: 3, status: "idle", items: [prompt, step, said] });
  assert.deepEqual(turn.work, [step]);
  assert.deepEqual(turn.closing, [said]);
});
