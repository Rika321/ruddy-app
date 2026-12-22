import assert from "node:assert/strict";
import { afterEach, test } from "node:test";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { isNative, isPreview, justAsked, keyOf, nameOf, nativePages, onShowPage, sameTarget, showPage, sourceOf, targetOfLink, withPreview } from "../src/lib/pages.ts";
import { codeLines, documentText, previewKind, targetOfFile } from "../src/lib/preview.ts";

globalThis.window = {};
afterEach(clearMocks);

const artifact = { kind: "artifact", url: "https://claude.ai/artifact/MqK9dmVDk3i351Xpkdh4e5" };
const file = { kind: "file", path: "/project/preview.html" };
const rect = { x: 920, y: 108, width: 420, height: 760 };

test("artifact links with a return query and fragment still select the artifact view", () => {
  const url = artifact.url + "?ask=return#review";
  assert.deepEqual(targetOfLink(url), { kind: "artifact", url });
  assert.equal(targetOfLink(url.replace("claude.ai", "claude.ai.example.org")), null);
  assert.equal(targetOfLink("https://claude.ai/login"), null);
});

test("leaving Page while the native view is being created hides it after the open", async () => {
  const created = Promise.withResolvers();
  const calls = [];
  mockIPC(async (name) => {
    if (name === "pane_open") await created.promise;
    calls.push(name);
  });

  const open = nativePages.pageOpen(artifact, rect, false);
  await Promise.resolve();
  const show = nativePages.pageShow(true);
  const close = nativePages.pageClose();
  created.resolve();
  await Promise.all([open, show, close]);
  assert.deepEqual(calls, ["pane_open", "pane_show", "pane_close"]);
});

test("an open in another thread cannot be hidden by a late close", async () => {
  const hidden = Promise.withResolvers();
  const calls = [];
  mockIPC(async (name, args) => {
    if (name === "pane_close") await hidden.promise;
    calls.push(args.target ?? name);
  });

  const close = nativePages.pageClose();
  await Promise.resolve();
  const reopen = nativePages.pageOpen(file, rect, false);
  hidden.resolve();
  await Promise.all([close, reopen]);
  assert.deepEqual(calls, ["pane_close", file]);
});

test("a failed open does not prevent closing or reopening the pane", async () => {
  const calls = [];
  mockIPC((name, args) => {
    if (args.target?.kind === "file") throw new Error("File missing");
    calls.push(name);
  });

  const failed = assert.rejects(nativePages.pageOpen(file, rect, false), /File missing/);
  const close = nativePages.pageClose();
  const reopen = nativePages.pageOpen(artifact, rect, false);
  await Promise.all([failed, close, reopen]);
  assert.deepEqual(calls, ["pane_close", "pane_open"]);
});

const notes = { kind: "preview", path: "/project/docs/notes.md" };
const carried = { kind: "attachment", messageId: "m1", index: 2, name: "brief.pdf", type: "pdf" };

test("a file the tab draws itself is never a native page", () => {
  for (const target of [artifact, file, { kind: "address", url: "http://localhost:3000" }]) {
    assert.equal(isNative(target), true);
    assert.equal(isPreview(target), false);
  }
  for (const target of [notes, carried]) {
    assert.equal(isNative(target), false);
    assert.equal(isPreview(target), true);
  }
  assert.equal(isNative({ kind: "doc", title: "Plan", path: "/project/plan.md", text: "" }), false);
  assert.equal(isNative(null), false);
  assert.equal(isPreview(null), false);
});

test("previews are told apart by their path, or by their place in a message", () => {
  assert.equal(sameTarget(notes, { ...notes }), true);
  assert.equal(sameTarget(notes, { ...notes, path: "/other/docs/notes.md" }), false);
  assert.equal(sameTarget(notes, { kind: "file", path: notes.path }), false);
  assert.equal(sameTarget(carried, { ...carried, name: "Renamed" }), true);
  assert.equal(sameTarget(carried, { ...carried, index: 1 }), false);
  assert.equal(sameTarget(carried, { ...carried, messageId: "m2" }), false);
  assert.equal(sameTarget(artifact, { ...artifact, url: `${artifact.url}?ask=return` }), true);
  assert.equal(new Set([artifact, file, notes, carried].map(keyOf)).size, 4);
});

test("a preview is named by its path in the project, by its name outside it", () => {
  assert.equal(nameOf(notes, "/project"), "docs/notes.md");
  assert.equal(nameOf(notes, "/elsewhere"), "notes.md");
  assert.equal(nameOf(carried, "/project"), "brief.pdf");
});

