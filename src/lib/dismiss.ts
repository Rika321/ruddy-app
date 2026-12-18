import { useEffect } from "react";
import type { RefObject } from "react";

/** Closes a popover on a click outside `box` (and `also`, a part of it drawn elsewhere) or on Escape. */
export function useDismiss(box: RefObject<HTMLElement | null>, open: boolean, close: () => void, also?: RefObject<HTMLElement | null>) {
  useEffect(() => {
    if (!open) return;
    const onDown = (event: MouseEvent) => {
      const at = event.target as Node;
      if (!box.current?.contains(at) && !also?.current?.contains(at)) close();
    };
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") close();
    };
    document.addEventListener("mousedown", onDown);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", onDown);
      document.removeEventListener("keydown", onKey);
    };
  }, [box, open, close, also]);
}
