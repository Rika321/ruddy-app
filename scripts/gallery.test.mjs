import assert from "node:assert/strict";
import { test } from "node:test";
import { commentsMessage, momentOf, peaks, resample, shelfOf, sideFor, splitMedia } from "../src/lib/gallery.ts";

const file = (path, binary = false) => ({ path, binary });

test("a file's shelf follows its ending; writing only when it is text", () => {
  assert.equal(shelfOf(file("art/duck.png", true)), "picture");
  assert.equal(shelfOf(file("icons/logo.svg")), "picture");
  assert.equal(shelfOf(file("music/theme.OGG", true)), "sound");
  assert.equal(shelfOf(file("trailer/teaser.mov", true)), "video");
  assert.equal(shelfOf(file("docs/story.md")), "writing");
  assert.equal(shelfOf(file("scripts/ep1.fountain")), "writing");
  assert.equal(shelfOf(file("subs/en.srt")), "writing");
  assert.equal(shelfOf(file("notes.txt", true)), null);
  assert.equal(shelfOf(file("src/player.ts")), null);
  assert.equal(shelfOf(file("levels/level-1.tmj")), null);
});

test("media comes in shelf order and keeps the review's order within a shelf", () => {
  const files = [
    file("src/a.ts"),
    file("docs/story.md"),
    file("sounds/b.wav", true),
    file("art/z.png", true),
    file("art/a.png", true),
    file("trailer/t.mp4", true),
  ];
  const { media, code } = splitMedia(files);
  assert.deepEqual(
    media.map((f) => f.path),
    ["art/z.png", "art/a.png", "sounds/b.wav", "trailer/t.mp4", "docs/story.md"],
  );
  assert.deepEqual(code.map((f) => f.path), ["src/a.ts"]);
});

test("a turn of code and a README stays code: writing alone is not media", () => {
  const files = [file("src/a.ts"), file("README.md"), file("CHANGELOG.md")];
  const { media, code } = splitMedia(files);
  assert.equal(media.length, 0);
  assert.equal(code, files);
});

test("Review opens on the side with more files, media when they tie", () => {
  assert.equal(sideFor(8, 5), "media");
  assert.equal(sideFor(2, 9), "code");
  assert.equal(sideFor(3, 3), "media");
  assert.equal(sideFor(0, 4), "code");
  assert.equal(sideFor(4, 0), "media");
});

test("peaks are the loudest sample of each stretch, across channels", () => {
  const left = Float32Array.from([0, 0.5, -0.9, 0.1, 0, 0.2, 0, 0]);
  const right = Float32Array.from([0, 0, 0, 0, 0, 0, 0, 0.7]);
  assert.deepEqual(
    peaks([left, right], 4).map((v) => Math.round(v * 10) / 10),
    [0.5, 0.9, 0.2, 0.7],
  );
  assert.deepEqual(peaks([new Float32Array(0)], 4), []);
  // More bars than samples still gives one value per bar.
  assert.equal(peaks([Float32Array.from([0.3, 0.6])], 5).length, 5);
});

test("resampling keeps the loudest of what each bar covers", () => {
  assert.deepEqual(resample([0.1, 0.8, 0.2, 0.4, 0.9, 0.3], 3), [0.8, 0.4, 0.9]);
  assert.deepEqual(resample([0.5, 0.2], 4), [0.5, 0.5, 0.2, 0.2]);
  assert.deepEqual(resample([], 4), []);
});

test("moments read as tenths of a second in short sounds, as a clock in long ones", () => {
  assert.equal(momentOf(1.06, 1.9), "1.1 s");
  assert.equal(momentOf(0, 0.3), "0.0 s");
  assert.equal(momentOf(41.2, 180), "0:41");
  assert.equal(momentOf(3725, 4000), "1:02:05");
});

test("the message says where each comment is: a line, a spot or a moment", () => {
  const text = commentsMessage([
    { path: "docs/story.md", line: 5, removed: false, quote: "Ruddy wakes at sunset.", text: " Say which frogs " },
    { path: "src/a.ts", line: 3, removed: true, quote: "old()", text: "Keep this" },
    {
      path: "art/pond.png",
      line: 0,
      removed: false,
      quote: "",
      text: "Lower the sun",
      spot: { kind: "point", x: 409.4, y: 71.6, width: 512, height: 288, before: false },
    },
    {
      path: "music/theme.ogg",
      line: 0,
      removed: false,
      quote: "",
      text: "Too high",
      spot: { kind: "time", at: 1.06, length: 1.3, before: true },
    },
  ]);
  assert.equal(
    text,
    [
      "Comments on the changes in Review:",
      "",
      "docs/story.md, line 5",
      "> Ruddy wakes at sunset.",
      "Say which frogs",
      "",
      "src/a.ts, line 3 before the change",
      "> old()",
      "Keep this",
      "",
      "art/pond.png, at x 409, y 72 of 512×288 px",
      "Lower the sun",
      "",
      "music/theme.ogg, before the change, at 1.1 s",
      "Too high",
    ].join("\n"),
  );
});
