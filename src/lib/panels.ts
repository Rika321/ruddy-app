import { prefs } from "./prefs";
/**
 * The projects on the left and the review on the right can be dragged wider or
 * narrower by their inner edges (components/ResizeHandle.tsx). A dragged width
 * is kept in ~/.ruddy/window.json and shown through a CSS variable on the page's root,
 * which styles.css sizes the panel by. A panel nobody has dragged keeps the
 * width styles.css gives it.
 */

/** Below this width the review lies over the conversation instead of beside it. Keep in step with styles.css. */
export const NARROW = "(max-width: 1099px)";

/** The narrowest and widest a panel may be right now, in pixels. */
export interface Limits {
  min: number;
  max: number;
  /**
   * The widest a panel may be short of `max`, for one that would leave too little beside it
   * past there: it goes straight on to `max`.
   */
  short?: number;
}

export interface Panel {
  /** Where a dragged width is kept. */
  key: string;
  /** The CSS variable styles.css sizes the panel by. */
  property: string;
  /**
   * The variable a drag shows its width in, on the box the panel sits in and on the
   * panel. styles.css has it not inherited, so a move restyles those two alone: the
   * root's `property` is inherited by every element, and a change to it restyles the
   * whole window, which is fine once but too slow for every move of a drag.
   */
  dragProperty: string;
  /** Picks the panel out of the box it sits in, and what in it styles.css also fits to the width. */
  selector: string;
  /** How narrow and how wide the panel may be, given the box it sits in. */
  limits(container: HTMLElement): Limits;
}

// Keep these in step with the clamp()s in styles.css, so a drag stops where the layout does.
const SIDEBAR_MIN = 200;
const SIDEBAR_MAX = 420;
/** The card beside the projects keeps at least this much. */
const CARD_MIN = 480;
const REVIEW_MIN = 320;
/** The conversation beside the review keeps at least this much. */
const CONVERSATION_MIN = 400;
/**
 * The least of the conversation the review lying over it leaves in sight: half its narrowest
 * width, as the panels go when dragged under half of theirs. With less, the review covers it.
 */
const CONVERSATION_STRIP = CONVERSATION_MIN / 2;
/** The gap between the conversation's card and the pane's beside it (seam.css). */
const SEAM_GAP = 10;

/** The width inside a box's padding, which is what percentages in its grid columns are of. */
function inner(box: HTMLElement): number {
  const style = getComputedStyle(box);
  return box.clientWidth - parseFloat(style.paddingLeft) - parseFloat(style.paddingRight);
}

export const SIDEBAR: Panel = {
  key: "ruddy:sidebar-width",
  property: "--side-w",
  dragProperty: "--side-drag",
  selector: ".sidebar",
  limits: (body) => ({ min: SIDEBAR_MIN, max: Math.min(SIDEBAR_MAX, inner(body) - CARD_MIN) }),
};

export const REVIEW: Panel = {
  key: "ruddy:review-width",
  property: "--review-w",
  dragProperty: "--review-drag",
  // Its head, on a narrow window, clears the window buttons once the pane covers the card.
  selector: ".review, :scope > .review > .rv-head",
  // On a narrow window the review lies over the conversation, so it may cover all of it.
  limits: (card) => {
    const room = inner(card);
    return window.matchMedia(NARROW).matches
      ? { min: REVIEW_MIN, max: room, short: room - CONVERSATION_STRIP }
      : { min: REVIEW_MIN, max: room - CONVERSATION_MIN - SEAM_GAP };
  },
};

/** Like CSS clamp(): when the limits cross, the minimum wins. Past `short` there is only `max`. */
export function clamp(value: number, { min, max, short }: Limits): number {
  const width = Math.max(min, Math.min(value, max));
  return short !== undefined && width > short ? max : width;
}

/** The width a press of an arrow key goes to. Narrower than `max`, the next one down is `short`. */
export function nudged(width: number, by: number, limits: Limits): number {
  const { short } = limits;
  return clamp(short !== undefined && by < 0 && width > short ? short : width + by, limits);
}

/** Shows a width at once, without keeping it. */
export function showWidth(panel: Panel, width: number) {
  document.documentElement.style.setProperty(panel.property, `${width}px`);
}

/**
 * Shows a width while a drag is under way, on the box the panel sits in and on the
 * panel, over what the root says; null takes it off again. The right pane may be two
 * in the page: the review waits, hidden, behind a page or the side chat.
 */
export function followWidth(panel: Panel, container: HTMLElement, width: number | null) {
  for (const box of [container, ...container.querySelectorAll<HTMLElement>(`:scope > ${panel.selector}`)]) {
    if (width === null) box.style.removeProperty(panel.dragProperty);
    else box.style.setProperty(panel.dragProperty, `${width}px`);
  }
}

/** Shows a width and keeps it for next time. */
export function keepWidth(panel: Panel, width: number) {
  showWidth(panel, width);
  try {
    prefs.setItem(panel.key, String(width));
  } catch {
    // Keeping it is a nicety; the width still holds for this run.
  }
}

/** Puts a panel back to the width styles.css gives it. */
export function resetWidth(panel: Panel) {
  document.documentElement.style.removeProperty(panel.property);
  try {
    prefs.removeItem(panel.key);
  } catch {
    // Nothing was kept, so there is nothing to forget.
  }
}

/** Shows the widths kept from last time. Call it before the first paint. */
export function restoreWidths() {
  for (const panel of [SIDEBAR, REVIEW]) {
    try {
      const saved = Number(prefs.getItem(panel.key));
      if (saved > 0) showWidth(panel, saved);
    } catch {
      // Without storage the panels keep their usual widths.
    }
  }
}
