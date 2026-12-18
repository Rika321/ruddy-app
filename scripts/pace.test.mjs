import assert from "node:assert/strict";
import { test } from "node:test";
import { nextStop, stepEvery, STEP_CHARS } from "../src/lib/pace.ts";
import { rehypeSettle } from "../src/lib/settle.ts";

/** Steps through a text as the window does, and gives back where each step stopped. */
function stops(text) {
  const out = [];
  let shown = 0;
  while (shown < text.length) {
    const stop = nextStop(text, shown);
    assert.ok(stop > shown, `a step at ${shown} must show something`);
    out.push(stop);
    shown = stop;
  }
  return out;
}

test("a step shows about 22 characters and stops at the end of a word", () => {
  const text = "Rivers carry water from the highlands to the sea, and shape the land they cross.";
  for (const stop of stops(text).slice(0, -1)) {
    assert.ok(stop >= STEP_CHARS, `${stop}`);
    assert.match(text[stop], /\s/);
  }
});

test("steps come sooner the more there is waiting, within 25 and 150 ms", () => {
  assert.equal(stepEvery(10), 150);
  assert.equal(stepEvery(100_000), 25);
  assert.ok(stepEvery(200) < stepEvery(100));
});

test("a code span or bold text is never shown half", () => {
  const text = "It answers with a bare 429. I'll add `RateLimit-Limit` and **Retry-After** from one place.";
  for (const stop of stops(text)) {
    const shown = text.slice(0, stop);
    assert.equal(shown.split("`").length % 2, 1, shown);
    assert.equal(shown.split("**").length % 2, 1, shown);
  }
});

test("a code span whose end has not come yet waits for it", () => {
  const text = "Read the header named `RateLimit-Rem";
  const stop = nextStop(text, 0);
  assert.equal(text.slice(0, stop), "Read the header named ");
});

test("a list's mark waits for its first word", () => {
  const text = "The headers:\n\n- ";
  assert.equal(nextStop(text, 0), "The headers:\n\n".length);
  assert.equal(nextStop("Done.\n- `Retry", 0), "Done.\n".length);
});

test("what cannot be held back is shown rather than waiting for ever", () => {
  const text = "`unclosed span with no end in sight at all here";
  assert.ok(nextStop(text, 0) > 0);
});

/** A hast text node at `from` in the text. */
const text = (value, from) => ({ type: "text", value, position: { start: { offset: from }, end: { offset: from + value.length } } });
const settle = (tree, fresh) => {
  rehypeSettle({ fresh })(tree);
  return tree;
};

test("each step's words are marked with when they were shown", () => {
  const tree = { type: "root", children: [{ type: "element", tagName: "p", children: [text("Rivers carry water to the sea.", 0)] }] };
  settle(tree, [
    { from: 0, to: 13, at: 100 },
    { from: 13, to: 30, at: 180 },
  ]);
  const [first, second] = tree.children[0].children;
  assert.deepEqual([first.properties.dataAt, first.children[0].value], ["100", "Rivers carry "]);
  assert.deepEqual([second.properties.dataAt, second.children[0].value], ["180", "water to the sea."]);
});

test("words shown before the steps that are settling stay plain text", () => {
  const tree = { type: "root", children: [{ type: "element", tagName: "p", children: [text("Rivers carry water.", 0)] }] };
  settle(tree, [{ from: 13, to: 19, at: 50 }]);
  const [plain, fresh] = tree.children[0].children;
  assert.deepEqual(plain, { type: "text", value: "Rivers carry " });
  assert.equal(fresh.children[0].value, "water.");
});

test("a code span settles whole and keeps its text plain, and a code block is left alone", () => {
  const code = { type: "element", tagName: "code", position: { start: { offset: 4 }, end: { offset: 21 } }, children: [{ type: "text", value: "Retry-After" }] };
  const pre = { type: "element", tagName: "pre", children: [{ type: "element", tagName: "code", children: [text("npm test", 30)] }] };
  const tree = { type: "root", children: [{ type: "element", tagName: "p", children: [text("Add ", 0), code] }, pre] };
  settle(tree, [{ from: 0, to: 40, at: 7 }]);
  const [, wrapped] = tree.children[0].children;
  assert.equal(wrapped.tagName, "span");
  assert.equal(wrapped.children[0], code);
  assert.equal(code.children[0].type, "text");
  assert.equal(tree.children[1], pre);
  assert.equal(pre.children[0].children[0].type, "text");
});

test("with nothing settling the tree is left as it was", () => {
  const tree = { type: "root", children: [text("Rivers.", 0)] };
  settle(tree, []);
  assert.deepEqual(tree.children, [text("Rivers.", 0)]);
});
