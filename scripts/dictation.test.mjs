import assert from "node:assert/strict";
import { test } from "node:test";
import { joined } from "../src/lib/attachments.ts";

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
