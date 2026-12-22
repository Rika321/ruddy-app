import { memo, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { CSSProperties, KeyboardEvent, PointerEvent as ReactPointerEvent, RefObject, WheelEvent } from "react";
import { createPortal } from "react-dom";
import { GOAL_TOP, type Going } from "../lib/follow";
import { keys } from "../lib/platform";
import { prefs } from "../lib/prefs";
import { around, dayOf, DOTS, firstDot, holds, LEAST, type NavTurn } from "../lib/turnNav";
import { clock } from "../lib/turns";
import { Icon } from "./Icon";
import "../turnnav.css";

// The rail of your messages down the thread's left edge (C of the turn-nav mock): a dot for each,
// a card for the one pointed at, and the whole list, with a filter, from the button under them.
// Pinned, on a pane with room, the list is a column beside the thread and the dots give way to it.

/** How far apart the dots are. */
const PITCH = 18;
/** The narrowest conversation the list can be pinned beside. */
const PIN_ROOM = 880;
/** From here on there is room outside the lane, and the strip is wider to hit. */
const ROOMY = 900;
/** The tallest the list grows, and what it keeps off the edges of the thread. */
const LIST_MAX = 520;
const EDGE = 8;
/** What the Latest button takes at the thread's foot, where a narrow pane puts it under the list. */
const LATEST = 54;
/** Crossing the rail on the way elsewhere shows nothing; leaving it gives time to cross to the card. */
const OPEN_MS = 90;
const CLOSE_MS = 160;
const LANDED_MS = 1500;
const PINNED = "ruddy:turn-list-pinned";

const FIELDS = "input, textarea, select, [contenteditable]";
const composing = (event: KeyboardEvent) => event.nativeEvent.isComposing || event.keyCode === 229;

interface Props {
  turns: NavTurn[];
  /** The thread's scrolling box. What this draws lies over it, in the same frame. */
  box: RefObject<HTMLDivElement | null>;
  /** What is in it: each message is found by its `data-msg`. */
  list: RefObject<HTMLDivElement | null>;
  going: Going;
  /** Back to the newest words, as the Latest button does. */
  onLatest(): void;
  /** Where the pinned list goes: a column of the conversation. */
  dock: HTMLElement | null;
}

export const TurnNav = memo(function TurnNav({ turns, box, list, going, onLatest, dock }: Props) {
  const [size, setSize] = useState({ height: 0, width: 0, pane: 0 });
  /** The message being read, by its id. */
  const [activeId, setActiveId] = useState<string | null>(null);
  const [hot, setHot] = useState<number | null>(null);
  const [peek, setPeek] = useState<number | null>(null);
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const [pinned, setPinned] = useState(() => prefs.getItem(PINNED) === "1");
  const [focused, setFocused] = useState<number | null>(null);

  const count = turns.length;
  const found = turns.findIndex((turn) => turn.id === activeId);
  const active = found < 0 ? count - 1 : found;
  const roomy = size.width >= ROOMY;
  const canPin = size.pane >= PIN_ROOM;
  const docked = pinned && canPin && dock !== null;
  // A box over the thread leaves it little height: then there are fewer dots, or none.
  const shown = Math.min(count, DOTS, Math.floor((size.height - 86) / PITCH));
  const railed = !docked && shown >= Math.min(count, 5);
  const start = firstDot(count, shown, focused ?? active);

  const win = useRef<HTMLDivElement>(null);
  const card = useRef<HTMLDivElement>(null);
  const pop = useRef<HTMLDivElement>(null);
  const button = useRef<HTMLButtonElement>(null);
  const find = useRef<HTMLInputElement>(null);

  // --- Which message is being read ---------------------------------------------------------

  /** Each message on the page, in order. */
  const marks = useRef<{ id: string; el: HTMLElement }[]>([]);
  /**
   * A jump names its message until the reader scrolls: near the thread's end a short turn cannot
   * reach the reading line, and the rail would name a neighbour of the one that was asked for.
   */
  const held = useRef<string | null>(null);
  /** The message being read and how far it stood under the view's top: kept when the lane changes width. */
  const place = useRef<{ el: HTMLElement; top: number } | null>(null);
  const latest = useRef({ turns, active });
  latest.current = { turns, active };

  const gather = useCallback(() => {
    const by = new Map<string, HTMLElement>();
    for (const el of list.current?.querySelectorAll<HTMLElement>("[data-msg]") ?? []) by.set(el.dataset.msg!, el);
    marks.current = latest.current.turns.flatMap(({ id }) => {
      const el = by.get(id);
      return el ? [{ id, el }] : [];
    });
  }, [list]);

  const read = useCallback(() => {
    const view = box.current;
    if (!view) return;
    if (marks.current.some(({ el }) => !el.isConnected)) gather();
    const all = marks.current;
    if (!all.length) return;
    const frame = view.getBoundingClientRect().top;
    const topOf = (at: number) => all[at].el.getBoundingClientRect().top - frame;
    // A view kept to the thread's end, or on its way there, is on the last message.
    const following = going.following();
    if (following) held.current = null;
    let at = following ? all.length - 1 : held.current === null ? -1 : all.findIndex(({ id }) => id === held.current);
    if (at < 0) {
      // The last message over a line 30% down the view. In the first screenful the line comes down
      // from the top, and in the last it goes on to the foot, so short turns there get their moment.
      const height = view.clientHeight;
      const left = view.scrollHeight - view.scrollTop - height;
      const line = Math.max(Math.min(height * 0.3, view.scrollTop + 24), height - left - 4);
      let low = 0;
      let high = all.length - 1;
      while (low < high) {
        const mid = (low + high + 1) >> 1;
        if (topOf(mid) <= line) low = mid;
        else high = mid - 1;
      }
      at = low;
    }
    place.current = { el: all[at].el, top: topOf(at) };
    setActiveId(all[at].id);
  }, [box, gather, going]);

  useLayoutEffect(() => {
    gather();
    read();
  }, [turns, gather, read]);

  useEffect(() => {
    const view = box.current;
    const lane = list.current;
    const area = view?.parentElement;
    const pane = area?.closest<HTMLElement>(".conversation");
    if (!view || !lane || !area || !pane) return;
    let queued = 0;
    const soon = () => {
      if (!queued) queued = requestAnimationFrame(() => ((queued = 0), read()));
    };
    const byHand = () => {
      held.current = null;
    };
    const onKey = (event: globalThis.KeyboardEvent) => {
      if (!event.altKey && /^(Arrow(Up|Down)|Page(Up|Down)|Home|End| )$/.test(event.key)) byHand();
    };
    // Only a press on the scroll bar scrolls.
    const onPress = (event: PointerEvent) => {
      if (event.target === view && event.offsetX > view.clientWidth) byHand();
    };
    const measure = () => {
      const now = { height: area.clientHeight, width: area.clientWidth, pane: pane.clientWidth };
      setSize((was) => (was.height === now.height && was.width === now.width && was.pane === now.pane ? was : now));
    };
    const sizes = new ResizeObserver(() => {
      measure();
      soon();
    });
    for (const el of [area, pane, lane]) sizes.observe(el);
    measure();
    view.addEventListener("scroll", soon, { passive: true });
    view.addEventListener("wheel", byHand, { passive: true });
    view.addEventListener("touchmove", byHand, { passive: true });
    view.addEventListener("keydown", onKey);
    view.addEventListener("pointerdown", onPress);
    return () => {
      cancelAnimationFrame(queued);
      sizes.disconnect();
      view.removeEventListener("scroll", soon);
      view.removeEventListener("wheel", byHand);
      view.removeEventListener("touchmove", byHand);
      view.removeEventListener("keydown", onKey);
      view.removeEventListener("pointerdown", onPress);
    };
  }, [box, list, read]);

  // --- Going to one ------------------------------------------------------------------------

  const landing = useRef<{ el: HTMLElement; timer: number } | null>(null);
  const unland = useCallback(() => {
    if (!landing.current) return;
    window.clearTimeout(landing.current.timer);
    landing.current.el.classList.remove("tn-landed");
    landing.current = null;
  }, []);
  useEffect(() => unland, [unland]);

  const go = useCallback(
    (at: number) => {
      const id = latest.current.turns[at]?.id;
      gather();
      const el = marks.current.find((mark) => mark.id === id)?.el;
      if (!id || !el) return;
      held.current = id;
      setActiveId(id);
      unland();
      going.goTo(el, at === latest.current.turns.length - 1, () => {
        unland();
        el.classList.add("tn-landed");
        landing.current = { el, timer: window.setTimeout(unland, LANDED_MS) };
      });
    },
    [gather, going, unland],
  );

  /** From the middle of a long reply, up goes to that turn's own message first, as a player's Back does. */
  const step = useCallback(
    (by: 1 | -1) => {
      const at = latest.current.active;
      const now = place.current;
      const top = now && box.current ? now.el.getBoundingClientRect().top - box.current.getBoundingClientRect().top : GOAL_TOP;
      if (by < 0 && top < GOAL_TOP - 24) return go(at);
      if (by > 0 && at >= latest.current.turns.length - 1) return onLatest();
      go(Math.max(0, at + by));
    },
    [box, go, onLatest],
  );

  // --- Pointing: the card ------------------------------------------------------------------

  const opening = useRef(0);
  const closing = useRef(0);
  const pointer = useRef<{ x: number; y: number } | null>(null);
  /** The last mark was pressed: its card stays away until the pointer goes to another. */
  const muted = useRef<number | null>(null);

  const stop = useCallback(() => {
    window.clearTimeout(opening.current);
    window.clearTimeout(closing.current);
    opening.current = closing.current = 0;
  }, []);
  const unpoint = useCallback(() => {
    stop();
    setPeek(null);
    setHot(null);
  }, [stop]);
  useEffect(() => stop, [stop]);

  /** The mark at this height: worked out, so no gap between two of them lets go of the card. */
  function markAt(y: number): number {
    const top = win.current?.getBoundingClientRect().top ?? 0;
    return start + Math.max(0, Math.min(shown - 1, Math.floor((y - top) / PITCH)));
  }

  function point(at: number, now = false) {
    window.clearTimeout(closing.current);
    closing.current = 0;
    setHot(at);
    if (muted.current === at) return;
    muted.current = null;
    if (peek !== null || now) return setPeek(at);
    window.clearTimeout(opening.current);
    opening.current = window.setTimeout(() => setPeek(at), OPEN_MS);
  }

  function leave() {
    pointer.current = null;
    muted.current = null;
    stop();
    setHot(null);
    closing.current = window.setTimeout(unpoint, CLOSE_MS);
  }

  function onMove(event: ReactPointerEvent) {
    // Marks that slide under a still pointer are not pointed at anew.
    if (event.pointerType === "touch" || (pointer.current?.x === event.clientX && pointer.current.y === event.clientY)) return;
    pointer.current = { x: event.clientX, y: event.clientY };
    const at = markAt(event.clientY);
    if (at !== hot || peek === null) point(at);
  }

  // The dots slid under the pointer: it is on another one now.
  useLayoutEffect(() => {
    if (!pointer.current) return;
    const at = markAt(pointer.current.y);
    setHot(at);
    if (muted.current !== null) muted.current = at;
    else setPeek((was) => (was === null ? null : at));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [start]);

  // The window lost the pointer, or the rail went away under it: nothing is pointed at.
  useEffect(() => {
    window.addEventListener("blur", unpoint);
    return () => window.removeEventListener("blur", unpoint);
  }, [unpoint]);
  useEffect(() => {
    pointer.current = null;
    if (!railed) unpoint();
  }, [railed, unpoint]);

  // Level with its dot, inside the thread's frame.
  const foot = size.height - (roomy ? EDGE : LATEST);
  const railHeight = shown * PITCH;
  useLayoutEffect(() => {
    const el = card.current;
    if (!el || peek === null) return;
    // The dots and the button under them are centred together.
    const middle = (size.height - railHeight - 30) / 2 + (peek - start + 0.5) * PITCH;
    el.style.top = `${Math.round(Math.max(EDGE, Math.min(middle - el.offsetHeight / 2, foot - el.offsetHeight)))}px`;
  }, [peek, start, size.height, railHeight, foot]);

  /** The rail lies beside the thread, not in it: a wheel over it still scrolls it. */
  function onWheel(event: WheelEvent) {
    held.current = null;
    going.wheel(event.deltaMode === 1 ? event.deltaY * 16 : event.deltaY);
  }

  // --- The dots by keys: one stop for Tab, arrows between them -----------------------------

  function onRailKey(event: KeyboardEvent) {
    if (event.altKey || event.metaKey || event.ctrlKey) return;
    const at = focused ?? active;
    if (event.key === "Escape" && peek !== null) {
      event.preventDefault();
      event.stopPropagation();
      return unpoint();
    }
    const to = { ArrowUp: at - 1, ArrowDown: at + 1, Home: 0, End: count - 1 }[event.key];
    if (to === undefined) return;
    event.preventDefault();
    if (turns[to]) win.current?.querySelectorAll<HTMLElement>(".tn-mark")[to]?.focus({ preventScroll: true });
  }

  // --- The list ----------------------------------------------------------------------------

  /** Where the keys were when the list opened: they go back there. */
  const before = useRef<HTMLElement | null>(null);
  const openList = useCallback(() => {
    unpoint();
    const had = document.activeElement;
    before.current = had instanceof HTMLElement && had !== document.body && had !== button.current ? had : null;
    setQuery("");
    setOpen(true);
  }, [unpoint]);
  const closeList = useCallback((refocus: boolean) => {
    setOpen(false);
    if (refocus && before.current?.isConnected) before.current.focus({ preventScroll: true });
  }, []);

  const listed = open && !docked && count >= LEAST;
  useLayoutEffect(() => {
    if (listed) find.current?.focus({ preventScroll: true });
  }, [listed]);

  // Opened, it stands in the middle. Its top stays there while the filter makes it shorter, so the
  // field typed in does not move; and it is cut to what is under it when the thread's frame shrinks.
  const [top, setTop] = useState(EDGE);
  useLayoutEffect(() => {
    if (!listed || !pop.current || query) return;
    const rows = pop.current.querySelector<HTMLElement>(".tn-rows");
    const whole = Math.min(LIST_MAX, pop.current.offsetHeight + (rows ? rows.scrollHeight - rows.clientHeight : 0));
    setTop(Math.round(Math.max(EDGE, (foot + EDGE - whole) / 2)));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [listed, foot, count]);

  useEffect(() => {
    if (!listed) return;
    const onDown = (event: PointerEvent) => {
      const at = event.target as Node;
      if (!pop.current?.contains(at) && !button.current?.contains(at)) closeList(false);
    };
    document.addEventListener("pointerdown", onDown, true);
    return () => document.removeEventListener("pointerdown", onDown, true);
  }, [listed, closeList]);

  function pin(on: boolean) {
    prefs.setItem(PINNED, on ? "1" : "0");
    setPinned(on);
    setOpen(false);
    setQuery("");
    if (on) requestAnimationFrame(() => find.current?.focus({ preventScroll: true }));
  }

  // The column takes room from the lane, or gives it back, and its words are laid out anew:
  // what was being read stays where it was.
  const wasDocked = useRef(docked);
  useLayoutEffect(() => {
    if (wasDocked.current === docked) return;
    wasDocked.current = docked;
    const was = place.current;
    const view = box.current;
    if (was?.el.isConnected && view) going.shift(was.el.getBoundingClientRect().top - view.getBoundingClientRect().top - was.top);
    read();
  }, [docked, box, going, read]);

  // --- Keys of the window ------------------------------------------------------------------

  const now = { step, docked, railed, listed, openList, closeList };
  const act = useRef(now);
  act.current = now;
  const enough = count >= LEAST;
  useEffect(() => {
    if (!enough) return;
    const onKey = (event: globalThis.KeyboardEvent) => {
      if (!event.altKey || event.metaKey || event.ctrlKey || event.shiftKey || event.isComposing || event.defaultPrevented) return;
      const target = event.target instanceof Element ? event.target : null;
      const { step, docked, listed, openList, closeList } = act.current;
      const own = Boolean(target?.closest(".tn-list"));
      if (!own && target?.closest('dialog, [role="dialog"], [role="menu"], .review')) return;
      // Alt and J types a letter of its own on a Mac, so the key is known by its place.
      if (event.code === "KeyJ") {
        event.preventDefault();
        if (docked) find.current?.focus({ preventScroll: true });
        else if (listed) closeList(true);
        else openList();
        return;
      }
      if (event.key !== "ArrowUp" && event.key !== "ArrowDown") return;
      // In a field with words the arrows are the field's own: ⌥↑ goes to the paragraph's start.
      const field = target?.closest<HTMLInputElement | HTMLTextAreaElement>(FIELDS);
      if (field && !own && !(field.matches(".composer textarea") && field.value === "")) return;
      event.preventDefault();
      if (listed) closeList(true);
      step(event.key === "ArrowUp" ? -1 : 1);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [enough]);

  if (!enough) return null;

  const pick = (at: number) => {
    if (!docked) closeList(true);
    go(at);
  };
  const rows = (
    <TurnList
      turns={turns}
      active={active}
      query={query}
      find={find}
      docked={docked}
      canPin={canPin}
      onQuery={setQuery}
      onPick={pick}
      onPin={() => pin(!docked)}
      onClose={() => closeList(true)}
      onHot={docked ? undefined : setHot}
    />
  );
  const shows = peek === null ? undefined : turns[peek];

  return (
    <>
      {railed && (
        <nav className={roomy ? "tn-rail roomy" : "tn-rail"} aria-label="Your messages" onWheel={onWheel}>
          <div
            ref={win}
            className="tn-window"
            style={{ height: railHeight, "--pitch": `${PITCH}px` } as CSSProperties}
            // A press leaves the keys where they are, as in the reply box.
            onMouseDown={(event) => event.preventDefault()}
            onPointerMove={onMove}
            onPointerLeave={leave}
            onPointerCancel={leave}
            onKeyDown={onRailKey}
            onBlur={(event) => {
              if (event.currentTarget.contains(event.relatedTarget)) return;
              setFocused(null);
              if (!pointer.current) unpoint();
            }}
          >
            <div className="tn-track" style={{ transform: `translateY(${-start * PITCH}px)` }}>
              {turns.map((turn, at) => {
                const out = at < start || at >= start + shown;
                // At an end with more past it the dots get smaller.
                const from = Math.min(start > 0 ? at - start : 9, start + shown < count ? start + shown - 1 - at : 9);
                return (
                  <button
                    key={turn.id}
                    type="button"
                    className={["tn-mark", at === hot && "hot", hot !== null && Math.abs(at - hot) === 1 && "near", out && "out", from === 0 && "last", from === 1 && "second"].filter(Boolean).join(" ")}
                    tabIndex={at === (focused ?? active) ? 0 : -1}
                    aria-current={at === active || undefined}
                    aria-label={`${at + 1} of ${count}: ${turn.words.slice(0, 80)}`}
                    onFocus={(event) => {
                      if (!event.currentTarget.matches(":focus-visible")) return;
                      setFocused(at);
                      muted.current = null;
                      point(at, true);
                    }}
                    onClick={(event) => {
                      // By the pointer, the mark it is level with; by keys, the one they are on.
                      const to = event.detail > 0 ? markAt(event.clientY) : at;
                      unpoint();
                      // Its card lets go, so the message it lands on is in sight.
                      muted.current = event.detail > 0 ? to : null;
                      go(to);
                    }}
                  >
                    <i />
                  </button>
                );
              })}
            </div>
          </div>
          <button
            ref={button}
            type="button"
            className="tn-open"
            aria-label="All your messages"
            aria-expanded={listed}
            title={`All your messages  ${keys("⌥J")}`}
            // The keys stay where they are, to go back to once the list closes.
            onMouseDown={(event) => event.preventDefault()}
            onPointerEnter={unpoint}
            onClick={() => (listed ? closeList(true) : openList())}
          >
            <Icon name="others" small />
          </button>
        </nav>
      )}
      {railed && !listed && shows && (
        <div
          ref={card}
          className={roomy ? "tn-peek roomy" : "tn-peek"}
          onPointerEnter={() => {
            stop();
            setHot(peek);
          }}
          onPointerLeave={leave}
          onWheel={onWheel}
          onClick={() => {
            const to = peek!;
            unpoint();
            go(to);
          }}
        >
          {shows.files.length > 0 && (
            <div className="tn-files">
              <span className="tn-pill" title={shows.files.map((file) => file.name).join("\n")}>
                <Icon name={shows.files[0].image ? "image" : "paperclip"} small />
                <span>{shows.files[0].name}</span>
              </span>
              {shows.files.length > 1 && <span className="tn-more">+{shows.files.length - 1}</span>}
            </div>
          )}
          {shows.words !== shows.files.map((file) => file.name).join(", ") && <div className="tn-words">{shows.words}</div>}
          <div className="tn-line">
            <span>
              {peek! + 1} of {count}
            </span>
            <time>{clock(shows.at)}</time>
          </div>
        </div>
      )}
      {listed && (
        <div ref={pop} className={roomy ? "tn-list float roomy" : "tn-list float"} role="dialog" aria-label="Your messages" style={{ top, maxHeight: Math.max(120, Math.min(LIST_MAX, foot - top)) }}>
          {rows}
        </div>
      )}
      {docked && createPortal(<div className="tn-list docked">{rows}</div>, dock)}
    </>
  );
});

interface ListProps {
  turns: NavTurn[];
  active: number;
  query: string;
  find: RefObject<HTMLInputElement | null>;
  docked: boolean;
  canPin: boolean;
  onQuery(query: string): void;
  onPick(at: number): void;
  onPin(): void;
  onClose(): void;
  onHot?(at: number | null): void;
}

/** Every message on a row of its own under its day, with a field that finds one. */
function TurnList({ turns, active, query, find, docked, canPin, onQuery, onPick, onPin, onClose, onHot }: ListProps) {
  const body = useRef<HTMLDivElement>(null);
  /** What is in the field. While a word is being composed (Chinese, Japanese) nothing is looked for yet. */
  const [typed, setTyped] = useState(query);
  const busy = useRef(false);
  /** The row the arrows are on, by its place among those found. */
  const [cursor, setCursor] = useState(-1);
  useEffect(() => setTyped(query), [query]);

  const days = useMemo(() => {
    const out: { day: string; rows: { turn: NavTurn; at: number }[] }[] = [];
    turns.forEach((turn, at) => {
      if (query && !holds(turn, query)) return;
      const day = dayOf(turn.at);
      if (out[out.length - 1]?.day !== day) out.push({ day, rows: [] });
      out[out.length - 1].rows.push({ turn, at });
    });
    return out;
  }, [turns, query]);
  // Under its day each message shows the time alone, as this computer writes it (9:41, 10:41 PM,
  // 上午10:41). The longest sets the column's width, so what stands before it lines up.
  const wide = useMemo(() => Math.max(0, ...turns.map((turn) => [...clock(turn.at, turn.at)].reduce((sum, ch) => sum + (ch > "\u2e80" ? 1.7 : 1), 0))), [turns]);
  const found = days.flatMap(({ rows }) => rows.map(({ at }) => at));

  function look(words: string) {
    setTyped(words);
    if (busy.current) return;
    const next = words.trim();
    if (next === query) return;
    onQuery(next);
    setCursor(next ? 0 : -1);
  }

  /** Brings a row into the list's sight, clear of the day held over it; in its middle when it opens. */
  const reveal = useCallback((at: number, middle = false) => {
    const view = body.current;
    const row = view?.querySelector<HTMLElement>(`[data-at="${at}"]`);
    if (!view || !row) return;
    const over = 32;
    const top = row.getBoundingClientRect().top - view.getBoundingClientRect().top;
    const bottom = top + row.offsetHeight;
    if (middle) view.scrollTop += top - (view.clientHeight - row.offsetHeight) / 2;
    else if (top < over) view.scrollTop += top - over;
    else if (bottom > view.clientHeight - 6) view.scrollTop += bottom - view.clientHeight + 6;
  }, []);

  // It opens on the message being read, and goes back to it when the field is cleared.
  useLayoutEffect(() => {
    if (!query) reveal(active, true);
    else if (body.current) body.current.scrollTop = 0;
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [query, reveal]);
  // Beside the thread it keeps up with the reading, unless the pointer is choosing in it.
  useLayoutEffect(() => {
    if (docked && !query && !body.current?.matches(":hover")) reveal(active);
  }, [docked, query, active, reveal]);

  function onKeyDown(event: KeyboardEvent<HTMLInputElement>) {
    // The Enter and the arrows that pick a word belong to the input method. WebKit ends the word
    // before it sends that Enter, and marks it with the code 229 alone.
    if (composing(event) || event.altKey) return;
    if ((event.key === "ArrowDown" || event.key === "ArrowUp") && found.length) {
      event.preventDefault();
      const by = event.key === "ArrowDown" ? 1 : -1;
      const from = cursor >= 0 ? cursor : found.indexOf(active);
      const next = (from + by + found.length) % found.length;
      setCursor(next);
      reveal(found[next]);
    } else if (event.key === "Enter") {
      event.preventDefault();
      if (found[cursor] !== undefined) onPick(found[cursor]);
    } else if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      if (typed) look("");
      else if (docked) event.currentTarget.blur();
      else onClose();
    }
  }

  return (
    <>
      <div className="tn-find">
        <Icon name="search" small />
        <input
          ref={find}
          value={typed}
          placeholder="Find a message"
          aria-label="Find a message"
          autoComplete="off"
          autoCorrect="off"
          spellCheck={false}
          onChange={(event) => look(event.target.value)}
          onCompositionStart={() => (busy.current = true)}
          onCompositionEnd={(event) => {
            busy.current = false;
            look(event.currentTarget.value);
          }}
          onKeyDown={onKeyDown}
        />
        <span className="tn-count">{query ? `${found.length} of ${turns.length}` : turns.length}</span>
        {canPin ? (
          <button type="button" className="mini" aria-pressed={docked} aria-label="Keep the list open" title={docked ? "Back to the dots" : "Keep the list beside the thread"} onClick={onPin}>
            <Icon name="pin" small />
          </button>
        ) : (
          <button type="button" className="mini" aria-label="Close" onClick={onClose}>
            <Icon name="close" small />
          </button>
        )}
      </div>
      <div ref={body} className="tn-rows" style={{ "--digits": String(turns.length).length, "--time": wide } as CSSProperties} onMouseDown={(event) => (event.target as Element).closest(".tn-row") && event.preventDefault()} onPointerLeave={() => onHot?.(null)}>
        {days.map(({ day, rows }) => (
          <section key={`${day}:${rows[0].turn.id}`} className="tn-group" aria-label={day}>
            <div className="tn-day" aria-hidden="true">
              {day}
            </div>
            {rows.map(({ turn, at }) => {
              const { before, hit, after } = around(turn.words, query);
              return (
                <button
                  key={turn.id}
                  type="button"
                  className={found[cursor] === at ? "tn-row cursor" : "tn-row"}
                  tabIndex={-1}
                  data-at={at}
                  aria-current={at === active || undefined}
                  title={turn.words.length > 28 ? turn.words.slice(0, 400) : undefined}
                  onPointerEnter={() => onHot?.(at)}
                  onClick={() => onPick(at)}
                >
                  <span className="tn-no">{at + 1}</span>
                  <span className="tn-said">
                    {before}
                    {hit && <mark>{hit}</mark>}
                    {after}
                  </span>
                  {turn.files.length > 0 && (
                    <span className="tn-has" title={turn.files.map((file) => file.name).join("\n")}>
                      <Icon name={turn.files[0].image ? "image" : "paperclip"} small />
                      {turn.files.length > 1 && turn.files.length}
                    </span>
                  )}
                  <time>{clock(turn.at, turn.at)}</time>
                </button>
              );
            })}
          </section>
        ))}
        {found.length === 0 && <p className="tn-none">No messages</p>}
      </div>
    </>
  );
}
