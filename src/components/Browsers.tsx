import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import type { FocusEvent, KeyboardEvent, MouseEvent } from "react";
import { createPortal } from "react-dom";
import {
  ASK_OVER,
  browsersWords,
  CLOSE_AFTER,
  closeAfterTip,
  closeAfterWords,
  fileWords,
  heldTogether,
  isFile,
  memory,
  noPage,
  pagesOf,
  pagesWords,
  pageWords,
  splitAddress,
  standing,
  useBrowsers,
  withoutSignIn,
} from "../lib/browsers";
import type { Browsers, ListedBrowser, PageToOpen } from "../lib/browsers";
import { FILES, isMac } from "../lib/platform";
import type { PageOpened } from "../lib/types";
import { AgentLogo } from "./AgentLogo";
import { copy } from "./CopyButton";
import { Icon } from "./Icon";
import "../browsers.css";

/** How far down the Mac's own window buttons reach: they are drawn over whatever is there. */
const WINDOW_BUTTONS = 56;
/** How long a button says that it did what it is for, and that it did only some of it. */
const DONE = 1400;
const PARTLY = 4000;

/** Whether nothing has the keyboard: what had it is no longer on the page. */
const nowhere = () => !document.activeElement || document.activeElement === document.body;

/** Something that shows for a moment. */
function useMoment<T>(): [T | null, (value: T, ms: number) => void] {
  const [value, setValue] = useState<T | null>(null);
  const timer = useRef<number | undefined>(undefined);
  useEffect(() => () => window.clearTimeout(timer.current), []);
  const show = useCallback((next: T, ms: number) => {
    setValue(next);
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => setValue(null), ms);
  }, []);
  return [value, show];
}

/** What one list of the browsers does and asks. The sidebar has one, which its line shares, and Settings another. */
interface Panel {
  browsers: Browsers;
  /** What "Open all" opens: the page each is on, each once. */
  pages: PageToOpen[];
  /** The browser the user is asked about: closing it takes away the page they are asked to say yes to. */
  asking: string | null;
  ask(id: string | null): void;
  /** Whether it asks before it opens this many pages. */
  confirming: boolean;
  cancel(): void;
  /** Whether the times after which unused ones close show in the foot. */
  picking: boolean;
  pick(on: boolean): void;
  /** What came of "Open all", for a moment. */
  opened: { words: string; all: boolean } | null;
  copied: boolean;
  /** Opens every page; more than a few only once the user is `sure`. */
  openAll(sure: boolean): void;
  copyAll(): void;
  openOne(page: PageToOpen): Promise<PageOpened>;
  copyOne(url: string): Promise<boolean>;
  /** One step back: from what it asks, then from the times. False with nowhere to go back from. */
  back(): boolean;
  /** Asks nothing any more: the list closes. */
  rest(): void;
  /** What was just done, for a screen reader. */
  said: { words: string; count: number } | null;
}

function usePanel(browsers: Browsers): Panel {
  const { listed } = browsers;
  const pages = pagesOf(listed);
  const [askedOf, ask] = useState<string | null>(null);
  const [wantsAll, setWantsAll] = useState(false);
  const [picking, pick] = useState(false);
  const [opened, showOpened] = useMoment<{ words: string; all: boolean }>();
  const [copied, showCopied] = useMoment<true>();
  const [said, showSaid] = useMoment<{ words: string; count: number }>();
  const count = useRef(0);
  const opening = useRef(false);

  // What is asked goes with what it is about.
  const asking = listed.some((one) => one.id === askedOf && one.doing === "waiting" && !one.closing && !one.gone) ? askedOf : null;
  const confirming = wantsAll && pages.length > 0;
  useEffect(() => {
    if (askedOf !== asking) ask(null);
    if (wantsAll !== confirming) setWantsAll(false);
  }, [askedOf, asking, wantsAll, confirming]);

  const say = (words: string) => showSaid({ words, count: ++count.current }, PARTLY);

  async function copyText(text: string): Promise<boolean> {
    const done = await copy(text);
    if (done) say("Copied");
    else browsers.complain("Could not copy");
    return done;
  }

  return {
    browsers,
    pages,
    asking,
    ask,
    confirming,
    cancel: () => setWantsAll(false),
    picking,
    pick,
    opened,
    copied: copied !== null,
    async openAll(sure) {
      if (!pages.length || opening.current) return;
      if (pages.length > ASK_OVER && !sure) return setWantsAll(true);
      setWantsAll(false);
      opening.current = true;
      const done = (await browsers.openPages(pages)).filter((one) => one.how).length;
      opening.current = false;
      const all = done === pages.length;
      showOpened({ words: all ? `Opened ${done}` : `Opened ${done} of ${pages.length}`, all }, all ? DONE : PARTLY);
      say(all ? `Opened ${pagesWords(done)}` : `Opened ${done} of ${pagesWords(pages.length)}`);
    },
    async copyAll() {
      if (pages.length && (await copyText(pages.map(({ url }) => url).join("\n")))) showCopied(true, DONE);
    },
    async openOne(page) {
      const [one] = await browsers.openPages([page]);
      say(one.error ?? (one.how === "finder" ? `Shown in ${FILES}` : "Opened"));
      return one;
    },
    copyOne: copyText,
    back() {
      if (asking) ask(null);
      else if (confirming) setWantsAll(false);
      else if (picking) pick(false);
      else return false;
      return true;
    },
    rest() {
      ask(null);
      setWantsAll(false);
      pick(false);
    },
    said,
  };
}

