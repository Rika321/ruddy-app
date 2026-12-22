import { Component, createContext, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { RefObject } from "react";

// How a thread follows the agent as it works: the thread's end stays at the window's foot, and
// the view goes to it line by line, gliding. A message sent comes in at the foot like any
// other line. A scroll back by hand stops the following, and the Latest button brings it back.
//
// The thread is never made taller than what is in it. Nothing can be scrolled to under its
// last line, so no blank is ever left there: not by a message sent, a thread opened, a turn
// that ends, or a window that changes size.
//
// The rail of your messages (TurnNav.tsx) moves the view through here too (`goTo`): going to a
// message stops the following, so a reply that streams in does not pull the view back down.
//
// Only the reader and this file move the view (the page's own anchoring is off, styles.css).
// WebKit lays a thread out while it is half redrawn, a turn's steps taken out and its reply
// not yet put in, and cuts the view back to what is left of it. Where the view was is noted
// right before each redraw (BeforeRedraw), and it is put back right after, before any of
// that is drawn.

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
/** How long a glide takes to cover most of its way, in ms. */
const GLIDE_MS = 120;
/** What is under the thread's last line: the list's padding. */
const UNDER = 20;
/** As GLIDE_MS, for a glide to a message that was asked for: quicker, as it is waited on. */
const GOAL_MS = 70;
/** How far under the view's top a message gone to stands: clear of the fade there (edges.css). */
export const GOAL_TOP = 36;

/** What paced words and growing turns tell the thread: it looks again for a while. */
export interface Follow {
  kick(): void;
  /** Notes where the view is: called right before the thread is redrawn. */
  before(): void;
}

/** How the rail of your messages moves the view and asks where it stands. */
export interface Going {
  /**
   * Glides to a message, and says when it is there. The reader's own scroll ends it on the way.
   * `newest`: it is the last one. Where that is the thread's end too, following starts again.
   */
  goTo(el: HTMLElement, newest: boolean, landed: () => void): void;
  /** Whether the view keeps to the thread's end. */
  following(): boolean;
  /** The reader's wheel, turned over something that lies beside the thread. */
  wheel(by: number): void;
  /** The lane took another width: what was read moved by this much, and the view goes with it. */
  shift(by: number): void;
}

export const FollowContext = createContext<Follow | null>(null);

/**
 * Drawn in the thread, it shows nothing: React asks only a class, right before it changes the
 * page, and that is when the view's place is noted.
 */
export class BeforeRedraw extends Component<{ follow: Follow }> {
  getSnapshotBeforeUpdate() {
    this.props.follow.before();
    return null;
  }
  componentDidUpdate() {}
  render() {
    return null;
  }
}

const still = typeof window === "undefined" ? null : window.matchMedia("(prefers-reduced-motion: reduce)");
const calm = () => Boolean(still?.matches);

interface State {
  follow: boolean;
  /** Where the view was left, by the last look or by the reader. */
  at: number;
  /** Where the view was right before the redraw now being made, until it has been looked at. */
  before: number | null;
  /** When the reader last scrolled, by wheel, touch, key or the bar, and whether they hold the bar now. */
  userAt: number;
  holding: boolean;
  /** Whether the reader holds the pointer down in the thread's text. */
  pressed: boolean;
  /** Where the view was at the last scroll, to tell a scroll up from one down. */
  lastTop: number;
  /** The message the view is on its way to. */
  goal: { el: HTMLElement; newest: boolean; landed: () => void } | null;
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
  /** The newest message sent here: one sent now is followed, wherever the reader had scrolled to. */
  sent: string | null;
}

/**
 * The furthest the view may go: the thread's end (the end marker and the list's padding under
 * it), never past it into overflow that nothing visible fills.
 */
function endTop(box: HTMLElement, tail: HTMLElement | null, height = box.clientHeight): number {
  const bottom = tail ? topIn(box, tail) + UNDER : box.scrollHeight;
  return Math.max(0, Math.min(box.scrollHeight, bottom) - height);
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
  const state = useRef<State>({ follow: true, at: 0, before: null, userAt: -1e9, holding: false, pressed: false, lastTop: 0, goal: null, anchor: null, until: 0, last: 0, frame: 0 });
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
    const maxTop = Math.max(0, Math.min(box.scrollHeight, bottom) - height);
    // The reader is scrolling: the view is theirs.
    const hands = st.holding || now - st.userAt < HANDS_OFF;

    // Following, the view goes up only as far as the thread's end does. Moved further by the
    // page, it is put back.
    if (st.follow && !hands) {
      const least = Math.min(st.at, maxTop);
      if (box.scrollTop < least - 0.5) box.scrollTop = least;
    }

    // The newest words stay where they are on screen while what is above them changes: a
    // note's steps opened, a turn's last words becoming its reply.
    const newest = items.querySelectorAll<HTMLElement>("[data-said]");
    const words = newest[newest.length - 1];
    if (words?.dataset.said) {
      const top = topIn(box, words);
      const was = st.anchor;
      const onScreen = top >= box.scrollTop && top <= box.scrollTop + height;
      if (!hands && !st.goal && was && was.id === words.dataset.said && Math.abs(top - was.top) >= 0.5 && (st.follow || onScreen)) {
        const moved = top - was.top;
        // What the page has moved the view by already, the same way: a view at the thread's end
        // goes up with what shrinks above it. Only the rest is this one's to do.
        const done = box.scrollTop - st.at;
        const rest = moved - (moved < 0 ? Math.max(moved, Math.min(0, done)) : Math.min(moved, Math.max(0, done)));
        if (Math.abs(rest) >= 0.5) box.scrollTop += rest;
      }
      st.anchor = { id: words.dataset.said, top };
    } else st.anchor = null;

    let gliding = false;
    if (st.follow && !hands) {
      const target = maxTop;
      const left = target - box.scrollTop;
      if (Math.abs(left) >= 1) {
        // Never less than a pixel a frame: a smaller step is rounded away, and the glide would never arrive.
        const step = left * (1 - Math.exp(-dt / GLIDE_MS));
        box.scrollTop += calm() || Math.abs(left) < 2 ? left : Math.abs(step) < 1 ? Math.sign(left) : step;
        gliding = Math.abs(target - box.scrollTop) >= 1;
      }
    }
    if (st.goal && !st.goal.el.isConnected) st.goal = null;
    if (st.goal) {
      // Where the message is now: what is above it may have changed on the way.
      const { el, newest, landed } = st.goal;
      const left = Math.max(0, Math.min(maxTop, topIn(box, el) - GOAL_TOP)) - box.scrollTop;
      const step = left * (1 - Math.exp(-dt / GOAL_MS));
      if (calm() || Math.abs(left) < 2) {
        box.scrollTop += left;
        st.goal = null;
        if (newest && maxTop - box.scrollTop < NEAR) st.follow = true;
        landed();
      } else {
        box.scrollTop += Math.abs(step) < 1 ? Math.sign(left) : step;
        gliding = true;
      }
    }
    st.at = box.scrollTop;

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

  // Another thread: its end in sight at once, following.
  useLayoutEffect(() => {
    const st = state.current;
    const box = scroller.current;
    st.follow = true;
    st.goal = null;
    st.anchor = null;
    st.before = null;
    if (box) {
      box.scrollTop = endTop(box, end.current);
      st.at = box.scrollTop;
    }
    awayNow.current = false;
    setAway(false);
    kick();
  }, [threadId, scroller, end, kick]);

  // A message sent here is followed to, from wherever the reader had scrolled.
  const lastSent = useRef<{ thread: string; sent: string | null }>({ thread: threadId, sent });
  useLayoutEffect(() => {
    const was = lastSent.current;
    lastSent.current = { thread: threadId, sent };
    if (was.thread !== threadId || !sent || was.sent === sent) return;
    state.current.follow = true;
    state.current.goal = null;
    kick();
  }, [threadId, sent, kick]);

  /** Where the view is, noted once for all that is redrawn in one go. */
  const before = useCallback(() => {
    const st = state.current;
    const box = scroller.current;
    if (box && st.before === null) {
      st.before = box.scrollTop;
      const newest = list.current?.querySelectorAll<HTMLElement>("[data-said]");
      const words = newest?.[newest.length - 1];
      st.anchor = words?.dataset.said ? { id: words.dataset.said, top: topIn(box, words) } : null;
    }
  }, [scroller, list]);

  // Every change of the thread is looked at, and the loop goes on while the agent works.
  // Keep the newest words in place before paint. The next frame starts from there.
  useLayoutEffect(() => {
    const st = state.current;
    const box = scroller.current;
    const was = st.before;
    st.before = null;
    const hands = st.holding || st.pressed || performance.now() - st.userAt < HANDS_OFF;
    if (box && was !== null && !hands) {
      let moved = 0;
      const anchor = st.anchor;
      if (!st.goal && anchor && (st.follow || (anchor.top >= was && anchor.top <= was + box.clientHeight))) {
        const words = list.current?.querySelector<HTMLElement>(`[data-said="${CSS.escape(anchor.id)}"]`);
        if (words) {
          const top = topIn(box, words);
          moved = top - anchor.top;
          anchor.top = top;
        }
      }
      const back = Math.min(was + moved, endTop(box, end.current));
      if (moved || box.scrollTop < back - 0.5) box.scrollTop = back;
      st.at = box.scrollTop;
    }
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
      st.goal = null;
    };
    const keys = new Set(["ArrowUp", "ArrowDown", "PageUp", "PageDown", "Home", "End", " "]);
    const onKey = (event: KeyboardEvent) => {
      if (keys.has(event.key)) touched();
    };
    // Only a press on the scroll bar is a scroll: one in the text is not. The bar is the reader's while held.
    const onPress = (event: PointerEvent) => {
      if (event.offsetX <= box.clientWidth) {
        st.pressed = true;
        return;
      }
      st.holding = true;
      touched();
      kick(HANDS_OFF);
    };
    const onRelease = () => {
      st.pressed = false;
      if (!st.holding) return;
      st.holding = false;
      touched();
    };
    const onScroll = () => {
      const top = box.scrollTop;
      const up = top < st.lastTop;
      st.lastTop = top;
      // A selection dragged past the window's edge scrolls the thread: that is the reader's scroll too.
      if (st.pressed && Math.abs(top - st.at) >= 1) touched();
      // On the way to a message, near the thread's end or not, this file moves the view.
      if (st.goal) return;
      if (!st.holding && performance.now() - st.userAt > 250) {
        // Not the reader's scroll, and not this one's: the page moved the view (a window that
        // grew for a moment cuts it back). It is looked at again.
        if (!st.frame && Math.abs(top - st.at) >= 1) kick();
        return;
      }
      st.at = top;
      const tail = end.current;
      if (!tail) return;
      const height = box.clientHeight;
      const bottom = topIn(box, tail) + UNDER;
      // How far the thread's end is under the window's foot.
      const past = bottom - (top + height);
      if (st.follow && ((up && past > 0) || past > LEAVE)) st.follow = false;
      else if (!st.follow && past < NEAR) st.follow = true;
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

  /** The Latest button: back to the thread's end, following again. */
  const jump = useCallback(() => {
    state.current.follow = true;
    state.current.goal = null;
    kick();
  }, [kick]);

  const going = useMemo<Going>(
    () => ({
      goTo(el, newest, landed) {
        const st = state.current;
        const box = scroller.current;
        if (!box) return;
        st.follow = false;
        st.goal = { el, newest, landed };
        // A wheel turned just before is over: this was asked for after it.
        st.userAt = -1e9;
        // A far message is not scrolled to through all that lies between: the last of the way is shown.
        const to = Math.max(0, Math.min(endTop(box, end.current), topIn(box, el) - GOAL_TOP));
        const way = to - box.scrollTop;
        const shown = box.clientHeight * 1.5;
        if (Math.abs(way) > shown * 1.6) box.scrollTop = to - Math.sign(way) * shown;
        st.at = st.lastTop = box.scrollTop;
        kick();
      },
      following: () => state.current.follow,
      wheel(by) {
        const box = scroller.current;
        if (!box) return;
        state.current.userAt = performance.now();
        state.current.goal = null;
        box.scrollTop += by;
      },
      shift(by) {
        const st = state.current;
        const box = scroller.current;
        if (!box) return;
        if (!st.follow) {
          box.scrollTop += by;
          st.at = st.lastTop = box.scrollTop;
          st.anchor = null;
        }
        kick();
      },
    }),
    [scroller, end, kick],
  );

  const follow = useMemo<Follow>(() => ({ kick: () => kick(), before }), [kick, before]);
  return { away, jump, follow, going };
}
