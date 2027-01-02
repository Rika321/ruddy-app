// The hidden browsers that are open now (src-tauri/src/browser/open.rs), for the line in the
// projects' column and for Settings: what each is doing, closing one, and opening its page in the
// user's own browser.

import { useCallback, useEffect, useRef, useState } from "react";
import { api } from "./api";
import type { OpenBrowser, OpenBrowsers, PageOpened } from "./types";

/** How long a browser that has closed stays listed, with what that gave back. */
const FAREWELL = 1800;

/** How long it says what went wrong. */
const COMPLAINT = 6000;

/** More pages than this at once are asked about first: the agents opened them, and the user may not know how many. */
export const ASK_OVER = 8;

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
  /** It has said that it closed, and stays only until the pointer is out of the list. */
  out?: boolean;
}

/** One page to open for the user, and the browsers that are on it. */
export interface PageToOpen {
  url: string;
  ids: string[];
}

export interface Browsers {
  /** Those that are open, and those that closed a moment ago, in the order they show in. */
  listed: ListedBrowser[];
  open: OpenBrowser[];
  /** Those nobody uses, which "Close unused" closes. */
  unused: OpenBrowser[];
  closeAfter: number;
  /** What went wrong with the last thing asked, if anything. */
  error: string | null;
  /** Why a browser's page did not open, by the browser's id. */
  failed: Record<string, string>;
  close(id: string): void;
  closeUnused(): void;
  setCloseAfter(seconds: number): void;
  /** Opens the pages in the user's own browser, in turn. One answer for each. */
  openPages(pages: PageToOpen[]): Promise<PageOpened[]>;
  /** Says what went wrong, for a moment. */
  complain(words: string): void;
  /** The pointer is over the list, or the keyboard is in it: no row moves from under either. */
  hold(pointer: boolean, keyboard: boolean): void;
}

/** What waits for the user, then what is in use, then the rest. */
const rank = (one: OpenBrowser) => (one.doing === "waiting" ? 0 : one.doing === "unused" ? 2 : 1);

/**
 * The order the rows show in: what waits for the user first, then those in use, then the rest, used
 * last first. Those in use keep their order whatever steps they take. While the list is `held` the
 * ones in `order` keep their places, and new ones come after them.
 */
export function arrange(listed: ListedBrowser[], order: string[], held: boolean): ListedBrowser[] {
  const sorted = [...listed].sort((a, b) => rank(a) - rank(b) || (rank(a) === 2 ? b.used - a.used : 0) || (a.id < b.id ? -1 : 1));
  if (!held) return sorted;
  const at = new Map(order.map((id, index) => [id, index]));
  const place = (one: ListedBrowser) => at.get(one.id) ?? order.length;
  return sorted.sort((a, b) => place(a) - place(b));
}

/** What `next` says, with those of `now` that are not in it any more marked as gone. */
export function follow(now: ListedBrowser[], next: OpenBrowser[]): ListedBrowser[] {
  const still = new Set(next.map((one) => one.id));
  return [...next, ...now.filter((one) => !still.has(one.id)).map((one) => (one.gone ? one : { ...one, gone: true }))];
}

/** The address as every browser writes it, to tell two of one page by. Query and # count: they often are the page. */
function whole(url: string): string {
  try {
    return new URL(url).href;
  } catch {
    return url;
  }
}

/** The page each open browser is on, each page once, in the order of the list. */
export function pagesOf(listed: ListedBrowser[]): PageToOpen[] {
  const found = new Map<string, PageToOpen>();
  for (const one of listed) {
    if (!one.url || one.gone || one.closing) continue;
    const page = found.get(whole(one.url));
    if (page) page.ids.push(one.id);
    else found.set(whole(one.url), { url: one.url, ids: [one.id] });
  }
  return [...found.values()];
}