/** Says what was just done to a screen reader. Always on the page, or the first thing said would not be heard. */
function Said({ panel, mark }: { panel: Panel; mark?: React.Ref<HTMLSpanElement> }) {
  return (
    <span ref={mark} className="sr-only" role="status">
      {panel.said && <span key={panel.said.count}>{panel.said.words}</span>}
    </span>
  );
}

/** Hands the keyboard on when what had it goes as a whole: `next` is where to. */
function useHandOn(gone: boolean, next: () => HTMLElement | null | undefined) {
  const ours = useRef(false);
  const to = useRef(next);
  to.current = next;
  useLayoutEffect(() => {
    if (gone && ours.current && nowhere()) to.current()?.focus({ preventScroll: true });
    if (gone) ours.current = false;
  }, [gone]);
  return {
    onFocus: () => void (ours.current = true),
    // As the whole window loses the keyboard, its own place in it stays.
    onBlur: (event: FocusEvent) => void (ours.current = document.activeElement === event.target),
  };
}

/** Words that change in place, as wide as the widest of them. */
function Swap({ now, all }: { now: string; all: string[] }) {
  return (
    <span className="hb-swap">
      <span>{now}</span>
      {all.map((words) => (
        <span key={words} className="off" aria-hidden="true">
          {words}
        </span>
      ))}
    </span>
  );
}

/** A page's address: its site whole, then as much of the rest as fits. A file by its name and folder. */
function Address({ url, address }: { url: string | null; address: string }) {
  const { site, rest } = url && isFile(url) ? { site: fileWords(url), rest: "" } : splitAddress(address);
  return (
    <span className="hb-at" title={withoutSignIn(url ?? address)}>
      {url && isFile(url) && <Icon name="file" small />}
      <span className="hb-site">{site}</span>
      {rest && <span className="hb-path">{rest}</span>}
    </span>
  );
}

/** Open and Copy for one page. */
function PageKeys({ page, address, panel }: { page: PageToOpen; address: string | null; panel: Panel }) {
  const [opened, showOpened] = useMoment<string>();
  const [copied, showCopied] = useMoment<string>();
  const opening = useRef(false);
  const words = pageWords({ url: page.url, address });
  // A file opens in its own app, which need not be the browser.
  const where = isFile(page.url) ? "" : " in your browser";

  async function open(event: MouseEvent) {
    // The second press of a double click is no second page.
    if (opening.current || event.detail > 1) return;
    opening.current = true;
    const { how } = await panel.openOne(page);
    opening.current = false;
    if (how) showOpened(how === "finder" ? `Shown in ${FILES}` : "Opened", DONE);
  }

  return (
    <>
      <button
        type="button"
        className={opened ? "hb-act open done" : "hb-act open"}
        data-act="open"
        aria-label={`Open ${words}${where}`}
        title={opened ?? `Open${where}`}
        onClick={(event) => void open(event)}
      >
        <Icon name={opened ? "check" : "external"} small />
      </button>
      <button
        type="button"
        className={copied ? "hb-act copy done" : "hb-act copy"}
        data-act="copy"
        aria-label={`Copy ${words}`}
        title={copied ?? "Copy address"}
        onClick={async () => {
          if (await panel.copyOne(page.url)) showCopied("Copied", DONE);
        }}
      >
        <Icon name={copied ? "check" : "copy"} small />
      </button>
    </>
  );
}

