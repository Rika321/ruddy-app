import assert from "node:assert/strict";
import { test } from "node:test";
import { around, dayOf, firstDot, holds, navTurns, sameNav } from "../src/lib/turnNav.ts";
import { toTurns } from "../src/lib/turns.ts";

const said = (id, text, more = {}) => ({ kind: "user", id, at: 1, text, ...more });
const reply = (id) => ({ kind: "text", id, at: 2, text: "Done." });
const nav = (items) => navTurns(toTurns({ id: "t", agent: "claude", createdAt: 1, lastActiveAt: 9, status: "idle", items }));

test("only messages a person wrote are listed", () => {
  const listed = nav([
    reply("lead"),
    said("a", "First"), reply("r1"),
    said("b", "Again", { by: "loop" }), reply("r2"),
    said("c", "Reports", { by: "team" }), reply("r3"),
    said("d", "Team changed", { by: "change" }), reply("r4"),
    { kind: "woke", id: "w", at: 3 }, reply("r5"),
    said("e", "From the phone", { by: "phone" }), reply("r6"),
  ]);
  assert.deepEqual(listed.map((turn) => turn.id), ["a", "e"]);
});

test("a message still waiting is not listed until its turn", () => {
  assert.deepEqual(nav([said("a", "One"), reply("r"), said("b", "Two", { followUp: "held" })]).map((turn) => turn.id), ["a"]);
});

test("a row shows the message's own words, or what it carried", () => {
  const [quoted, onlyQuote, files, empty, looped] = nav([
    said("a", "> their words\n\nMy   words\nhere"), reply("1"),
    said("b", "> their words"), reply("2"),
    said("c", "", { attachments: [{ kind: "image", name: "a.png" }, { kind: "file", name: "b.csv" }] }), reply("3"),
    said("d", "", { by: "phone" }), reply("4"),
    said("e", "check the build", { lead: "/loop 10m" }), reply("5"),
  ]);
  assert.equal(quoted.words, "My words here");
  assert.equal(onlyQuote.words, "their words");
  assert.equal(files.words, "a.png, b.csv");
  assert.deepEqual(files.files, [{ image: true, name: "a.png" }, { image: false, name: "b.csv" }]);
  assert.equal(empty.words, "…");
  assert.equal(looped.words, "/loop 10m check the build");
});

test("the same messages are the same list", () => {
  const items = [said("a", "One"), reply("r")];
  assert.ok(sameNav(nav(items), nav([...items, reply("more")])));
  assert.ok(!sameNav(nav(items), nav([...items, said("b", "Two")])));
});

test("the dots slide with the one being read in the middle", () => {
  assert.equal(firstDot(13, 13, 12), 0);
  assert.equal(firstDot(36, 15, 3), 0);
  assert.equal(firstDot(36, 15, 20), 13);
  assert.equal(firstDot(36, 15, 35), 21);
});

test("days are named", () => {
  const now = new Date(2026, 11, 22, 0, 30).getTime();
  assert.equal(dayOf(new Date(2026, 11, 22, 0, 10).getTime(), now), "Today");
  assert.equal(dayOf(new Date(2026, 11, 21, 23, 50).getTime(), now), "Yesterday");
  assert.equal(dayOf(new Date(2026, 11, 18, 9).getTime(), now), new Date(2026, 11, 18).toLocaleDateString([], { weekday: "long" }));
  assert.match(dayOf(new Date(2025, 10, 3).getTime(), now), /2025/);
});

test("finding looks at words and file names, and shows the match", () => {
  const turn = { id: "a", at: 1, words: "Tag colours that must work in dark mode too", files: [{ image: true, name: "Palette.png" }] };
  assert.ok(holds(turn, "DARK"));
  assert.ok(holds(turn, "palette"));
  assert.ok(!holds(turn, "light"));
  assert.deepEqual(around(turn.words, "dark"), { before: "…work in ", hit: "dark", after: " mode too" });
  assert.deepEqual(around("搜索框的样子", "样子"), { before: "搜索框的", hit: "样子", after: "" });
  assert.deepEqual(around(turn.words, "palette"), { before: turn.words, hit: "", after: "" });
});
