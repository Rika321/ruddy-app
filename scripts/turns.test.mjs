import assert from "node:assert/strict";
import { test } from "node:test";
import { askReply, duringOf, groupClosing, haltOf, isAsking, isResume, liveChecklist, openAsks, partsOf, pausedBy, stoppedAt, stoppedMessage, toTurns } from "../src/lib/turns.ts";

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

const halt = { step: "check", during: "Ran npm test", ms: 12_000 };
const stopNotice = { kind: "notice", id: "stop", at: 5, text: "Stopped.", halt };
const idle = (items) => ({ status: "idle", items });

test("a thread stands at a stop until it goes on", () => {
  assert.deepEqual(haltOf(idle([prompt, step, stopNotice])), halt);
  assert.equal(haltOf({ status: "working", items: [prompt, step, stopNotice] }), null);
  assert.equal(haltOf({ status: "failed", items: [prompt, stopNotice] }), null);
  assert.equal(haltOf(idle([prompt, stopNotice, followUp])), null);
  assert.equal(haltOf(idle([prompt, step, update])), null);
  assert.equal(haltOf(idle([])), null);
});

test("a message that was never sent does not carry a stopped thread on", () => {
  const unsent = { ...followUp, followUp: "notSent" };
  assert.deepEqual(haltOf(idle([prompt, step, stopNotice, unsent])), halt);
});

test("a stop from before Ruddy kept what it cut off can still be resumed", () => {
  const { halt: _halt, ...old } = stopNotice;
  assert.deepEqual(haltOf(idle([prompt, old])), { ms: 0 });
  assert.deepEqual(stoppedAt({ status: "idle", preview: "Stopped." }), { ms: 0 });
  // The agent's own words are not a stop.
  assert.equal(haltOf(idle([prompt, { ...update, text: "Stopped." }])), null);
});

test("a thread's summary says what it was stopped on, and nothing while it works", () => {
  assert.deepEqual(stoppedAt({ status: "idle", preview: "Stopped.", stopped: halt }), halt);
  assert.equal(stoppedAt({ status: "working", preview: "Stopped.", stopped: halt }), null);
  assert.equal(stoppedAt({ status: "idle", preview: "All done", stopped: null }), null);
});

test("only the agents your own stop paused are taken along by Resume all", () => {
  const worker = (id, createdAt, asked = {}, rest = {}) => ({
    id,
    createdAt,
    status: "idle",
    preview: "Stopped.",
    stopped: halt,
    asked: { by: "lead", name: id, brief: "", since: 0, stopped: "user", ...asked },
    ...rest,
  });
  const list = [
    worker("late", 9),
    worker("early", 2),
    worker("of-another", 3, { by: "other" }),
    worker("by-its-manager", 4, { stopped: "ruddy" }),
    worker("starting-again", 5, { restarting: true }),
    worker("put-away", 6, {}, { archived: true }),
    worker("at-work", 7, {}, { status: "working" }),
    worker("went-on", 8, {}, { preview: "All done", stopped: null }),
    { id: "lead", createdAt: 1, status: "idle", preview: "Stopped.", stopped: halt },
  ];
  const threads = Object.fromEntries(list.map((one) => [one.id, one]));
  assert.deepEqual(pausedBy(threads, "lead").map((one) => one.id), ["early", "late"]);
  assert.deepEqual(pausedBy(threads, "nobody"), []);
});

test("a stop names a command by itself, and any other step in its own words", () => {
  assert.deepEqual(duringOf(halt), { verb: null, words: "npm test", code: true });
  assert.deepEqual(duringOf({ during: "Read src/shop.ts", ms: 0 }), { verb: "Read", words: "src/shop.ts", code: true });
  assert.deepEqual(duringOf({ during: "Searched the web for ducks", ms: 0 }), { verb: null, words: "Searched the web for ducks", code: false });
  assert.deepEqual(duringOf({ during: "Compacted the conversation", ms: 0 }), { verb: null, words: "Compacted the conversation", code: false });
  assert.equal(duringOf({ ms: 0 }), null);
});

