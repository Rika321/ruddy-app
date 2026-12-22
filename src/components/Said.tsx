import { createContext, useContext, useEffect, useLayoutEffect, useReducer, useRef } from "react";
import { FollowContext } from "../lib/follow";
import { nextStop, SETTLE_MS, stepEvery } from "../lib/pace";
import type { Fresh } from "../lib/pace";
import { Markdown } from "./Markdown";

/**
 * The text items a thread had when it was opened: those are shown whole at once. What the
 * agent says after that is paced out as it comes. A new value each time a thread is opened.
 * Null where nothing is paced.
 */
export interface Opened {
  ids: ReadonlySet<string>;
}

export const OpenedWith = createContext<Opened | null>(null);

interface Progress {
  /** How much of the text is shown. */
  shown: number;
  /** The steps whose words are still settling. Kept until the last has settled, so what is drawn only grows. */
  fresh: readonly Fresh[];
  /** The opening of the thread it was last shown in. */
  opened: Opened | null;
}

/**
 * How far each item has been shown, by its id. Kept apart from the views, so an item that moves
 * (a turn's last words become its reply once the turn is over) goes on where it was.
 */
const progress = new Map<string, Progress>();
/** Every note of a thread stays in sight, so a long thread mounts many at once: room for them all. */
const KEPT = 2000;

/**
 * Makes room for one more. What was shown whole when its thread was opened is let go first: it
 * comes back whole. What was said while the thread was open is kept, so it never starts again.
 */
function forget(added: string) {
  for (const [id, known] of progress) {
    if (id !== added && known.opened?.ids.has(id)) {
      progress.delete(id);
      return;
    }
  }
  progress.delete(progress.keys().next().value!);
}

const NOTHING: readonly Fresh[] = [];

const still = typeof window === "undefined" ? null : window.matchMedia("(prefers-reduced-motion: reduce)");
const calm = () => Boolean(still?.matches);

function progressOf(id: string, text: string, opened: Opened | null): Progress {
  let known = progress.get(id);
  // Something said before the thread was opened again is shown whole, wherever its words had got to.
  const whole = opened === null || opened.ids.has(id) || calm();
  if (!known || (whole && known.opened !== opened)) {
    known = { shown: whole ? text.length : 0, fresh: NOTHING, opened };
    progress.set(id, known);
    if (progress.size > KEPT) forget(id);
  }
  return known;
}

/** Whether an item has been shown before, here or in another place. */
export function shownBefore(id: string): boolean {
  return progress.has(id);
}

/** The words of each step settle from yellow to ink. A word drawn anew goes on from where it was. */
function settle(id: string) {
  if (calm()) return;
  const root = document.querySelector<HTMLElement>(`[data-said="${CSS.escape(id)}"]`);
  if (!root) return;
  const now = performance.now();
  let tint: string | null = null;
  for (const el of root.querySelectorAll<HTMLElement>(".settle")) {
    const at = el.dataset.at;
    if (!at || el.dataset.settled === at) continue;
    el.dataset.settled = at;
    for (const running of el.getAnimations()) running.cancel();
    const age = now - Number(at);
    if (age >= SETTLE_MS) continue;
    tint ??= getComputedStyle(root).getPropertyValue("--settle").trim() || "currentColor";
    const ink = getComputedStyle(el).color;
    el.animate(
      [
        { opacity: 0, color: tint, offset: 0 },
        { opacity: 1, color: tint, offset: 0.35 },
        { opacity: 1, color: ink, offset: 1 },
      ],
      { duration: SETTLE_MS, delay: -age, easing: "ease-out", fill: "backwards" },
    );
  }
}

/**
 * Something an agent said, as Markdown. Said while the thread is open, it is shown a step at a
 * time, and each step's words settle into place.
 */
export function Said({ id, text }: { id: string; text: string }) {
  const opened = useContext(OpenedWith);
  const follow = useContext(FollowContext);
  const [, redraw] = useReducer((n: number) => n + 1, 0);
  const state = progressOf(id, text, opened);
  const latest = useRef(text);
  latest.current = text;

  // One step at a time while there is more to show, then once more when the last words have settled.
  useEffect(() => {
    let timer = 0;
    let stopped = false;
    const step = () => {
      if (stopped) return;
      const now = performance.now();
      const words = latest.current;
      const known = progress.get(id) ?? progressOf(id, words, null);
      if (known.shown > words.length) known.shown = words.length;
      if (document.hidden || calm()) {
        progress.set(id, { ...known, shown: words.length, fresh: NOTHING });
        redraw();
        return;
      }
      if (known.shown < words.length) {
        const stop = nextStop(words, known.shown);
        progress.set(id, { ...known, shown: stop, fresh: [...known.fresh, { from: known.shown, to: stop, at: now }] });
        redraw();
        timer = window.setTimeout(step, stepEvery(words.length - stop));
        return;
      }
      const last = known.fresh[known.fresh.length - 1];
      if (!last) return;
      const left = SETTLE_MS - (now - last.at);
      if (left > 0) {
        // More words may come meanwhile: they are looked for now and then.
        timer = window.setTimeout(step, Math.min(left + 20, 100));
        return;
      }
      progress.set(id, { ...known, fresh: NOTHING });
      redraw();
    };
    const known = progress.get(id);
    if (known && (known.shown < text.length || known.fresh.length)) timer = window.setTimeout(step, 0);
    return () => {
      stopped = true;
      window.clearTimeout(timer);
    };
    // A loop per item: more words only make it go on, so the text is read from `latest`.
  }, [id, text.length > state.shown || state.fresh.length > 0]);

  // Shown here, the words settle, and the thread follows what was added.
  useLayoutEffect(() => {
    if (state.fresh.length) settle(id);
    follow?.kick();
  });

  const shown = Math.min(state.shown, text.length);
  return <Markdown text={shown < text.length ? text.slice(0, shown) : text} fresh={state.fresh} said={id} />;
}
