// Pages the Page tab can show: a Claude artifact on claude.ai, an HTML or SVG
// file of the project, or a server on this computer. The page itself is a
// native view the backend lays over the tab (src-tauri/src/pane.rs); this file
// holds what the window needs to ask for one and to know which is showing.
// Documents, code, pictures, players and PDFs are drawn in the tab by Ruddy itself
// (components/FilePreview.tsx), with no native view over them.

import { useSyncExternalStore } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { AttachmentKind, Item, Page, Thread } from "./types";

export type PageTarget =
  | { kind: "artifact"; url: string; title?: string | null; version?: number | null }
  | { kind: "file"; path: string }
  | { kind: "address"; url: string }
  /** A document the agent wrote, shown from the thread rather than in a native view. */
  | { kind: "doc"; title: string; path: string; text: string }
  /** A file on this computer that Ruddy draws itself, by its whole path. */
  | { kind: "preview"; path: string }
  /** Something a sent message carried, by its place in the message. */
  | { kind: "attachment"; messageId: string; index: number; name: string; type: AttachmentKind };

/** A page the backend lays over the tab. */
export type NativeTarget = Extract<PageTarget, { kind: "artifact" | "file" | "address" }>;
/** A file the tab draws itself. */
export type PreviewTarget = Extract<PageTarget, { kind: "preview" | "attachment" }>;

export function isNative(target: PageTarget | null): target is NativeTarget {
  return target?.kind === "artifact" || target?.kind === "file" || target?.kind === "address";
}

export function isPreview(target: PageTarget | null): target is PreviewTarget {
  return target?.kind === "preview" || target?.kind === "attachment";
}

/** How the backend is asked for a previewed file (src-tauri/src/preview.rs). */
export type PreviewSource = { kind: "path"; path: string } | { kind: "attachment"; messageId: string; index: number };

export function sourceOf(target: PreviewTarget): PreviewSource {
  return target.kind === "preview"
    ? { kind: "path", path: target.path }
    : { kind: "attachment", messageId: target.messageId, index: target.index };
}

/** A rectangle in the window, in CSS pixels. */
export interface Rect {
  x: number;
  y: number;
  width: number;
  height: number;
}

export type PageKind = "artifact" | "local";

export interface PageShown {
  kind: PageKind;
  address: string;
  /** A cached page that is already loaded won't send another load event. */
  loaded: boolean;
}

// pane_open runs off the UI thread. A close (or another open) sent while
// it creates the view can finish first, leaving the page over another tab.
// Keep the order across PagePane mounts. An open returns when the view is
// placed, without waiting for the website to load.
let pending: Promise<unknown> = Promise.resolve();

function pageCommand<T = void>(command: string, args?: Record<string, unknown>): Promise<T> {
  const result = pending.then(() => invoke<T>(command, args));
  pending = result.catch(() => {});
  return result;
}

export const nativePages = {
  pageOpen(target: NativeTarget, rect: Rect, reload: boolean) {
    // Only the interface uses the artifact's title and version.
    const page = target.kind === "artifact" ? { kind: target.kind, url: target.url } : target;
    return pageCommand<PageShown>("pane_open", { target: page, rect, reload });
  },
  pageBounds: (rect: Rect) => pageCommand("pane_bounds", { rect }),
  pageShow: (visible: boolean) => pageCommand("pane_show", { visible }),
  pageReload: () => pageCommand("pane_reload"),
  pageClose: () => pageCommand("pane_close"),
};

/** What the backend reports about the page as it loads. */
export type PageEvent =
  | { event: "loading"; kind: PageKind; address: string }
  | { event: "loaded"; kind: PageKind; address: string }
  | { event: "title"; kind: PageKind; title: string }
  /** A link the page could not show, which went to the system browser. */
  | { event: "sent"; address: string };

