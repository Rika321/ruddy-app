import assert from "node:assert/strict";
import { test } from "node:test";
import { insertSpeech, joined } from "../src/lib/attachments.ts";

test("dictated Chinese continues an existing draft without spaces between characters or before punctuation", () => {
  assert.equal(joined("请检查", "语音输入"), "请检查语音输入");
  assert.equal(joined("你好，", "请检查"), "你好，请检查");
  assert.equal(joined("可以吗", "？"), "可以吗？");
});

test("English words stay separated when switching languages or continuing a sentence", () => {
  assert.equal(joined("请检查", "Ruddy"), "请检查 Ruddy");
  assert.equal(joined("Ruddy", "的语音输入"), "Ruddy 的语音输入");
  assert.equal(joined("check ", " the microphone"), "check the microphone");
  assert.equal(joined("", "你好"), "你好");
  assert.equal(joined("Hello", ""), "Hello");
});

/** Speech put in a draft written with its cursor as `|`, or its selection between two. The result has the cursor as `|`. */
function say(marked, heard) {
  const start = marked.indexOf("|");
  const last = marked.lastIndexOf("|");
  const draft = marked.replaceAll("|", "");
  const end = last === start ? start : last - 1;
  const put = insertSpeech(draft, start, end, heard);
  assert.equal(put.before + put.inserted + put.after, put.text);
  assert.equal(put.caret, put.before.length + put.inserted.length);
  return `${put.text.slice(0, put.caret)}|${put.text.slice(put.caret)}`;
}

test("speech goes in at the start, in the middle and at the end, with the cursor right after it", () => {
  assert.equal(say("|", "hello"), "hello|");
  assert.equal(say("|the microphone", "check"), "check| the microphone");
  assert.equal(say("check |microphone", "the"), "check the| microphone");
  assert.equal(say("check| microphone", "the"), "check the| microphone");
  assert.equal(say("check the|", "microphone"), "check the microphone|");
  assert.equal(say("check the |", " microphone "), "check the microphone|");
});

test("speech takes the place of the selection", () => {
  assert.equal(say("check |the old| microphone", "a new"), "check a new| microphone");
  assert.equal(say("请|检查|语音输入", "测试"), "请测试|语音输入");
  assert.equal(say("|all of it|", "nothing"), "nothing|");
});

test("line breaks and spaces around the cursor stay", () => {
  assert.equal(say("one\n\n|", "two"), "one\n\ntwo|");
  assert.equal(say("one\n|\nthree", "two"), "one\ntwo|\nthree");
  assert.equal(say("|\n\nthree", "two"), "two|\n\nthree");
  assert.equal(say("one  |  three", "two"), "one  two|  three");
  assert.equal(say("  - |", "请检查"), "  - 请检查|");
});

test("Chinese and English are spaced on both sides as when they are joined", () => {
  assert.equal(say("请|语音输入", "检查"), "请检查|语音输入");
  assert.equal(say("请检查|的语音输入", "Ruddy"), "请检查 Ruddy| 的语音输入");
  assert.equal(say("open|now", "设置"), "open 设置| now");
  assert.equal(say("你好，|谢谢", "请检查。"), "你好，请检查。|谢谢");
  assert.equal(say("可以吗|", "？"), "可以吗？|");
});

test("no space goes in front of punctuation or inside brackets and quotes", () => {
  assert.equal(say("你好|，谢谢", "Ruddy"), "你好 Ruddy|，谢谢");
  assert.equal(say("hello|, thanks", "there"), "hello there|, thanks");
  assert.equal(say("is it on|?", "now"), "is it on now|?");
  assert.equal(say("run it (|)", "twice"), "run it (twice|)");
  assert.equal(say('call it "|"', "Ruddy"), 'call it "Ruddy|"');
  assert.equal(say("打开（|）", "Ruddy"), "打开（Ruddy|）");
  assert.equal(say("请看|（注）", "这里"), "请看这里|（注）");
  assert.equal(say("edit |.env", "the file"), "edit the file| .env");
});

test("nothing heard leaves the draft as it was", () => {
  for (const heard of ["", "  \n"]) {
    const put = insertSpeech("one two \n", 4, 7, heard);
    assert.deepEqual(put, { text: "one two \n", before: "one two", inserted: "", after: " \n", caret: 7 });
  }
  assert.equal(insertSpeech("", 0, 0, "").text, "");
});
