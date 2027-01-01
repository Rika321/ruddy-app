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

/** What the system asks for now. */
export function systemTheme(): Theme {
  return window.matchMedia(DARK).matches ? "dark" : "light";
}

/** Puts the theme in use on the page. It is always there, so the dark palette is written once, in tokens.css. */
export function paintTheme(theme: Theme) {
  document.documentElement.dataset.theme = theme;
}

/** Puts the choice on the native window, so its menus and dialogs match. Null follows the system. */
function setWindowTheme(choice: Theme | null) {
  if (isTauri()) getCurrentWindow().setTheme(choice).catch(() => {});
}

/** Puts a choice on the page and on the native window. */
export function applyTheme(choice: Theme | null) {
  paintTheme(choice ?? systemTheme());
  setWindowTheme(choice);
}

/**
 * The theme in use and a function that flips it, then the user's own choice
 * (null while Ruddy follows the system) and a function that sets it.
 * Flipping stops following the system.
 */
export function useTheme(): [Theme, () => void, Theme | null, (choice: Theme | null) => void] {
  const [choice, setChoice] = useState<Theme | null>(storedTheme);
  const [system, setSystem] = useState<Theme>(systemTheme);

  useEffect(() => {
    const media = window.matchMedia(DARK);
    const follow = () => setSystem(media.matches ? "dark" : "light");
    media.addEventListener("change", follow);
    return () => media.removeEventListener("change", follow);
  }, []);

  const theme = choice ?? system;
  // Apart, as the page may change without a choice: with the system, and once the window lets go of
  // a forced theme, which the media query says only then.
  useEffect(() => setWindowTheme(choice), [choice]);
  useEffect(() => paintTheme(theme), [theme]);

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