/**
 * One hidden browser: whose it is with a dot for how it stands, its page, and what it holds. The cell
 * at its end is one size whatever is in it, so nothing else in the row moves: Open is always there,
 * Copy and Close come where the memory was, under the pointer or the keyboard.
 */
function BrowserRow({ one, now, panel, more, onMore }: { one: ListedBrowser; now: number; panel: Panel; more: boolean; onMore(): void }) {
  const { browsers } = panel;
  const asking = panel.asking === one.id;
  const { dot, words, tip } = standing(one, now);
  const failed = browsers.failed[one.id];
  const count = one.tabs.length;

  return (
    <li className={`hb-row${asking ? " asking" : ""}${one.gone ? " gone" : ""}`} data-id={one.id}>
      <span className="hb-face" aria-hidden="true">
        <AgentLogo agent={one.agent} size={one.agent === "pi" || one.agent === "agy" ? 13 : 16} />
        {!one.gone && <i className={`hb-dot ${dot}`} title={tip} />}
      </span>
      <span className="hb-names">
        <b title={one.name}>{one.name}</b>
        <span className="hb-sub">
          {failed ? (
            <span className="no" title={failed}>
              {failed}
            </span>
          ) : one.gone ? (
            <span>Closed</span>
          ) : asking ? (
            <span>It asks you about this page</span>
          ) : (
            <>
              {one.url || !noPage(one.address) ? <Address url={one.url} address={one.address ?? ""} /> : <span className="hb-at">{noPage(one.address)}</span>}
              {count > 0 && (
                <button
                  type="button"
                  className="hb-more"
                  data-act="more"
                  aria-expanded={more}
                  aria-label={`${count} more ${count === 1 ? "tab" : "tabs"} of ${one.name}`}
                  title={`${count} more ${count === 1 ? "tab" : "tabs"}`}
                  onClick={onMore}
                >
                  +{count}
                  <Icon name="down" small />
                </button>
              )}
              {words && <span className={dot === "ask" ? "how ask" : "how"}>{words}</span>}
            </>
          )}
        </span>
      </span>
      <span className="hb-end">
        {asking ? (
          <span className="hb-ask">
            <button type="button" className="keep" data-act="keep" autoFocus onClick={() => panel.ask(null)}>
              Keep
            </button>
            <button type="button" className="sure" data-act="sure" onClick={() => browsers.close(one.id)}>
              Close
            </button>
          </span>
        ) : one.closing && !one.gone ? (
          <span className="hb-mem">Closing</span>
        ) : (
          <>
            {one.mb !== null && <span className="hb-mem gives">{one.gone ? `${memory(one.mb)} freed` : memory(one.mb)}</span>}
            <span className="hb-acts">
              {one.url && <PageKeys page={{ url: one.url, ids: [one.id] }} address={one.address} panel={panel} />}
              {!one.gone && (
                <button
                  type="button"
                  className="hb-act shut"
                  data-act="shut"
                  aria-label={`Close the browser of ${one.name}`}
                  title="Close · opens again if the agent needs it"
                  onClick={() => (one.doing === "waiting" ? panel.ask(one.id) : browsers.close(one.id))}
                >
                  <Icon name="close" small />
                </button>
              )}
            </span>
          </>
        )}
      </span>
      {more && count > 0 && !one.gone && (
        <ul className="hb-tabs" role="list" aria-label={`More tabs of ${one.name}`}>
          {one.tabs.map((tab) => (
            <li key={tab.url}>
              <Address url={tab.url} address={tab.address} />
              <span className="hb-end">
                <span className="hb-acts">
                  <PageKeys page={{ url: tab.url, ids: [one.id] }} address={tab.address} panel={panel} />
                </span>
              </span>
            </li>
          ))}
        </ul>
      )}
    </li>
  );
}

