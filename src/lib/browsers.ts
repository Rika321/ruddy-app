// The hidden browsers that are open now (src-tauri/src/browser/open.rs), for the line in the
// projects' column and for Settings: what each is doing, and closing one.

import { useCallback, useEffect, useRef, useState } from "react";
import { api } from "./api";
import type { OpenBrowser, OpenBrowsers } from "./types";

/** How long a browser that has closed stays listed, with what that gave back. */
const FAREWELL = 1800;

const MIN = 60_000;

/** Set as the time, it has no browser closed by itself. */
const NEVER = 0;

/** After how long one that is not used is closed, as Settings offers it. */
export const CLOSE_AFTER: { seconds: number; words: string }[] = [
  { seconds: 3600, words: "1 hour" },
  { seconds: 7200, words: "2 hours" },
  { seconds: 14_400, words: "4 hours" },
  { seconds: 43_200, words: "12 hours" },
  { seconds: NEVER, words: "Never" },
];

/** A browser in the list: open, or closed a moment ago. */
export interface ListedBrowser extends OpenBrowser {
  gone?: boolean;
}

export interface Browsers {
  /** Those that are open, and those that closed a moment ago in their old places. */
  listed: ListedBrowser[];
  open: OpenBrowser[];
  /** Those nobody uses, which "Close unused" closes. */
  unused: OpenBrowser[];
  closeAfter: number;
  /** What went wrong with the last thing asked, if anything. */
  error: string | null;
  close(id: string): void;
  closeUnused(): void;
  setCloseAfter(seconds: number): void;
}

/** `now` as it was, with those that are not in `next` any more marked as gone. */
function follow(now: ListedBrowser[], next: OpenBrowser[]): ListedBrowser[] {
  const still = new Set(next.map((one) => one.id));
  const listed: ListedBrowser[] = [...next];
  now.forEach((one, at) => {
    if (!still.has(one.id)) listed.splice(Math.min(at, listed.length), 0, { ...one, gone: true });
  });
  return listed;
}

/** The open browsers, kept current. Null until the app has said. */
export function useBrowsers(): Browsers | null {
  const [closeAfter, setAfter] = useState<number | null>(null);
  const [listed, setListed] = useState<ListedBrowser[]>([]);
  const [error, setError] = useState<string | null>(null);
  const leaving = useRef(new Map<string, number>());

  useEffect(() => {
    let live = true;
    let heard = false;
    const timers = leaving.current;
    const take = (next: OpenBrowsers) => {
      setAfter(next.closeAfter);
      setListed((now) => follow(now, next.browsers));
    };
    const stop = api.onBrowsers((next) => {
      heard = true;
      take(next);
    });
    api.openBrowsers().then((now) => {
      if (live && now && !heard) take(now);
    });
    return () => {
      live = false;
      stop();
      timers.forEach((timer) => window.clearTimeout(timer));
      timers.clear();
    };
  }, []);

  // One that has gone says so for a moment, then leaves the list.
  useEffect(() => {
    const timers = leaving.current;
    for (const { id, gone } of listed) {
      if (!gone && timers.has(id)) {
        window.clearTimeout(timers.get(id));
        timers.delete(id);
      } else if (gone && !timers.has(id)) {
        const leave = () => {
          timers.delete(id);
          setListed((now) => now.filter((one) => one.id !== id || !one.gone));
        };
        timers.set(id, window.setTimeout(leave, FAREWELL));
      }
    }
  }, [listed]);

  const close = useCallback((id: string) => {
    setError(null);
    setListed((now) => now.map((one) => (one.id === id ? { ...one, closing: true } : one)));
    api.closeBrowser(id).catch((why) => {
      setError(String(why));
      setListed((now) => now.map((one) => (one.id === id ? { ...one, closing: false } : one)));
    });
  }, []);

  if (closeAfter === null) return null;
  const open = listed.filter((one) => !one.gone);
  const unused = open.filter((one) => one.doing === "unused" && !one.closing);
  return {
    listed,
    open,
    unused,
    closeAfter,
    error,
    close,
    closeUnused: () => unused.forEach((one) => close(one.id)),
    setCloseAfter(seconds) {
      const before = closeAfter;
      setError(null);
      setAfter(seconds);
      api.closeBrowsersAfter(seconds).catch((why) => {
        setError(String(why));
        setAfter(before);
      });
    },
  };
}

/** "3 browsers" */
export const browsersWords = (count: number) => `${count} ${count === 1 ? "browser" : "browsers"}`;

/** "351 MB", "1.2 GB" */
export const memory = (mb: number) => (mb >= 1000 ? `${(mb / 1024).toFixed(1)} GB` : `${mb} MB`);

/** What they hold together. Null where the system does not say. */
export function heldTogether(open: OpenBrowser[]): string | null {
  const sum = open.reduce((all, one) => all + (one.mb ?? 0), 0);
  return sum > 0 ? memory(sum) : null;
}

/** "4 hours", as the time in Settings is called. */
export const closeAfterWords = (seconds: number) => CLOSE_AFTER.find((one) => one.seconds === seconds)?.words ?? `${Math.round(seconds / 60)} min`;

/** What the time means for the browsers nobody uses, for the tooltip. */
export const closeAfterTip = (seconds: number) => (seconds === NEVER ? "Unused ones stay open" : `Unused ones close after ${closeAfterWords(seconds)}`);

/**
 * How a browser stands: the dot on its face, the few words beside its page (none when the dot
 * says it all), and the whole of it for the tooltip.
 */
export function standing(one: OpenBrowser, now: number): { dot: "now" | "ask" | "idle"; words: string | null; tip: string } {
  if (one.closing) {
    const words = one.doing === "step" ? "closes after this step" : "closing";
    return { dot: one.doing === "step" ? "now" : "idle", words, tip: words };
  }
  if (one.doing === "waiting") return { dot: "ask", words: "Waiting for you", tip: "Waiting for you" };
  if (one.doing === "step" || one.doing === "used") return { dot: "now", words: null, tip: "In use" };
  const minutes = Math.floor((now - one.used) / MIN);
  const since = minutes < 1 ? null : minutes < 60 ? `${minutes} min` : `${Math.floor(minutes / 60)} h`;
  if (one.held === "download") return { dot: "now", words: "downloading", tip: "Downloading" };
  if (one.held === "text") return { dot: "idle", words: since ? `typed text · ${since}` : "typed text", tip: since ? `Has typed text, not used for ${since}` : "Has typed text" };
  return { dot: "idle", words: since, tip: since ? `Not used for ${since}` : "Not used now" };
}
