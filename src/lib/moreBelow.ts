import { useEffect, useRef } from "react";

/**
 * Marks a scrolling box with data-more while some of it lies below the fold,
 * so CSS can fade its lower edge instead of cutting rows in half.
 * Set straight on the element: no re-render on every scroll.
 */
export function useMoreBelow<T extends HTMLElement>() {
  const ref = useRef<T>(null);
  useEffect(() => {
    const box = ref.current;
    if (!box) return;
    const mark = () => {
      const below = box.scrollHeight - box.scrollTop - box.clientHeight;
      box.toggleAttribute("data-more", below > 2);
    };
    mark();
    box.addEventListener("scroll", mark, { passive: true });
    // The box changes height with the window; its rows with folds, threads and drafts.
    const sizes = new ResizeObserver(mark);
    sizes.observe(box);
    const rows = new MutationObserver(mark);
    rows.observe(box, { childList: true, subtree: true, attributes: true, attributeFilter: ["class", "style", "inert"] });
    return () => {
      box.removeEventListener("scroll", mark);
      sizes.disconnect();
      rows.disconnect();
    };
  }, []);
  return ref;
}