function Rows({ panel }: { panel: Panel }) {
  const { listed, hold } = panel.browsers;
  const list = useRef<HTMLUListElement>(null);
  /** The browsers whose other pages show. */
  const [more, setMore] = useState<string[]>([]);
  // "Not used for 3 min" counts on while it shows.
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    const timer = window.setInterval(() => setNow(Date.now()), 5000);
    return () => window.clearInterval(timer);
  }, []);

  // No row moves from under the pointer or the keyboard. Neither says so when the list itself goes, or
  // when the page that was opened comes over the window.
  const held = useRef({ pointer: false, keyboard: false });
  const holds = (next: { pointer?: boolean; keyboard?: boolean }) => {
    Object.assign(held.current, next);
    hold(held.current.pointer, held.current.keyboard);
  };
  useEffect(() => {
    const now = held.current;
    const away = () => {
      now.pointer = false;
      hold(false, now.keyboard);
    };
    window.addEventListener("blur", away);
    return () => {
      window.removeEventListener("blur", away);
      now.pointer = now.keyboard = false;
      hold(false, false);
    };
  }, [hold]);

  // A button that goes while it has the keyboard, with its row or without, hands it to the same one in
  // its row, else in the next row, else in the one before. Keep and Close stand where Close was.
  const last = useRef<{ button: HTMLElement; id: string; act: string } | null>(null);
  const order = useRef<string[]>([]);
  useLayoutEffect(() => {
    const ids = order.current;
    order.current = listed.map((one) => one.id);
    const was = last.current;
    if (!was || was.button.isConnected) return;
    last.current = null;
    if (!nowhere()) return;
    const at = ids.indexOf(was.id);
    const rows = new Map([...(list.current?.children ?? [])].map((row) => [(row as HTMLElement).dataset.id, row]));
    const near = [was.id, ...ids.slice(at + 1), ...ids.slice(0, Math.max(at, 0)).reverse()].map((id) => rows.get(id));
    const find = (what: string) => near.map((row) => row?.querySelector<HTMLElement>(what)).find(Boolean);
    const act = was.act === "keep" || was.act === "sure" ? "shut" : was.act;
    (find(`[data-act="${act}"]`) ?? find("button") ?? list.current?.closest<HTMLElement>('[role="dialog"]'))?.focus({ preventScroll: true });
  });

  return (
    <ul
      ref={list}
      className="hb-list"
      role="list"
      aria-label="Browsers"
      onPointerEnter={() => holds({ pointer: true })}
      onPointerMove={() => holds({ pointer: true })}
      onPointerLeave={() => holds({ pointer: false })}
      onFocus={({ target }) => {
        const id = target.closest<HTMLElement>(".hb-row")?.dataset.id;
        last.current = id && target.dataset.act ? { button: target, id, act: target.dataset.act } : null;
        holds({ keyboard: target.matches(":focus-visible") });
      }}
      onBlur={({ target, currentTarget, relatedTarget }) => {
        if (currentTarget.contains(relatedTarget)) return;
        // As the whole window loses the keyboard, its own place in it stays.
        if (document.activeElement !== target) last.current = null;
        holds({ keyboard: false });
      }}
    >
      {listed.map((one) => (
        <BrowserRow
          key={one.id}
          one={one}
          now={Math.max(now, one.used)}
          panel={panel}
          more={more.includes(one.id)}
          onMore={() => setMore(more.includes(one.id) ? more.filter((id) => id !== one.id) : [...more, one.id])}
        />
      ))}
    </ul>
  );
}

/** The keys in a list and its head: up and down to the same button of the next row, and ⌘C for a row's address. */
function onKeys(event: KeyboardEvent<HTMLElement>) {
  const here = event.target as HTMLElement;
  const { key, metaKey, ctrlKey, altKey, shiftKey } = event;
  if (key.toLowerCase() === "c" && (isMac ? metaKey && !ctrlKey : ctrlKey) && !altKey && !shiftKey) {
    const button = here.closest("li")?.querySelector<HTMLElement>(':scope > .hb-end [data-act="copy"]');
    if (!button || String(window.getSelection())) return;
    event.preventDefault();
    button.click();
    return;
  }
  if (metaKey || ctrlKey || altKey || shiftKey || here.closest('[role="radiogroup"]')) return;
  const rows = [...event.currentTarget.querySelectorAll<HTMLElement>(".hb-row")];
  const row = here.closest<HTMLElement>(".hb-row");
  const at = row ? rows.indexOf(row) : -1;
  let ways: HTMLElement[];
  if (key === "Home" || (key === "ArrowDown" && !row)) ways = rows;
  else if (key === "End" || (key === "ArrowUp" && !row)) ways = rows.reverse();
  else if (key === "ArrowDown") ways = rows.slice(at + 1);
  else if (key === "ArrowUp") ways = rows.slice(0, at).reverse();
  else return;
  event.preventDefault();
  const act = (row && here.dataset.act) || "open";
  // One that is closing has nothing to press: it is passed over.
  const to = ways.find((one) => one.querySelector("button"));
  for (const what of [`[data-act="${act}"]`, '[data-act="open"]', "button"]) {
    const button = to?.querySelector<HTMLElement>(what);
    if (button) return button.focus();
  }
}