/** An address without the name and password one may have before its site. Only there: an @ further on is the page's. */
export function withoutSignIn(address: string): string {
  const [, scheme = "", site = "", rest = ""] = /^([a-z][a-z\d+.-]*:\/\/)?([^/?#]*)([^]*)$/i.exec(address) ?? [];
  return `${scheme}${site.slice(site.lastIndexOf("@") + 1)}${rest}`;
}

/** An address as it is drawn: its site, which shows whole, then the rest, which is cut to fit. */
export function splitAddress(address: string): { site: string; rest: string } {
  const shown = withoutSignIn(address);
  const end = shown.search(/[/?#]/);
  return end < 0 ? { site: shown, rest: "" } : { site: shown.slice(0, end), rest: shown.slice(end) };
}

export const isFile = (url: string) => /^file:/i.test(url);

/** A file as it is drawn: its name, and the folder it is in. */
export function fileWords(url: string): string {
  const path = url.replace(/^file:(\/\/[^/]*)?/i, "").replace(/[?#].*$/, "");
  const words = path.split("/").filter(Boolean).slice(-2).join("/");
  try {
    return decodeURIComponent(words) || "/";
  } catch {
    // A % that is none of a code's.
    return words;
  }
}

/** A page in a few words, for the names of its buttons. */
export function pageWords(page: { url: string; address: string | null }): string {
  const words = isFile(page.url) ? fileWords(page.url) : withoutSignIn(page.address ?? page.url);
  return words.length > 80 ? `${words.slice(0, 80)}…` : words;
}

/** What a browser shows that is on no page the user could open. Null where its address says more. */
export function noPage(address: string | null): string | null {
  if (!address || /^about:/i.test(address)) return "No page yet";
  if (/^(data|blob):/i.test(address)) return "Inline page";
  return /^chrome-error:/i.test(address) ? "Page did not load" : null;
}

/** The open browsers, kept current. Null until the app has said. */
export function useBrowsers(): Browsers | null {
  const [closeAfter, setAfter] = useState<number | null>(null);
  const [listed, setListed] = useState<ListedBrowser[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [failed, setFailed] = useState<Record<string, string>>({});
  const leaving = useRef(new Map<string, number>());
  const held = useRef({ pointer: false, keyboard: false });
  /** When each thing that went wrong is no longer said: a browser's id, or "" for the list's own. */
  const complaints = useRef(new Map<string, number>());

  /** `next` in its order, given how the rows were. */
  const place = useCallback(
    (next: ListedBrowser[], now: ListedBrowser[]) => arrange(next, now.map((one) => one.id), held.current.pointer || held.current.keyboard),
    [],
  );

  useEffect(() => {
    let live = true;
    let heard = false;
    const timers = leaving.current;
    const said = complaints.current;
    const take = (next: OpenBrowsers) => {
      setAfter(next.closeAfter);
      setListed((now) => place(follow(now, next.browsers), now));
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
      for (const all of [timers, said]) {
        all.forEach((timer) => window.clearTimeout(timer));
        all.clear();
      }
    };
  }, [place]);

  // One that has gone says so for a moment, then leaves the list: once the pointer is out of it, or the rows below would move up under it.
  useEffect(() => {
    const timers = leaving.current;
    for (const { id, gone, out } of listed) {
      if (!gone && timers.has(id)) {
        window.clearTimeout(timers.get(id));
        timers.delete(id);
      } else if (gone && !out && !timers.has(id)) {
        const leave = () => {
          timers.delete(id);
          const there = held.current.pointer;
          setListed((now) => (there ? now.map((one) => (one.id === id && one.gone ? { ...one, out: true } : one)) : now.filter((one) => one.id !== id || !one.gone)));
        };
        timers.set(id, window.setTimeout(leave, FAREWELL));
      }
    }
  }, [listed]);

  const hold = useCallback(
    (pointer: boolean, keyboard: boolean) => {
      if (held.current.pointer === pointer && held.current.keyboard === keyboard) return;
      held.current = { pointer, keyboard };
      setListed((now) => {
        const next = place(pointer ? now : now.filter((one) => !one.out), now);
        return next.length === now.length && next.every((one, at) => one === now[at]) ? now : next;
      });
    },
    [place],
  );

  /** Says `words` for a moment: in the row of the browser `id`, or in the list's foot. */
  const say = useCallback((id: string, words: string | null) => {
    const said = complaints.current;
    window.clearTimeout(said.get(id));
    said.delete(id);
    const put = (words: string | null) =>
      id
        ? setFailed((all) => {
            if (words === null && !(id in all)) return all;
            const { [id]: _, ...rest } = all;
            return words === null ? rest : { ...rest, [id]: words };
          })
        : setError(words);
    put(words);
    if (words !== null) said.set(id, window.setTimeout(() => put(null), COMPLAINT));
  }, []);
  const complain = useCallback((words: string) => say("", words), [say]);

  const close = useCallback(
    (id: string) => {
      say("", null);
      setListed((now) => now.map((one) => (one.id === id ? { ...one, closing: true } : one)));
      api.closeBrowser(id).catch((why) => {
        say("", String(why));
        setListed((now) => now.map((one) => (one.id === id ? { ...one, closing: false } : one)));
      });
    },
    [say],
  );

  const openPages = useCallback(
    async (pages: PageToOpen[]) => {
      const refused = (why: unknown) => pages.map(({ url }): PageOpened => ({ url, how: null, error: String(why) }));
      const opened = await api.openPages(pages.map(({ url }) => url)).catch(refused);
      // An answer that is missing is no answer that it opened.
      const each = pages.map(({ url }, at): PageOpened => opened[at] ?? { url, how: null, error: "Could not open it in your browser." });
      pages.forEach(({ ids }, at) => ids.forEach((id) => say(id, each[at].error)));
      return each;
    },
    [say],
  );

  if (closeAfter === null) return null;
  const open = listed.filter((one) => !one.gone);
  const unused = open.filter((one) => one.doing === "unused" && !one.closing);
  return {
    listed,
    open,
    unused,
    closeAfter,
    error,
    failed,
    close,
    openPages,
    complain,
    hold,
    closeUnused: () => unused.forEach((one) => close(one.id)),
    setCloseAfter(seconds) {
      const before = closeAfter;
      say("", null);
      setAfter(seconds);
      api.closeBrowsersAfter(seconds).catch((why) => {
        say("", String(why));
        setAfter(before);
      });
    },
  };
}

/** "3 browsers" */
export const browsersWords = (count: number) => `${count} ${count === 1 ? "browser" : "browsers"}`;

/** "3 pages" */
export const pagesWords = (count: number) => `${count} ${count === 1 ? "page" : "pages"}`;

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
    const step = one.doing === "step";
    return { dot: step ? "now" : "idle", words: step ? "after this step" : null, tip: step ? "Closes after this step" : "Closing" };
  }
  if (one.doing === "waiting") return { dot: "ask", words: "Waiting for you", tip: "Waiting for you" };
  if (one.doing === "step" || one.doing === "used") return { dot: "now", words: null, tip: "In use" };
  const minutes = Math.floor((now - one.used) / MIN);
  const since = minutes < 1 ? null : minutes < 60 ? `${minutes} min` : `${Math.floor(minutes / 60)} h`;
  if (one.held === "download") return { dot: "now", words: "downloading", tip: "Downloading" };
  if (one.held === "text") return { dot: "idle", words: since ? `typed text · ${since}` : "typed text", tip: since ? `Has typed text, not used for ${since}` : "Has typed text" };
  return { dot: "idle", words: since, tip: since ? `Not used for ${since}` : "Not used now" };
}
