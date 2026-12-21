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
import { api, inApp, openExternal } from "./api";
import { prefs } from "./prefs";
import type { CliUpdate, CliUpdateEvent } from "./types";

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

// ---------------------------------------------------------------------------
// The agents' own commands (src-tauri/src/cli_update.rs)
//
// Whether each agent's command has a newer version out, and the updates Ruddy runs for them.
// Kept here, outside any component, so an update goes on, and keeps what it printed, while
// Settings is closed. The release servers are asked quietly a while after the start, when
// Settings opens, and every six hours (the backend keeps their answers that long); Check again
// asks them anew. A check that fails changes nothing and says nothing.
// ---------------------------------------------------------------------------

/** One update Ruddy started, or is about to. */
export interface CliRun {
  /** Tells this attempt from the last. Null until the app has answered. */
  session: number | null;
  running: boolean;
  /** Waiting its turn in Update all. */
  queued: boolean;
  /** What was run, e.g. `brew upgrade --cask codex`. */
  command: string | null;
  lines: string[];
  /** How it ended, when it did not end well. */
  problem: string | null;
}

export interface CliUpdates {
  /** By agent. Empty until the first answer. */
  byAgent: Record<string, CliUpdate>;
  checking: boolean;
  /** When the release servers were last asked. */
  checkedAt: number | null;
  /** Running, queued or failed updates, by agent. */
  runs: Record<string, CliRun>;
  /** Threads running on each agent now: its update waits for them. */
  busy: Record<string, number>;
}

/** More than any update prints that is worth reading back. */
const MAX_CLI_LINES = 300;
const CLI_FIRST_CHECK_MS = 12_000;

let cli: CliUpdates = { byAgent: {}, checking: false, checkedAt: null, runs: {}, busy: {} };
const cliWatchers = new Set<() => void>();
const cliDone = new Set<(agent: string, ok: boolean) => void>();
let cliStarted = false;

function setCli(next: Partial<CliUpdates>) {
  cli = { ...cli, ...next };
  for (const watcher of cliWatchers) watcher();
}

function setRun(agent: string, run: CliRun | null) {
  const { [agent]: _was, ...rest } = cli.runs;
  setCli({ runs: run ? { ...rest, [agent]: run } : rest });
}

export function useCliUpdates(): CliUpdates {
  return useSyncExternalStore(
    (watcher) => {
      cliWatchers.add(watcher);
      return () => cliWatchers.delete(watcher);
    },
    () => cli,
  );
}

/** Whether Ruddy offers its Update for this agent now: newer, its own to run, and nothing in the way. */
export function canRunCliUpdate(update: CliUpdate | undefined, state = cli): boolean {
  if (!update?.newer || !update.canUpdate) return false;
  return !state.runs[update.agent]?.running && !state.runs[update.agent]?.queued;
}

/** The agents with a newer version Ruddy can install. */
export function outdated(state = cli): CliUpdate[] {
  return Object.values(state.byAgent).filter((update) => update.newer && update.canUpdate);
}

/** Asks the release servers, quietly: `fresh` asks them anew rather than going by the last answer. */
export async function checkCliUpdates(fresh = false) {
  if (cli.checking) return;
  setCli({ checking: true });
  try {
    const list = await api.cliUpdates(fresh);
    setCli({ byAgent: Object.fromEntries(list.map((update) => [update.agent, update])), checkedAt: Date.now() });
  } catch {
    // Never news: the next check tries again.
  } finally {
    setCli({ checking: false });
  }
}

function why(error: unknown): string {
  if (typeof error === "string") return error;
  if (error instanceof Error) return error.message;
  return "The update could not start.";
}

function fresh(session: number | null, queued = false): CliRun {
  return { session, running: !queued, queued, command: null, lines: [], problem: null };
}

/** Starts the agent's update, unless one runs or its threads do. Resolves once it has ended. */
export function runCliUpdate(agent: string): Promise<boolean> {
  const now = cli.runs[agent];
  if (now?.running) return Promise.resolve(false);
  if ((cli.busy[agent] ?? 0) > 0) {
    setRun(agent, null);
    return Promise.resolve(false);
  }
  setRun(agent, fresh(null));
  const ended = new Promise<boolean>((resolve) => {
    const off = onCliUpdateDone((which, ok) => {
      if (which !== agent) return;
      off();
      resolve(ok);
    });
  });
  api.cliUpdate(agent).then(
    (session) => {
      const run = cli.runs[agent];
      if (run && run.session == null) setRun(agent, { ...run, session });
    },
    (error) => {
      const run = cli.runs[agent];
      if (run && run.session == null) {
        setRun(agent, { ...run, running: false, problem: why(error) });
        for (const done of cliDone) done(agent, false);
      }
    },
  );
  return ended;
}

