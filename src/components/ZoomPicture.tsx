// A picture that zooms and moves around. Pinch, ⌘-scroll, a double-click, the keys + − 0 or the
// − % + pill zoom it, where the pointer is; a drag or two fingers move it; a little map shows
// where you are and takes you elsewhere.
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { PointerEvent as ReactPointerEvent, RefObject } from "react";
import { clampCentre, closerThanFit, inView, keepUnder, offsetFor, stepZoom, zoomTo } from "../lib/zoom";
import type { InView, ZoomLevel } from "../lib/zoom";
import { Icon } from "./Icon";
import "../zoom.css";

interface ZoomState {
  key: string;
  level: ZoomLevel;
  /** The scale the picture shows at when it fits, once measured. */
  fit: number;
  /** The point of the picture in the middle of the view, 0 to 1 across and down. */
  fx: number;
  fy: number;
}

export interface Zoom extends ZoomState {
  /** The scale it shows at now. */
  scale: number;
  set(patch: Partial<Omit<ZoomState, "key">> | ((was: ZoomState) => Partial<Omit<ZoomState, "key">>)): void;
  /** Zooms keeping the middle where it is; back at fit, the middle is the picture's. */
  to(level: ZoomLevel): void;
}

/** One picture's zoom, shared by the picture and the pill in the viewer's foot. A new key starts at fit. */
export function useZoom(key: string): Zoom {
  const [state, setState] = useState<ZoomState>(() => ({ key, level: "fit", fit: 1, fx: 0.5, fy: 0.5 }));
  const fresh = (): ZoomState => ({ key, level: "fit", fit: 1, fx: 0.5, fy: 0.5 });
  const now = state.key === key ? state : fresh();
  const set: Zoom["set"] = (patch) =>
    setState((was) => {
      const base = was.key === key ? was : fresh();
      return { ...base, ...(typeof patch === "function" ? patch(base) : patch) };
    });
  return {
    ...now,
    scale: now.level === "fit" ? now.fit : now.level,
    set,
    to: (level) => set(level === "fit" ? { level, fx: 0.5, fy: 0.5 } : { level }),
  };
}

/** True when a key press is going into a field rather than to the picture. */
export const typing = (event: KeyboardEvent) =>
  event.target instanceof Element && Boolean(event.target.closest("input, textarea, select, [contenteditable]"));

/** The zoom a key asks for, or null: + and = in, − out, 0 back to fit; with or without ⌘. */
export function zoomKey(event: KeyboardEvent, scale: number, fit: number): ZoomLevel | null {
  if (event.altKey || typing(event)) return null;
  if (event.key === "+" || event.key === "=") return stepZoom(scale, 1, fit);
  if (event.key === "-" || event.key === "_") return stepZoom(scale, -1, fit);
  if (event.key === "0") return "fit";
  return null;
}

