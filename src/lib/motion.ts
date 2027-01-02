import { useEffect, useState } from "react";
import { prefs } from "./prefs.ts";

export type Motion = "full" | "reduced";

const KEY = "ruddy:motion";
const REDUCE = "(prefers-reduced-motion: reduce)";

/** What asks the system about motion. Null outside a browser, as in the tests. */
function reduceQuery(): MediaQueryList | null {
  return typeof window === "undefined" || typeof window.matchMedia !== "function" ? null : window.matchMedia(REDUCE);
}

/** The motion the user chose, or null while Ruddy follows the system. */
export function storedMotion(): Motion | null {
  try {
    const saved = prefs.getItem(KEY);
    return saved === "full" || saved === "reduced" ? saved : null;
  } catch {
    return null;
  }
}

/** What the system asks for now. */
export function systemMotion(): Motion {
  return reduceQuery()?.matches ? "reduced" : "full";
}

/** Puts the motion in use on the page. It is always there, so the styles ask it and never the system. */
export function paintMotion(motion: Motion) {
  if (typeof document === "undefined") return;
  document.documentElement.dataset.motion = motion;
}

/** Puts a choice on the page. Null follows the system. */
export function applyMotion(choice: Motion | null) {
  paintMotion(choice ?? systemMotion());
}

/** Whether things should keep still now: what the page wears, so scripts and styles always agree. */
export function isReducedMotion(): boolean {
  const painted = typeof document === "undefined" ? undefined : document.documentElement?.dataset.motion;
  return (painted ?? systemMotion()) === "reduced";
}

/**
 * The motion in use, then the user's own choice (null while Ruddy follows the system), a function
 * that sets it, and what the system asks for now.
 */
export function useMotion(): [Motion, Motion | null, (choice: Motion | null) => void, Motion] {
  const [choice, setChoice] = useState<Motion | null>(storedMotion);
  const [system, setSystem] = useState<Motion>(systemMotion);

  useEffect(() => {
    const media = reduceQuery();
    if (!media) return;
    const follow = () => setSystem(media.matches ? "reduced" : "full");
    media.addEventListener("change", follow);
    return () => media.removeEventListener("change", follow);
  }, []);

  const motion = choice ?? system;
  useEffect(() => paintMotion(motion), [motion]);

  function choose(next: Motion | null) {
    try {
      if (next) prefs.setItem(KEY, next);
      else prefs.removeItem(KEY);
    } catch {
      // The choice still applies for this run.
    }
    setChoice(next);
  }
  return [motion, choice, choose, system];
}
