import { useEffect, useState } from "react";
import { api } from "./api";
import type { PhoneView } from "./types";

/** The phone as Settings shows it, kept current as it changes. Null until it is known. */
export function usePhone(): PhoneView | null {
  const [view, setView] = useState<PhoneView | null>(null);
  useEffect(() => {
    let live = true;
    void api.phoneStatus().then((now) => live && setView(now), () => {});
    const stop = api.onPhone(setView);
    return () => {
      live = false;
      stop();
    };
  }, []);
  return view;
}

/**
 * Whether the phone is asked along with Ruddy in a thread on this agent. Not with Antigravity or
 * Grok Build: whole turns hand over there, and one of Ruddy's is Ruddy's to answer.
 */
export function phoneAsks(view: PhoneView | null, agent: string | undefined): boolean {
  if (!view) return false;
  if (agent === "codex") return view.codex && view.codexState === "connected";
  if (agent === "claude") return view.claude && !view.claudeError;
  return false;
}

/** How Codex's remote stands, in a word or two, and whether that is good. */
export function codexWords(view: PhoneView): { words: string; good: boolean } {
  switch (view.codexState) {
    case "connected":
      return { words: "Connected", good: true };
    case "connecting":
    case "starting":
      return { words: "Connecting", good: false };
    case "noServer":
      return { words: "Can’t reach Codex", good: false };
    case "noCodex":
      return { words: "Codex not found", good: false };
    case "errored":
      return { words: "Can’t connect", good: false };
    case "elsewhere":
      return { words: "Not linked", good: false };
    default:
      return { words: "Off", good: false };
  }
}

/** How Antigravity's remote control stands, in the same way. */
export function agyWords(view: PhoneView): { words: string; good: boolean } {
  switch (view.agyState) {
    case "connected":
      return { words: "Connected", good: true };
    case "starting":
      return { words: "Connecting", good: false };
    case "noAgy":
      return { words: "Antigravity not found", good: false };
    case "errored":
      return { words: "Can’t connect", good: false };
    default:
      return { words: "Off", good: false };
  }
}

/** How Grok Build's remote control stands, in the same way. */
export function grokWords(view: PhoneView): { words: string; good: boolean } {
  switch (view.grokState) {
    case "connected":
      return { words: "Connected", good: true };
    case "starting":
      return { words: "Connecting", good: false };
    case "elsewhere":
      return { words: "In another window", good: false };
    case "otherAccount":
      return { words: "Another account", good: false };
    case "noGrok":
      return { words: "Grok Build not found", good: false };
    case "errored":
      return { words: "Can’t connect", good: false };
    default:
      return { words: "Off", good: false };
  }
}

/** The countdown on a pairing code: 4:52. */
export function countdown(until: number, now: number): string {
  const left = Math.max(0, Math.round((until - now) / 1000));
  return `${Math.floor(left / 60)}:${String(left % 60).padStart(2, "0")}`;
}
