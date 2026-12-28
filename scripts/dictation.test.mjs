import assert from "node:assert/strict";
import { after, before, test } from "node:test";
import { act, createElement } from "react";
import { createServer } from "vite";
import { insertSpeech, joined } from "../src/lib/attachments.ts";

let server;
let api;
let createRoot;
let useDictation;
let settle;
let listenedFor;
let faceOf;

before(async () => {
  // As in markdown.test.mjs. The hook finds the app's side by its imports, which Node alone cannot follow.
  server = await createServer({
    configFile: false,
    logLevel: "error",
    appType: "custom",
    server: { middlewareMode: true, hmr: false, ws: false, watch: null },
    optimizeDeps: { noDiscovery: true },
  });
  ({ useDictation, settle, listenedFor, faceOf } = await server.ssrLoadModule("/src/lib/dictation.ts"));
  ({ api } = await server.ssrLoadModule("/src/lib/api.ts"));
  // As much of a page as React looks for around a box that draws nothing.
  globalThis.IS_REACT_ACT_ENVIRONMENT = true;
  globalThis.window = { HTMLIFrameElement: class {} };
  ({ createRoot } = await import("react-dom/client"));
});
after(() => server?.close());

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

test("a pause waits with its words, and only a take that went on from one goes back to it", () => {
  const done = { type: "done", reason: "stop" };
  assert.deepEqual(settle(done, "pause", false), { phase: "paused", reason: "pause" });
  assert.deepEqual(settle({ type: "done", reason: "limit" }, "pause", false), { phase: "paused", reason: "pause" });
  assert.deepEqual(settle(done, "stop", true), { phase: "off", reason: "stop" });
  assert.deepEqual(settle({ type: "done", reason: "limit" }, null, true), { phase: "off", reason: "limit" });
  for (const type of ["error", "cancelled"]) {
    assert.equal(settle({ type }, null, true).phase, "paused");
    assert.equal(settle({ type }, "pause", true).phase, "paused");
    assert.equal(settle({ type }, "stop", true).phase, "off");
    assert.equal(settle({ type }, "pause", false).phase, "off");
  }
});

test("the clock counts on from what a pause kept, and never back", () => {
  assert.equal(listenedFor({ elapsed: 0, since: null }, 5000), 0);
  assert.equal(listenedFor({ elapsed: 12_000, since: null }, 5000), 12_000);
  assert.equal(listenedFor({ elapsed: 12_000, since: 5000 }, 8000), 15_000);
  // The clock's own time is a moment old when the microphone comes on.
  assert.equal(listenedFor({ elapsed: 12_000, since: 5000 }, 4000), 12_000);
});

test("the round button is the one thing to do next", () => {
  const face = (bare, running, stopped) => faceOf({ bare, running, stopped });
  assert.equal(face(true, false, false), "mic");
  assert.equal(face(true, true, false), "stop");
  assert.equal(face(true, false, true), "resume");
  // A thread told to go on is stopped until it is known to run.
  assert.equal(face(true, true, true), "stop");
  for (const running of [true, false]) assert.equal(face(false, running, !running), "send");
});

/**
 * A box that dictates, with the test as the app: `app` is what it was asked to do, `heard` what the
 * box was told, `say` tells the box something of a session, and `press` presses one of its buttons.
 */
async function openBox(t, { finish = true } = {}) {
  t.mock.timers.enable({ apis: ["Date"], now: 1_000_000 });
  const app = [];
  const heard = [];
  const starts = [];
  let hearer = null;
  let sessions = 0;
  let now;
  api.onDictation = (handler) => {
    hearer = handler;
    return () => (hearer = null);
  };
  api.startDictation = () => {
    app.push("start");
    return new Promise((given, refused) => starts.push({ given: () => given(++sessions), refused }));
  };
  api.stopDictation = async () => void app.push("stop");
  api.cancelDictation = async () => void app.push("cancel");
  function Box() {
    now = useDictation(
      {
        onDone: (text, reason, left) => heard.push(left ? [text, reason, "left"] : [text, reason]),
        onError: (code) => heard.push([code]),
      },
      finish,
    );
    return null;
  }
  const page = { nodeType: 9, addEventListener() {}, removeEventListener() {}, activeElement: null };
  const root = createRoot({ nodeType: 1, nodeName: "DIV", tagName: "DIV", ownerDocument: page, addEventListener() {}, removeEventListener() {} });
  await act(async () => root.render(createElement(Box)));
  const box = {
    app,
    heard,
    now: () => now,
    clock: () => listenedFor(now, Date.now()),
    wait: (ms) => t.mock.timers.tick(ms),
    press: (name, ...rest) => act(async () => void now[name](...rest)),
    /** The app answers the oldest start it has not answered yet. */
    started: () => act(async () => starts.shift().given()),
    refused: () => act(async () => starts.shift().refused("no helper")),
    say: (session, event) => act(async () => hearer?.({ session, ...event })),
    leave: () => act(async () => root.unmount()),
    listens: () => hearer !== null,
  };
  /** Presses `name`, and has the microphone on. */
  box.listen = async (name) => {
    await box.press(name);
    await box.started();
    await box.say(sessions, { type: "listening", locale: "en-US" });
  };
  t.after(() => box.leave());
  return box;
}