/** The head of a list: what it is, and its pages all at once. It asks there before it opens many. */
function BrowsersHead({ panel, title, sum }: { panel: Panel; title: string; sum?: string }) {
  const { pages, opened, copied, confirming } = panel;
  const head = useRef<HTMLDivElement>(null);
  const count = pages.length;
  const asked = useRef(confirming);
  // Cancel has the keyboard while it asks, also as the list opens to ask; after that the button it came from.
  useLayoutEffect(() => {
    const was = asked.current;
    asked.current = confirming;
    const button = (act: string) => head.current?.querySelector<HTMLElement>(`[data-act="${act}"]`);
    if (confirming) button("cancel")?.focus({ preventScroll: true });
    else if (was && nowhere()) (button("openall") ?? button("copyall"))?.focus({ preventScroll: true });
  }, [confirming]);

  if (confirming)
    return (
      <div key="asks" ref={head} className="hb-head" role="group" aria-label={`Open ${pagesWords(count)}?`}>
        <span className="hb-title">Open {pagesWords(count)}?</span>
        <span className="hb-grow" />
        <button type="button" className="hb-btn" data-act="cancel" onClick={panel.cancel}>
          Cancel
        </button>
        <button type="button" className="hb-btn go" onClick={(event) => event.detail < 2 && panel.openAll(true)}>
          <Icon name="external" small />
          Open {count}
        </button>
      </div>
    );
  const open = `Open ${pagesWords(count)}`;
  const addresses = count === 1 ? "Copy address" : `Copy ${count} addresses`;
  return (
    <div key="head" ref={head} className="hb-head">
      <span className="hb-title">{title}</span>
      {sum && <span className="sum">{sum}</span>}
      <span className="hb-grow" />
      {/* One page has its own Open in its row, always in sight. */}
      {count > 1 && (
        <button type="button" className="hb-btn go" data-act="openall" title={`${open} in your browser`} onClick={(event) => event.detail < 2 && panel.openAll(false)}>
          <Icon name={opened ? (opened.all ? "check" : "alert") : "external"} small />
          <Swap now={opened?.words ?? open} all={[open, `Opened ${count} of ${count}`]} />
        </button>
      )}
      {count > 0 && (
        <button type="button" className="hb-btn" data-act="copyall" aria-label={addresses} title={addresses} onClick={panel.copyAll}>
          <Icon name={copied ? "check" : "copy"} small />
          <Swap now={copied ? "Copied" : "Copy"} all={["Copied"]} />
        </button>
      )}
    </div>
  );
}

/**
 * After how long an unused one closes. The arrows only move: a time takes effect once it is pressed,
 * as a short one closes browsers at once.
 */
function Times({ browsers, className, label, labelledBy, onPicked }: { browsers: Browsers; className: string; label?: string; labelledBy?: string; onPicked?(): void }) {
  const known = CLOSE_AFTER.some(({ seconds }) => seconds === browsers.closeAfter);
  function onKeyDown(event: KeyboardEvent<HTMLDivElement>) {
    const step = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[event.key];
    if (!step) return;
    event.preventDefault();
    const all = [...event.currentTarget.children] as HTMLElement[];
    all[(all.indexOf(event.target as HTMLElement) + step + all.length) % all.length].focus();
  }
  return (
    <div className={className} role="radiogroup" aria-label={label} aria-labelledby={labelledBy} onKeyDown={onKeyDown}>
      {CLOSE_AFTER.map(({ seconds, words }, at) => {
        const on = browsers.closeAfter === seconds;
        return (
          <button
            key={seconds}
            type="button"
            role="radio"
            aria-checked={on}
            tabIndex={on || (!known && at === 0) ? 0 : -1}
            onClick={() => {
              browsers.setCloseAfter(seconds);
              onPicked?.();
            }}
          >
            {words}
          </button>
        );
      })}
    </div>
  );
}

/**
 * The line over the projects' foot while hidden browsers are open: how many, and what they hold in
 * memory. It opens the list of them, where each can be opened, copied and closed; the button at its
 * end opens all their pages in the user's own browser.
 */
