import { useLayoutEffect } from "react";
import type { RefObject } from "react";

/** How many steps the box's row can give way by: see boxrow.css for what each hides. */
export const GIVE_STEPS = 7;

/** The model's name keeps at least this much before the next step is taken. */
const NAME_ROOM = 52;

/**
 * Gives way in the box's row one step at a time until the model's chip holds what it shows, so
 * nothing in it runs under its neighbours, whatever the names, the workers or the box's width.
 * The fixed widths in boxrow.css still hide things in a narrow box; this takes over where they miss.
 */
export function useGiveWay(row: RefObject<HTMLElement | null>) {
  useLayoutEffect(() => {
    const line = row.current;
    if (!line) return;
    const fits = () => {
      const chip = line.querySelector<HTMLElement>(".mp-chip");
      const name = line.querySelector<HTMLElement>(".mp-chip .label");
      if (line.scrollWidth > line.clientWidth + 1) return false;
      if (chip && chip.scrollWidth > chip.clientWidth + 1) return false;
      if (name && name.clientWidth < Math.min(name.scrollWidth, NAME_ROOM)) return false;
      return true;
    };
    const fit = () => {
      for (let step = 0; step <= GIVE_STEPS; step++) {
        for (let n = 1; n <= GIVE_STEPS; n++) line.classList.toggle(`give-${n}`, n <= step);
        if (fits()) return;
      }
    };
    fit();
    // Only a change of width counts: a row that wraps changes its height as it gives way.
    let width = line.clientWidth;
    const sizes = new ResizeObserver(() => {
      if (line.clientWidth === width) return;
      width = line.clientWidth;
      fit();
    });
    sizes.observe(line);
    const changes = new MutationObserver(fit);
    changes.observe(line, { childList: true, subtree: true, characterData: true });
    return () => {
      sizes.disconnect();
      changes.disconnect();
    };
  }, [row]);
}