// The same shape Claude Code accepts: /artifact/<id>, /code/artifact/<id> or
// /code/frame/<id>, the id a UUID or 22 characters, optionally after a name.
const ARTIFACT_PATH =
  /^\/(?:code\/(?:artifact|frame)|artifact)\/(?:[A-Za-z0-9_-]*-)?(?:[0-9a-fA-F]{8}(?:-[0-9a-fA-F]{4}){3}-[0-9a-fA-F]{12}|[1-9A-HJ-NP-Za-km-z]{22})$/;

function parse(url: string): URL | null {
  try {
    return new URL(url);
  } catch {
    return null;
  }
}

function isLocalHost(host: string): boolean {
  return host === "localhost" || host === "127.0.0.1" || host === "[::1]" || host.endsWith(".localhost");
}

/** The page a link leads to, if the Page tab shows that kind; null for every other link. */
export function targetOfLink(url: string): PageTarget | null {
  const parsed = parse(url);
  if (!parsed) return null;
  if (parsed.protocol === "https:" && /^claude\.(ai|com)$/.test(parsed.hostname) && ARTIFACT_PATH.test(parsed.pathname)) {
    return { kind: "artifact", url };
  }
  if ((parsed.protocol === "http:" || parsed.protocol === "https:") && isLocalHost(parsed.hostname)) {
    return { kind: "address", url };
  }
  return null;
}

export function targetOfPage(page: Page): PageTarget {
  if (page.kind === "doc") return { kind: "doc", title: page.title, path: page.path, text: page.text };
  return page.kind === "artifact"
    ? { kind: "artifact", url: page.url, title: page.title, version: page.version }
    : { kind: "file", path: page.path };
}

/** An artifact's address without the part that only says where on the page to look. */
function artifactKey(url: string): string {
  const parsed = parse(url);
  return parsed ? `${parsed.origin}${parsed.pathname}` : url;
}

/** Whether two targets are the same page. Two links into one artifact are. */
export function sameTarget(a: PageTarget | null, b: PageTarget | null): boolean {
  if (!a || !b || a.kind !== b.kind) return false;
  if (a.kind === "artifact" && b.kind === "artifact") return artifactKey(a.url) === artifactKey(b.url);
  return keyOf(a) === keyOf(b);
}

/** The target's own key: one page is the same page however it is told of. */
export function keyOf(target: PageTarget): string {
  if (target.kind === "artifact" || target.kind === "address") return `${target.kind}:${target.url}`;
  if (target.kind === "attachment") return `attachment:${target.messageId}:${target.index}`;
  return `${target.kind}:${target.path}`;
}

/** A path as the project sees it: `docs/page.html` rather than the whole path. */
export function relativePath(path: string, root: string | undefined): string {
  const base = root?.replace(/\/+$/, "");
  return base && path.startsWith(`${base}/`) ? path.slice(base.length + 1) : path;
}

