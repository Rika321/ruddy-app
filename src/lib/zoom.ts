// Zooming a picture: the stops − and + go through, how far in and out it goes, and where the
// view sits on a picture bigger than it.

/** "fit": as big as the room allows. A number: the picture's own size times that. */
export type ZoomLevel = number | "fit";

/** The scales − and + step through, besides the one that fits. */
export const ZOOM_STEPS = [0.1, 0.25, 0.5, 1, 1.5, 2, 3, 4, 6, 8, 12, 16, 24, 32];
/** A press of − or + goes at least this much further, so none is a step too small to see. */
const MIN_STEP = 1.1;
export const ZOOM_MAX = 32;

/** The furthest out a picture goes: the size that fits, or its own size if that is smaller. */
export const zoomFloor = (fit: number) => Math.min(fit, 1);

/** A scale kept within bounds; at the scale that fits, it is "fit". */
export function zoomTo(next: number, fit: number): ZoomLevel {
  const scale = Math.min(ZOOM_MAX, Math.max(zoomFloor(fit), next));
  return Math.abs(scale / fit - 1) < 0.01 ? "fit" : scale;
}

/** The next stop in (1) or out (-1) from `scale`; the scale that fits is one of the stops. */
export function stepZoom(scale: number, dir: 1 | -1, fit: number): ZoomLevel {
  const stops = [...ZOOM_STEPS, fit].sort((a, b) => a - b);
  const next = dir > 0 ? stops.find((s) => s >= scale * MIN_STEP) : stops.reverse().find((s) => s <= scale / MIN_STEP);
  return zoomTo(next ?? scale, fit);
}

/** Where a double-click goes from fit: the picture's own size, or twice as close when it already shows at that. */
export function closerThanFit(fit: number): number {
  if (fit < 0.75) return 1;
  return ZOOM_STEPS.find((s) => s >= fit * 2 * 0.99) ?? ZOOM_MAX;
}

/**
 * The middle of the view along one side, as a part of the picture (0 to 1). A picture bigger
 * than the view never shows past its edges; a smaller one sits in the middle.
 */
export function clampCentre(at: number, view: number, whole: number): number {
  if (whole <= view) return 0.5;
  const half = view / 2 / whole;
  return Math.min(1 - half, Math.max(half, at));
}

/** How far the picture's edge is from the view's, in pixels, for a middle `at`. */
export const offsetFor = (at: number, view: number, whole: number) => view / 2 - clampCentre(at, view, whole) * whole;

/** The middle that keeps the picture's point `part` (0 to 1) under the pointer at `pointer` pixels into the view. */
export const keepUnder = (part: number, pointer: number, view: number, whole: number) =>
  clampCentre(part + (view / 2 - pointer) / whole, view, whole);

/** The part of a picture in view, each side 0 to 1, or null when all of it shows. */
export interface InView {
  x: number;
  y: number;
  w: number;
  h: number;
}

export function inView(fx: number, fy: number, view: { w: number; h: number }, whole: { w: number; h: number }): InView | null {
  if (whole.w <= view.w + 1 && whole.h <= view.h + 1) return null;
  const w = Math.min(1, view.w / whole.w);
  const h = Math.min(1, view.h / whole.h);
  return { x: clampCentre(fx, view.w, whole.w) - w / 2, y: clampCentre(fy, view.h, whole.h) - h / 2, w, h };
}
