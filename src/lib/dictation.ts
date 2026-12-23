import { useCallback, useEffect, useRef, useState, useSyncExternalStore } from "react";
import { api } from "./api";
import { joined } from "./attachments";
import type { DictationEvent, DictationLocale, VoiceActive } from "./types";
import { prefs } from "./prefs";

const LOCALE_KEY = "ruddy:dictation-locale";

export const DICTATION_LANGUAGES: { locale: DictationLocale; label: string; short: string }[] = [
  { locale: null, label: "System language", short: "" },
  { locale: "zh-CN+en-US", label: "中文 + English", short: "中EN" },
  { locale: "zh-CN", label: "中文（普通话）", short: "中" },
  { locale: "en-US", label: "English (US)", short: "EN" },
];

function languageFor(value: string | null) {
  return DICTATION_LANGUAGES.find((language) => language.locale === value) ?? DICTATION_LANGUAGES[0];
}

function savedLocale(): DictationLocale {
  try {
    return languageFor(prefs.getItem(LOCALE_KEY)).locale;
  } catch {
    return null;
  }
}

// The language is picked beside the mic and in Settings › Voice: both show the one that was picked last.
let locale: DictationLocale | undefined;
const localeWatchers = new Set<() => void>();

function localeNow(): DictationLocale {
  return (locale ??= savedLocale());
}

function watchLocale(watcher: () => void) {
  localeWatchers.add(watcher);
  return () => void localeWatchers.delete(watcher);
}

function chooseLocale(value: DictationLocale) {
  const next = languageFor(value).locale;
  locale = next;
  try {
    if (next) prefs.setItem(LOCALE_KEY, next);
    else prefs.removeItem(LOCALE_KEY);
  } catch {
    // Still use this language until Ruddy closes.
  }
  localeWatchers.forEach((watcher) => watcher());
}

const SYSTEM_VOICE: VoiceActive = { id: "system", name: "" };
let voice: VoiceActive | null = null;
const voiceWatchers = new Set<() => void>();

function watchVoice(watcher: () => void) {
  voiceWatchers.add(watcher);
  return () => void voiceWatchers.delete(watcher);
}

/** Asks the backend who turns speech into text, after Settings › Voice changed it. */
export async function refreshVoice(): Promise<void> {
  try {
    voice = await api.voiceActive();
  } catch {
    voice = SYSTEM_VOICE;
  }
  voiceWatchers.forEach((watcher) => watcher());
}

/** Who turns speech into text: the system, or a cloud provider with Ruddy's own recorder. */
export function useVoice(): VoiceActive {
  useEffect(() => {
    if (!voice) void refreshVoice();
  }, []);
  return useSyncExternalStore(watchVoice, () => voice ?? SYSTEM_VOICE);
}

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
  /** Keep the preparation message separate from its optional whole percent. */
  note: { message: string; percent: number | null } | null;
}

export interface DictationHandlers {
  /**
   * The words heard, once listening has stopped. `limit` means it ran for five minutes. `left`: the
   * box has gone meanwhile, which only a box that finishes its takes (`finish`) is told.
   */
  onDone(text: string, reason: "stop" | "limit", left: boolean): void;
  /** `parts` is what a cloud provider's failure comes in, for a place with room for both. */
  onError(code: string, message: string, parts?: { title: string; detail: string }): void;
}

/** Loudness samples kept for the meter. */
export const LEVEL_SAMPLES = 14;

const OFF: DictationState = { phase: "off", final: "", volatile: "", levels: [], since: null, note: null };

/**
 * Dictation through the app: start, stop (keep the words) and cancel. With `finish`, a box that goes
 * away stops a take rather than drop it: its words still come, to `onDone`.
 */
