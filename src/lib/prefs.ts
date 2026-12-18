// What the window keeps between runs. In the app it is kept in Ruddy’s folder (`~/.ruddy`):
// `window.json` for what a page would keep in its localStorage, and `kinds.json` for the kinds of
// work you kept (kept.rs). Both are read once, before the first paint, so reading stays at hand.
// The browser preview has no Ruddy behind it and keeps them in its own localStorage.

import { invoke, isTauri } from "@tauri-apps/api/core";

const inApp = isTauri();

/** What window.json holds: one text by key, as localStorage would. */
let values: Record<string, string> = {};
/** What kinds.json holds, as kinds.ts wrote it. */
let kinds: unknown = null;
let pending: ReturnType<typeof setTimeout> | null = null;

/** Reads what was kept. Called once before anything reads `prefs`. */
export async function loadKept(): Promise<void> {
  if (!inApp) return;
  try {
    const kept = await invoke<{ window: unknown; kinds: unknown }>("kept_load");
    const win = kept.window;
    if (win && typeof win === "object" && !Array.isArray(win)) {
      values = Object.fromEntries(Object.entries(win).filter((entry): entry is [string, string] => typeof entry[1] === "string"));
    }
    kinds = kept.kinds ?? null;
  } catch (err) {
    // An unreadable folder: the window starts as on a first run, and says why in the console.
    console.error("ruddy: could not read what the window kept", err);
  }
}

/** Writes window.json, a moment after the last change: dragging a panel changes it often. */
function soon() {
  if (pending) clearTimeout(pending);
  pending = setTimeout(flush, 250);
}

function flush() {
  if (pending) clearTimeout(pending);
  pending = null;
  invoke("kept_save", { name: "window", value: values }).catch((err) => console.error("ruddy: could not keep window.json", err));
}

if (inApp) {
  addEventListener("pagehide", () => pending && flush());
  document.addEventListener("visibilitychange", () => document.visibilityState === "hidden" && pending && flush());
}

/** localStorage's own three calls, kept in ~/.ruddy/window.json. */
export const prefs = {
  getItem(key: string): string | null {
    if (!inApp) return local(() => localStorage.getItem(key));
    return Object.prototype.hasOwnProperty.call(values, key) ? values[key] : null;
  },
  setItem(key: string, value: string): void {
    if (!inApp) return void local(() => localStorage.setItem(key, value));
    if (values[key] === value) return;
    values = { ...values, [key]: value };
    soon();
  },
  removeItem(key: string): void {
    if (!inApp) return void local(() => localStorage.removeItem(key));
    if (!Object.prototype.hasOwnProperty.call(values, key)) return;
    const { [key]: _gone, ...rest } = values;
    values = rest;
    soon();
  },
};

const KINDS = "ruddy:kinds";

/** What kinds.json holds; null before anything was kept. */
export function keptKinds(): unknown {
  if (inApp) return kinds;
  return local(() => JSON.parse(localStorage.getItem(KINDS) ?? "null") as unknown);
}

/** Keeps the kinds at once: they change only when you say so. */
export function keepKinds(value: unknown): void {
  if (!inApp) return void local(() => localStorage.setItem(KINDS, JSON.stringify(value)));
  kinds = value;
  invoke("kept_save", { name: "kinds", value }).catch((err) => console.error("ruddy: could not keep kinds.json", err));
}

/** localStorage throws where it is full or closed: then nothing is kept. */
function local<T>(read: () => T): T | null {
  try {
    return read();
  } catch {
    return null;
  }
}
