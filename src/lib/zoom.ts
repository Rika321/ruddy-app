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

/* ---------- Smooth, continuous zoom (the Media tab's picture viewer) ---------- */

/** A view onto a picture: the picture shows at `s` times its own size, its top left corner `x`, `y` pixels into the view. */
export interface Cam {
  s: number;
  x: number;
  y: number;
}

export interface Size2 {
  w: number;
  h: number;
}

export interface Pt {
  x: number;
  y: number;
}

/** Where the slider's knob sits for `scale`, 0 to 1, on a scale that grows by the same ratio along its length. */
export function sliderAt(scale: number, min: number, max: number): number {
  if (!(max > min) || !(min > 0)) return 0;
  return Math.min(1, Math.max(0, Math.log(scale / min) / Math.log(max / min)));
}

/** The scale at a slider position `t` (0 to 1): the inverse of `sliderAt`. */
export function scaleAt(t: number, min: number, max: number): number {
  if (!(max > min) || !(min > 0)) return min;
  return min * Math.pow(max / min, Math.min(1, Math.max(0, t)));
}

/** A short tap of − or +: a little further out or in, by `by` (15%) of the scale, kept within bounds. */
export function nudgeZoom(scale: number, dir: 1 | -1, min: number, max: number, by = 0.15): number {
  return Math.min(max, Math.max(min, scale * Math.pow(1 + by, dir)));
}

/** How much a wheel turn zooms: in for a turn away from you, out toward you. A pinch (⌃-wheel) moves faster. */
export function wheelFactor(deltaY: number, deltaMode = 0, pinch = false): number {
  const px = deltaMode === 1 ? deltaY * 16 : deltaMode === 2 ? deltaY * 400 : deltaY;
  const step = Math.max(-120, Math.min(120, px));
  return Math.exp(-step * (pinch ? 0.012 : 0.0022));
}

/** What a wheel event asks for: a pinch, a move (a trackpad's two fingers), or a zoom (a mouse wheel). */
export type WheelKind = "pinch" | "pan" | "zoom";

export function wheelKind(e: { deltaX: number; deltaY: number; deltaMode: number; ctrlKey: boolean; metaKey: boolean; wheelDeltaY?: number }): WheelKind {
  if (e.ctrlKey || e.metaKey) return "pinch";
  if (e.deltaMode !== 0) return "zoom";
  if (e.deltaX !== 0) return "pan";
  // WebKit and Blink keep the old wheelDelta: a trackpad's is three times deltaY the other way, a
  // mouse wheel's comes in notches of 120.
  const legacy = e.wheelDeltaY;
  if (legacy != null && legacy !== 0) {
    if (Math.abs(Math.abs(legacy) - Math.abs(e.deltaY) * 3) < 1) return "pan";
    if (legacy % 120 === 0) return "zoom";
  }
  return Number.isInteger(e.deltaY) && Math.abs(e.deltaY) >= 40 ? "zoom" : "pan";
}

/** The scale at which all of `img` shows in `view` with `pad` pixels around it; made bigger, by whole steps. */
export function fitScale(view: Size2, img: Size2, pad = 0): number {
  if (!img.w || !img.h || view.w <= 0 || view.h <= 0) return 1;
  const fit = Math.max(0.01, Math.min((view.w - pad * 2) / img.w, (view.h - pad * 2) / img.h));
  return fit > 1 ? Math.floor(fit) : fit;
}

/** A view kept on the picture: a picture smaller than the view sits in its middle, a bigger one never shows past its edges. */
export function clampCam(cam: Cam, img: Size2, view: Size2): Cam {
  const w = img.w * cam.s;
  const h = img.h * cam.s;
  return {
    s: cam.s,
    x: w <= view.w ? (view.w - w) / 2 : Math.min(0, Math.max(view.w - w, cam.x)),
    y: h <= view.h ? (view.h - h) / 2 : Math.min(0, Math.max(view.h - h, cam.y)),
  };
}

/** The point of the picture (in its own pixels) under the view's point `p`. */
export const camToImage = (cam: Cam, p: Pt): Pt => ({ x: (p.x - cam.x) / cam.s, y: (p.y - cam.y) / cam.s });

/** Zooms to `s`, keeping the picture's point under `p` where it is. */
export function zoomAround(cam: Cam, s: number, p: Pt, img: Size2, view: Size2): Cam {
  const at = camToImage(cam, p);
  return clampCam({ s, x: p.x - at.x * s, y: p.y - at.y * s }, img, view);
}

/** A view at scale `s` with the picture's point (`ix`, `iy`) in its middle. */
export const centreCam = (ix: number, iy: number, s: number, img: Size2, view: Size2): Cam =>
  clampCam({ s, x: view.w / 2 - ix * s, y: view.h / 2 - iy * s }, img, view);

/** The picture's point in the middle of the view. */
export const camCentre = (cam: Cam, view: Size2): Pt => camToImage(cam, { x: view.w / 2, y: view.h / 2 });

/**
 * Where a box dragged from `a` to `b` (view pixels) zooms to: the scale that shows the box in the
 * view with a little room around it, and the picture's point in its middle. Clicks too small to be
 * a box come back null.
 */