test("a resume starts a turn of its own, and a fork from before the stop is cut at your message", () => {
  const resumed = { kind: "user", id: "resume", at: 6, text: "Continue", by: "resume" };
  assert.equal(isResume(resumed), true);
  assert.equal(isResume(prompt), false);
  const turns = running([prompt, step, stopNotice, resumed, { ...step, id: "again", at: 7 }]);
  assert.equal(turns.length, 2);
  assert.equal(turns[1].user.id, "resume");
  // The turn that was stopped keeps its end; the live one is the resume's.
  assert.equal(turns[0].live, false);
  assert.equal(turns[1].live, true);
  assert.equal(stoppedMessage(turns).id, "prompt");
});

test("a turn nobody wrote has no message to fork before", () => {
  assert.equal(stoppedMessage([{ user: prompt }, { user: { ...followUp, by: "team" } }]), null);
  assert.equal(stoppedMessage([{ user: prompt }, { user: { ...followUp, by: "loop" } }]), null);
  assert.equal(stoppedMessage([{ user: null }]), null);
  assert.equal(stoppedMessage([]), null);
});

test("async questions stay open until a later user message answers them", () => {
  const askItem = (id, at, question = "Close them?") => ({
    kind: "text",
    id,
    at,
    text: `${question}\n- Yes\n- No`,
    ask: { questions: [{ question, header: "", multiSelect: false, options: [{ label: "Yes", description: "" }, { label: "No", description: "" }] }] },
  });
  const q1 = askItem("q1", 10, "First?");
  const q2 = askItem("q2", 30, "Second?");
  assert.equal(isAsking(q1), true);
  assert.equal(isAsking(update), false);

  // Open when nothing followed, and ignored by automated/notSent messages.
  const automated = [
    { kind: "user", id: "u-loop", at: 20, text: "tick", by: "loop" },
    { kind: "user", id: "u-team", at: 21, text: "report", by: "team" },
    { kind: "user", id: "u-change", at: 22, text: "changed", by: "change" },
    { kind: "user", id: "u-resume", at: 23, text: "Continue", by: "resume" },
    { kind: "user", id: "u-unsent", at: 24, text: "draft", followUp: "notSent" },
  ];
  assert.deepEqual([...openAsks([prompt, q1, ...automated])], ["q1"]);

  // A user message sent before q2 (even if read later and moved after q2) only closes q1.
  const lateRead = { kind: "user", id: "u-late", at: 20, text: "Yes", steered: true };
  assert.deepEqual([...openAsks([prompt, q1, q2, lateRead])], ["q2"]);

  // A user message sent after q2 closes both.
  assert.deepEqual([...openAsks([prompt, q1, q2, { kind: "user", id: "u-after", at: 35, text: "Yes" }])], []);
});

test("async questions render as their own card in work and closing runs and format replies cleanly", () => {
  const q1 = { question: "Which DB?", header: "", multiSelect: false, options: [{ label: "Postgres", description: "" }] };
  const q2 = { question: "Name?", header: "", multiSelect: false, options: [] };
  assert.equal(askReply([q1], ["Postgres"], false), "Postgres");
  assert.equal(askReply([q1, q2], ["Postgres", "app"], true), "Which DB?\nPostgres\n\nName?\napp");

  const askItem = { kind: "text", id: "ask-1", at: 3, text: "Which DB?\n- Postgres", ask: { questions: [q1] } };
  const parts = partsOf([step, askItem, update]);
  assert.deepEqual(
    parts.map((part) => part.kind),
    ["note", "ask", "note"],
  );

  const rows = groupClosing([update, askItem, { ...update, id: "after", at: 4 }]);
  assert.deepEqual(
    rows.map((row) => row.kind),
    ["text", "ask", "text"],
  );
});

test("Ruddy's answer closes an agent's question, and one from its card says what it is for", () => {
  const q = { question: "Which DB?", header: "Database", multiSelect: false, options: [{ label: "Postgres", description: "" }] };
  const asked = { kind: "text", id: "ask-1", at: 10, text: "Which DB?", ask: { questions: [q] } };
  const brief = { ...prompt, by: "ruddy" };
  assert.deepEqual([...openAsks([brief, asked])], ["ask-1"]);
  assert.deepEqual([...openAsks([brief, asked, { kind: "user", id: "u-ruddy", at: 20, text: "Postgres", by: "ruddy", followUp: "queued" }])], []);
  assert.equal(askReply([q], ["Postgres"], true), "Which DB?\nPostgres");
});