/** Calls `onPinch` with a scale for trackpad pinches and ⌘-scroll, and `onScroll` for plain scrolling. */
export function useZoomGestures(
  target: RefObject<HTMLElement | null>,
  handlers: { onPinch(factor: number, x: number, y: number, start: boolean): void; onScroll?(dx: number, dy: number): boolean },
) {
  const latest = useRef(handlers);
  latest.current = handlers;
  useEffect(() => {
    const el = target.current;
    if (!el) return;
    // WebKit reports a pinch as gesture events with a scale from where it started; others as ⌃-scroll.
    let pinching = false;
    const onWheel = (event: WheelEvent) => {
      if (event.ctrlKey || event.metaKey) {
        event.preventDefault();
        if (pinching) return;
        const step = Math.max(-40, Math.min(40, event.deltaMode === 1 ? event.deltaY * 16 : event.deltaY));
        latest.current.onPinch(Math.exp(-step * 0.008), event.clientX, event.clientY, true);
      } else if (latest.current.onScroll?.(event.deltaX, event.deltaY)) {
        event.preventDefault();
      }
    };
    type Gesture = Event & { scale: number; clientX: number; clientY: number };
    const onStart = (event: Event) => {
      event.preventDefault();
      pinching = true;
      const g = event as Gesture;
      latest.current.onPinch(1, g.clientX, g.clientY, true);
    };
    const onChange = (event: Event) => {
      event.preventDefault();
      const g = event as Gesture;
      latest.current.onPinch(g.scale, g.clientX, g.clientY, false);
    };
    const onEnd = (event: Event) => {
      event.preventDefault();
      pinching = false;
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
  }, [target]);
}

export function MinusGlyph() {
  return (
    <svg className="i small" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.4" strokeLinecap="round" aria-hidden="true">
      <path d="M6 12h12" />
    </svg>
  );
}

/** − 150% +: steps out and in; the middle goes between fit and close up. */
export function ZoomPill({ scale, fit, fitted, onZoom }: { scale: number; fit: number; fitted: boolean; onZoom(level: ZoomLevel): void }) {
  const out = stepZoom(scale, -1, fit);
  const into = stepZoom(scale, 1, fit);
  const scaleOf = (level: ZoomLevel) => (level === "fit" ? fit : level);
  const closer = closerThanFit(fit);
  return (
    <span className="zoom-pill" role="group" aria-label="Zoom">
      <button type="button" aria-label="Zoom out" title="Zoom out  −" disabled={scaleOf(out) >= scale * 0.99} onClick={() => onZoom(out)}>
        <MinusGlyph />
      </button>
      <button
        type="button"
        className="zoom-level"
        title={fitted ? (closer === 1 ? "Actual size" : "Closer") : "Fit  0"}
        onClick={() => onZoom(fitted ? closer : "fit")}
      >
        {fitted ? "Fit" : `${Math.round(scale * 100)}%`}
      </button>
      <button type="button" aria-label="Zoom in" title="Zoom in  +" disabled={scaleOf(into) <= scale * 1.01} onClick={() => onZoom(into)}>
        <Icon name="plus" small />
      </button>
    </span>
  );
}

/** The whole picture, small, with the part in view outlined. A press or drag on it goes there. */
export function ZoomMap(props: { url: string; view: InView; aspect: number; crisp?: boolean; onGo(fx: number, fy: number): void }) {
  const { url, view, crisp, onGo } = props;
  function go(event: ReactPointerEvent<HTMLSpanElement>) {
    const box = event.currentTarget.getBoundingClientRect();
    onGo(Math.min(1, Math.max(0, (event.clientX - box.left) / box.width)), Math.min(1, Math.max(0, (event.clientY - box.top) / box.height)));
  }
  return (
    <span className="zoom-map" aria-hidden="true">
      <span
        className="zoom-map-in"
        // At most 116 px across and 88 px down, the picture's shape kept.
        style={{ width: Math.max(24, Math.min(116, 88 * props.aspect)) }}
        onPointerDown={(event) => {
          event.stopPropagation();
          event.currentTarget.setPointerCapture(event.pointerId);
          go(event);
        }}
        onPointerMove={(event) => event.currentTarget.hasPointerCapture(event.pointerId) && go(event)}
      >
        <img src={url} alt="" draggable={false} className={crisp ? "crisp" : undefined} />
        <span
          className="zoom-map-view"
          style={{ left: `${view.x * 100}%`, top: `${view.y * 100}%`, width: `${view.w * 100}%`, height: `${view.h * 100}%` }}
        />
      </span>
    </span>
  );
}

interface WellProps {
  zoom: Zoom;
  url: string;
  alt: string;
  /** The picture's size, when known before it loads. */
  width?: number;
  height?: number;
  onSize?(width: number, height: number): void;
  onError?(): void;
}

/** A picture in a viewer over the window: fitted at first, then zoomed in a view the size the window allows. */
export function ZoomWell({ zoom, url, alt, width, height, onSize, onError }: WellProps) {
  const [natural, setNatural] = useState<{ w: number; h: number } | null>(width && height ? { w: width, h: height } : null);
  const well = useRef<HTMLDivElement>(null);
  const fitted = useRef<HTMLImageElement>(null);
  const port = useRef<HTMLDivElement>(null);
  const [view, setView] = useState({ w: 0, h: 0 });
  const [moving, setMoving] = useState(false);
  /** A point of the picture to keep under the pointer once the zoom is drawn. */
  const anchor = useRef<{ u: number; v: number; x: number; y: number } | null>(null);
  const pinchFrom = useRef(1);
  const zoomed = zoom.level !== "fit" && natural != null;
  const W = natural ? natural.w * zoom.scale : 0;
  const H = natural ? natural.h * zoom.scale : 0;
  const latest = useRef({ zoom, natural, view, W, H });
  latest.current = { zoom, natural, view, W, H };

  // Fitted, the window decides the scale; it is measured for the pill and the steps.
  useLayoutEffect(() => {
    const img = fitted.current;
    if (!img || !natural || zoomed || typeof ResizeObserver === "undefined") return;
    const measure = () => {
      if (!img.clientWidth) return;
      const fit = img.clientWidth / natural.w;
      if (Math.abs(fit - latest.current.zoom.fit) > 0.001) latest.current.zoom.set({ fit });
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(img);
    return () => observer.disconnect();
  }, [natural, zoomed]);

  // Zoomed, the view is as big as the picture, up to what the window allows.
  useLayoutEffect(() => {
    const el = port.current;
    if (!el) return;
    const measure = () => setView((was) => (was.w === el.clientWidth && was.h === el.clientHeight ? was : { w: el.clientWidth, h: el.clientHeight }));
    measure();
    const a = anchor.current;
    if (a) {
      anchor.current = null;
      const box = el.getBoundingClientRect();
      latest.current.zoom.set({
        fx: keepUnder(a.u, a.x - box.left - el.clientLeft, el.clientWidth, W),
        fy: keepUnder(a.v, a.y - box.top - el.clientTop, el.clientHeight, H),
      });
    }
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    return () => observer.disconnect();
  }, [zoomed, W, H]);

  /** Zooms to `level`, keeping the point under (x, y) where it is; without a point, the middle stays. */
  function zoomAt(level: ZoomLevel, x?: number, y?: number) {
    const now = latest.current;
    if (!now.natural) return;
    if (level === "fit") return now.zoom.set({ level, fx: 0.5, fy: 0.5 });
    const img = port.current?.querySelector("img") ?? fitted.current;
    if (img && x != null && y != null) {
      const box = img.getBoundingClientRect();
      anchor.current = {
        u: (x - box.left - img.clientLeft) / (img.clientWidth || 1),
        v: (y - box.top - img.clientTop) / (img.clientHeight || 1),
        x,
        y,
      };
    }
    now.zoom.set({ level });
  }

  useZoomGestures(well, {
    onPinch(factor, x, y, start) {
      const { zoom: z } = latest.current;
      if (start) pinchFrom.current = z.scale;
      zoomAt(zoomTo((start ? z.scale : pinchFrom.current) * factor, z.fit), x, y);
    },
    onScroll(dx, dy) {
      const { zoom: z, view: v, W: w, H: h } = latest.current;
      if (z.level === "fit") return false;
      z.set((was) => ({ fx: clampCentre(was.fx + dx / w, v.w, w), fy: clampCentre(was.fy + dy / h, v.h, h) }));
      return true;
    },
  });

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      const { zoom: z } = latest.current;
      const level = zoomKey(event, z.scale, z.fit);
      if (level == null) return;
      event.preventDefault();
      zoomAt(level);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  /** A drag moves the picture with the pointer, even out past the view's edge. */
  function drag(event: ReactPointerEvent<HTMLDivElement>) {
    if (event.button !== 0 || !zoomed || (event.target as Element).closest(".zoom-map")) return;
    event.preventDefault();
    const from = { x: event.clientX, y: event.clientY, fx: zoom.fx, fy: zoom.fy };
    setMoving(true);
    const move = (e: PointerEvent) =>
      zoom.set({
        fx: clampCentre(from.fx - (e.clientX - from.x) / W, view.w, W),
        fy: clampCentre(from.fy - (e.clientY - from.y) / H, view.h, H),
      });
    const up = () => {
      setMoving(false);
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
      window.removeEventListener("pointercancel", up);
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
    window.addEventListener("pointercancel", up);
  }

  const shown = zoomed ? inView(zoom.fx, zoom.fy, view, { w: W, h: H }) : null;
  return (
    <div
      className="zoom-well"
      ref={well}
      onDoubleClick={(event) => {
        if (event.target instanceof Element && event.target.closest(".zoom-map")) return;
        if (zoomed) zoomAt("fit");
        else zoomAt(closerThanFit(zoom.fit), event.clientX, event.clientY);
      }}
    >
      {zoomed ? (
        <div className={moving ? "zoom-port moving" : "zoom-port"} ref={port} style={{ width: W + 4, height: H + 4 }} onPointerDown={drag}>
          <img
            src={url}
            alt={alt}
            draggable={false}
            className={zoom.scale >= 2 ? "crisp" : undefined}
            style={{ width: W, height: H, left: offsetFor(zoom.fx, view.w, W), top: offsetFor(zoom.fy, view.h, H) }}
          />
          {shown && natural && (
            <ZoomMap url={url} view={shown} aspect={natural.w / natural.h} crisp={zoom.scale >= 2} onGo={(fx, fy) => zoom.set({ fx, fy })} />
          )}
        </div>
      ) : (
        <img
          ref={fitted}
          src={url}
          alt={alt}
          width={natural?.w}
          height={natural?.h}
          decoding="async"
          draggable={false}
          onLoad={(event) => {
            const w = event.currentTarget.naturalWidth;
            const h = event.currentTarget.naturalHeight;
            setNatural((was) => (was && was.w === w && was.h === h ? was : { w, h }));
            onSize?.(w, h);
          }}
          onError={onError}
        />
      )}
    </div>
  );
}