test("the backend is asked for a sent file by its message, never by a path", () => {
  assert.deepEqual(sourceOf(notes), { kind: "path", path: notes.path });
  assert.deepEqual(sourceOf(carried), { kind: "attachment", messageId: "m1", index: 2 });
});

test("opened files are kept newest first, each once, and not without end", () => {
  let opened = withPreview([], notes);
  opened = withPreview(opened, carried);
  assert.deepEqual(opened, [carried, notes]);
  opened = withPreview(opened, { ...notes });
  assert.deepEqual(opened, [notes, carried]);
  for (let n = 0; n < 40; n++) opened = withPreview(opened, { kind: "preview", path: `/project/${n}.md` });
  assert.equal(opened.length, 20);
  assert.equal(opened[0].path, "/project/39.md");
});

test("a file is asked for by a click, and only just", () => {
  const shown = [];
  const off = onShowPage((target) => shown.push(target));
  showPage(notes);
  off();
  assert.deepEqual(shown, [notes]);
  assert.equal(justAsked(notes), true);
  assert.equal(justAsked(carried), false);
});

test("a file's name says how the tab draws it", () => {
  const kinds = {
    markdown: ["README.md", "a/b.markdown", "page.mdx"],
    text: ["main.rs", "a.ts", "data.CSV", "app.log", "conf.yaml", "x.json", "Makefile", "/p/Dockerfile", "LICENSE", ".gitignore", ".env.local", "C:\\code\\a.py"],
    image: ["a.png", "b.JPG", "c.jpeg", "d.gif", "e.webp", "f.avif", "g.heic", "h.bmp", "i.ico", "j.svg"],
    video: ["a.mp4", "b.m4v", "c.mov", "d.webm"],
    audio: ["a.mp3", "b.wav", "c.m4a", "d.aac", "e.flac", "f.ogg", "g.opus", "h.aiff", "i.caf"],
    pdf: ["a.pdf", "B.PDF"],
  };
  for (const [kind, names] of Object.entries(kinds)) for (const name of names) assert.equal(previewKind(name), kind, name);
  // These run, unpack, lead elsewhere or need an app of their own.
  for (const name of ["a.docx", "b.xlsx", "c.pptx", "d.zip", "e.dmg", "f.pkg", "g.app", "h.command", "i.webloc", "j.url", "k.desktop", "l.exe", "m.jar", "program", "n.html"]) {
    assert.equal(previewKind(name), null, name);
  }
});

test("an HTML file is a page in the project and opens in the browser outside it", () => {
  assert.deepEqual(targetOfFile("/project/a.html", true), { kind: "file", path: "/project/a.html" });
  assert.equal(targetOfFile("/tmp/a.html", false), null);
  assert.deepEqual(targetOfFile("/tmp/a.md", false), { kind: "preview", path: "/tmp/a.md" });
  assert.equal(targetOfFile("/project/a.zip", true), null);
});

test("code is coloured whole and cut into its lines", () => {
  const text = "/* one\r\ntwo */\nconst a = `x\ny`;\n\nlast\n";
  const rows = codeLines(text, "a.ts");
  assert.deepEqual(rows.map((row) => row.map((piece) => piece.text).join("")), ["/* one", "two */", "const a = `x", "y`;", "", "last"]);
  assert.match(rows[0][0].className, /hljs-comment/);
  assert.match(rows[1][0].className, /hljs-comment/);
  assert.equal(codeLines(text, "notes.txt").flat().some((piece) => piece.className), false);
  assert.equal(codeLines("const a = 1;\n".repeat(40_000), "a.ts").flat().some((piece) => piece.className), false);
  assert.deepEqual(codeLines("", "a.ts"), [[]]);
});

test("a document's front matter is drawn as a block, and a rule stays a rule", () => {
  assert.equal(documentText("---\nname: a\n---\n\n# Title"), "```yaml\nname: a\n```\n\n\n# Title");
  assert.equal(documentText("# Title\n\n---\n\nWords\n\n---\n"), "# Title\n\n---\n\nWords\n\n---\n");
});

test("moving from a page to a file the tab draws hides the page after it opens", async () => {
  const created = Promise.withResolvers();
  const calls = [];
  mockIPC(async (name) => {
    if (name === "pane_open") await created.promise;
    calls.push(name);
  });

  // As App.tsx does on each new target: only a native page stays up.
  const open = nativePages.pageOpen(file, rect, false);
  const away = isNative(notes) ? null : nativePages.pageClose();
  created.resolve();
  await Promise.all([open, away]);
  assert.deepEqual(calls, ["pane_open", "pane_close"]);
});
