import assert from "node:assert/strict";
import { test } from "node:test";
import {
  addQuote,
  clearQuotes,
  formatQuotedMessage,
  leavesQuotes,
  normalizeQuote,
  quotesOf,
  removeQuote,
  splitLeadingQuotes,
  watchQuotes,
} from "../src/lib/quotes.ts";

test("picked words lose the blank round them and keep their line breaks", () => {
  assert.equal(normalizeQuote("\n\n  one\ntwo\n\nthree \n\n"), "one\ntwo\n\nthree");
  assert.equal(normalizeQuote("a\r\nb"), "a\nb");
  assert.equal(normalizeQuote("if x:\n    go()"), "if x:\n    go()");
  assert.equal(normalizeQuote(""), null);
  assert.equal(normalizeQuote(" \n\t\u00a0\n"), null);
});

test("each quote is one blockquote, apart from the next and from the words", () => {
  assert.equal(formatQuotedMessage(["one"], "why?"), "> one\n\nwhy?");
  assert.equal(formatQuotedMessage(["one\n\ntwo"], "why?"), "> one\n>\n> two\n\nwhy?");
  assert.equal(formatQuotedMessage(["one", "two"], "why?"), "> one\n\n> two\n\nwhy?");
  assert.equal(formatQuotedMessage(["one"], ""), "> one");
  assert.equal(formatQuotedMessage([], "why?"), "why?");
});

test("a sent message is read back as its quotes and its words", () => {
  for (const [quotes, body] of [
    [["one"], "why?"],
    [["one\n\ntwo", "三\n四"], "why?\n\nand how?"],
    [["> quoted before\nand after"], "  indented"],
    [["one"], ""],
    [["one"], "see:\n> later quote"],
  ]) {
    assert.deepEqual(splitLeadingQuotes(formatQuotedMessage(quotes, body)), { quotes, rest: body });
  }
});

test("a message that begins with no quote is left as it is", () => {
  for (const text of ["", "hello\n> not leading", ">_<", ">= 5 items", "\n\nhello ", ">"]) {
    assert.deepEqual(splitLeadingQuotes(text), { quotes: [], rest: text });
  }
  assert.deepEqual(splitLeadingQuotes("> one\ntwo"), { quotes: ["one"], rest: "two" });
});

test("the agent's own bare commands leave the quotes waiting", () => {
  assert.equal(leavesQuotes("/compact"), true);
  assert.equal(leavesQuotes("/review"), false);
});

test("each box keeps its own quotes until they are sent", () => {
  let told = 0;
  const stop = watchQuotes(() => (told += 1));
  addQuote("thread:a", " one ");
  addQuote("thread:a", "one");
  addQuote("thread:a", "  ");
  assert.equal(told, 1);
  addQuote("thread:a", "two");
  addQuote("thread:a", "one");
  addQuote("thread:b", "other");
  assert.deepEqual(quotesOf("thread:a"), ["one", "two", "one"]);
  assert.equal(quotesOf("thread:a"), quotesOf("thread:a"));
  removeQuote("thread:a", 0);
  assert.deepEqual(quotesOf("thread:a"), ["two", "one"]);
  const sent = quotesOf("thread:a");
  addQuote("thread:a", "late");
  clearQuotes("thread:a", sent);
  assert.deepEqual(quotesOf("thread:a"), ["late"]);
  clearQuotes("thread:a");
  assert.deepEqual(quotesOf("thread:a"), []);
  assert.deepEqual(quotesOf("thread:b"), ["other"]);
  clearQuotes("thread:b");
  stop();
});
