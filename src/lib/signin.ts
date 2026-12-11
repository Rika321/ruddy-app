// The sign-ins Ruddy started (src-tauri/src/signin.rs). They live outside any
// component, so one keeps going, and keeps what the agent said, while Settings is closed.

import { useSyncExternalStore } from "react";
import { api } from "./api";
import type { SignInEvent } from "./types";

export interface SignIn {
  /** Tells this attempt from the last. Null until the app has answered. */
  session: number | null;
  running: boolean;
  /** What was run, e.g. `claude auth login`. */
  command: string | null;
  /** What the agent printed, a line at a time. */
  lines: string[];
  /** A question the agent is waiting on, if it asked one. */
  prompt: string | null;
  /** An address the agent printed. Claude Code's shows a code to paste back. */
  link: string | null;
  /** The page the agent opened, which comes back to it by itself. */
  page: string | null;
  /** How it ended, when it did not end well. */
  problem: string | null;
}

/** More than any sign-in prints; a runaway command cannot fill the window's memory. */
const MAX_LINES = 200;

let all: Record<string, SignIn> = {};
const watchers = new Set<() => void>();
const doneHandlers = new Set<(agent: string, ok: boolean) => void>();

function set(agent: string, next: SignIn | null) {
  const { [agent]: _was, ...rest } = all;
  all = next ? { ...rest, [agent]: next } : rest;
  for (const watcher of watchers) watcher();
}

function fresh(session: number | null): SignIn {
  return { session, running: true, command: null, lines: [], prompt: null, link: null, page: null, problem: null };
}

function message(error: unknown): string {
  if (typeof error === "string") return error;
  if (error instanceof Error) return error.message;
  return "The sign-in could not start.";
}

function hear(event: SignInEvent) {
  let now = all[event.agent];
  // An attempt that was already put away, or the one before this one, has nothing more to say.
  if (now?.session != null && event.session < now.session) return;
  if (!now || (now.session != null && event.session > now.session)) {
    if (event.type === "ended") return;
    now = fresh(event.session);
  }
  now = { ...now, session: event.session };
  switch (event.type) {
    case "started":
      set(event.agent, { ...now, running: true, command: event.command });
      break;
    case "line":
      set(event.agent, { ...now, lines: [...now.lines, event.text].slice(-MAX_LINES) });
      break;
    case "prompt":
      set(event.agent, { ...now, prompt: event.text || null });
      break;
    case "link":
      // An agent also prints the address on this Mac that its page comes back to
      // (Codex: http://localhost:1455). That is not a page to sign in on.
      if (!/^https?:\/\/(localhost|127\.0\.0\.1|\[::1\])([:/]|$)/i.test(event.url)) set(event.agent, { ...now, link: event.url });
      break;
    case "page":
      if (/^https:\/\//i.test(event.url)) set(event.agent, { ...now, page: event.url });
      break;
    case "ended":
      if (event.ok || event.cancelled) set(event.agent, null);
      else set(event.agent, { ...now, running: false, prompt: null, problem: event.message ?? "It ended without saying why." });
      // Whatever it said, the agent is asked again who is signed in.
      for (const done of doneHandlers) done(event.agent, event.ok);
      break;
  }
}

const stopHearing = api.onSignIn(hear);
// In development a saved change loads this file again; the old copy lets go first.
if (import.meta.hot) import.meta.hot.dispose(stopHearing);

/** Starts the agent's own sign-in. What happens next arrives through `useSignIns`. */
export function startSignIn(agent: string) {
  if (all[agent]?.running) return;
  set(agent, fresh(null));
  api.signIn(agent).then(
    (session) => {
      const now = all[agent];
      if (now && now.session == null) set(agent, { ...now, session });
    },
    (error) => {
      const now = all[agent];
      // If its events are already here, the attempt is theirs to finish.
      if (now && now.session == null) set(agent, { ...now, running: false, problem: message(error) });
    },
  );
}

/** Types one line to the agent: the code its page showed. Resolves to why it could not, or null. */
export function replySignIn(agent: string, text: string): Promise<string | null> {
  return api.signInReply(agent, text).then(
    () => null,
    (error) => message(error),
  );
}

export function cancelSignIn(agent: string) {
  const now = all[agent];
  if (!now) return;
  // One that never started has nothing to stop, and will send no word that it ended.
  if (now.session == null) set(agent, null);
  api.cancelSignIn(agent).catch(() => {});
}

/** Puts away a sign-in that failed. */
export function dismissSignIn(agent: string) {
  if (all[agent] && !all[agent].running) set(agent, null);
}

/** Calls `handler` each time a sign-in ends, so the agent can be asked who is signed in now. */
export function onSignInDone(handler: (agent: string, ok: boolean) => void): () => void {
  doneHandlers.add(handler);
  return () => doneHandlers.delete(handler);
}

function watch(watcher: () => void): () => void {
  watchers.add(watcher);
  return () => watchers.delete(watcher);
}

/** Every sign-in that is running or has failed, by agent. */
export function useSignIns(): Record<string, SignIn> {
  return useSyncExternalStore(watch, () => all);
}
