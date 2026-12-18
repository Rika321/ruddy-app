import { createContext, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { RefObject } from "react";

// How a thread follows the agent as it works, as Claude's and Codex's apps do it. The message
// just sent moves near the top with room kept under it, and the reply grows into that room,
// so the scroll bar holds still. When the reply reaches the foot of the window a page turns,
// gliding. A scroll back by hand stops the following, and the Latest button brings it back.

/**
 * A scroll back by hand that hides the newest words stops following, as does any that leaves
 * them this far under the window. Back within NEAR of them, following starts again.
 */
const LEAVE = 80;
const NEAR = 12;
/** For this long after the reader's last scroll, nothing but the reader moves the view. */
const HANDS_OFF = 300;
/** Further above the end than this, the Latest button shows. */
const AWAY = 112;
/** How close the reply comes to the foot of the window before a page turns, and how much of the window a turn moves. */
const FOOT = 24;
const PAGE = 0.75;
/** The message just sent sits this far under the top. */
const SEAT_GAP = 16;
/** How long a glide takes to cover most of its way, in ms. */
const GLIDE_MS = 120;
/** What is under the thread's last line: the list's padding. */
const UNDER = 20;
/**
 * Room kept beyond a window's worth. The window grows when the box under it shrinks (a turn
 * ends, a card over the box goes): with this much more, the view is never cut back by it.
 */
const SPARE = 160;

/** What paced words and folding turns tell the thread: it looks again for a while. */
export interface Follow {
  kick(): void;
}

export const FollowContext = createContext<Follow | null>(null);

const still = typeof window === "undefined" ? null : window.matchMedia("(prefers-reduced-motion: reduce)");
const calm = () => Boolean(still?.matches);

interface State {
  follow: boolean;
  /** Where the top of the window is kept, once there is room under the reply. */
  seat: number | null;
  /** When the reader last scrolled, by wheel, touch, key or the bar, and whether they hold the bar now. */
  userAt: number;
  holding: boolean;
  /** Where the view was at the last scroll, to tell a scroll up from one down. */
  lastTop: number;
  /** The newest words of the thread, and where they were. */
  anchor: { id: string; top: number } | null;
  /** Until when the loop runs without being asked again. */
  until: number;
  last: number;
  frame: number;
}

interface Options {
  threadId: string;
  busy: boolean;
  /** The newest message sent here: one sent now takes its seat near the top. */
  sent: string | null;
}

/**
 * Where an element is in the scrolling box's content, from its top. Read from the layout, not
 * from what is drawn: a row still rising into place is where it will stand.
 */
function topIn(box: HTMLElement, el: Element): number {
  let top = 0;
  let at = el as HTMLElement | null;
  while (at && at !== box) {
    top += at.offsetTop;
    const parent = at.offsetParent as HTMLElement | null;
    // The box is the offset parent of what is in it (`.conversation .scroll` is positioned); elsewhere, what is drawn.
    if (!parent || (parent !== box && !box.contains(parent))) return el.getBoundingClientRect().top - box.getBoundingClientRect().top + box.scrollTop;
    at = parent;
  }
  return top;
}

export function useFollow(
  scroller: RefObject<HTMLElement | null>,
  list: RefObject<HTMLElement | null>,
  end: RefObject<HTMLElement | null>,
  { threadId, busy, sent }: Options,
) {
  const state = useRef<State>({ follow: true, seat: null, userAt: -1e9, holding: false, lastTop: 0, anchor: null, until: 0, last: 0, frame: 0 });
  const working = useRef(busy);
  working.current = busy;
  const [away, setAway] = useState(false);
  const awayNow = useRef(false);

  const frame = useCallback((now: number) => {
    const st = state.current;
    st.frame = 0;
    const box = scroller.current;
    const items = list.current;
    const tail = end.current;
    if (!box || !items || !tail) return;
    const dt = Math.min(64, Math.max(1, now - (st.last || now - 16)));
    st.last = now;
    const height = box.clientHeight;
    const bottom = topIn(box, tail) + UNDER;
    // The reader is scrolling: the view is theirs.
    const hands = st.holding || now - st.userAt < HANDS_OFF;

    // The newest words stay where they are on screen while what is above them changes: a
    // finished turn's steps folding away, its last words moving under the fold.
    const newest = items.querySelectorAll<HTMLElement>("[data-said]");
    const words = newest[newest.length - 1];
    if (words?.dataset.said) {
      const top = topIn(box, words);
      const was = st.anchor;
      const onScreen = top >= box.scrollTop && top <= box.scrollTop + height;
      if (!hands && was && was.id === words.dataset.said && Math.abs(top - was.top) >= 0.5 && (st.follow || onScreen)) {
        const moved = top - was.top;
        box.scrollTop += moved;
        if (st.seat !== null) st.seat += moved;
      }
      st.anchor = { id: words.dataset.said, top };
    } else st.anchor = null;

    let target: number | null = null;
    if (st.follow && !hands) {
      // A thread that has filled its window while the agent works keeps room under the reply from here on.
      if (st.seat === null && working.current && box.scrollHeight > height + 1) st.seat = Math.max(0, bottom - height);
      if (st.seat !== null) {
        const turn = Math.max(48, Math.round(height * PAGE - FOOT));
        while (bottom > st.seat + height - FOOT) st.seat += turn;
        target = st.seat;
      } else target = box.scrollHeight - height;
    }
    // The room is the list's least height, so it never lags behind what grows or folds in it.
    if (st.seat !== null) {
      const least = `${Math.round(st.seat + height + SPARE)}px`;
      if (items.style.minHeight !== least) {
        items.style.minHeight = least;
        // The thread starts at the top of its room, not at its foot as a short thread does.
        items.style.justifyContent = "flex-start";
      }
    }
    let gliding = false;
    if (target !== null) {
      const left = target - box.scrollTop;
      if (Math.abs(left) >= 1) {
        box.scrollTop += calm() || Math.abs(left) < 2 ? left : left * (1 - Math.exp(-dt / GLIDE_MS));
        gliding = Math.abs(target - box.scrollTop) >= 1;
      }
    }

    const isAway = !st.follow && bottom - (box.scrollTop + height) > AWAY;
    if (isAway !== awayNow.current) {
      awayNow.current = isAway;
      setAway(isAway);
    }

    if (gliding || hands || working.current || now < st.until) st.frame = requestAnimationFrame(frame);
  }, [scroller, list, end]);

  /** Looks again, each frame, for a while. */
  const kick = useCallback((ms = 600) => {
    const st = state.current;
    st.until = Math.max(st.until, performance.now() + ms);
    if (!st.frame) st.frame = requestAnimationFrame(frame);
  }, [frame]);

  // Another thread: its end in sight at once, following, no room yet.
  useLayoutEffect(() => {
    const st = state.current;
    const box = scroller.current;
    st.follow = true;
    st.seat = null;
    st.anchor = null;
    if (list.current) {
      list.current.style.minHeight = "";
      list.current.style.justifyContent = "";
    }
    if (box) box.scrollTop = box.scrollHeight;
    awayNow.current = false;
    setAway(false);
    kick();
  }, [threadId, scroller, list, kick]);

  // A message sent here takes its seat near the top, once the thread fills its window.
  const lastSent = useRef<{ thread: string; sent: string | null }>({ thread: threadId, sent });
  useLayoutEffect(() => {
    const was = lastSent.current;
    lastSent.current = { thread: threadId, sent };
    if (was.thread !== threadId || !sent || was.sent === sent) return;
    const st = state.current;
    const box = scroller.current;
    const message = box?.querySelector(`[data-msg="${CSS.escape(sent)}"]`);
    st.follow = true;
    if (box && message && box.scrollHeight > box.clientHeight + 1) st.seat = Math.max(0, topIn(box, message) - SEAT_GAP);
    kick();
  }, [threadId, sent, scroller, kick]);

  // Every change of the thread is looked at, and the loop goes on while the agent works.
  useLayoutEffect(() => {
    kick();
  });
  useEffect(() => {
    if (busy) kick();
  }, [busy, kick]);

  // The reader's own scrolling: far from the end it stops the following, back at the end it starts it again.
  useEffect(() => {
    const box = scroller.current;
    if (!box) return;
    const st = state.current;
    const touched = () => {
      st.userAt = performance.now();
    };
    const keys = new Set(["ArrowUp", "ArrowDown", "PageUp", "PageDown", "Home", "End", " "]);
    const onKey = (event: KeyboardEvent) => {
      if (keys.has(event.key)) touched();
    };
    // Only a press on the scroll bar is a scroll: one in the text is not. The bar is the reader's while held.
    const onPress = (event: PointerEvent) => {
      if (event.offsetX <= box.clientWidth) return;
      st.holding = true;
      touched();
      kick(HANDS_OFF);
    };
    const onRelease = () => {
      if (!st.holding) return;
      st.holding = false;
      touched();
    };
    const onScroll = () => {
      const top = box.scrollTop;
      const up = top < st.lastTop;
      st.lastTop = top;
      if (!st.holding && performance.now() - st.userAt > 250) return;
      const tail = end.current;
      if (!tail) return;
      const height = box.clientHeight;
      const bottom = topIn(box, tail) + UNDER;
      // How far the newest words are past the line where a page would turn.
      const past = bottom - (top + height - FOOT);
      if (st.follow && ((up && past > 0) || past > LEAVE)) st.follow = false;
      else if (!st.follow && bottom - (top + height) < NEAR) st.follow = true;
      // Moved by hand, the seat is where the reader put it, the newest words above the turning line:
      // following never pulls against them.
      if (st.follow && st.seat !== null) st.seat = Math.max(top, bottom - height + FOOT);
      kick(HANDS_OFF);
    };
    box.addEventListener("wheel", touched, { passive: true });
    box.addEventListener("touchmove", touched, { passive: true });
    box.addEventListener("keydown", onKey);
    box.addEventListener("pointerdown", onPress);
    window.addEventListener("pointerup", onRelease);
    window.addEventListener("pointercancel", onRelease);
    box.addEventListener("scroll", onScroll, { passive: true });
    // A window that changes size is looked at again.
    const watch = new ResizeObserver(() => kick(300));
    watch.observe(box);
    return () => {
      box.removeEventListener("wheel", touched);
      box.removeEventListener("touchmove", touched);
      box.removeEventListener("keydown", onKey);
      box.removeEventListener("pointerdown", onPress);
      window.removeEventListener("pointerup", onRelease);
      window.removeEventListener("pointercancel", onRelease);
      box.removeEventListener("scroll", onScroll);
      watch.disconnect();
    };
  }, [scroller, end, kick]);

  useEffect(
    () => () => {
      cancelAnimationFrame(state.current.frame);
      state.current.frame = 0;
    },
    [],
  );

  /** The Latest button: back to the newest words, following again. */
  const jump = useCallback(() => {
    const st = state.current;
    const box = scroller.current;
    const tail = end.current;
    st.follow = true;
    if (box && tail && st.seat !== null) st.seat = Math.max(0, topIn(box, tail) + UNDER - box.clientHeight * PAGE);
    kick();
  }, [scroller, end, kick]);

  const follow = useMemo<Follow>(() => ({ kick: () => kick() }), [kick]);
  return { away, jump, follow };
}
