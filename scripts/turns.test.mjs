import assert from "node:assert/strict";
import { test } from "node:test";
import { foldWork, isSubstantial, liveChecklist, partsOf, toTurns } from "../src/lib/turns.ts";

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

// What stays in sight of a finished turn's steps once they fold away.

const report = `Both workers are done.\n\n${"- The bridge level loads, and its tests pass.\n".repeat(6)}\nNext I will join the two parts.`;
const said = (id, text) => ({ kind: "text", id, at: 5, text });
const ran = (id) => ({ ...step, id, at: 5 });
const ids = (items) => items.map((item) => item.id);

function finished(items, settings = {}) {
  return toTurns({ id: "chat", agent: "agy", createdAt: 1, lastActiveAt: 9, status: "idle", items, ...settings });
}

test("short working notes are not replies, in any language", () => {
  for (const text of ["Now the tests.", "Claude Code 仍在编写第一关，完成后我会立刻接入并跑测试。", "Two left:\n\n- the menu\n- the sound", ""]) {
    assert.equal(isSubstantial(text), false, text);
  }
  // One plain paragraph of the length agents often write between steps.
  assert.equal(isSubstantial("The first check passed and I am on the next one. ".repeat(8)), false);
});

test("a text in parts is a reply sooner than one plain paragraph", () => {
  const words = "x".repeat(300);
  assert.equal(isSubstantial(words), false);
  assert.equal(isSubstantial("x".repeat(600)), true);
  assert.equal(isSubstantial(`Done.\n\n${words}`), true);
  for (const mark of ["## ", "- ", "1. ", "| ", "```\n"]) assert.equal(isSubstantial(`Done:\n${mark}${words}`), true, mark);
  assert.equal(isSubstantial(`Done.\n\n${"x".repeat(200)}`), false);
  // A dash or a number inside a sentence is no list.
  assert.equal(isSubstantial(`It took 3. And - so far - ${words}`), false);
});

test("a link counts for its words, not its address", () => {
  const link = `[main.js](file:///Volumes/disk/${"deep/".repeat(60)}main.js)`;
  assert.equal(isSubstantial(`Editing ${link}.\n\nThen the tests.`), false);
});

test("a Chinese character counts for two", () => {
  assert.equal(isSubstantial(`四路任务已完成。\n\n${"关".repeat(145)}`), true);
  assert.equal(isSubstantial("关".repeat(299)), false);
  assert.equal(isSubstantial("关".repeat(300)), true);
});

test("a finished turn folds its short notes and steps, and nothing of them stays out", () => {
  const [turn] = finished([prompt, ran("a"), said("note", "Now the tests."), ran("b"), said("end", "All done.")]);
  const kept = foldWork(turn);
  assert.deepEqual(kept, { leading: [], replies: [], asked: [], background: [], folds: true });
  assert.deepEqual(ids(turn.closing), ["end"]);
});

test("a report given between steps stays in sight, once, and the steps around it fold", () => {
  const [turn] = finished([prompt, ran("a"), said("report", report), ran("b"), said("note", "Now the tests."), ran("c"), said("end", "All done.")]);
  const kept = foldWork(turn);
  assert.deepEqual(ids(kept.replies), ["report"]);
  assert.deepEqual(kept.leading, []);
  assert.equal(kept.folds, true);
  // It keeps its place among the steps for when they are opened, and is not in the closing words too.
  assert.deepEqual(ids(turn.work), ["a", "report", "b", "note", "c"]);
  assert.deepEqual(ids(turn.closing), ["end"]);
});

test("a report stays in sight of a turn that ended on a step", () => {
  const [turn] = finished([prompt, said("report", report), ran("a")]);
  assert.deepEqual(ids(foldWork(turn).replies), ["report"]);
  assert.deepEqual(turn.closing, []);
});

test("the end of earlier work, said first to a message read mid-turn, stays right under the message", () => {
  const steered = { ...followUp, steered: true };
  const [earlier, latest] = finished([prompt, ran("a"), steered, said("lead", report), ran("b"), said("mid", report), ran("c"), said("end", "Done.")]);
  assert.equal(earlier.joins, false);
  assert.equal(latest.joins, true);
  const kept = foldWork(latest);
  assert.deepEqual(ids(kept.leading), ["lead"]);
  assert.deepEqual(ids(kept.replies), ["mid"]);
  assert.equal(kept.folds, true);
});

test("a plain leading reply stays from a lower bound, and a bare word of receipt folds", () => {
  const steered = { ...followUp, steered: true };
  const answer = "The slope no longer cuts the rings, and I checked it in the browser. ".repeat(6);
  assert.equal(isSubstantial(answer), false);
  // What agents mostly say first is what they will do next.
  const plan = "I’ll use the new key-art path. The tank’s close-up and game-camera checks are done, and I’m now checking the kit against the first mission.";
  const [, planned] = finished([prompt, ran("a"), steered, said("plan", plan), ran("b")]);
  assert.deepEqual(foldWork(planned).leading, []);
  const [, latest] = finished([prompt, ran("a"), steered, said("ok", "Got it."), said("lead", answer), ran("b"), said("end", "Done.")]);
  assert.deepEqual(ids(foldWork(latest).leading), ["lead"]);
  // A change of the team made before it spoke is no work of its own.
  const change = { kind: "user", id: "change", at: 5, text: "Added Codex", by: "change" };
  const [, changed] = finished([prompt, ran("a"), steered, change, said("lead", answer), ran("b")]);
  assert.deepEqual(ids(foldWork(changed).leading), ["lead"]);
  // After a step or a thought it is a note like any other, and so it is in a turn of its own.
  const thought = { kind: "thought", id: "thought", at: 5, text: "Hm." };
  const [, after] = finished([prompt, ran("a"), steered, thought, said("note", answer), ran("b")]);
  assert.deepEqual(foldWork(after).leading, []);
  assert.deepEqual(foldWork(after).replies, []);
  const [own] = finished([prompt, said("note", answer), ran("b")]);
  assert.deepEqual(foldWork(own).leading, []);
});

test("there is no fold where all of the work stays in sight", () => {
  const asked = { kind: "asked", id: "asked", at: 5 };
  const background = { kind: "background", id: "background", at: 5 };
  const checklist = { kind: "checklist", id: "steps", at: 6, steps: [] };
  const stays = [said("report", report), asked, background];
  const kept = foldWork({ joins: false, work: stays });
  assert.equal(kept.folds, false);
  assert.deepEqual([kept.replies, kept.asked, kept.background].map(ids), [["report"], ["asked"], ["background"]]);
  assert.equal(foldWork({ joins: true, work: stays }).folds, false);
  assert.equal(foldWork({ joins: false, work: [] }).folds, false);
  for (const more of [ran("a"), said("note", "Now the tests."), checklist]) {
    assert.equal(foldWork({ joins: false, work: [...stays, more] }).folds, true, more.id);
  }
});

test("every item of a turn's work is kept in one place or folded, never both", () => {
  const work = [said("lead", report), ran("a"), said("report", report), said("note", "Next."), { kind: "asked", id: "asked", at: 5 }];
  const kept = foldWork({ joins: true, work });
  const seen = [...kept.leading, ...kept.replies, ...kept.asked, ...kept.background].map((item) => item.id);
  assert.deepEqual(seen, ["lead", "report", "asked"]);
});
