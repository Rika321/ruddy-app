import { useEffect } from "react";
import type { RefObject } from "react";

/** How near the end still counts as at the end, in CSS pixels: the thread itself stops 20 short of it. */
const SLACK = 32;

/**
 * Keeps the end of a scrolling box in sight when the box gets shorter, as when a line or a card
 * appears over the composer below it. Only if it was at its end: a box scrolled back stays put.
 */
export function useStickToEnd(box: RefObject<HTMLElement | null>) {
  useEffect(() => {
    const element = box.current;
    if (!element) return;
    let atEnd = true;
    let height = element.clientHeight;
    const measure = () => {
      atEnd = element.scrollHeight - element.scrollTop - element.clientHeight <= SLACK;
    };
    measure();
    const watch = new ResizeObserver(() => {
      const now = element.clientHeight;
      // What was at the bottom edge stays there.
      if (now < height && atEnd) element.scrollTop += height - now;
      height = now;
      measure();
    });
    watch.observe(element);
    element.addEventListener("scroll", measure, { passive: true });
    return () => {
      watch.disconnect();
      element.removeEventListener("scroll", measure);
    };
  }, [box]);
}