const done = (text, reason = "stop") => ({ type: "done", text, reason });

test("Pause waits for the last words and keeps the clock, and Continue counts on", async (t) => {
  const box = await openBox(t);
  await box.listen("start");
  box.wait(7000);
  await box.press("pause");
  assert.equal(box.now().phase, "finishing");
  assert.deepEqual(box.app, ["start", "stop"]);
  assert.deepEqual(box.heard, []);
  // Working the last words out is not listening.
  box.wait(2000);
  await box.say(1, done("check the clip"));
  assert.equal(box.now().phase, "paused");
  assert.equal(box.now().active, true);
  assert.deepEqual(box.heard, [["check the clip", "pause"]]);
  box.wait(60_000);
  assert.equal(box.clock(), 7000);

  await box.listen("resume");
  assert.equal(box.now().phase, "listening");
  assert.equal(box.clock(), 7000);
  box.wait(3000);
  assert.equal(box.clock(), 10_000);
  await box.press("stop");
  await box.say(2, done("and the plus"));
  assert.equal(box.now().phase, "off");
  assert.deepEqual(box.app, ["start", "stop", "start", "stop"]);
  // The second words come by themselves: the first are in the box, and may have been changed there.
  assert.deepEqual(box.heard, [["check the clip", "pause"], ["and the plus", "stop"]]);
});

test("Stop while a pause waits for its words makes it a stop, and the app is told once", async (t) => {
  const box = await openBox(t);
  await box.listen("start");
  await box.press("pause");
  await box.press("stop");
  // Too late to pause: it goes out as soon as the words are in.
  await box.press("pause");
  assert.deepEqual(box.app, ["start", "stop"]);
  await box.say(1, done("send this"));
  assert.equal(box.now().phase, "off");
  assert.deepEqual(box.heard, [["send this", "stop"]]);
});

test("Cancel drops the words, also ones that come after it", async (t) => {
  const box = await openBox(t);
  await box.listen("start");
  await box.press("pause");
  await box.press("cancel");
  assert.equal(box.now().phase, "off");
  await box.say(1, done("too late"));
  assert.deepEqual(box.heard, []);
  assert.deepEqual(box.app, ["start", "stop", "cancel"]);
});

test("while paused the app has nothing to stop or cancel", async (t) => {
  for (const name of ["cancel", "stop", "endPause"]) {
    const box = await openBox(t);
    await box.listen("start");
    await box.press("pause");
    await box.say(1, done("words"));
    await box.press(name);
    assert.equal(box.now().phase, "off", name);
    assert.deepEqual(box.app, ["start", "stop"], name);
    assert.deepEqual(box.heard, [["words", "pause"]], name);
    await box.leave();
    t.mock.timers.reset();
  }
});

test("endPause leaves a take that listens alone, with the pause it came from", async (t) => {
  const box = await openBox(t);
  await box.listen("start");
  await box.press("pause");
  await box.say(1, done("words"));
  await box.listen("resume");
  await box.press("endPause");
  assert.equal(box.now().phase, "listening");
  await box.say(2, { type: "error", code: "network", message: "No answer." });
  assert.equal(box.now().phase, "paused");
});

