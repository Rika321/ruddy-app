import { useCallback, useEffect, useRef, useState } from "react";
import { api } from "./api";

export type DictationPhase = "off" | "starting" | "preparing" | "listening" | "finishing";

export interface DictationState {
  phase: DictationPhase;
  /** Words that will not change any more. */
  final: string;
  /** Words still being worked out; they may change as more is heard. */
  volatile: string;
  /** Recent loudness, oldest first, each 0 to 1. */
  levels: number[];
  /** When the microphone came on, for the clock. */
  since: number | null;
  /** What is being got ready, e.g. "Downloading the speech model · 40%". */
  note: string | null;
}

export interface DictationHandlers {
  /** The words heard, once listening has stopped. `limit` means it ran for five minutes. */
  onDone(text: string, reason: "stop" | "limit"): void;
  onError(code: string, message: string): void;
}

/** Loudness samples kept for the meter. */
export const LEVEL_SAMPLES = 14;

const OFF: DictationState = { phase: "off", final: "", volatile: "", levels: [], since: null, note: null };

/** Dictation through the app's helper: start, stop (keep the words) and cancel. */
export function useDictation(handlers: DictationHandlers) {
  const [state, setState] = useState<DictationState>(OFF);
  // The session whose events count. Anything from an older one is ignored.
  const session = useRef<number | null>(null);
  const latest = useRef(handlers);
  latest.current = handlers;

  useEffect(
    () =>
      api.onDictation((event) => {
        if (event.session !== session.current) return;
        switch (event.type) {
          case "preparing": {
            const percent = event.progress === undefined ? "" : ` · ${Math.round(event.progress * 100)}%`;
            setState((s) => ({ ...s, phase: s.phase === "finishing" ? s.phase : "preparing", note: event.message + percent }));
            break;
          }
          case "listening":
            setState((s) => ({ ...s, phase: s.phase === "finishing" ? s.phase : "listening", since: Date.now(), note: null }));
            break;
          case "level":
            setState((s) => ({ ...s, levels: [...s.levels.slice(1 - LEVEL_SAMPLES), event.value] }));
            break;
          case "text":
            setState((s) => ({ ...s, final: event.final, volatile: event.volatile }));
            break;
          case "done":
            session.current = null;
            setState(OFF);
            latest.current.onDone(event.text, event.reason);
            break;
          case "cancelled":
            session.current = null;
            setState(OFF);
            break;
          case "error":
            session.current = null;
            setState(OFF);
            latest.current.onError(event.code, event.message);
            break;
        }
      }),
    [],
  );

  // Never leave the microphone on behind a composer that has gone away.
  useEffect(
    () => () => {
      if (session.current !== null) void api.cancelDictation();
    },
    [],
  );

  const start = useCallback(async () => {
    setState({ ...OFF, phase: "starting" });
    try {
      session.current = await api.startDictation();
    } catch (err) {
      session.current = null;
      setState(OFF);
      latest.current.onError("start", String(err));
    }
  }, []);

  const stop = useCallback(() => {
    if (session.current === null) return;
    setState((s) => ({ ...s, phase: "finishing" }));
    void api.stopDictation();
  }, []);

  const cancel = useCallback(() => {
    if (session.current === null) return;
    session.current = null;
    setState(OFF);
    void api.cancelDictation();
  }, []);

  return { ...state, active: state.phase !== "off", start, stop, cancel };
}
