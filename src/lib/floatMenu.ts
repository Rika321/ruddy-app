import { useLayoutEffect, useRef, useState } from "react";
import type { RefObject } from "react";

/* A menu drawn over the page beside its chip (an agent's model menu in the Team panel and in
   Settings, the start screen's folders), so what holds the chip does not cut it to the room left. */

/** Where a model menu drawn over the page goes, against the window: over its chip or under it, cut to fit only where neither side has room. */
export interface FloatPlace {
  up: boolean;
  left: number;
  top?: number;
  bottom?: number;
  height?: number;
}

/** How much of a list inside a menu is cut now, up to the height it stops growing at by itself. */
function cutOff(list: HTMLElement): number {
  const most = parseFloat(getComputedStyle(list).maxHeight) || Infinity;
  return Math.max(0, Math.min(most, list.scrollHeight) - list.clientHeight);
}

/**
 * How tall the menu is with nothing cut: its longer list, and what is under the lists; a menu of one list,
 * all of it. It must come out the same while the menu is cut to fit as while it is not: a menu that seemed
 * to fit once cut would grow, be cut and grow again without end, which takes the whole window down.
 */
function wholeHeight(box: HTMLElement): number {
  const edge = box.offsetHeight - box.clientHeight;
  const cols = box.querySelector<HTMLElement>(".tp-cols, .m2-mm-cols");
  if (!cols) return box.scrollHeight + edge + [...box.querySelectorAll<HTMLElement>(":scope > .m2-cap-body")].reduce((sum, list) => sum + cutOff(list), 0);
  const style = getComputedStyle(cols);
  // A column of the picker's (.m2-mm-box) keeps a head over a list that scrolls on its own.
  const lists = [...cols.children].map((column) => {
    const list = column.querySelector<HTMLElement>(":scope > .m2-mm-col");
    return column.scrollHeight + (list ? cutOff(list) : 0);
  });
  // The manager's columns are one height whatever they list; the workers' stop growing at theirs.
  const tall = parseFloat(style.flexBasis) || Math.min(parseFloat(style.maxHeight) || Infinity, Math.max(0, ...lists));
  const rest = [...box.children].filter((child) => child !== cols).reduce((sum, child) => sum + (child as HTMLElement).offsetHeight, 0);
  return tall + rest + edge;
}

/**
 * A model menu's place beside its chip: on the side it prefers where it fits whole, else the other
 * side where it fits, else the roomier side, cut to fit there with its lists scrolling. Once open it
 * keeps its side (`side`), so a list that grows does not make it jump.
 */
export function floatPlace(chip: DOMRect, box: HTMLElement, prefer: "up" | "down", side?: boolean, align: "left" | "right" = "right"): FloatPlace {
  const width = box.offsetWidth;
  const left = Math.round(Math.max(8, Math.min(align === "left" ? chip.left : chip.right - width, window.innerWidth - width - 8)));
  const need = wholeHeight(box);
  const above = chip.top - 13;
  const below = window.innerHeight - chip.bottom - 13;
  const [first, second] = prefer === "up" ? [above, below] : [below, above];
  const firstSide = prefer === "up";
  const up = side ?? (need <= first ? firstSide : need <= second ? !firstSide : (first >= second) === firstSide);
  const room = up ? above : below;
  const height = need > room ? Math.round(Math.max(120, room)) : undefined;
  return up
    ? { up, left, bottom: Math.round(window.innerHeight - chip.top + 5), height }
    : { up, left, top: Math.round(chip.bottom + 5), height };
}

export function sameFloat(was: FloatPlace | null, now: FloatPlace): boolean {
  return was !== null && was.up === now.up && was.left === now.left && was.top === now.top && was.bottom === now.bottom && was.height === now.height;
}

/**
 * Where an open model menu drawn over the page sits beside its chip: placed before it shows, and
 * again whenever its size changes, as when its older models unfold. It keeps the side it opened to.
 * It lines up with the chip's right edge, or its left (`align`).
 */
export function useFloatPlace(
  open: string | null,
  chip: () => HTMLElement | null | undefined,
  box: RefObject<HTMLElement | null>,
  prefer: "up" | "down",
  align: "left" | "right" = "right",
): FloatPlace | null {
  const [place, setPlace] = useState<FloatPlace | null>(null);
  const measure = useRef<(() => void) | null>(null);
  useLayoutEffect(() => {
    const el = box.current;
    measure.current = null;
    if (!open || !el) {
      setPlace(null);
      return;
    }
    let up: boolean | undefined;
    const now = () => {
      const at = chip()?.getBoundingClientRect();
      if (!at) return;
      const next = floatPlace(at, el, prefer, up, align);
      up = next.up;
      setPlace((was) => (sameFloat(was, next) ? was : next));
    };
    measure.current = now;
    now();
    const watch = new ResizeObserver(now);
    watch.observe(el);
    return () => {
      measure.current = null;
      watch.disconnect();
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open]);
  // Opened where its lists are cut to fit, each starts with what is picked in sight.
  const placed = place !== null;
  useLayoutEffect(() => {
    if (!placed) return;
    for (const list of box.current?.querySelectorAll<HTMLElement>(".m2-mm-col") ?? []) {
      const picked = list.querySelector<HTMLElement>('[aria-checked="true"], [data-on="true"]')?.getBoundingClientRect();
      const seen = list.getBoundingClientRect();
      if (picked && picked.bottom > seen.bottom - 8) list.scrollTop += (picked.top + picked.bottom - seen.top - seen.bottom) / 2;
    }
  }, [placed, open, box]);
  // A pick can move the chip (the panel's head grows a line): the menu follows it.
  useLayoutEffect(() => measure.current?.());
  return place;
}

/** The style of a model menu at its place; hidden until it is placed, so it can be measured first. */
export function floatStyle(place: FloatPlace | null) {
  return place
    ? { left: place.left, top: place.top, bottom: place.bottom, maxHeight: place.height }
    : { visibility: "hidden" as const, left: 0, top: 0 };
}
