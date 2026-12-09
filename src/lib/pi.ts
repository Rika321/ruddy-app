// Pi's providers and the sign-ins to them (src-tauri/src/pi/providers.rs). They live
// outside any component, so a sign-in keeps going while Settings is closed, and the
// page that lists them opens from wherever a way to it is offered.

import { useSyncExternalStore } from "react";
import { api } from "./api";
import type { PiHow, PiListed, PiPrompt, PiSignInEvent } from "./piTypes";

export interface PiSignIn {
  /** Tells this attempt from the last. Null until the app has answered. */
  session: number | null;
  how: PiHow;
  running: boolean;
  /** What Pi is waiting on, oldest first. */
  prompts: PiPrompt[];
  /** The page to sign in on, once Pi has named it, and what Pi says to do there. */
  page: string | null;
  instructions: string | null;
  /** A code to type on the provider's page. */
  code: { code: string; url: string; expires: number | null } | null;
  /** What Pi said along the way, the last few lines. */
  said: string[];
  /** Pi has the sign-in, and is fetching the provider's models. */
  kept: boolean;
  /** How it ended, when it did not end well. */
  problem: string | null;
}

interface State {
  /** The page of providers is what Settings shows. */
  page: boolean;
  /** The provider the page has open. */
  picked: string | null;
  listed: PiListed | null;
  loading: boolean;
  /** Why the providers could not be listed. */
  trouble: string | null;
  signIns: Record<string, PiSignIn>;
}

let state: State = { page: false, picked: null, listed: null, loading: false, trouble: null, signIns: {} };
const watchers = new Set<() => void>();
const changeHandlers = new Set<() => void>();

function set(next: Partial<State>) {
  state = { ...state, ...next };
  for (const watcher of watchers) watcher();
}

function setSignIn(provider: string, next: PiSignIn | null) {
  const { [provider]: _was, ...rest } = state.signIns;
  set({ signIns: next ? { ...rest, [provider]: next } : rest });
}

function message(error: unknown, fallback: string): string {
  if (typeof error === "string") return error;
  if (error instanceof Error) return error.message;
  return fallback;
}

let asking = false;

/** Asks Pi for its providers. One question at a time. */
export function loadPiProviders() {
  if (asking) return;
  asking = true;
  set({ loading: true });
  api
    .piProviders()
    .then(
      (listed) => set({ listed, trouble: null }),
      (error) => set({ trouble: message(error, "Pi’s providers could not be read.") }),
    )
    .finally(() => {
      asking = false;
      set({ loading: false });
    });
}

/** Shows the page of Pi's providers, with one of them open if named. */
export function openPiProviders(provider?: string) {
  set({ page: true, picked: provider ?? state.picked });
  loadPiProviders();
}

export function closePiProviders() {
  if (state.page) set({ page: false });
}

export function pickPiProvider(provider: string | null) {
  set({ picked: provider });
}

function fresh(session: number | null, how: PiHow): PiSignIn {
  return { session, how, running: true, prompts: [], page: null, instructions: null, code: null, said: [], kept: false, problem: null };
}

function hear(event: PiSignInEvent) {
  let now = state.signIns[event.provider];
  // An attempt that was put away, or the one before this one, has nothing more to say.
  if (now?.session != null && event.session < now.session) return;
  if (!now || (now.session != null && event.session > now.session)) {
    if (event.type === "ended") return;
    now = fresh(event.session, "oauth");
  }
  now = { ...now, session: event.session };
  switch (event.type) {
    case "prompt": {
      const { provider: _provider, session: _session, type: _type, ...prompt } = event;
      setSignIn(event.provider, { ...now, prompts: [...now.prompts.filter((p) => p.id !== prompt.id), prompt] });
      break;
    }
    case "prompt_over":
      setSignIn(event.provider, { ...now, prompts: now.prompts.filter((p) => p.id !== event.id) });
      break;
    case "auth_url":
      setSignIn(event.provider, { ...now, page: event.url, instructions: event.instructions });
      break;
    case "device_code":
      setSignIn(event.provider, { ...now, code: { code: event.code, url: event.url, expires: event.expires } });
      break;
    case "info":
    case "progress":
      setSignIn(event.provider, { ...now, said: [...now.said, event.message].slice(-6) });
      break;
    case "kept":
      setSignIn(event.provider, { ...now, kept: true, prompts: [] });
      break;
    case "ended":
      if (event.ok || event.cancelled) setSignIn(event.provider, null);
      else setSignIn(event.provider, { ...now, running: false, prompts: [], problem: event.message ?? "It ended without saying why." });
      if (event.ok) changed();
      break;
  }
}

/** Pi has a provider more, or one less: its list is read again, and whoever asked is told. */
function changed() {
  loadPiProviders();
  for (const handler of changeHandlers) handler();
}

const stopHearing = api.onPiSignIn(hear);
// In development a saved change loads this file again; the old copy lets go first.
if (import.meta.hot) import.meta.hot.dispose(stopHearing);

/** Starts signing Pi in to a provider: with an account, or with a key. */
export function startPiSignIn(provider: string, how: PiHow) {
  if (state.signIns[provider]?.running) return;
  setSignIn(provider, fresh(null, how));
  api.piSignIn(provider, how).then(
    (session) => {
      const now = state.signIns[provider];
      if (now && now.session == null) setSignIn(provider, { ...now, session });
    },
    (error) => {
      const now = state.signIns[provider];
      // If its events are already here, the attempt is theirs to finish.
      if (now && now.session == null) setSignIn(provider, { ...now, running: false, problem: message(error, "The sign-in could not start.") });
    },
  );
}

/** Answers what Pi asked, or skips the question. Resolves to why it could not, or null. */
export function answerPi(provider: string, id: number, value: string | null): Promise<string | null> {
  const now = state.signIns[provider];
  if (now) setSignIn(provider, { ...now, prompts: now.prompts.filter((p) => p.id !== id) });
  return api.piReply(provider, id, value).then(
    () => null,
    (error) => message(error, "Pi did not take the answer."),
  );
}

export function cancelPiSignIn(provider: string) {
  if (!state.signIns[provider]) return;
  // The app says nothing more about an attempt that was given up.
  setSignIn(provider, null);
  api.piCancel(provider).catch(() => {});
}

/** Puts away a sign-in that failed. */
export function dismissPiSignIn(provider: string) {
  if (state.signIns[provider] && !state.signIns[provider].running) setSignIn(provider, null);
}

/** Signs Pi out of a provider. Resolves to why it could not, or null. */
export function signOutPi(provider: string): Promise<string | null> {
  return api
    .piSignOut(provider)
    .then(
      () => null,
      (error) => message(error, "The sign-out did not finish."),
    )
    .finally(changed);
}

/** Calls `handler` when Pi's providers change, so its models can be asked for again. */
export function onPiChanged(handler: () => void): () => void {
  changeHandlers.add(handler);
  return () => changeHandlers.delete(handler);
}

function watch(watcher: () => void): () => void {
  watchers.add(watcher);
  return () => watchers.delete(watcher);
}

/** Pi's providers, the sign-ins to them, and whether their page is open. */
export function usePi(): State {
  return useSyncExternalStore(watch, () => state);
}