test("called off before the microphone is on, it does not come on behind the box", async (t) => {
  for (const name of ["pause", "stop", "cancel"]) {
    const box = await openBox(t);
    await box.press("start");
    await box.press(name);
    assert.equal(box.now().phase, "off", name);
    // It could not be named until now.
    assert.deepEqual(box.app, ["start"], name);
    await box.started();
    assert.deepEqual(box.app, ["start", "cancel"], name);
    await box.say(1, { type: "listening", locale: "en-US" });
    assert.equal(box.now().phase, "off", name);
    // Stopped, the box is told that there was nothing: what was typed may be waiting to go.
    assert.deepEqual(box.heard, name === "stop" ? [["", "stop"]] : [], name);
    await box.leave();
    t.mock.timers.reset();
  }
});

test("called off and started again at once, only the second start counts", async (t) => {
  const box = await openBox(t);
  await box.press("start");
  await box.press("cancel");
  await box.press("start");
  await box.started();
  // The app dropped the first session as the second began: a cancel now would hit the second.
  assert.deepEqual(box.app, ["start", "start"]);
  await box.started();
  await box.say(1, { type: "cancelled" });
  await box.say(2, { type: "listening", locale: "en-US" });
  assert.equal(box.now().phase, "listening");
});

test("Continue that comes to nothing goes back to the pause", async (t) => {
  const box = await openBox(t);
  await box.listen("start");
  box.wait(4000);
  await box.press("pause");
  await box.say(1, done("kept"));

  // Paused again before the microphone was on.
  await box.press("resume");
  await box.press("pause");
  assert.equal(box.now().phase, "paused");
  await box.started();

  // The app could not start.
  await box.press("resume");
  await box.refused();
  assert.equal(box.now().phase, "paused");

  // It failed while listening.
  await box.listen("resume");
  await box.say(3, { type: "error", code: "network", message: "No answer." });
  assert.equal(box.now().phase, "paused");
  assert.equal(box.clock(), 4000);
  assert.deepEqual(box.heard, [["kept", "pause"], ["start"], ["network"]]);
});

test("a first take that fails is over", async (t) => {
  const box = await openBox(t);
  await box.listen("start");
  await box.press("pause");
  await box.say(1, { type: "error", code: "network", message: "No answer." });
  assert.equal(box.now().phase, "off");
  assert.deepEqual(box.heard, [["network"]]);

  // Started anew over a pause, it is a first take again.
  await box.listen("start");
  box.wait(4000);
  await box.press("pause");
  await box.say(2, done("words"));
  await box.listen("start");
  assert.equal(box.clock(), 0);
  await box.say(3, { type: "error", code: "network", message: "No answer." });
  assert.equal(box.now().phase, "off");
});

test("a language switch keeps the words and the clock, also when it is paused or fails", async (t) => {
  for (const [name, end, told] of [
    ["pause", null, [["检查一下", "pause"]]],
    [null, { type: "error", code: "locale", message: "No such language." }, [["检查一下", "error"], ["locale"]]],
    [null, done("the clip"), [["检查一下 the clip", "stop"]]],
  ]) {
    const box = await openBox(t);
    await box.listen("start");
    box.wait(2000);
    await box.say(1, { type: "text", final: "检查", volatile: "一下" });
    await box.press("relisten", "en-US");
    assert.equal(box.now().final, "检查一下");
    assert.equal(box.clock(), 2000);
    if (name) await box.press(name);
    else {
      await box.started();
      await box.say(2, end);
    }
    assert.deepEqual(box.heard, told);
    await box.leave();
    t.mock.timers.reset();
  }
});

test("a box that goes away keeps its words and leaves no microphone on", async (t) => {
  const open = async () => {
    t.mock.timers.reset();
    const box = await openBox(t);
    await box.listen("start");
    return box;
  };

  // Paused, they are in the box already.
  let box = await open();
  await box.press("pause");
  await box.say(1, done("in the box"));
  await box.leave();
  assert.deepEqual(box.app, ["start", "stop"]);
  assert.equal(box.listens(), false);

  // The pause was still waiting for them.
  box = await open();
  await box.press("pause");
  await box.leave();
  await box.say(1, done("on the way"));
  assert.deepEqual(box.app, ["start", "stop"]);
  assert.deepEqual(box.heard, [["on the way", "pause", "left"]]);
  assert.equal(box.listens(), false);

  // Between two languages.
  box = await open();
  await box.say(1, { type: "text", final: "before the switch", volatile: "" });
  await box.press("relisten", "zh-CN");
  await box.leave();
  assert.deepEqual(box.heard, [["before the switch", "stop", "left"]]);
  await box.started();
  assert.deepEqual(box.app, ["start", "start", "cancel"]);
});