export function BrowsersLine() {
  const browsers = useBrowsers();
  return browsers && <Line browsers={browsers} />;
}

function Line({ browsers }: { browsers: Browsers }) {
  const panel = usePanel(browsers);
  const [open, setOpen] = useState(false);
  const mark = useRef<HTMLSpanElement>(null);
  const frame = useRef<HTMLDivElement>(null);
  const none = !browsers.listed.length;
  const count = panel.pages.length;
  const { opened } = panel;

  function shut() {
    setOpen(false);
    panel.rest();
  }
  // With the last one gone there is nothing to list, and the keyboard goes to what is next in the column.
  useEffect(() => {
    if (none) setOpen(false);
  }, [none]);
  const keyboard = useHandOn(none, () => {
    for (let next = mark.current?.nextElementSibling; next; next = next.nextElementSibling) {
      const button = next.matches("button") ? next : next.querySelector("button:not(:disabled)");
      if (button instanceof HTMLElement) return button;
    }
  });

  const held = heldTogether(browsers.open);
  return (
    <>
      <Said panel={panel} mark={mark} />
      {!none && (
        <div ref={frame} className="hb-line" {...keyboard}>
          <button
            type="button"
            className="hb-line-list"
            aria-haspopup="dialog"
            aria-expanded={open}
            title="Hidden browsers the agents have open"
            onClick={() => (open ? shut() : setOpen(true))}
          >
            <Icon name="globe" small />
            <span className="words">{browsers.open.length ? browsersWords(browsers.open.length) : "Browsers closed"}</span>
            <span className="dots" aria-hidden="true">
              {browsers.open.slice(0, 6).map((one) => (
                <i key={one.id} className={`hb-dot ${standing(one, Date.now()).dot}`} />
              ))}
            </span>
            {held && <span className="mem">{held}</span>}
          </button>
          {browsers.open.length > 0 && (
            <button
              type="button"
              className="hb-line-open"
              disabled={!count}
              aria-label={`Open ${pagesWords(count)} in your browser`}
              title={opened?.words ?? (count ? `Open ${pagesWords(count)} in your browser` : "No page to open")}
              onClick={(event) => {
                if (event.detail > 1) return;
                // It asks about many in the list's head.
                if (count > ASK_OVER) setOpen(true);
                panel.openAll(false);
              }}
            >
              <Icon name={opened ? (opened.all ? "check" : "alert") : "external"} small />
            </button>
          )}
          {open && <BrowsersList panel={panel} line={frame} onClose={shut} />}
        </div>
      )}
    </>
  );
}

/** The list the line opens, drawn over the window: it is wider than the column. */
function BrowsersList({ panel, line, onClose }: { panel: Panel; line: React.RefObject<HTMLElement | null>; onClose(): void }) {
  const { browsers } = panel;
  const box = useRef<HTMLDivElement>(null);
  const [place, setPlace] = useState<{ left: number; bottom: number; maxHeight: number } | null>(null);
  const latest = useRef({ back: panel.back, onClose });
  latest.current = { back: panel.back, onClose };

  useLayoutEffect(() => {
    const put = () => {
      const at = line.current?.getBoundingClientRect();
      if (!at) return;
      const most = Math.max(8, window.innerWidth - (box.current?.offsetWidth ?? 0) - 8);
      const bottom = Math.round(window.innerHeight - at.top + 6);
      setPlace({ left: Math.min(most, Math.max(8, Math.round(at.left))), bottom, maxHeight: Math.max(180, window.innerHeight - bottom - WINDOW_BUTTONS) });
    };
    put();
    window.addEventListener("resize", put);
    return () => window.removeEventListener("resize", put);
  }, [line]);

  // The keys come here, unless a question in it has them already, and go back to the line unless they
  // were taken elsewhere meanwhile.
  useLayoutEffect(() => {
    const own = box.current;
    const back = line.current?.querySelector<HTMLElement>(".hb-line-list");
    if (!own?.contains(document.activeElement)) own?.focus({ preventScroll: true });
    return () => {
      if (own?.contains(document.activeElement) || nowhere()) back?.focus({ preventScroll: true });
    };
  }, [line]);

  useEffect(() => {
    const away = (event: PointerEvent) => {
      const to = event.target as Node;
      // The line closes the list itself, on its click.
      if (!box.current?.contains(to) && !line.current?.contains(to)) latest.current.onClose();
    };
    const key = (event: globalThis.KeyboardEvent) => {
      if (event.key !== "Escape") return;
      // Escape goes one step back in the list, then closes it, and not Settings behind it.
      event.preventDefault();
      event.stopPropagation();
      if (!latest.current.back()) latest.current.onClose();
    };
    window.addEventListener("pointerdown", away, true);
    window.addEventListener("keydown", key, true);
    return () => {
      window.removeEventListener("pointerdown", away, true);
      window.removeEventListener("keydown", key, true);
    };
  }, [line]);

  const sum = [browsers.open.length || null, heldTogether(browsers.open)].filter(Boolean).join(" · ");
  return createPortal(
    <div ref={box} className="hb-pop" role="dialog" aria-label="Hidden browsers" tabIndex={-1} style={place ?? { opacity: 0 }} onKeyDown={onKeys}>
      <BrowsersHead panel={panel} title="Browsers" sum={sum} />
      <Rows panel={panel} />
      <BrowsersFoot panel={panel} />
    </div>,
    document.body,
  );
}

