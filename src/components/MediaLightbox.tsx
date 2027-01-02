// A picture or a video over the whole window, with nothing round it: three thin buttons in the
// corner, a line of small print at the foot, and the rest in the ··· menu. ZoomStage, the picture
// that zooms and moves, is the Page tab's too.

import { useEffect, useImperativeHandle, useLayoutEffect, useRef, useState } from "react";
import type { CSSProperties, PointerEvent as ReactPointerEvent, Ref, RefObject } from "react";
import { createPortal } from "react-dom";
import { api } from "../lib/api";
import { closeLightbox, copyPicture, handoffOf, mayBeClear, playbackOf, setHandoff, stepLightbox, takeHandoff, useLightbox } from "../lib/lightbox";
import type { LightboxItem } from "../lib/lightbox";
import { linkAppOf, openOutside, revealOutside } from "../lib/links";
import type { LinkApp } from "../lib/links";
import { isReducedMotion } from "../lib/motion";
import { keyOf, showPage, sourceOf } from "../lib/pages";
import { FILES } from "../lib/platform";
import { ZOOM_MAX, clampCam, closerThanFit, easeCam, easeShare, flyAnchor, nudgeZoom, wheelFactor, wheelKind, zoomAround } from "../lib/zoom";
import type { Cam, Pt, Size2, WheelKind } from "../lib/zoom";
import { copy } from "./CopyButton";
import { playAlone } from "./reviewBits";
import { Glyph, IDLE_MS, VideoPlayer, fullscreenNow, leaveFullscreen } from "./VideoPlayer";
import { typing } from "./ZoomPicture";
import "../lightbox.css";

/* ---------- A picture that zooms and moves ---------- */

export type Backdrop = "auto" | "dark" | "paper" | "checker";

/** How a picture shows now: its scale, the scale it fits at, and whether it is closer than that. */
export interface Look {
  scale: number;
  fit: number;
  zoomed: boolean;
}

export interface Stage {
  /** The whole picture again. */
  toFit(): void;
  /** At its own size. */
  toActual(): void;
  /** A little in (1) or out (-1). */
  nudge(dir: 1 | -1): void;
}

interface StageProps {
  url: string;
  alt: string;
  /** In pixels, when known before it loads. */
  width?: number;
  height?: number;
  /** It may be see-through: fine checks show behind it. */
  clear?: boolean;
  backdrop?: Backdrop;
  /** The room a picture that fits takes of the view. */
  room(view: Size2): Size2;
  /** + − and 0 zoom it from anywhere in the window. */
  keys?: boolean;
  ref?: Ref<Stage>;
  onLook?(look: Look): void;
  onSize?(width: number, height: number): void;
  onError?(): void;
  /** A press beside the picture. */
  onAside?(): void;
}

/** A picture a hair closer than it fits is not zoomed yet. */
const ZOOMED = 1.02;
/** A key's step in or out. */
const STEP = 0.35;
/** A trackpad sends a stream of events; ones closer together than this are one gesture. */
const SAME_GESTURE_MS = 180;

const middle = (view: Size2): Pt => ({ x: view.w / 2, y: view.h / 2 });
const sameSize = (a: Size2 | null, b: Size2) => a !== null && a.w === b.w && a.h === b.h;

