import assert from "node:assert/strict";
import { afterEach, test } from "node:test";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { nativePages, targetOfLink } from "../src/lib/pages.ts";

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
