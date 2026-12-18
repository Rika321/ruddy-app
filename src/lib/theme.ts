import { isTauri } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { useEffect, useState } from "react";
import { prefs } from "./prefs";

export type Theme = "light" | "dark";

const KEY = "ruddy:theme";
const DARK = "(prefers-color-scheme: dark)";

/** The theme the user switched to, or null while Ruddy follows the system. */
export function storedTheme(): Theme | null {
  try {
    const saved = prefs.getItem(KEY);
    return saved === "light" || saved === "dark" ? saved : null;
  } catch {
    return null;
  }
}

/** Puts a theme on the page and on the native window, so its menus and dialogs match. */
export function applyTheme(choice: Theme | null) {
  const root = document.documentElement;
  if (choice) root.dataset.theme = choice;
  else delete root.dataset.theme;
  if (isTauri()) getCurrentWindow().setTheme(choice).catch(() => {});
}

/**
 * The theme in use and a function that flips it, then the user's own choice
 * (null while Ruddy follows the system) and a function that sets it.
 * Flipping stops following the system.
 */
export function useTheme(): [Theme, () => void, Theme | null, (choice: Theme | null) => void] {
  const [choice, setChoice] = useState<Theme | null>(storedTheme);
  const [system, setSystem] = useState<Theme>(() => (window.matchMedia(DARK).matches ? "dark" : "light"));

  useEffect(() => {
    const media = window.matchMedia(DARK);
    const follow = () => setSystem(media.matches ? "dark" : "light");
    media.addEventListener("change", follow);
    return () => media.removeEventListener("change", follow);
  }, []);

  useEffect(() => applyTheme(choice), [choice]);

  const theme = choice ?? system;
  function choose(next: Theme | null) {
    try {
      if (next) prefs.setItem(KEY, next);
      else prefs.removeItem(KEY);
    } catch {
      // The choice still applies for this run.
    }
    setChoice(next);
  }
  function toggle() {
    choose(theme === "dark" ? "light" : "dark");
  }
  return [theme, toggle, choice, choose];
}
