import assert from "node:assert/strict";
import { test } from "node:test";
import {
  SHELF_PAGE,
  areaBetween,
  cardAt,
  commentsMessage,
  dayOf,
  filesSince,
  hasWords,
  markParts,
  momentOf,
  peaks,
  resample,
  shelfOf,
  shelvesOf,
  sideFor,
  sortMedia,
  spanCounts,
  spanShown,
  splitMedia,
  spotKey,
  whenWords,
  wordsOf,
} from "../src/lib/gallery.ts";
import { buildRows, lineKey, normalize } from "../src/lib/diff.ts";
import {
  ZOOM_MAX,
  boxZoom,
  camCentre,
  camPart,
  camToImage,
  centreCam,
  clampCam,
  clampCentre,
  closerThanFit,
  detailLayout,
  easeCam,
  easeShare,
  finderOf,
  fitScale,
  flyAnchor,
  inView,
  keepUnder,
  nudgeZoom,
  offsetFor,
  parsePercent,
  resizeFinder,
  scaleAt,
  sliderAt,
  stepZoom,
  wheelFactor,
  wheelKind,
  zoomAround,
  zoomTo,
} from "../src/lib/zoom.ts";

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

test("an area says where it starts and ends, and the picture's size; points and areas go together", () => {
  const spot = (kind, more) => ({ path: "art/storyboard.png", line: 0, removed: false, quote: "", ...more, spot: { kind, width: 1600, height: 900, before: false, ...more.spot } });
  const text = commentsMessage([
    spot("area", { text: "Make the sky warmer", spot: { x: 120.4, y: 40, w: 300.2, h: 99.6 } }),
    spot("point", { text: "A frog here", spot: { x: 800, y: 450 } }),
    spot("area", { text: " Bigger title ", spot: { x: 0, y: 700, w: 1600, h: 200, before: true } }),
  ]);
  assert.equal(
    text,
    [
      "Comments on the changes in Review:",
      "",
      "art/storyboard.png, area x 120, y 40 to x 421, y 140 of 1600×900 px",
      "Make the sky warmer",
      "",
      "art/storyboard.png, at x 800, y 450 of 1600×900 px",
      "A frog here",
      "",
      "art/storyboard.png, before the change, area x 0, y 700 to x 1600, y 900 of 1600×900 px",
      "Bigger title",
    ].join("\n"),
  );
});

test("an area dragged any way round is the same box, in whole pixels, kept on the picture", () => {
  const size = { w: 640, h: 480 };
  assert.deepEqual(areaBetween({ x: 10.4, y: 20.6 }, { x: 110.2, y: 70.5 }, size), { x: 10, y: 21, w: 100, h: 50 });
  assert.deepEqual(areaBetween({ x: 110.2, y: 70.5 }, { x: 10.4, y: 20.6 }, size), { x: 10, y: 21, w: 100, h: 50 });
  assert.deepEqual(areaBetween({ x: -40, y: 400 }, { x: 50, y: 900 }, size), { x: 0, y: 400, w: 50, h: 80 });
  assert.deepEqual(areaBetween({ x: 700, y: -5 }, { x: 800, y: -1 }, size), { x: 640, y: 0, w: 0, h: 0 });
});

test("a spot's key tells points, areas and moments apart", () => {
  assert.equal(spotKey({ kind: "point", x: 3, y: 4, width: 9, height: 9, before: false }), "p3,4");
  assert.equal(spotKey({ kind: "area", x: 3, y: 4, w: 5, h: 6, width: 9, height: 9, before: false }), "a3,4,5,6");
  assert.equal(spotKey({ kind: "time", at: 1.234, length: 9, before: false }), "t1.23");
});