export function ZoomStage({ url, alt, width, height, clear, backdrop = "auto", room, keys, ref, ...on }: StageProps) {
  const box = useRef<HTMLDivElement>(null);
  const frame = useRef<HTMLDivElement>(null);
  const [loaded, setLoaded] = useState(false);
  const [look, setLook] = useState<Look>({ scale: 1, fit: 1, zoomed: false });
  const [moving, setMoving] = useState(false);
  /** Where the picture is, where it is going, and the point of the view it holds on to on the way. */
  const cam = useRef({ cur: null as Cam | null, tgt: { s: 1, x: 0, y: 0 } as Cam, anchor: null as Pt | null, raf: 0, last: 0 });
  const img = useRef<Size2 | null>(width && height ? { w: width, h: height } : null);
  const view = useRef<Size2>({ w: 0, h: 0 });
  const fit = useRef(1);
  /** The press that is ending moved the picture, so it is no press beside it. */
  const moved = useRef(false);

  function draw() {
    const el = frame.current;
    const { cur } = cam.current;
    if (!el || !cur || !img.current) return;
    // Sized, not scaled: its corners, hairline and checks stay as they are at every zoom.
    el.style.width = `${img.current.w * cur.s}px`;
    el.style.height = `${img.current.h * cur.s}px`;
    el.style.transform = `translate3d(${cur.x}px, ${cur.y}px, 0)`;
  }

  function tick(now: number) {
    const c = cam.current;
    c.raf = 0;
    if (!c.cur) return;
    const seconds = Math.min(64, Math.max(0, now - c.last)) / 1000;
    c.last = now;
    const { cam: next, done } = easeCam(c.cur, c.tgt, easeShare(seconds), c.anchor);
    c.cur = next;
    draw();
    if (!done) c.raf = requestAnimationFrame(tick);
  }

  /** Goes to `tgt`: by easing round `anchor`, or at once. */
  function go(tgt: Cam, anchor: Pt | null, atOnce = false) {
    const c = cam.current;
    c.tgt = tgt;
    c.anchor = anchor;
    if (atOnce || !c.cur || isReducedMotion()) {
      cancelAnimationFrame(c.raf);
      c.raf = 0;
      c.cur = tgt;
      draw();
    } else if (!c.raf) {
      c.last = performance.now();
      c.raf = requestAnimationFrame(tick);
    }
    const next = { scale: tgt.s, fit: fit.current, zoomed: tgt.s > fit.current * ZOOMED };
    setLook((was) => (was.scale === next.scale && was.fit === next.fit ? was : next));
  }

  const fitted = (): Cam => clampCam({ s: fit.current, x: 0, y: 0 }, img.current as Size2, view.current);

  function toFit() {
    if (!img.current) return;
    const tgt = fitted();
    go(tgt, cam.current.cur && flyAnchor(cam.current.cur, tgt));
  }

  function zoomAt(scale: number, at: Pt = middle(view.current), atOnce = false) {
    if (!img.current) return;
    const s = Math.min(ZOOM_MAX, Math.max(fit.current, scale));
    go(zoomAround(cam.current.tgt, s, at, img.current, view.current), at, atOnce);
  }

  function panBy(dx: number, dy: number, atOnce = false) {
    if (!img.current) return;
    const { tgt } = cam.current;
    go(clampCam({ s: tgt.s, x: tgt.x + dx, y: tgt.y + dy }, img.current, view.current), null, atOnce);
  }

  const isZoomed = () => cam.current.tgt.s > fit.current * ZOOMED;

  /** Fits the picture to the view again when either has another size. One that is zoomed keeps its scale. */
  function measure() {
    const el = box.current;
    if (!el || !img.current) return;
    const first = cam.current.cur === null;
    const held = !first && isZoomed();
    view.current = { w: el.clientWidth, h: el.clientHeight };
    if (!view.current.w || !view.current.h) return;
    const most = room(view.current);
    fit.current = Math.max(0.005, Math.min(most.w / img.current.w, most.h / img.current.h, 1));
    if (held && cam.current.tgt.s > fit.current * ZOOMED) return go(clampCam(cam.current.tgt, img.current, view.current), null, true);
    const tgt = fitted();
    go(tgt, null, true);
    // It arrives from a little further off.
    if (!first || isReducedMotion()) return;
    cam.current.cur = clampCam({ ...tgt, s: tgt.s * 0.965 }, img.current, view.current);
    draw();
    go(tgt, middle(view.current));
  }

  const now = useRef({ toFit, zoomAt, panBy, isZoomed, measure });
  now.current = { toFit, zoomAt, panBy, isZoomed, measure };

  useImperativeHandle(
    ref,
    () => ({
      toFit: () => now.current.toFit(),
      toActual: () => now.current.zoomAt(1),
      nudge: (dir) => now.current.zoomAt(nudgeZoom(cam.current.tgt.s, dir, fit.current, ZOOM_MAX, STEP)),
    }),
    [],
  );

  const { onLook } = on;
  useEffect(() => onLook?.(look), [look, onLook]);

  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
    now.current.measure();
    const sizes = new ResizeObserver(() => {
      if (!sameSize(view.current, { w: el.clientWidth, h: el.clientHeight })) now.current.measure();
    });
    sizes.observe(el);
    const c = cam.current;
    return () => {
      sizes.disconnect();
      cancelAnimationFrame(c.raf);
      c.raf = 0;
    };
  }, []);

  // A wheel and a pinch zoom where the pointer is; two fingers move a picture that is zoomed.
  useEffect(() => {
    const el = box.current;
    if (!el) return;
    const local = (event: { clientX: number; clientY: number }): Pt => {
      const at = el.getBoundingClientRect();
      return { x: event.clientX - at.left, y: event.clientY - at.top };
    };
    let gesture: { kind: WheelKind; at: number } = { kind: "zoom", at: -Infinity };
    /** The scale a pinch started at, while there is one. WebKit tells of it in events of its own. */
    let pinch: number | null = null;
    const onWheel = (event: WheelEvent) => {
      event.preventDefault();
      if (pinch !== null) return;
      // The first event of a gesture says what all of it does.
      const at = performance.now();
      let { kind } = gesture;
      if (at - gesture.at >= SAME_GESTURE_MS) {
        kind = wheelKind({
          deltaX: event.deltaX,
          deltaY: event.deltaY,
          deltaMode: event.deltaMode,
          ctrlKey: event.ctrlKey,
          metaKey: event.metaKey,
          wheelDeltaY: (event as WheelEvent & { wheelDeltaY?: number }).wheelDeltaY,
        });
        if (kind === "pan" && !now.current.isZoomed()) kind = "zoom";
      }
      gesture = { kind, at };
      if (kind === "pan") {
        const unit = event.deltaMode === 1 ? 16 : event.deltaMode === 2 ? 400 : 1;
        return now.current.panBy(-event.deltaX * unit, -event.deltaY * unit);
      }
      // A pinch comes as ⌃ with small steps, and zooms faster than a wheel's notches with ⌘ or ⌃ held.
      const pinched = event.ctrlKey && !event.metaKey && event.deltaMode === 0 && Math.abs(event.deltaY) < 50;
      now.current.zoomAt(cam.current.tgt.s * wheelFactor(event.deltaY, event.deltaMode, pinched), local(event));
    };
    type Gesture = Event & { scale: number; clientX: number; clientY: number };
    const onStart = (event: Event) => {
      event.preventDefault();
      pinch = cam.current.tgt.s;
    };
    const onChange = (event: Event) => {
      event.preventDefault();
      if (pinch !== null) now.current.zoomAt(pinch * (event as Gesture).scale, local(event as Gesture), true);
    };
    const onEnd = (event: Event) => {
      event.preventDefault();
      pinch = null;
    };
    el.addEventListener("wheel", onWheel, { passive: false });
    el.addEventListener("gesturestart", onStart);
    el.addEventListener("gesturechange", onChange);
    el.addEventListener("gestureend", onEnd);
    return () => {
      el.removeEventListener("wheel", onWheel);
      el.removeEventListener("gesturestart", onStart);
      el.removeEventListener("gesturechange", onChange);
      el.removeEventListener("gestureend", onEnd);
    };
  }, []);

  useEffect(() => {
    if (!keys) return;
    const onKey = (event: KeyboardEvent) => {
      if (event.altKey || event.defaultPrevented || typing(event)) return;
      if (event.key === "0") now.current.toFit();
      else if (event.key === "+" || event.key === "=") now.current.zoomAt(nudgeZoom(cam.current.tgt.s, 1, fit.current, ZOOM_MAX, STEP));
      else if (event.key === "-" || event.key === "_") now.current.zoomAt(nudgeZoom(cam.current.tgt.s, -1, fit.current, ZOOM_MAX, STEP));
      else return;
      event.preventDefault();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [keys]);

  const from = useRef<Pt | null>(null);
  function onPointerDown(event: ReactPointerEvent<HTMLDivElement>) {
    moved.current = false;
    if (event.button !== 0 || !isZoomed() || (event.target as Element).closest("button")) return;
    event.currentTarget.setPointerCapture(event.pointerId);
    from.current = { x: event.clientX, y: event.clientY };
    setMoving(true);
  }
  function onPointerMove(event: ReactPointerEvent<HTMLDivElement>) {
    const last = from.current;
    if (!last) return;
    const dx = event.clientX - last.x;
    const dy = event.clientY - last.y;
    if (!moved.current && Math.hypot(dx, dy) < 3) return;
    moved.current = true;
    from.current = { x: event.clientX, y: event.clientY };
    panBy(dx, dy, true);
  }
  function endMove() {
    from.current = null;
    setMoving(false);
  }

  return (
    <div
      ref={box}
      className={["stage", look.zoomed && "zoomed", moving && "moving"].filter(Boolean).join(" ")}
      onPointerDown={onPointerDown}
      onPointerMove={onPointerMove}
      onPointerUp={endMove}
      onPointerCancel={endMove}
      onLostPointerCapture={endMove}
      onClick={(event) => {
        // A drag holds the pointer, so its click lands on the stage wherever it ends.
        if (event.target === event.currentTarget && !moved.current && event.detail < 2) onAsidePress(event.clientX, event.clientY);
      }}
      onDoubleClick={(event) => {
        if ((event.target as Element).closest("button") || !onPicture(event.clientX, event.clientY)) return;
        const at = event.currentTarget.getBoundingClientRect();
        if (isZoomed()) toFit();
        else zoomAt(closerThanFit(fit.current), { x: event.clientX - at.left, y: event.clientY - at.top });
      }}
    >
      <div ref={frame} className={["stage-frame", loaded && "loaded", clear && "clear", backdrop !== "auto" && backdrop].filter(Boolean).join(" ")}>
        <img
          src={url}
          alt={alt}
          draggable={false}
          decoding="async"
          className={look.scale >= 2 ? "crisp" : undefined}
          onLoad={({ currentTarget: at }) => {
            // A drawing without a size of its own says 0.
            const found = { w: at.naturalWidth || 512, h: at.naturalHeight || 512 };
            if (!sameSize(img.current, found) || !cam.current.cur) {
              img.current = found;
              measure();
            }
            setLoaded(true);
            on.onSize?.(found.w, found.h);
          }}
          onError={on.onError}
        />
      </div>
      <div className={look.zoomed ? "stage-toast on" : "stage-toast"}>
        <span>{Math.round(look.scale * 100)}%</span>
        <button type="button" title="Fit  0" onClick={toFit}>
          Reset
        </button>
      </div>
    </div>
  );

  /** Whether a point of the window is on the picture. A held pointer's presses all land on the stage. */
  function onPicture(x: number, y: number): boolean {
    const at = frame.current?.getBoundingClientRect();
    return Boolean(at && x >= at.left && x <= at.right && y >= at.top && y <= at.bottom);
  }

  function onAsidePress(x: number, y: number) {
    if (!onPicture(x, y)) on.onAside?.();
  }
}

/* ---------- The viewer ---------- */

const LIGHTBOX_ROOM = (view: Size2): Size2 => ({ w: view.w * 0.86, h: view.h * 0.82 });
const BACKDROPS: [Backdrop, string][] = [
  ["auto", "Auto"],
  ["dark", "Dark"],
  ["paper", "Paper"],
  ["checker", "Checker"],
];
const SPEEDS = [0.5, 1, 1.5, 2];
/** How long a word about what was just done stays. */
const SAID_MS = 1600;

/** Where an item loads from, once it is known. What a message carried is read, and let go of after. */
function useSource(item: LightboxItem): { url: string | null; mediaType?: string; lost: boolean } {
  const [read, setRead] = useState<{ key: string; url: string | null; mediaType?: string } | null>(null);
  const reading = typeof item.source !== "string";
  const latest = useRef(item);
  latest.current = item;
  useEffect(() => {
    const { key, source } = latest.current;
    if (typeof source === "string") return;
    let wanted = true;
    let url: string | null = null;
    source().then(
      (blob) => {
        if (!wanted) return;
        url = URL.createObjectURL(blob);
        setRead({ key, url, mediaType: blob.type });
      },
      () => wanted && setRead({ key, url: null }),
    );
    return () => {
      wanted = false;
      if (!url) return;
      URL.revokeObjectURL(url);
      setRead(null);
    };
  }, [item.key, reading]);

  if (typeof item.source === "string") return { url: item.source, mediaType: item.mediaType, lost: false };
  const mine = read?.key === item.key ? read : null;
  return { url: mine?.url ?? null, mediaType: mine?.mediaType ?? item.mediaType, lost: mine !== null && mine.url === null };
}

interface FilmProps {
  item: LightboxItem;
  url: string;
  rate: number;
  loop: boolean;
  video: RefObject<HTMLVideoElement | null>;
  onError(): void;
}

/** The video of the viewer, going on from where the Page tab had it. */
function Film({ item, url, rate, loop, video, onError }: FilmProps) {
  const key = item.target ? keyOf(item.target) : null;
  const [start] = useState(() => (key ? handoffOf(key) : null));
  const [size, setSize] = useState<Size2 | null>(item.width && item.height ? { w: item.width, h: item.height } : null);
  useEffect(() => {
    if (key) takeHandoff(key);
  }, [key]);
  return (
    <div className={size ? "lb-film loaded" : "lb-film"} style={{ "--w": size?.w ?? 1280, "--h": size?.h ?? 720 } as CSSProperties}>
      <VideoPlayer
        ref={video}
        src={url}
        label={item.name}
        autoPlay={start?.playing ?? true}
        initialTime={start?.time}
        initialMuted={start?.muted}
        playbackRate={rate}
        loop={loop}
        onPlay={playAlone}
        onLoadedMetadata={(media) => setSize({ w: media.videoWidth || 1280, h: media.videoHeight || 720 })}
        onError={onError}
      />
    </div>
  );
}

interface Props {
  items: LightboxItem[];
  /** The one that is open. */
  at: number;
  /** What takes the focus back after, when it is not what has it now. */
  opener?: HTMLElement | null;
  onStep(by: number): void;
  onClose(): void;
}

export function MediaLightbox({ items, at, opener = null, onStep, onClose }: Props) {
  const item = items[at];
  const { url, mediaType, lost } = useSource(item);
  const card = useRef<HTMLDivElement>(null);
  const more = useRef<HTMLButtonElement>(null);
  const menuBox = useRef<HTMLDivElement>(null);
  const stage = useRef<Stage>(null);
  const video = useRef<HTMLVideoElement>(null);
  const [menu, setMenu] = useState(false);
  const [idle, setIdle] = useState(false);
  const [backdrop, setBackdrop] = useState<Backdrop>("auto");
  // Each video keeps its own speed and loop, starting from what the Page tab handed over if any.
  const [videoPrefs, setVideoPrefs] = useState<{ key: string; rate: number; loop: boolean }>(() => {
    const start = item.target ? handoffOf(keyOf(item.target)) : null;
    return { key: item.key, rate: start?.rate ?? 1, loop: start?.loop ?? false };
  });
  const activePrefs =
    videoPrefs.key === item.key
      ? videoPrefs
      : (() => {
          const start = item.target ? handoffOf(keyOf(item.target)) : null;
          return { key: item.key, rate: start?.rate ?? 1, loop: start?.loop ?? false };
        })();
  const { rate, loop } = activePrefs;
  const setRate = (next: number) => setVideoPrefs({ key: item.key, rate: next, loop });
  const setLoop = (next: boolean) => setVideoPrefs({ key: item.key, rate, loop: next });
  const [broken, setBroken] = useState<string | null>(null);
  const [size, setSize] = useState<{ key: string; w: number; h: number } | null>(null);
  const [look, setLook] = useState<Look>({ scale: 1, fit: 1, zoomed: false });
  const [app, setApp] = useState<{ key: string; app: LinkApp } | null>(null);
  const [said, setSaid] = useState<{ words: string; ok: boolean; copied?: boolean } | null>(null);
  const timers = useRef<{ idle?: number; said?: number }>({});

  const { target } = item;
  const picture = item.kind === "image";
  const many = items.length > 1;
  const failed = lost || broken === item.key;
  const zoomed = picture && !failed && look.zoomed;
  const shownSize = size?.key === item.key ? size : item.width && item.height ? { w: item.width, h: item.height } : null;

  function wake() {
    setIdle(false);
    window.clearTimeout(timers.current.idle);
    timers.current.idle = window.setTimeout(() => setIdle(true), IDLE_MS);
  }

  function say(words: string, ok: boolean, copied = false) {
    setSaid({ words, ok, copied });
    window.clearTimeout(timers.current.said);
    timers.current.said = window.setTimeout(() => setSaid(null), SAID_MS);
  }

  function step(by: number) {
    if (!many) return;
    setMenu(false);
    onStep(by);
  }

  function dock() {
    if (!target) return;
    if (video.current) setHandoff(keyOf(target), playbackOf(video.current));
    onClose();
    showPage(target);
  }

  function leave(way: typeof openOutside | typeof revealOutside, words: string) {
    if (!target) return;
    setMenu(false);
    video.current?.pause();
    way(sourceOf(target)).catch(() => say(words, false));
  }

  function onCopy() {
    const done = () => say("Copied", true, true);
    const not = () => say("Could not be copied", false, true);
    if (picture) {
      if (url) copyPicture(url).then(done, not);
    } else if (target) {
      // A video goes by its path, which one a message carried has to be asked for.
      const path = target.kind === "preview" ? Promise.resolve(target.path) : api.previewPath(sourceOf(target));
      path.then(copy).then((ok) => (ok ? done() : not()), not);
    }
  }

  function toggleMenu(byKey: boolean) {
    setMenu(!menu);
    if (!menu && byKey) requestAnimationFrame(() => menuBox.current?.querySelector("button")?.focus());
  }

  useEffect(() => {
    wake();
    const held = timers.current;
    return () => {
      window.clearTimeout(held.idle);
      window.clearTimeout(held.said);
    };
  }, []);

  const path = target?.kind === "preview" ? target.path : null;
  useEffect(() => {
    if (!path) return;
    let wanted = true;
    void linkAppOf(path).then((answer) => {
      if (wanted && answer) setApp({ key: path, app: answer });
    });
    return () => {
      wanted = false;
    };
  }, [path]);

  const latest = useRef({ menu, picture, many, target, step, dock, wake, onClose, setMenu });
  latest.current = { menu, picture, many, target, step, dock, wake, onClose, setMenu };

  useEffect(() => {
    const back = opener ?? (document.activeElement instanceof HTMLElement ? document.activeElement : null);
    card.current?.focus({ preventScroll: true });

    /** Does what a key asks for, and says whether the key is done with. */
    function act(event: KeyboardEvent): boolean {
      const now = latest.current;
      const { key } = event;
      const on = event.target instanceof Element && card.current?.contains(event.target) ? event.target : null;
      if (now.picture && (key === "+" || key === "=")) stage.current?.nudge(1);
      else if (now.picture && (key === "-" || key === "_")) stage.current?.nudge(-1);
      else if (now.picture && key === "0") stage.current?.toFit();
      else if (event.metaKey || event.ctrlKey) return false;
      else if (now.picture && key === "1") stage.current?.toActual();
      else if (key === "Escape") {
        // One at a time: the full screen, the menu, then the viewer.
        if (event.repeat) return true;
        if (fullscreenNow()) leaveFullscreen();
        else if (now.menu) {
          // Taken from a row of the menu, the focus goes back to its button.
          if (menuBox.current?.contains(document.activeElement)) more.current?.focus();
          now.setMenu(false);
        } else now.onClose();
      } else if (key === "Tab") {
        // Tab stays among the viewer's own buttons while it is open.
        const stops = [...(card.current?.querySelectorAll<HTMLElement>('button, [role="slider"]') ?? [])].filter(
          (el) => el.getClientRects().length > 0 && getComputedStyle(el).visibility !== "hidden",
        );
        if (stops.length === 0) return true;
        const here = stops.indexOf(document.activeElement as HTMLElement);
        const next = event.shiftKey ? (here <= 0 ? stops.length - 1 : here - 1) : (here + 1) % stops.length;
        stops[next].focus();
      } else if (now.menu && (key === "ArrowDown" || key === "ArrowUp")) {
        const rows = [...(menuBox.current?.querySelectorAll("button") ?? [])];
        const here = rows.indexOf(document.activeElement as HTMLButtonElement);
        const by = key === "ArrowDown" ? 1 : -1;
        rows[here < 0 ? (by > 0 ? 0 : rows.length - 1) : (here + by + rows.length) % rows.length]?.focus();
      } else if (on?.closest('[role="slider"]') && /^(?:Arrow|Home|End)/.test(key)) return false;
      else if (key === "ArrowLeft" || key === "ArrowRight") {
        const by = key === "ArrowLeft" ? -1 : 1;
        // Another item would take a video out of the full screen: there (and for a lone video) the arrows seek.
        if ((fullscreenNow() || !now.many) && video.current) {
          const dur = video.current.duration;
          video.current.currentTime = Math.min(Number.isFinite(dur) ? dur : Infinity, Math.max(0, video.current.currentTime + by * 5));
        } else now.step(by);
      } else if (key === " ") {
        // A button under the focus takes Space itself.
        if (on?.closest("button")) return false;
        if (!event.repeat) video.current?.click();
      } else if (key.toLowerCase() === "d" && now.target) {
        if (!event.repeat) now.dock();
      } else return false;
      return true;
    }

    function onKey(event: KeyboardEvent) {
      if (event.altKey) return;
      latest.current.wake();
      if (!act(event)) return;
      // Nothing behind the viewer should act on the same key.
      event.preventDefault();
      event.stopImmediatePropagation();
    }

    window.addEventListener("keydown", onKey, true);
    return () => {
      window.removeEventListener("keydown", onKey, true);
      if (back?.isConnected) back.focus({ preventScroll: true });
    };
    // The opener is the one it was opened with.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const known = app && app.key === path ? app.app : null;
  const openWords = known?.opens && known.app ? `Open in ${known.app}` : known ? null : "Open in its app";
  const copyWords = said?.copied ? said.words : picture ? "Copy the picture" : "Copy path";
  const actualIsFit = look.fit >= 0.99;
  return createPortal(
    <div
      className="lb"
      ref={card}
      role="dialog"
      aria-modal="true"
      aria-label={many ? `${item.name}, ${at + 1} of ${items.length}` : item.name}
      tabIndex={-1}
      data-idle={(idle && !menu) || undefined}
      data-zoomed={zoomed || undefined}
      data-backdrop={picture ? backdrop : "auto"}
      onPointerMove={wake}
      onClickCapture={(event) => {
        // A press anywhere else only closes the menu.
        if (!menu || (event.target as Element).closest(".lb-actions")) return;
        event.stopPropagation();
        setMenu(false);
      }}
    >
      <div className="lb-scrim" />

      {failed || !url ? (
        <div className="stage lb-none" onClick={onClose}>
          {failed && (
            <p role="status">
              {!picture ? "This video could not be played" : target && !lost ? "This picture could not be shown" : "This picture is no longer kept"}
            </p>
          )}
        </div>
      ) : picture ? (
        <ZoomStage
          key={item.key}
          ref={stage}
          url={url}
          alt={item.name}
          width={item.width}
          height={item.height}
          clear={mayBeClear(mediaType, item.name)}
          backdrop={backdrop}
          room={LIGHTBOX_ROOM}
          onLook={setLook}
          onSize={(w, h) => setSize({ key: item.key, w, h })}
          onError={() => setBroken(item.key)}
          onAside={onClose}
        />
      ) : (
        <div className="stage" onClick={(event) => event.target === event.currentTarget && onClose()}>
          <Film key={item.key} item={item} url={url} rate={rate} loop={loop} video={video} onError={() => setBroken(item.key)} />
        </div>
      )}

      {/* A press on these leaves the focus where it is, so the keys go on doing what they did. */}
      <div className="lb-actions" onMouseDown={(event) => event.preventDefault()}>
        <button type="button" className={said?.copied ? "lb-btn lit" : "lb-btn"} aria-label={picture ? "Copy the picture" : "Copy path"} title={copyWords} disabled={failed} onClick={onCopy}>
          <Glyph name={!said?.copied ? "copy" : said.ok ? "check" : "failed"} />
        </button>
        <button
          ref={more}
          type="button"
          className="lb-btn"
          aria-label="More"
          title="More"
          aria-haspopup="menu"
          aria-expanded={menu}
          onClick={(event) => toggleMenu(event.detail === 0)}
        >
          <Glyph name="more" />
        </button>
        <button type="button" className="lb-btn" aria-label="Close" title="Close  Esc" onClick={onClose}>
          <Glyph name="close" />
        </button>
        {menu && (
          <div className="lb-menu" ref={menuBox} role="menu" aria-label="More">
            {target && (
              <>
                <button type="button" role="menuitem" className="lb-row" onClick={dock}>
                  <Glyph name="dock" size={15} />
                  Dock to Page
                  <kbd>D</kbd>
                </button>
                <button type="button" role="menuitem" className="lb-row" onClick={() => leave(revealOutside, "Could not be found")}>
                  <Glyph name="folder" size={15} />
                  Show in {FILES}
                </button>
                {openWords && (
                  <button type="button" role="menuitem" className="lb-row" onClick={() => leave(openOutside, "Could not be opened")}>
                    <Glyph name="open" size={15} />
                    {openWords}
                  </button>
                )}
                <div className="lb-sep" role="separator" />
              </>
            )}
            <div className="lb-label" aria-hidden="true">
              {picture ? "Canvas backdrop" : "Speed"}
            </div>
            <div className="lb-seg" role="group" aria-label={picture ? "Canvas backdrop" : "Speed"}>
              {picture
                ? BACKDROPS.map(([name, words]) => (
                    <button key={name} type="button" role="menuitemradio" aria-checked={backdrop === name} onClick={() => setBackdrop(name)}>
                      {words}
                    </button>
                  ))
                : SPEEDS.map((speed) => (
                    <button key={speed} type="button" role="menuitemradio" aria-checked={rate === speed} onClick={() => setRate(speed)}>
                      {speed}×
                    </button>
                  ))}
            </div>
            {!picture && (
              <button type="button" role="menuitemcheckbox" aria-checked={loop} className="lb-row" onClick={() => setLoop(!loop)}>
                <span className="lb-tick">{loop && <Glyph name="check" size={15} />}</span>
                Loop
              </button>
            )}
          </div>
        )}
      </div>

      {many && (
        <>
          <button type="button" className="lb-edge prev" aria-label="Previous" title="Previous  ←" onMouseDown={(event) => event.preventDefault()} onClick={() => step(-1)}>
            <Glyph name="prev" size={20} />
          </button>
          <button type="button" className="lb-edge next" aria-label="Next" title="Next  →" onMouseDown={(event) => event.preventDefault()} onClick={() => step(1)}>
            <Glyph name="next" size={20} />
          </button>
        </>
      )}

      <div className="lb-foot" onMouseDown={(event) => event.preventDefault()}>
        <div className="lb-caption">
          <span className="name" title={item.name}>
            {said && !said.copied ? said.words : item.name}
          </span>
          {picture && shownSize && (
            <span>
              {shownSize.w} × {shownSize.h}
            </span>
          )}
          {many && (
            <span>
              {at + 1} / {items.length}
            </span>
          )}
          {picture && !failed && (zoomed || !actualIsFit) && (
            <button type="button" title={zoomed ? "Fit  0" : "Actual size  1"} onClick={() => (zoomed ? stage.current?.toFit() : stage.current?.toActual())}>
              {zoomed ? "Fit" : "1:1"}
            </button>
          )}
        </div>
      </div>
      <span className="sr-only" role="status">
        {said?.words}
      </span>
    </div>,
    document.body,
  );
}

/** The viewer that openLightbox opens, once in the window. */
export function MediaLightboxHost() {
  const open = useLightbox();
  return open && <MediaLightbox key={open.id} items={open.items} at={open.at} opener={open.opener} onStep={stepLightbox} onClose={closeLightbox} />;
}