/** Updates every agent with a newer version Ruddy can install, one at a time: two package
 * managers at once can trip on each other. An agent with running threads is left out. */
export async function updateAllCli() {
  const agents = outdated().filter((update) => canRunCliUpdate(update) && !(cli.busy[update.agent] > 0)).map((update) => update.agent);
  for (const agent of agents) setRun(agent, fresh(null, true));
  for (const agent of agents) {
    // Cancelled while it waited, or its threads started meanwhile.
    if (!cli.runs[agent]?.queued) continue;
    if ((cli.busy[agent] ?? 0) > 0) {
      setRun(agent, null);
      continue;
    }
    await runCliUpdate(agent);
  }
}

export function cancelCliUpdate(agent: string) {
  const run = cli.runs[agent];
  if (!run) return;
  // One waiting its turn, or one that never started, has nothing to stop.
  if (run.queued || run.session == null) {
    setRun(agent, null);
    if (!run.queued) {
      api.cancelCliUpdate(agent).catch(() => {});
      // No word that it ended will come for it: whoever waits on it hears now.
      for (const done of cliDone) done(agent, false);
    }
    return;
  }
  api.cancelCliUpdate(agent).catch(() => {});
}

/** Puts away an update that failed. */
export function dismissCliUpdate(agent: string) {
  if (cli.runs[agent] && !cli.runs[agent].running) setRun(agent, null);
}

/** Calls `handler` each time an update ends, so the agent can be asked its version again. */
export function onCliUpdateDone(handler: (agent: string, ok: boolean) => void): () => void {
  cliDone.add(handler);
  return () => cliDone.delete(handler);
}

/** How many threads run on each agent; App keeps it current. */
export function setCliBusy(busy: Record<string, number>) {
  const same = Object.keys({ ...busy, ...cli.busy }).every((agent) => (busy[agent] ?? 0) === (cli.busy[agent] ?? 0));
  if (!same) setCli({ busy });
}

function hearCli(event: CliUpdateEvent) {
  let now = cli.runs[event.agent];
  if (now?.session != null && event.session < now.session) return;
  if (!now || (now.session != null && event.session > now.session)) {
    if (event.type === "ended") return;
    now = fresh(event.session);
  }
  now = { ...now, session: event.session, queued: false };
  switch (event.type) {
    case "started":
      setRun(event.agent, { ...now, running: true, command: event.command });
      break;
    case "line":
      setRun(event.agent, { ...now, lines: [...now.lines, event.text].slice(-MAX_CLI_LINES) });
      break;
    case "ended": {
      if (event.ok || event.cancelled) setRun(event.agent, null);
      else setRun(event.agent, { ...now, running: false, problem: event.message ?? "It ended without saying why." });
      // The version it says now replaces the one it said before.
      // Still newer only while the version is the one it was; the check below settles the rest.
      const known = cli.byAgent[event.agent];
      if (known && event.version) {
        const newer = known.newer && event.version === known.current;
        setCli({ byAgent: { ...cli.byAgent, [event.agent]: { ...known, current: event.version, newer } } });
      }
      for (const done of cliDone) done(event.agent, event.ok);
      // And the backend is asked again, with the newest it knows.
      void checkCliUpdates();
      break;
    }
  }
}

const stopHearingCli = api.onCliUpdate(hearCli);
if (import.meta.hot) import.meta.hot.dispose(stopHearingCli);

/** Starts the quiet checks: once, from App. */
export function startCliUpdateChecks(): () => void {
  if (cliStarted) return () => {};
  cliStarted = true;
  const first = window.setTimeout(() => void checkCliUpdates(), inApp ? CLI_FIRST_CHECK_MS : 0);
  const every = window.setInterval(() => void checkCliUpdates(), EVERY_MS);
  return () => {
    cliStarted = false;
    window.clearTimeout(first);
    window.clearInterval(every);
  };
}
