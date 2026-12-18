// Updates from GitHub Releases, as Mallard has them (docs/RELEASING.md).
//
// The backend (src-tauri/src/app_update.rs) owns the release: a check that finds
// a newer published version downloads and checks it, and it goes in when the user
// presses Update or quits. This module decides when to ask, and keeps what the
// sidebar's pill and Settings show. A failure is never shown: an offline check, a
// failed download or a bad signature leaves things as they were, and the next
// check tries again. The restart waits while a thread is running, since a
// restart ends its agent.

import { useSyncExternalStore } from "react";
import { invoke } from "@tauri-apps/api/core";
import { version as currentVersion } from "../../package.json";
import { inApp, openExternal } from "./api";
import { prefs } from "./prefs";

export const RELEASES_PAGE = "https://github.com/Rika321/ruddy-app/releases";
/** The first check waits for the start to settle. */
const FIRST_CHECK_MS = 8_000;
const EVERY_MS = 6 * 60 * 60 * 1_000;
const AUTO_KEY = "ruddy:auto-update";
const LAST_RUN_KEY = "ruddy:last-run-version";

export interface Updates {
  /** Downloaded and checked; goes in at Update or at quit. */
  readyVersion: string | null;
  /** A check (and its download) is under way. */
  checking: boolean;
  restarting: boolean;
  /** Threads running now: Update waits for them. */
  busy: number;
  /** When a check last reached GitHub. A failed one leaves it alone. */
  checkedAt: number | null;
  /** The version this launch was updated to, until its notes are opened. */
  arrived: string | null;
  /** Scheduled checks: on unless the user turned them off. */
  auto: boolean;
}

interface Status {
  currentVersion: string;
  readyVersion: string | null;
}

function readAuto(): boolean {
  try {
    return prefs.getItem(AUTO_KEY) !== "off";
  } catch {
    return true;
  }
}

/** The version this launch arrived at, when the last launch ran another one. */
export function arrivedAt(previous: string | null, now: string): string | null {
  return previous && previous !== now ? now : null;
}

/** A scheduled check runs only when the user allows it and one is due; a check from Settings ignores both. */
export function due(auto: boolean, lastTry: number, now = Date.now(), every = EVERY_MS): boolean {
  return auto && now - lastTry >= every;
}

function firstArrival(): string | null {
  if (!inApp) return demo() ? currentVersion : null;
  try {
    return arrivedAt(prefs.getItem(LAST_RUN_KEY), currentVersion);
  } catch {
    return null;
  }
}

/** On sample data (`npm run dev`), `?update` shows the pill as it is with a release ready. */
function demo(): boolean {
  return !inApp && typeof location !== "undefined" && new URLSearchParams(location.search).has("update");
}

let state: Updates = {
  readyVersion: demo() ? "0.1.1" : null,
  checking: false,
  restarting: false,
  busy: 0,
  checkedAt: null,
  arrived: firstArrival(),
  auto: readAuto(),
};
const watchers = new Set<() => void>();
let lastTry = 0;
let started = false;

function set(next: Partial<Updates>) {
  state = { ...state, ...next };
  for (const watcher of watchers) watcher();
}

export function useUpdates(): Updates {
  return useSyncExternalStore(
    (watcher) => {
      watchers.add(watcher);
      return () => watchers.delete(watcher);
    },
    () => state,
  );
}

/** Asks GitHub now (`manual`), or when a scheduled check is due. */
export async function checkForUpdate(manual = false) {
  if (!inApp || state.checking || state.restarting) return;
  if (!manual && !due(state.auto, lastTry)) return;
  lastTry = Date.now();
  set({ checking: true });
  try {
    const status = await invoke<Status>("prepare_app_update");
    set({ readyVersion: status.readyVersion, checkedAt: Date.now() });
  } catch {
    // Never news: the next check tries again.
  } finally {
    set({ checking: false });
  }
}

/** Installs the ready release and restarts into it, unless a thread is running. */
export async function restartToUpdate() {
  if (!state.readyVersion || state.busy > 0 || state.restarting) return;
  if (!inApp) return;
  set({ restarting: true });
  try {
    // On success the app restarts into the new version.
    await invoke("restart_to_update");
  } catch {
    // The backend dropped the package; the next check downloads it again.
    set({ restarting: false, readyVersion: null });
  }
}

export function setAutoUpdate(on: boolean) {
  try {
    prefs.setItem(AUTO_KEY, on ? "on" : "off");
  } catch {
    // Kept for this run only.
  }
  set({ auto: on });
}

/** How many threads are running; App keeps it current. */
export function setUpdateBusy(count: number) {
  if (count !== state.busy) set({ busy: count });
}

/** Opens the notes of the version this launch arrived at, once. */
export function openArrivalNotes() {
  if (!state.arrived) return;
  openExternal(`${RELEASES_PAGE}/tag/v${state.arrived}`);
  set({ arrived: null });
}

/** Starts the schedule: once, from App. */
export function startUpdateChecks(): () => void {
  if (!inApp || started) return () => {};
  started = true;
  try {
    prefs.setItem(LAST_RUN_KEY, currentVersion);
  } catch {
    // The "What's new" pill is a courtesy.
  }
  const first = window.setTimeout(() => void checkForUpdate(), FIRST_CHECK_MS);
  const every = window.setInterval(() => void checkForUpdate(), EVERY_MS);
  const onFocus = () => void checkForUpdate();
  window.addEventListener("focus", onFocus);
  return () => {
    started = false;
    window.clearTimeout(first);
    window.clearInterval(every);
    window.removeEventListener("focus", onFocus);
  };
}