export function boxZoom(cam: Cam, a: Pt, b: Pt, view: Size2, min: number, max: number, room = 0.94): { s: number; cx: number; cy: number } | null {
  const w = Math.abs(b.x - a.x);
  const h = Math.abs(b.y - a.y);
  if (w < 6 && h < 6) return null;
  const s = Math.min(max, Math.max(min, cam.s * Math.min(view.w / Math.max(4, w), view.h / Math.max(4, h)) * room));
  const mid = camToImage(cam, { x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 });
  return { s, cx: mid.x, cy: mid.y };
}

/**
 * The fixed point of the move from `from` to `to`: easing around it keeps the path straight, so a
 * fly-in heads right at its target. Null when only the scale is the same (a plain move).
 */
export function flyAnchor(from: Cam, to: Cam): Pt | null {
  const d = 1 / from.s - 1 / to.s;
  if (Math.abs(d) < 1e-9) return null;
  return { x: (from.x / from.s - to.x / to.s) / d, y: (from.y / from.s - to.y / to.s) / d };
}

/**
 * One frame of easing from `cur` toward `to`: the scale moves by a share `k` of the way (by ratio),
 * keeping the picture's point under `anchor` on its own straight path. `done` once close enough to snap.
 */
export function easeCam(cur: Cam, to: Cam, k: number, anchor: Pt | null): { cam: Cam; done: boolean } {
  const p = anchor ?? { x: 0, y: 0 };
  const a = camToImage(cur, p);
  const b = camToImage(to, p);
  const s = anchor ? Math.exp(Math.log(cur.s) + (Math.log(to.s) - Math.log(cur.s)) * k) : cur.s + (to.s - cur.s) * k;
  const cam = anchor
    ? { s, x: p.x - (a.x + (b.x - a.x) * k) * s, y: p.y - (a.y + (b.y - a.y) * k) * s }
    : { s, x: cur.x + (to.x - cur.x) * k, y: cur.y + (to.y - cur.y) * k };
  const done = Math.abs(Math.log(to.s / cam.s)) < 0.0008 && Math.abs(to.x - cam.x) < 0.3 && Math.abs(to.y - cam.y) < 0.3;
  return { cam: done ? { ...to } : cam, done };
}

/** The share of a frame's way to go: frame-rate independent damping. */
export const easeShare = (seconds: number, rate = 13) => 1 - Math.exp(-Math.max(0, seconds) * rate);

/** The part of the picture a view shows, each side 0 to 1, or null when all of it shows. */
export function camPart(cam: Cam, img: Size2, view: Size2): InView | null {
  const w = img.w * cam.s;
  const h = img.h * cam.s;
  if (w <= view.w + 1 && h <= view.h + 1) return null;
  const x0 = Math.max(0, -cam.x / w);
  const y0 = Math.max(0, -cam.y / h);
  const x1 = Math.min(1, (view.w - cam.x) / w);
  const y1 = Math.min(1, (view.h - cam.y) / h);
  return { x: x0, y: y0, w: Math.max(0, x1 - x0), h: Math.max(0, y1 - y0) };
}

/** The detail's viewfinder: the part of the picture (in its own pixels) the detail view shows. */
export function finderOf(cam: Cam, img: Size2, view: Size2): { x: number; y: number; w: number; h: number } {
  const a = camToImage(cam, { x: 0, y: 0 });
  const b = camToImage(cam, { x: view.w, y: view.h });
  const x = Math.max(0, a.x);
  const y = Math.max(0, a.y);
  return { x, y, w: Math.max(0, Math.min(img.w, b.x) - x), h: Math.max(0, Math.min(img.h, b.y) - y) };
}

/**
 * A viewfinder corner dragged to `p` (picture pixels) while the opposite corner `fixed` stays put:
 * the detail's new scale, from the wider of the drag's two sides kept to the view's shape, and the
 * new middle of the finder.
 */
export function resizeFinder(fixed: Pt, p: Pt, img: Size2, view: Size2, min: number, max: number): { s: number; cx: number; cy: number } {
  const aspect = view.w / view.h;
  const want = Math.max(Math.abs(p.x - fixed.x), Math.abs(p.y - fixed.y) * aspect, 1);
  const s = Math.min(max, Math.max(min, view.w / want));
  const w = view.w / s;
  const h = view.h / s;
  const sx = p.x >= fixed.x ? 1 : -1;
  const sy = p.y >= fixed.y ? 1 : -1;
  const cx = Math.min(img.w, Math.max(0, fixed.x + (sx * w) / 2));
  const cy = Math.min(img.h, Math.max(0, fixed.y + (sy * h) / 2));
  return { s, cx, cy };
}

/** Overview beside the detail, or above it: whichever shows the whole picture bigger. */
export function detailLayout(area: Size2, img: Size2, gap = 12, tag = 44): "side" | "stack" {
  if (!img.w || !img.h) return "side";
  const side = Math.min(((area.w - gap) / 2 - 20) / img.w, (area.h - tag) / img.h);
  const stack = Math.min((area.w - 20) / img.w, ((area.h - gap) / 2 - tag) / img.h);
  return stack > side * 1.1 ? "stack" : "side";
}

/** A typed percentage ("250", "250%", " 2.5 x") as a scale, or null when it is not one. */
export function parsePercent(text: string): number | null {
  const m = /^\s*(\d+(?:\.\d+)?)\s*(%|x|×)?\s*$/i.exec(text);
  if (!m) return null;
  const n = Number(m[1]);
  if (!(n > 0)) return null;
  return m[2] && m[2] !== "%" ? n : n / 100;
}