/** A few words for a page: its title, its path in the project, or its address. */
export function nameOf(target: PageTarget, root?: string): string {
  if (target.kind === "file") return relativePath(target.path, root);
  if (target.kind === "doc") return target.title;
  if (target.kind === "attachment") return target.name;
  // Outside the project the name says more than the way to it, which would be cut short.
  if (target.kind === "preview") {
    const shown = relativePath(target.path, root);
    return shown === target.path ? (shown.split(/[\\/]/).pop() ?? shown) : shown;
  }
  if (target.kind === "address") return target.url.replace(/^https?:\/\//, "").replace(/\/$/, "");
  return target.title?.trim() || "Artifact";
}

export interface Published {
  target: PageTarget & { kind: "artifact" };
  title: string;
  version: number | null;
  /** How many times these steps published it. */
  times: number;
}

/** The artifacts a run of steps published, each once, as it was last published. */
export function publishedIn(items: Item[]): Published[] {
  const found = new Map<string, Published>();
  for (const item of items) {
    if (item.kind !== "tool" || item.state !== "ok" || item.page?.kind !== "artifact") continue;
    const key = artifactKey(item.page.url);
    const before = found.get(key);
    found.delete(key);
    found.set(key, {
      target: { kind: "artifact", url: item.page.url, title: item.page.title, version: item.page.version },
      title: item.page.title?.trim() || before?.title || "Artifact",
      version: item.page.version ?? before?.version ?? null,
      times: (before?.times ?? 0) + 1,
    });
  }
  return [...found.values()];
}

/** Every page of a thread, newest first: what it published, the page files it wrote, and local addresses it linked. */
export function pagesOf(thread: Thread | null): PageTarget[] {
  if (!thread) return [];
  const pages: PageTarget[] = [];
  const add = (target: PageTarget) => {
    const at = pages.findIndex((other) => sameTarget(other, target));
    if (at !== -1) pages.splice(at, 1);
    pages.push(target);
  };
  for (const item of thread.items) {
    if (item.kind === "tool" && item.state === "ok" && item.page) add(targetOfPage(item.page));
    if (item.kind === "text") {
      for (const match of item.text.matchAll(/https?:\/\/[^\s)<>\]"'`]+/g)) {
        const target = targetOfLink(match[0].replace(/[.,;:!?]+$/, ""));
        if (target) add(target);
      }
    }
  }
  return pages.reverse();
}

/** How many opened files a thread's list keeps. */
const MAX_PREVIEWS = 20;

/** The files opened in a thread, with this one put first. */
export function withPreview(opened: PageTarget[], target: PreviewTarget): PageTarget[] {
  return [target, ...opened.filter((other) => !sameTarget(other, target))].slice(0, MAX_PREVIEWS);
}

/** The newest step that published an artifact, to open by itself when it arrives. */
export function newestPublished(thread: Thread): { id: string; target: PageTarget } | null {
  for (let at = thread.items.length - 1; at >= 0; at -= 1) {
    const item = thread.items[at];
    if (item.kind === "tool" && item.state === "ok" && item.page?.kind === "artifact") {
      return { id: item.id, target: targetOfPage(item.page) };
    }
  }
  return null;
}

/** Changes whenever a step finishes editing a page file in `folder`, so the page can be read again. */
export function editStamp(thread: Thread | null, folder: string): string {
  if (!thread) return "";
  for (let at = thread.items.length - 1; at >= 0; at -= 1) {
    const item = thread.items[at];
    if (item.kind === "tool" && item.state === "ok" && item.page?.kind === "file" && item.page.path.startsWith(folder)) {
      return item.id;
    }
  }
  return "";
}

// ---- Asking for a page, from anywhere in the window ----

type Ask = (target: PageTarget, reload: boolean) => void;

const askers = new Set<Ask>();
let asked = { key: "", at: 0 };

/** Whether the target was asked for just now, by a click, and not come back to: a video then plays by itself. */
export function justAsked(target: PageTarget): boolean {
  return asked.key === keyOf(target) && Date.now() - asked.at < 2000;
}

/** Asks for a page in the Page tab. `reload` reads it again if it is already there. */
export function showPage(target: PageTarget, reload = false): void {
  asked = { key: keyOf(target), at: Date.now() };
  for (const ask of askers) ask(target, reload);
}

export function onShowPage(ask: Ask): () => void {
  askers.add(ask);
  return () => askers.delete(ask);
}

// ---- Which page is showing, for the buttons that say so ----

let showing: PageTarget | null = null;
const watchers = new Set<() => void>();

export function setShowing(target: PageTarget | null): void {
  showing = target;
  for (const watcher of watchers) watcher();
}

function watch(watcher: () => void): () => void {
  watchers.add(watcher);
  return () => watchers.delete(watcher);
}

/** The page in the Page tab right now, or null when the tab is closed or empty. */
export function useShowing(): PageTarget | null {
  return useSyncExternalStore(watch, () => showing);
}
