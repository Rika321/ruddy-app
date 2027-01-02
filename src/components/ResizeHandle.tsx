import { useEffect, useRef, useState } from "react";
import type { KeyboardEvent as ReactKeyboardEvent, PointerEvent as ReactPointerEvent } from "react";
import { holdPlace, pinAcross } from "../lib/longDiffs";
import { clamp, followWidth, keepWidth, nudged, resetWidth } from "../lib/panels";
import type { Limits, Panel } from "../lib/panels";

/**
 * For a panel a drag of its edge can put out of sight and bring back, as Claude's
 * sidebar: under half its narrowest width it goes, from half on it shows.
 */
export interface Showing {
  /** While a drag is under way, whether the panel shows; null once the drag is over. */
  onDrag(shows: boolean | null): void;
  /** A drag ended with the panel showing (true) or gone (false), and that is new. */
  onEnd(shows: boolean): void;
}

interface Props {
  panel: Panel;
  /** The edge of the panel the handle sits on. Dragging it away from the panel widens the panel. */
  edge: "left" | "right";
  /** What screen readers call it, such as "Resize projects". */
  label: string;
  /**
   * Lets a drag put the panel out of sight: let go with it gone and it closes,
   * keeping the width it had before the drag for when it opens again.
   */
  showing?: Showing;
}

interface EdgeStripProps {
  panel: Panel;
  /** The side of the card the panel is on. */
  side: "left" | "right";
  showing: Showing;
  /** Opens the panel, for a click that did not drag. */
  onOpen(): void;
}

/** How far one press of an arrow key moves the edge, in pixels. */
const STEP = 16;

/** A press that moves less than this is a click, not a drag (Claude's figure). */
const SLOP = 3;

type Measure = Limits & { now: number };

/** The panel's width now, and how far it may go in the box it sits in. */
function measure(panel: Panel, handle: HTMLElement): Measure | null {
  const box = handle.parentElement;
  const container = box?.parentElement;
  if (!box || !container) return null;
  return { ...panel.limits(container), now: Math.round(box.getBoundingClientRect().width) };
}

interface Drag {
  panel: Panel;
  /** The box the panel's limits are measured in. */
  container: HTMLElement;
  /** The panel's width where the drag starts: 0, or near it, for a closed panel. */
  from: number;
  /** 1 when dragging right widens the panel, -1 when dragging left does. */
  outward: number;
  showing?: Showing;
  /** The press ended where it began. */
  onClick?(): void;
  /** The drag is over, however it ended. */
  onDone(): void;
}

/**
 * Follows a drag of a panel's edge that `event` began on `handle`, until the
 * pointer comes up. Escape, or the window losing focus, calls it off and puts
 * back what was there, as in Claude. The width goes straight onto the panel and
 * the box it sits in, once a frame, so nothing re-renders and only those two
 * restyle; letting go keeps it on the page's root. The window hears the pointer,
 * so the drag goes on while the panel is out of sight. Returns what ends it at
 * once, keeping what it did.
 */
function followDrag(event: ReactPointerEvent<HTMLElement>, handle: HTMLElement, drag: Drag): () => void {
  const { panel, container, from, outward, showing } = drag;
  const pointer = event.pointerId;
  const fromX = event.clientX;
  const root = document.documentElement;
  /** The width the page showed before the drag, put back when the drag is called off or the panel goes. */
  const before = root.style.getPropertyValue(panel.property);
  // A panel a drag may hide is gone under half its narrowest width; a closed one starts there.
  const wasAway = showing !== undefined && from < panel.limits(container).min / 2;
  let away = wasAway;
  let width: number | null = null;
  let moved = false;
  /** Where the pointer went since the last frame, if it moved. */
  let to: number | null = null;
  let frame = 0;

  // One width a frame, however many moves come in it: measuring after a width went
  // in would have the page lay out then and there, once for every move.
  const show = () => {
    frame = 0;
    if (to === null) return;
    const wanted = Math.round(from + (to - fromX) * outward);
    to = null;
    // Measured each time, as the room changes when the panel goes or comes.
    const limits = panel.limits(container);
    const gone = showing !== undefined && wanted < limits.min / 2;
    if (gone !== away) {
      away = gone;
      showing?.onDrag(!gone);
    }
    if (gone) return;
    width = clamp(wanted, limits);
    followWidth(panel, container, width);
  };

  const move = (at: PointerEvent) => {
    if (at.pointerId !== pointer) return;
    if (Math.abs(at.clientX - fromX) > SLOP) moved = true;
    to = at.clientX;
    if (!frame) frame = requestAnimationFrame(show);
  };

  const end = (keep: boolean, lifted = false) => {
    window.removeEventListener("pointermove", move);
    window.removeEventListener("pointerup", lift);
    window.removeEventListener("pointercancel", cancel);
    window.removeEventListener("keydown", escape, true);
    window.removeEventListener("blur", callOff);
    cancelAnimationFrame(frame);
    // The last move counts, though its frame has not come yet.
    if (keep) show();
    const keepPlace = holdPlace(container);
    root.classList.remove("resizing");
    unpin();
    drag.onDone();
    if (keep && !away) {
      if (width !== null) keepWidth(panel, width);
    } else if (before) {
      root.style.setProperty(panel.property, before);
    } else {
      root.style.removeProperty(panel.property);
    }
    followWidth(panel, container, null);
    keepPlace();
    if (showing) {
      showing.onDrag(null);
      if (keep && away !== wasAway) showing.onEnd(!away);
    }
    if (lifted && !moved) drag.onClick?.();
  };
  const lift = (up: PointerEvent) => {
    if (up.pointerId === pointer) end(true, true);
  };
  const cancel = (gone: PointerEvent) => {
    if (gone.pointerId === pointer) end(true);
  };
  const escape = (pressed: KeyboardEvent) => {
    if (pressed.key !== "Escape") return;
    pressed.preventDefault();
    pressed.stopPropagation();
    end(false);
  };
  const callOff = () => end(false);

  const unpin = pinAcross(container);
  handle.setPointerCapture(pointer);
  window.addEventListener("pointermove", move);
  window.addEventListener("pointerup", lift);
  window.addEventListener("pointercancel", cancel);
  window.addEventListener("keydown", escape, true);
  window.addEventListener("blur", callOff);
  root.classList.add("resizing");
  return () => end(true);
}

