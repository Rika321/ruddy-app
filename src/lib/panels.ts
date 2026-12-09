/**
 * The projects on the left and the review on the right can be dragged wider or
 * narrower by their inner edges (components/ResizeHandle.tsx). A dragged width
 * is kept in localStorage and shown through a CSS variable on the page's root,
 * which styles.css sizes the panel by. A panel nobody has dragged keeps the
 * width styles.css gives it.
 */

/** Below this width the review lies over the conversation instead of beside it. Keep in step with styles.css. */
export const NARROW = "(max-width: 1099px)";

/** The narrowest and widest a panel may be right now, in pixels. */
export interface Limits {
  min: number;
  max: number;
}

export interface Panel {
  /** Where a dragged width is kept. */
  key: string;
  /** The CSS variable styles.css sizes the panel by. */
  property: string;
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

/** The width inside a box's padding, which is what percentages in its grid columns are of. */
function inner(box: HTMLElement): number {
  const style = getComputedStyle(box);
  return box.clientWidth - parseFloat(style.paddingLeft) - parseFloat(style.paddingRight);
}

export const SIDEBAR: Panel = {
  key: "ruddy:sidebar-width",
  property: "--side-w",
  limits: (body) => ({ min: SIDEBAR_MIN, max: Math.min(SIDEBAR_MAX, inner(body) - CARD_MIN) }),
};

export const REVIEW: Panel = {
  key: "ruddy:review-width",
  property: "--review-w",
  // On a narrow window the review lies over the conversation, so it may cover all of it.
  limits: (card) => ({
    min: REVIEW_MIN,
    max: inner(card) - (window.matchMedia(NARROW).matches ? 0 : CONVERSATION_MIN),
  }),
};

/** Like CSS clamp(): when the limits cross, the minimum wins. */
export function clamp(value: number, { min, max }: Limits): number {
  return Math.max(min, Math.min(value, max));
}

/** Shows a width at once, without keeping it. */
export function showWidth(panel: Panel, width: number) {
  document.documentElement.style.setProperty(panel.property, `${width}px`);
}

/** Shows a width and keeps it for next time. */
export function keepWidth(panel: Panel, width: number) {
  showWidth(panel, width);
  try {
    localStorage.setItem(panel.key, String(width));
  } catch {
    // Keeping it is a nicety; the width still holds for this run.
  }
}

/** Puts a panel back to the width styles.css gives it. */
export function resetWidth(panel: Panel) {
  document.documentElement.style.removeProperty(panel.property);
  try {
    localStorage.removeItem(panel.key);
  } catch {
    // Nothing was kept, so there is nothing to forget.
  }
}

/** Shows the widths kept from last time. Call it before the first paint. */
export function restoreWidths() {
  for (const panel of [SIDEBAR, REVIEW]) {
    try {
      const saved = Number(localStorage.getItem(panel.key));
      if (saved > 0) showWidth(panel, saved);
    } catch {
      // Without storage the panels keep their usual widths.
    }
  }
}
