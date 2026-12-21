import { type RefObject, useCallback } from "react";

type Edges = {
  /** Mark data-above while some of the box lies above its top edge. */
  top?: boolean;
  /** Mark data-more while some of it lies below its bottom edge. Off for a box that follows
      its end as text streams in: the mark would come and go with every line. */
  foot?: boolean;
};

/**
 * A ref for a scrolling box that marks it with data-above and data-more while some of it lies
 * past that edge, so edges.css fades the edge instead of cutting rows in half where the list
 * passes under a bar. Set straight on the element: no re-render on every scroll.
 * Pass the box's own ref to keep using it; the returned callback fills it in.
 */
export function useEdges<T extends HTMLElement>(own?: RefObject<T | null>, { top = true, foot = true }: Edges = {}) {
  return useCallback(
    (box: T | null) => {
      if (own) own.current = box;
      if (!box) return;
      const mark = () => {
        if (top) box.toggleAttribute("data-above", box.scrollTop > 2);
        if (foot) box.toggleAttribute("data-more", box.scrollHeight - box.scrollTop - box.clientHeight > 2);
      };
      // Size changes come in bursts (rows streaming in, a fold opening): read once a frame.
      let queued = 0;
      const soon = () => {
        if (!queued) queued = requestAnimationFrame(() => ((queued = 0), mark()));
      };
      // The box changes height with the window, its rows with folds, threads and drafts:
      // watching the rows' own sizes catches content that grows inside them.
      const sizes = new ResizeObserver(soon);
      const watch = () => {
        sizes.disconnect();
        sizes.observe(box);
        for (const row of box.children) sizes.observe(row);
      };
      watch();
      const rows = new MutationObserver(() => {
        watch();
        soon();
      });
      rows.observe(box, { childList: true });
      mark();
      box.addEventListener("scroll", mark, { passive: true });
      // A picture or video that loads grows its row.
      box.addEventListener("load", soon, true);
      return () => {
        box.removeEventListener("scroll", mark);
        box.removeEventListener("load", soon, true);
        cancelAnimationFrame(queued);
        sizes.disconnect();
        rows.disconnect();
        if (own) own.current = null;
      };
    },
    [own, top, foot],
  );
}