export function useDictation(handlers: DictationHandlers, finish = false) {
  const [state, setState] = useState<DictationState>(OFF);
  const locale = useSyncExternalStore(watchLocale, localeNow);
  // The session whose events count. Anything from an older one is ignored.
  const session = useRef<number | null>(null);
  // Events that came while a session was being started, before its id did: one can fail at once.
  const early = useRef<DictationEvent[] | null>(null);
  // Words heard before the language was switched: one take with what the new session hears.
  const carry = useRef("");
  const now = useRef(state);
  now.current = state;
  const latest = useRef(handlers);
  latest.current = handlers;
  // Stop pressed before the session it asked for had started: it is told as soon as it has.
  const stopNext = useRef(false);
  // The box has gone away, and what still listens for the end of its last take.
  const gone = useRef(false);
  const unhear = useRef(() => {});

  const take = useRef((_event: DictationEvent) => {});
  take.current = (event) => {
    if (early.current) {
      early.current.push(event);
      return;
    }
    if (event.session !== session.current) return;
    switch (event.type) {
      case "preparing": {
        const { message, progress } = event;
        const percent = progress === undefined ? null : Math.round(progress * 100);
        setState((s) => {
          if (s.phase !== "starting" && s.phase !== "preparing") return s;
          if (s.note?.message === message) {
            if (percent === null || (s.note.percent !== null && percent <= s.note.percent)) return s;
          }
          return { ...s, phase: "preparing", note: { message, percent } };
        });
        break;
      }
      case "listening":
        setState((s) => ({ ...s, phase: s.phase === "finishing" ? s.phase : "listening", since: s.since ?? Date.now(), note: null }));
        break;
      case "level":
        setState((s) => ({ ...s, levels: [...s.levels.slice(1 - LEVEL_SAMPLES), event.value] }));
        break;
      case "text":
        setState((s) => ({ ...s, final: joined(carry.current, event.final), volatile: event.volatile }));
        break;
      case "done": {
        const text = joined(carry.current, event.text);
        session.current = null;
        carry.current = "";
        setState(OFF);
        latest.current.onDone(text, event.reason, gone.current);
        if (gone.current) unhear.current();
        break;
      }
      case "cancelled":
        session.current = null;
        carry.current = "";
        setState(OFF);
        if (gone.current) unhear.current();
        break;
      case "error":
        session.current = null;
        failed(event.code, event.message, event.title === undefined ? undefined : { title: event.title, detail: event.detail ?? "" });
        if (gone.current) unhear.current();
        break;
    }
  };

  // Never leave the microphone on behind a composer that has gone away, also when it went before
  // the session it asked for had started. A box that finishes its takes still hears the end of one.
  useEffect(() => {
    gone.current = false;
    unhear.current = api.onDictation((event) => take.current(event));
    return () => {
      gone.current = true;
      const { phase } = now.current;
      if (finish && session.current !== null && (phase === "listening" || phase === "finishing")) {
        if (phase === "listening") void api.stopDictation();
        return;
      }
      unhear.current();
      if (session.current !== null) void api.cancelDictation();
    };
    // `finish` is the same for as long as the box is there.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // A failure keeps what was heard before a switch rather than lose it.
  function failed(code: string, message: string, parts?: { title: string; detail: string }) {
    const kept = carry.current;
    carry.current = "";
    setState(OFF);
    if (kept) latest.current.onDone(kept, "stop", gone.current);
    latest.current.onError(code, message, parts);
  }

  const begin = useCallback(async (language: DictationLocale, carried = "") => {
    carry.current = carried;
    // A switch keeps the words and the clock; a new start begins afresh.
    setState((s) => (carried ? { ...OFF, phase: "starting", final: carried, since: s.since } : { ...OFF, phase: "starting" }));
    early.current = [];
    stopNext.current = false;
    try {
      session.current = await api.startDictation(language);
      const missed = early.current ?? [];
      early.current = null;
      if (gone.current) void api.cancelDictation();
      else {
        missed.forEach((event) => take.current(event));
        if (stopNext.current && session.current !== null) void api.stopDictation();
      }
    } catch (err) {
      early.current = null;
      session.current = null;
      failed("start", String(err));
    }
    // failed() reads only refs and stable setters.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const start = useCallback(() => begin(locale), [begin, locale]);

  /**
   * Listens on in another language. What was heard so far is kept as the start of the same take, so
   * Stop keeps it and Cancel drops it with the rest. The helper drops the old session as the new
   * one starts, and its last events are ignored.
   */
  const relisten = useCallback(
    (value: DictationLocale) => {
      // Not while a session is still starting, nor once Stop has been pressed.
      if (session.current === null || now.current.phase === "finishing") return;
      const kept = joined(now.current.final, now.current.volatile);
      chooseLocale(value);
      session.current = null;
      void begin(languageFor(value).locale, kept);
    },
    [begin],
  );

  const stop = useCallback(() => {
    if (session.current === null && !early.current) return;
    if (now.current.phase === "finishing") return;
    setState((s) => ({ ...s, phase: "finishing", note: null }));
    if (session.current === null) stopNext.current = true;
    else void api.stopDictation();
  }, []);

  const cancel = useCallback(() => {
    if (session.current === null) return;
    session.current = null;
    carry.current = "";
    setState(OFF);
    void api.cancelDictation();
  }, []);

  return { ...state, language: languageFor(locale), chooseLocale, relisten, active: state.phase !== "off", start, stop, cancel };
}
