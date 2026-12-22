// Links in a reply that point at files on this computer (src-tauri/src/links.rs). A click
// shows the file in the Page tab where Ruddy can draw it, else opens it in the app macOS opens
// it with, a folder in Finder; a right-click gives Ruddy's own menu in place of WebKit's, whose
// items do not work on a path.

import { createContext, useEffect, useState } from "react";
import { api } from "./api";
import type { PageTarget, PreviewSource } from "./pages";
import { FILES } from "./platform";

export type LinkKind = "file" | "folder" | "gone";

/** What a link names, as the backend found it. */
export interface LinkFile {
  /** The link as it was asked about. */
  href: string;
  /** The whole path, links followed. */
  path: string;
  /** The same put shortly: its path in the project, else `~/…`. */
  shown: string;
  kind: LinkKind;
  inProject: boolean;
}

/** Who opens a linked file: `app` is named only when Ruddy would open the file with it. */
export interface LinkApp {
  app: string | null;
  /** False: a click only shows the file in Finder (it would run, or no app opens it). */
  opens: boolean;
}

/** What a click did. */
export interface Opened {
  how: "app" | "finder";
  app: string | null;
}

/**
 * Whether a link points at a file rather than an address: a path (`/Users/…`, `out/a.mp4`,
 * `~/…`) or a `file:` URL. A link within the page (`#…`) or with any other scheme is not.
 */
export function isFileLink(href: string): boolean {
  const target = href.trim();
  if (!target || target.startsWith("#") || target.startsWith("//")) return false;
  if (/^file:/i.test(target)) return true;
  return !/^[a-z][a-z0-9+.-]*:/i.test(target);
}

/**
 * The folder of the document whose links these are, when a file is being read: its links start
 * there, and lead only to files of the project. Empty for one with no folder of its own (what a
 * message carried); null for a reply.
 */
export const LinkFolderContext = createContext<string | null>(null);

/** A link in a document, as a whole path, if it was written from the document's folder. */
export function fromFolder(href: string, folder: string | null): string {
  const whole = /^(?:[\\/~]|file:|[a-z]:[\\/])/i.test(href.trim());
  return folder && !whole ? `${folder}/${href.trim()}` : href;
}

/** Opens a previewed file, or what a message carried, in the app macOS opens it with; one that would run is shown in Finder. */
export async function openOutside(source: PreviewSource): Promise<Opened> {
  return api.linkOpen(await api.previewPath(source));
}

export async function revealOutside(source: PreviewSource): Promise<void> {
  return api.linkReveal(await api.previewPath(source));
}

/** The backend reads at most this many links at once. */
const AT_ONCE = 200;

interface Ask {
  href: string;
  done(file: LinkFile | null): void;
}

interface Batch {
  projectId: string | null;
  inProjectOnly: boolean;
  asks: Ask[];
}

/** Links waiting to be read, by project and reach: every link drawn in one moment is read in one call. */
const waiting = new Map<string, Batch>();
let soon = false;
/** What each link was found to name, by project, reach, moment and link. */
const found = new Map<string, Promise<LinkFile | null>>();

/** Who asks: a reply's links and a document's are never answered for each other. */
function askerOf(projectId: string | null, inProjectOnly: boolean): string {
  return `${projectId ?? ""}\n${inProjectOnly ? "project" : "any"}`;
}

function keyOf(projectId: string | null, stamp: string, href: string, inProjectOnly: boolean): string {
  return `${askerOf(projectId, inProjectOnly)}\n${stamp}\n${href}`;
}

function readWaiting() {
  soon = false;
  const all = [...waiting.values()];
  waiting.clear();
  for (const { projectId, inProjectOnly, asks } of all) {
    const hrefs = [...new Set(asks.map((ask) => ask.href))];
    for (let at = 0; at < hrefs.length; at += AT_ONCE) {
      const part = new Set(hrefs.slice(at, at + AT_ONCE));
      const mine = asks.filter((ask) => part.has(ask.href));
      api.linksAbout(projectId, [...part], inProjectOnly).then(
        (files) => {
          const byHref = new Map(files.map((file) => [file.href, file]));
          for (const ask of mine) ask.done(byHref.get(ask.href) ?? null);
        },
        // An app not restarted since this was added has no such command: the links stay as they were.
        () => mine.forEach((ask) => ask.done(null)),
      );
    }
  }
}

/**
 * What a link names, read again when `stamp` changes (with each turn, and when one ends),
 * since the agent may make or remove the file. Null when the backend cannot say, and, with
 * `inProjectOnly`, for all that is outside the project.
 */
export function linkFile(projectId: string | null, stamp: string, href: string, inProjectOnly = false): Promise<LinkFile | null> {
  const key = keyOf(projectId, stamp, href, inProjectOnly);
  let file = found.get(key);
  if (!file) {
    if (found.size > 4000) found.clear();
    file = new Promise<LinkFile | null>((done) => {
      const asker = askerOf(projectId, inProjectOnly);
      const batch = waiting.get(asker) ?? { projectId, inProjectOnly, asks: [] };
      batch.asks.push({ href, done });
      waiting.set(asker, batch);
      if (!soon) {
        soon = true;
        window.setTimeout(readWaiting, 0);
      }
    });
    found.set(key, file);
  }
  return file;
}

/** Reads the link again next time: after an open failed, the file may have gone. */
export function forgetLink(projectId: string | null, stamp: string, href: string, inProjectOnly = false): void {
  found.delete(keyOf(projectId, stamp, href, inProjectOnly));
}

/**
 * What a link names, for drawing it. `undefined` until it is known; the last answer stays
 * while it is read again, so the link does not flicker at each turn.
 */
export function useLinkFile(projectId: string | null, stamp: string, href: string, inProjectOnly: boolean, again = 0): LinkFile | null | undefined {
  const [file, setFile] = useState<{ href: string; file: LinkFile | null } | undefined>(undefined);
  useEffect(() => {
    let wanted = true;
    void linkFile(projectId, stamp, href, inProjectOnly).then((next) => {
      if (wanted) setFile({ href, file: next });
    });
    return () => {
      wanted = false;
    };
  }, [projectId, stamp, href, inProjectOnly, again]);
  return file?.href === href ? file.file : undefined;
}

const APP_AGE = 5 * 60 * 1000;
const apps = new Map<string, { at: number; app: Promise<LinkApp | null> }>();

/** Who opens the file, asked of macOS once in a while. Null when the backend cannot say. */
export function linkAppOf(path: string): Promise<LinkApp | null> {
  const kept = apps.get(path);
  if (kept && Date.now() - kept.at < APP_AGE) return kept.app;
  if (apps.size > 2000) apps.clear();
  const app = api.linkApp(path).catch(() => null);
  apps.set(path, { at: Date.now(), app });
  return app;
}

/** The link's tooltip: what a click does, then where the file is. */
export function linkTitle(file: LinkFile, app: LinkApp | null, target: PageTarget | null): string {
  if (file.kind === "gone") return `Not found\n${file.shown}`;
  if (file.kind === "folder") return `Open in ${FILES}\n${file.shown}`;
  if (target) return `${target.kind === "file" ? "Show in Page tab" : "Preview"}\n${file.shown}`;
  if (!app) return file.shown;
  return `${app.opens && app.app ? `Open in ${app.app}` : `Show in ${FILES}`}\n${file.shown}`;
}
