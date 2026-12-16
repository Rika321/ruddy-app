import assert from "node:assert/strict";
import { test } from "node:test";
import { commentsMessage, hasWords, markParts, momentOf, peaks, resample, shelfOf, shelvesOf, sideFor, sortMedia, splitMedia, wordsOf } from "../src/lib/gallery.ts";
import { ZOOM_MAX, clampCentre, closerThanFit, inView, keepUnder, offsetFor, stepZoom, zoomTo } from "../src/lib/zoom.ts";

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

test("sorting a shelf by name counts numbers up and keeps ties in Review's order", () => {
  const files = [
    { path: "art/shots/shot-10.png", status: "added" },
    { path: "art/b/Shot-2.png", status: "modified" },
    { path: "art/a/shot-2.png", status: "deleted" },
    { path: "art/duck.png", status: "modified" },
  ];
  assert.deepEqual(
    sortMedia(files, "name").map((f) => f.path),
    ["art/duck.png", "art/b/Shot-2.png", "art/a/shot-2.png", "art/shots/shot-10.png"],
  );
  assert.deepEqual(
    sortMedia(files, "new").map((f) => f.path),
    ["art/shots/shot-10.png", "art/b/Shot-2.png", "art/duck.png", "art/a/shot-2.png"],
  );
  assert.equal(sortMedia(files, "folder"), files);
});

test("a search finds every word anywhere in the path and marks them in the name", () => {
  assert.deepEqual(wordsOf("  Duck  RUN "), ["duck", "run"]);
  assert.equal(hasWords("art/ducks/duck-run.png", wordsOf("duck run")), true);
  assert.equal(hasWords("art/ducks/duck-run.png", wordsOf("ducks png")), true);
  assert.equal(hasWords("art/ducks/duck-run.png", wordsOf("frog")), false);
  assert.equal(hasWords("anything.wav", []), true);
  assert.deepEqual(markParts("Duck-run-duck.png", wordsOf("duck")), [
    { text: "Duck", hit: true },
    { text: "-run-", hit: false },
    { text: "duck", hit: true },
    { text: ".png", hit: false },
  ]);
  assert.deepEqual(markParts("pond.png", wordsOf("on nd")), [
    { text: "p", hit: false },
    { text: "ond", hit: true },
    { text: ".png", hit: false },
  ]);
  assert.deepEqual(markParts("pond.png", []), [{ text: "pond.png", hit: false }]);
});

test("zoom stops include the scale that fits and stay within bounds", () => {
  assert.equal(stepZoom(0.37, 1, 0.37), 0.5);
  assert.equal(stepZoom(0.5, -1, 0.37), "fit");
  assert.equal(stepZoom(0.37, -1, 0.37), "fit");
  // Every press goes far enough to see: from 0.63 the next is 1, not a step just past it.
  assert.equal(stepZoom(0.63, 1, 0.63), 1);
  assert.equal(stepZoom(0.87, 1, 0.87), 1);
  assert.equal(stepZoom(1, 1, 0.87), 1.5);
  assert.equal(stepZoom(12, 1, 12), 16);
  assert.equal(stepZoom(12, -1, 12), 8);
  assert.equal(stepZoom(1, -1, 12), 1);
  assert.equal(stepZoom(32, 1, 4), 32);
  assert.equal(zoomTo(0.05, 0.4), "fit");
  assert.equal(zoomTo(100, 0.4), ZOOM_MAX);
  assert.equal(closerThanFit(0.3), 1);
  assert.equal(closerThanFit(1), 2);
  assert.equal(closerThanFit(5), 12);
});

test("the view on a zoomed picture never shows past its edges", () => {
  assert.equal(clampCentre(0, 100, 400), 0.125);
  assert.equal(clampCentre(1, 100, 400), 0.875);
  assert.equal(clampCentre(0.3, 100, 80), 0.5);
  assert.equal(offsetFor(0, 100, 400), 0);
  assert.equal(offsetFor(1, 100, 400), -300);
  // The point under the pointer stays there: a quarter in, pointer 20 px into a 100 px view.
  const at = keepUnder(0.25, 20, 100, 400);
  assert.equal(offsetFor(at, 100, 400) + 0.25 * 400, 20);
  assert.equal(inView(0.5, 0.5, { w: 100, h: 100 }, { w: 80, h: 90 }), null);
  assert.deepEqual(inView(0, 0.5, { w: 100, h: 100 }, { w: 400, h: 100 }), { x: 0, y: 0, w: 0.25, h: 1 });
});

test("shelves show what a search found, in the order picked, and drop when nothing is", () => {
  const files = [
    { path: "art/frog.png", binary: true, status: "modified" },
    { path: "art/duck-10.png", binary: true, status: "modified" },
    { path: "art/duck-2.png", binary: true, status: "added" },
    { path: "sounds/quack.wav", binary: true, status: "added" },
  ];
  const shelves = shelvesOf(files, wordsOf("duck"), "name");
  assert.deepEqual(
    shelves.map((s) => [s.name, s.total, s.files.map((f) => f.path)]),
    [["Pictures", 3, ["art/duck-2.png", "art/duck-10.png"]]],
  );
  assert.deepEqual(
    shelvesOf(files, [], "new").map((s) => s.files.map((f) => f.path)),
    [["art/duck-2.png", "art/frog.png", "art/duck-10.png"], ["sounds/quack.wav"]],
  );
});