test("a comment card hangs under its mark, above it near the floor, and stays inside the stage", () => {
  const room = { w: 800, h: 600 };
  const card = { w: 300, h: 120 };
  // Room below: under the mark, from its left edge.
  assert.deepEqual(cardAt({ left: 100, above: 80, below: 200 }, card, room, 520), { x: 100, y: 210 });
  // Not enough room down to the floor: above.
  assert.deepEqual(cardAt({ left: 100, above: 300, below: 450 }, card, room, 520), { x: 100, y: 170 });
  // No room either way: as low as the stage allows.
  assert.deepEqual(cardAt({ left: 100, above: 60, below: 560 }, card, room, 520), { x: 100, y: 472 });
  // Near the right edge, it moves in; off the left, it starts 8 px in.
  assert.deepEqual(cardAt({ left: 700, above: 80, below: 200 }, card, room, 520), { x: 492, y: 210 });
  assert.deepEqual(cardAt({ left: -50, above: 80, below: 200 }, card, room, 520), { x: 8, y: 210 });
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

const near = (a, b, eps = 1e-6) => assert.ok(Math.abs(a - b) <= eps, `${a} is not close to ${b}`);

test("the zoom slider goes by ratio: halfway between 50% and 200% is 100%, and back", () => {
  near(sliderAt(1, 0.5, 2), 0.5);
  near(sliderAt(0.5, 0.5, 2), 0);
  near(sliderAt(2, 0.5, 2), 1);
  assert.equal(sliderAt(0.1, 0.5, 2), 0);
  assert.equal(sliderAt(9, 0.5, 2), 1);
  near(scaleAt(0.5, 0.5, 2), 1);
  for (const s of [0.37, 1, 4.2, 31]) near(scaleAt(sliderAt(s, 0.37, 32), 0.37, 32), s, 1e-9);
  // A range with no length, or a bad floor, does not divide by nothing.
  assert.equal(sliderAt(1, 1, 1), 0);
  assert.equal(scaleAt(0.7, 1, 1), 1);
});

test("a short tap of − or + nudges by 15% and stays within bounds", () => {
  near(nudgeZoom(1, 1, 0.2, 10), 1.15);
  near(nudgeZoom(1.15, -1, 0.2, 10), 1);
  assert.equal(nudgeZoom(9.5, 1, 0.2, 10), 10);
  assert.equal(nudgeZoom(0.21, -1, 0.2, 10), 0.2);
  near(nudgeZoom(2, 1, 0.2, 10, 0.25), 2.5);
});

test("a wheel turn away zooms in, toward zooms out, a pinch faster, and a huge turn is held back", () => {
  assert.ok(wheelFactor(-100) > 1);
  assert.ok(wheelFactor(100) < 1);
  near(wheelFactor(100) * wheelFactor(-100), 1);
  assert.ok(wheelFactor(-10, 0, true) > wheelFactor(-10));
  // Lines and pages are made pixels: 3 lines are 48 px.
  near(wheelFactor(3, 1), wheelFactor(48));
  near(wheelFactor(-5000), wheelFactor(-120));
});

test("a wheel event is told apart: pinch, trackpad move or mouse wheel", () => {
  const e = (o) => ({ deltaX: 0, deltaY: 0, deltaMode: 0, ctrlKey: false, metaKey: false, ...o });
  assert.equal(wheelKind(e({ deltaY: 4, ctrlKey: true })), "pinch");
  assert.equal(wheelKind(e({ deltaY: 100, metaKey: true })), "pinch");
  assert.equal(wheelKind(e({ deltaY: 3, deltaMode: 1 })), "zoom");
  assert.equal(wheelKind(e({ deltaX: 2.5, deltaY: 1 })), "pan");
  // WebKit: a trackpad's wheelDeltaY is −3 × deltaY; a mouse notch is 120.
  assert.equal(wheelKind(e({ deltaY: 40, wheelDeltaY: -120 })), "pan");
  assert.equal(wheelKind(e({ deltaY: 4.000244140625, wheelDeltaY: -120 })), "zoom");
  assert.equal(wheelKind(e({ deltaY: 100 })), "zoom");
  assert.equal(wheelKind(e({ deltaY: 2.5 })), "pan");
});

test("fit leaves room around a picture and grows small ones by whole steps", () => {
  assert.equal(fitScale({ w: 432, h: 332 }, { w: 800, h: 600 }, 16), 0.5);
  assert.equal(fitScale({ w: 432, h: 332 }, { w: 64, h: 32 }, 16), 6);
  assert.equal(fitScale({ w: 0, h: 300 }, { w: 64, h: 32 }), 1);
  assert.equal(fitScale({ w: 300, h: 300 }, { w: 0, h: 0 }), 1);
});

const IMG = { w: 1000, h: 500 };
const VIEW = { w: 400, h: 300 };

test("a view keeps a big picture covering it and a small one in the middle", () => {
  assert.deepEqual(clampCam({ s: 1, x: 50, y: 20 }, IMG, VIEW), { s: 1, x: 0, y: 0 });
  assert.deepEqual(clampCam({ s: 1, x: -900, y: -400 }, IMG, VIEW), { s: 1, x: -600, y: -200 });
  assert.deepEqual(clampCam({ s: 0.2, x: -50, y: 99 }, IMG, VIEW), { s: 0.2, x: 100, y: 100 });
});

test("zooming around a point keeps it under the pointer", () => {
  const cam = { s: 1, x: -300, y: -100 };
  const p = { x: 120, y: 80 };
  const before = camToImage(cam, p);
  const next = zoomAround(cam, 2, p, IMG, VIEW);
  assert.equal(next.s, 2);
  const after = camToImage(next, p);
  near(after.x, before.x);
  near(after.y, before.y);
  // Out to where the picture fits, it sits in the middle instead.
  assert.deepEqual(zoomAround(cam, 0.3, p, IMG, VIEW), { s: 0.3, x: 50, y: 75 });
});

test("centring puts the point in the middle, and the middle reads back", () => {
  const cam = centreCam(600, 250, 2, IMG, VIEW);
  assert.deepEqual(cam, { s: 2, x: -1000, y: -350 });
  assert.deepEqual(camCentre(cam, VIEW), { x: 600, y: 250 });
  // Near an edge, the view stops at it.
  assert.deepEqual(centreCam(0, 0, 2, IMG, VIEW), { s: 2, x: 0, y: 0 });
});

test("a dragged box zooms so the box fills the view, aimed at its middle", () => {
  const cam = { s: 0.4, x: 0, y: 50 };
  const z = boxZoom(cam, { x: 100, y: 100 }, { x: 200, y: 175 }, VIEW, 0.4, 32, 1);
  // 100 × 75 view pixels into a 400 × 300 view: four times closer.
  near(z.s, 1.6);
  near(z.cx, 375);
  near(z.cy, 218.75);
  // Dragged the other way, the same box.
  assert.deepEqual(boxZoom(cam, { x: 200, y: 175 }, { x: 100, y: 100 }, VIEW, 0.4, 32, 1), z);
  // A click is not a box; a tiny box stops at the closest zoom, one as big as the view stays put.
  assert.equal(boxZoom(cam, { x: 10, y: 10 }, { x: 13, y: 12 }, VIEW, 0.4, 32), null);
  assert.equal(boxZoom(cam, { x: 10, y: 10 }, { x: 18, y: 14 }, VIEW, 0.4, 2).s, 2);
  assert.equal(boxZoom(cam, { x: 10, y: 10 }, { x: 10, y: 300 }, VIEW, 0.4, 2).s, 0.4);
});

test("easing flies straight and lands exactly on its target", () => {
  const from = { s: 0.4, x: 0, y: 50 };
  const to = centreCam(375, 218.75, 1.6, IMG, VIEW);
  const anchor = flyAnchor(from, to);
  // The fixed point is in the same place on the picture in both views.
  near(camToImage(from, anchor).x, camToImage(to, anchor).x, 1e-6);
  near(camToImage(from, anchor).y, camToImage(to, anchor).y, 1e-6);
  let cam = from;
  let frames = 0;
  let done = false;
  while (!done && frames < 400) {
    ({ cam, done } = easeCam(cam, to, easeShare(1 / 60), anchor));
    frames += 1;
  }
  assert.ok(done && frames < 120, `took ${frames} frames`);
  assert.deepEqual(cam, to);
  // A plain move eases without an anchor, and a move to where it is is already done.
  assert.equal(flyAnchor(from, { ...from, x: 30 }), null);
  assert.equal(easeCam(to, to, 0.2, null).done, true);
  near(easeShare(0), 0);
  near(easeShare(1), 1, 1e-5);
});

test("the part in view for the little map, null when all of it shows", () => {
  assert.equal(camPart({ s: 0.3, x: 50, y: 75 }, IMG, VIEW), null);
  const part = camPart({ s: 1, x: -300, y: -100 }, IMG, VIEW);
  for (const [k, v] of Object.entries({ x: 0.3, y: 0.2, w: 0.4, h: 0.6 })) near(part[k], v, 1e-9);
});

test("the viewfinder is what the detail shows, kept to the picture", () => {
  assert.deepEqual(finderOf({ s: 2, x: -400, y: -100 }, IMG, VIEW), { x: 200, y: 50, w: 200, h: 150 });
  // A picture smaller than the detail: all of it.
  assert.deepEqual(finderOf({ s: 0.2, x: 100, y: 100 }, IMG, VIEW), { x: 0, y: 0, w: 1000, h: 500 });
});

test("a viewfinder corner resizes around the opposite corner, in the detail's shape", () => {
  // From the top left corner (100, 100) dragged to (300, 180): 200 wide wins over 80 × 4/3.
  const z = resizeFinder({ x: 100, y: 100 }, { x: 300, y: 180 }, IMG, VIEW, 1, 10);
  near(z.s, 2);
  near(z.cx, 200);
  near(z.cy, 175);
  // Dragged up and to the left of it, the finder grows that way.
  const back = resizeFinder({ x: 500, y: 400 }, { x: 300, y: 380 }, IMG, VIEW, 1, 10);
  near(back.cx, 400);
  near(back.cy, 325);
  // Never closer than the most the detail allows, nor further than 100%.
  assert.equal(resizeFinder({ x: 10, y: 10 }, { x: 11, y: 11 }, IMG, VIEW, 1, 10).s, 10);
  assert.equal(resizeFinder({ x: 0, y: 0 }, { x: 1000, y: 500 }, IMG, VIEW, 1, 10).s, 1);
});

test("the overview goes beside the detail when wide, above it when narrow", () => {
  assert.equal(detailLayout({ w: 1200, h: 600 }, { w: 1600, h: 900 }), "side");
  assert.equal(detailLayout({ w: 420, h: 900 }, { w: 1600, h: 900 }), "stack");
  assert.equal(detailLayout({ w: 800, h: 600 }, { w: 0, h: 0 }), "side");
});

test("a typed zoom reads as a percent, or as times with x", () => {
  assert.equal(parsePercent("250"), 2.5);
  assert.equal(parsePercent(" 250 % "), 2.5);
  assert.equal(parsePercent("12.5%"), 0.125);
  assert.equal(parsePercent("3x"), 3);
  assert.equal(parsePercent("3×"), 3);
  assert.equal(parsePercent(""), null);
  assert.equal(parsePercent("0"), null);
  assert.equal(parsePercent("-50"), null);
  assert.equal(parsePercent("big"), null);
});

import { countBefore, nthIndex, rowOfQuote, splitBlocks, squeeze } from "../src/lib/docBlocks.ts";

test("writing splits into blocks at blank lines, fences whole", () => {
  const rows = ["# Title", "", "One line", "two line", "", "```", "a", "", "b", "```", "", "", "- x", "- y"].map((text) => ({ text }));
  const blocks = splitBlocks(rows).map((b) => b.map((r) => r.text).join("|"));
  assert.deepEqual(blocks, ["# Title|", "One line|two line|", "```|a||b|```|", "|- x|- y"]);
  assert.deepEqual(splitBlocks([{ text: "" }, { text: "" }]).length, 1);
  assert.deepEqual(splitBlocks([{ text: "a" }, { text: "" }, { text: "" }]).map((b) => b.length), [3]);
});

test("picked words are found again by their letters and which repeat they are", () => {
  const page = squeeze("the duck and the pond and the duck");
  const needle = squeeze("the duck");
  assert.equal(nthIndex(page, needle, 0), 0);
  assert.equal(nthIndex(page, needle, 1), page.lastIndexOf(needle));
  assert.equal(nthIndex(page, needle, 2), -1);
  assert.equal(countBefore(page, needle, page.lastIndexOf(needle)), 1);
  assert.equal(countBefore(page, needle, 0), 0);
});

test("the line picked words start on, through Markdown marks", () => {
  const rows = [{ text: "Pip is the **youngest** of five." }, { text: "She [hums](x) when she is nervous." }];
  assert.equal(rowOfQuote(rows, "hums when she is").text, rows[1].text);
  assert.equal(rowOfQuote(rows, "youngest of five").text, rows[0].text);
  assert.equal(rowOfQuote(rows, "nothing here at all").text, rows[0].text);
});

// A folder without git: its media by when each file changed.
const NOW = new Date(2026, 11, 18, 3, 21).getTime();
const at = (day, hour, minute = 0) => new Date(2026, 11, day, hour, minute).getTime();
const dated = (path, modified, binary = true) => ({ path, binary, modified });
const FOLDER = [
  dated("shots/j06b.png", at(18, 3, 8)),
  dated("cuts/j06.mp4", at(18, 3, 20)),
  dated("sound/rain.wav", at(18, 1, 5)),
  dated("script/s6.fountain", at(18, 0, 30), false),
  dated("shots/j04a.png", at(16, 22)),
  dated("shots/j03a.png", at(12, 9)),
  dated("shots/j01.png", at(1, 9)),
  dated("make.py", at(18, 3, 15), false),
  dated("notes.txt", at(18, 3, 16)),
];

test("a folder's spans count only what goes on a shelf; This turn only with a turn", () => {
  const turnAt = at(18, 3, 0);
  assert.deepEqual(spanCounts(FOLDER, NOW, turnAt), { turn: 2, today: 4, week: 6, all: 7 });
  assert.deepEqual(spanCounts(FOLDER, NOW, null), { today: 4, week: 6, all: 7 });
  assert.deepEqual(spanCounts([], NOW, null), { today: 0, week: 0, all: 0 });
});

test("a span's files come the newest first", () => {
  const paths = (files) => files.map((f) => f.path);
  assert.deepEqual(paths(filesSince(FOLDER, "turn", NOW, at(18, 3, 0))), ["cuts/j06.mp4", "shots/j06b.png"]);
  assert.deepEqual(paths(filesSince(FOLDER, "today", NOW, null)), ["cuts/j06.mp4", "shots/j06b.png", "sound/rain.wav", "script/s6.fountain"]);
  assert.deepEqual(paths(filesSince(FOLDER, "week", NOW, null)).slice(4), ["shots/j04a.png", "shots/j03a.png"]);
  assert.equal(filesSince(FOLDER, "all", NOW, null).at(-1).path, "shots/j01.png");
  assert.deepEqual(filesSince(FOLDER, "turn", NOW, null), []);
});

test("with nothing today, Review opens on the latest day that has files, named by its date", () => {
  assert.equal(dayOf(FOLDER, NOW).name, "Today");
  const older = FOLDER.filter((f) => f.modified < at(18, 0));
  const day = dayOf(older, NOW);
  assert.equal(day.name, "Dec 16");
  assert.deepEqual([day.from, day.to], [at(16, 0), at(17, 0)]);
  assert.deepEqual(filesSince(older, "today", NOW, null).map((f) => f.path), ["shots/j04a.png"]);
  assert.equal(spanCounts(older, NOW, null).today, 1);
  // Code changed today does not make it today's.
  assert.equal(dayOf([...older, dated("make.py", at(18, 3), false)], NOW).name, "Dec 16");
  assert.equal(dayOf([], NOW).name, "Today");
});

test("the span shown is the one picked, or Today when This turn has no turn", () => {
  assert.equal(spanShown(undefined, null), "today");
  assert.equal(spanShown("turn", null), "today");
  assert.equal(spanShown("turn", 5), "turn");
  assert.equal(spanShown("all", null), "all");
});

test("a tile says when its file changed: the time today, a short date before", () => {
  assert.equal(whenWords(at(18, 3, 8), NOW), "03:08");
  assert.equal(whenWords(at(18, 0, 0), NOW), "00:00");
  assert.equal(whenWords(at(17, 23, 59), NOW), "Dec 17");
  assert.equal(whenWords(at(6, 12), NOW), "Dec 6");
  assert.equal(whenWords(new Date(2025, 11, 6).getTime(), NOW), "Dec 6, 2025");
  assert.equal(whenWords(undefined, NOW), "");
  assert.equal(whenWords(0, NOW), "");
});

test("New first goes by when files changed where that is known", () => {
  const files = [dated("a/x.png", 10), dated("b/y.png", 30), dated("c/z.png", 20)];
  assert.deepEqual(sortMedia(files, "new").map((f) => f.path), ["b/y.png", "c/z.png", "a/x.png"]);
  assert.deepEqual(sortMedia(files, "folder").map((f) => f.path), ["a/x.png", "b/y.png", "c/z.png"]);
  assert.ok(SHELF_PAGE >= 100);
});

// Writing from a folder without git comes with its first lines only; the viewer reads the rest.
const headOf = (total, head, more = {}) =>
  normalize({
    path: "script/shooting.md",
    status: "added",
    binary: false,
    added: total,
    removed: 0,
    note: null,
    truncated: false,
    linesNow: total,
    lines: Array.from({ length: head }, (_, i) => ({ kind: "add", old: null, new: i + 1, text: `line ${i + 1}` })),
    ...more,
  });

test("a folder's writing ends on the lines still to read, which come in numbered as in the file", () => {
  const file = headOf(258, 40, { modified: NOW });
  const rows = buildRows(file, new Map());
  assert.equal(rows.length, 41);
  assert.deepEqual(rows.at(-1), { type: "gap", from: 41, to: 258, shift: 40, known: true });

  // The first part read: lines 41 to 240, then what is still missing.
  const read = new Map(Array.from({ length: 200 }, (_, i) => [41 + i, `line ${41 + i}`]));
  const more = buildRows(file, read);
  const line = more.find((row) => row.type === "line" && row.new === 120);
  assert.equal(line.text, "line 120");
  // A comment on it is kept on line 120, and goes to the agent as that line.
  assert.equal(lineKey(line), "n120");
  assert.match(commentsMessage([{ path: file.path, line: line.new, removed: false, quote: line.text, text: "Shorter" }]), /shooting\.md, line 120\n> line 120/);
  assert.deepEqual(more.at(-1), { type: "gap", from: 241, to: 258, shift: 40, known: true });

  const all = new Map(Array.from({ length: 218 }, (_, i) => [41 + i, `line ${41 + i}`]));
  const whole = buildRows(file, all);
  assert.equal(whole.filter((row) => row.type === "gap").length, 0);
  assert.equal(whole.at(-1).new, 258);
});

test("a new file in a repository is shown whole as it came, with nothing more to read", () => {
  const rows = buildRows(headOf(258, 40), new Map());
  assert.equal(rows.filter((row) => row.type === "gap").length, 0);
  assert.equal(buildRows(headOf(40, 40, { modified: NOW }), new Map()).filter((row) => row.type === "gap").length, 0);
});