/**
 * The inner edge of a side panel. Drag it to resize the panel, double-click it
 * for the usual width, or focus it and use the arrow keys. It goes inside the
 * panel, which needs position: relative.
 */
export function ResizeHandle({ panel, edge, label, showing }: Props) {
  const [dragging, setDragging] = useState(false);
  /** What screen readers hear: the width now and how far it can go. */
  const [value, setValue] = useState<Measure | null>(null);
  /** Ends the drag under way, also when the handle goes away in the middle of one. */
  const endDrag = useRef<(() => void) | null>(null);
  useEffect(() => () => endDrag.current?.(), []);

  // A handle on the right edge widens its panel when dragged right; one on the left edge, when dragged left.
  const outward = edge === "right" ? 1 : -1;

  function startDrag(event: ReactPointerEvent<HTMLDivElement>) {
    if (event.button !== 0) return;
    const handle = event.currentTarget;
    const box = handle.parentElement;
    const container = box?.parentElement;
    if (!box || !container) return;
    endDrag.current = followDrag(event, handle, {
      panel,
      container,
      from: Math.round(box.getBoundingClientRect().width),
      outward,
      showing,
      onDone: () => {
        endDrag.current = null;
        setDragging(false);
      },
    });
    setDragging(true);
  }

  function nudge(event: ReactKeyboardEvent<HTMLDivElement>) {
    if (event.key !== "ArrowLeft" && event.key !== "ArrowRight") return;
    event.preventDefault();
    const now = measure(panel, event.currentTarget);
    if (!now) return;
    const toward = event.key === "ArrowRight" ? 1 : -1;
    const width = nudged(now.now, toward * outward * STEP, now);
    keepWidth(panel, width);
    setValue({ ...now, now: width });
  }

  return (
    <div
      className={dragging ? "resize dragging" : "resize"}
      role="separator"
      aria-orientation="vertical"
      aria-label={label}
      aria-valuenow={value?.now}
      aria-valuemin={value?.min}
      aria-valuemax={value?.max}
      tabIndex={0}
      onPointerDown={startDrag}
      // Focus and any text selection stay where they were.
      onMouseDown={(event) => event.preventDefault()}
      onDoubleClick={(event) => {
        resetWidth(panel);
        setValue(measure(panel, event.currentTarget));
      }}
      onFocus={(event) => setValue(measure(panel, event.currentTarget))}
      onKeyDown={nudge}
    />
  );
}

/**
 * While a side panel is closed, a strip at the card's edge on its side, as Claude
 * has for its sidebar: drag it out past half the panel's narrowest width and the
 * panel comes, following the pointer, and stays at the width you let go at; a
 * click opens it as it was. It goes in the box the panel would sit in. The panel's
 * own button does the same from the keyboard, so the strip takes no focus.
 */
export function EdgeStrip({ panel, side, showing, onOpen }: EdgeStripProps) {
  const [dragging, setDragging] = useState(false);
  const endDrag = useRef<(() => void) | null>(null);
  useEffect(() => () => endDrag.current?.(), []);

  function startDrag(event: ReactPointerEvent<HTMLDivElement>) {
    if (event.button !== 0) return;
    const handle = event.currentTarget;
    const container = handle.parentElement;
    if (!container) return;
    // The panel's edge goes where the pointer is: its width is the pointer's distance
    // from the inside of the box's edge on the panel's side, less than 0 just outside it.
    const box = container.getBoundingClientRect();
    const style = getComputedStyle(container);
    const from =
      side === "left"
        ? event.clientX - box.left - parseFloat(style.borderLeftWidth)
        : box.right - parseFloat(style.borderRightWidth) - event.clientX;
    endDrag.current = followDrag(event, handle, {
      panel,
      container,
      from: Math.round(from),
      outward: side === "left" ? 1 : -1,
      showing,
      onClick: onOpen,
      onDone: () => {
        endDrag.current = null;
        setDragging(false);
      },
    });
    setDragging(true);
  }

  return (
    <div
      className={`resize edge-strip ${side}${dragging ? " dragging" : ""}`}
      aria-hidden="true"
      onPointerDown={startDrag}
      // Focus and any text selection stay where they were.
      onMouseDown={(event) => event.preventDefault()}
    />
  );
}