function BrowsersFoot({ panel }: { panel: Panel }) {
  const { browsers, picking, pick } = panel;
  const foot = useRef<HTMLDivElement>(null);
  const was = useRef(picking);
  // The times take the chip's place, and the keyboard with it.
  useLayoutEffect(() => {
    if (was.current === picking) return;
    was.current = picking;
    const to = foot.current?.querySelector<HTMLElement>(picking ? '[role="radio"][tabindex="0"]' : ".hb-chip");
    if (picking || nowhere()) to?.focus({ preventScroll: true });
  }, [picking]);
  return (
    <div ref={foot} className="hb-foot">
      {picking ? (
        <Times browsers={browsers} className="hb-after" label="Close unused ones after" onPicked={() => pick(false)} />
      ) : (
        <button type="button" className="hb-chip" title={closeAfterTip(browsers.closeAfter)} onClick={() => pick(true)}>
          <Icon name="clock" small />
          {closeAfterWords(browsers.closeAfter)}
        </button>
      )}
      <span className="hb-said" role="alert" title={browsers.error ?? undefined}>
        {browsers.error}
      </span>
      {!picking && browsers.unused.length > 0 && (
        <button type="button" className="hb-btn band" onClick={browsers.closeUnused}>
          Close {browsers.unused.length} unused
        </button>
      )}
    </div>
  );
}

/** The line under the browser's name in Settings: "2 browsers open · 529 MB". */
export function BrowsersSum({ browsers }: { browsers: Browsers }) {
  const held = heldTogether(browsers.open);
  const words = browsers.open.length ? `${browsersWords(browsers.open.length)} open` : "None open";
  return <span className="set-sub hb-total">{held ? `${words} · ${held}` : words}</span>;
}

/** What Settings has of the hidden browsers: after how long an unused one closes, and those open now. */
export function BrowsersSettings({ browsers }: { browsers: Browsers }) {
  const panel = usePanel(browsers);
  const times = useRef<HTMLDivElement>(null);
  const none = !browsers.listed.length;
  const keyboard = useHandOn(none, () => times.current?.querySelector<HTMLElement>('[role="radio"][tabindex="0"]'));

  // Escape takes back what the list asks, before it leaves Settings. An open list over the page goes first.
  const back = useRef(panel.back);
  back.current = panel.back;
  useEffect(() => {
    const key = (event: globalThis.KeyboardEvent) => {
      if (event.key !== "Escape" || document.querySelector(".hb-pop") || !back.current()) return;
      event.preventDefault();
      event.stopPropagation();
    };
    window.addEventListener("keydown", key, true);
    return () => window.removeEventListener("keydown", key, true);
  }, []);

  const error = browsers.error && (
    <span className="hb-said" role="alert">
      {browsers.error}
    </span>
  );
  return (
    <>
      <div ref={times} className="set-row slim" data-find="browser-after">
        <Said panel={panel} />
        <span className="set-label" id="set-browsers-after">
          Close unused after
        </span>
        <Times browsers={browsers} className="set-seg" labelledBy="set-browsers-after" />
      </div>
      {none ? (
        error && <div className="set-row slim hb-error">{error}</div>
      ) : (
        <div className="hb-set" onKeyDown={onKeys} {...keyboard}>
          <BrowsersHead panel={panel} title="Open now" />
          <Rows panel={panel} />
          {error && <div className="hb-foot">{error}</div>}
        </div>
      )}
    </>
  );
}
