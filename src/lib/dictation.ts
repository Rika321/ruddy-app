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

/** `paused`: the words so far are in the box, to be changed there, and Continue listens on from them. */
export type DictationPhase = "off" | "starting" | "preparing" | "listening" | "finishing" | "paused";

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
  /** How long it had listened before that, in milliseconds: a pause keeps it, and Continue counts on from it. */
  elapsed: number;
  /** Keep the preparation message separate from its optional whole percent. */
  note: { message: string; percent: number | null } | null;
}

/** Why the words come: it was stopped or paused, it ran for five minutes, or it failed after some were heard. */
export type DictationReason = "stop" | "pause" | "limit" | "error";

export interface DictationHandlers {
  /**
   * The words heard since it was started, or since Continue, once listening has stopped. `left`: the
   * box has gone meanwhile, which only a box that finishes its takes (`finish`) is told.
   */
  onDone(text: string, reason: DictationReason, left: boolean): void;
  /** `parts` is what a cloud provider's failure comes in, for a place with room for both. */
  onError(code: string, message: string, parts?: { title: string; detail: string }): void;
}

/** Loudness samples kept for the meter. */
export const LEVEL_SAMPLES = 14;

const OFF: DictationState = { phase: "off", final: "", volatile: "", levels: [], since: null, elapsed: 0, note: null };

/** How long it has listened by `now`, in milliseconds, the pauses left out. */
export function listenedFor({ elapsed, since }: Pick<DictationState, "elapsed" | "since">, now: number): number {
  return elapsed + (since === null ? 0 : Math.max(0, now - since));
}

/** What a take was asked to do. It only goes further: a pause can become a stop, and no stop a pause. */
type Ask = "pause" | "stop" | null;

/** How listening ended, in the app's words. */
type End = { type: "done"; reason: "stop" | "limit" } | { type: "cancelled" } | { type: "error" };

/**
 * What is left once listening has ended. Asked to pause, it waits with its words. Cut short without
 * being asked to stop, it goes back to the pause it went on from (`held`), whose words are still in
 * the box; the first time there is none to go back to.
 */
export function settle(end: End, ask: Ask, held: boolean): { phase: "off" | "paused"; reason: DictationReason } {
  if (end.type === "done") return ask === "pause" ? { phase: "paused", reason: "pause" } : { phase: "off", reason: end.reason };
  return { phase: held && ask !== "stop" ? "paused" : "off", reason: "error" };
}

/** What the box's round button is for: the one thing to do next. */
export type BoxFace = "mic" | "send" | "stop" | "resume";

/** `bare`: there is nothing in the box to send, nor anything on its way in. `running` and `stopped` are the thread's agent. */
export function faceOf({ bare, running, stopped }: { bare: boolean; running: boolean; stopped: boolean }): BoxFace {
  if (!bare) return "send";
  return running ? "stop" : stopped ? "resume" : "mic";
}

/**
 * Dictation through the app: start, stop (keep the words), pause and go on, and cancel. The app knows
 * no pause: it is told to stop, and to start anew. With `finish`, a box that goes away stops a take
 * rather than drop it: its words still come, to `onDone`.
 */
export function useDictation(handlers: DictationHandlers, finish = false) {
  const [state, setState] = useState<DictationState>(OFF);
  const locale = useSyncExternalStore(watchLocale, localeNow);
  // The session whose events count. Anything from an older one is ignored.
  const session = useRef<number | null>(null);
  // A session asked for whose id has not come yet. `early`: events that came before it did, as one can
  // fail at once. `off`: it was called off meanwhile, and is cancelled as soon as it can be named.
  const pending = useRef<{ early: DictationEvent[]; off: boolean } | null>(null);
  // Words heard before the language was switched: one take with what the new session hears.
  const carry = useRef("");
  const asked = useRef<Ask>(null);
  // Whether it went on from a pause, and has that to go back to.
  const held = useRef(false);
  const now = useRef(state);
  now.current = state;
  const latest = useRef(handlers);
  latest.current = handlers;
  // The box has gone away, and what still listens for the end of its last take.
  const gone = useRef(false);
  const unhear = useRef(() => {});

  const take = useRef((_event: DictationEvent) => {});
  take.current = (event) => {
    if (pending.current) {
      pending.current.early.push(event);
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
        setState((s) => (s.phase === "finishing" ? s : { ...s, phase: "listening", since: s.since ?? Date.now(), note: null }));
        break;
      case "level":
        setState((s) => ({ ...s, levels: [...s.levels.slice(1 - LEVEL_SAMPLES), event.value] }));
        break;
      case "text":
        setState((s) => ({ ...s, final: joined(carry.current, event.final), volatile: event.volatile }));
        break;
      case "done":
        ended(event, joined(carry.current, event.text));
        break;
      case "cancelled":
        ended(event, carry.current);
        break;
      case "error":
        failed(event.code, event.message, event.title === undefined ? undefined : { title: event.title, detail: event.detail ?? "" });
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
      // Between two languages nothing is listening, but something was heard before.
      if (finish && carry.current) latest.current.onDone(carry.current, "stop", true);
    };
    // `finish` is the same for as long as the box is there.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  /** Listening is over: it is off, or paused, and the box gets the words. */
  function ended(end: End, words: string) {
    const { phase, reason } = settle(end, asked.current, held.current);
    const at = Date.now();
    session.current = null;
    carry.current = "";
    asked.current = null;
    held.current = phase === "paused";
    setState((s) => (phase === "paused" ? { ...OFF, phase, elapsed: listenedFor(s, at) } : OFF));
    if (end.type === "done" || words) latest.current.onDone(words, reason, gone.current);
    if (gone.current) unhear.current();
  }

  // A failure keeps what was heard before a switch rather than lose it.
  function failed(code: string, message: string, parts?: { title: string; detail: string }) {
    ended({ type: "error" }, carry.current);
    latest.current.onError(code, message, parts);
  }

  /** The microphone goes off, and the words that are still being worked out are waited for. */
  function finishUp() {
    const at = Date.now();
    setState((s) => ({ ...s, phase: "finishing", elapsed: listenedFor(s, at), since: null, note: null }));
    void api.stopDictation();
  }

  /** Lets go of the session: nothing it still says counts. */
  function drop() {
    if (pending.current) pending.current.off = true;
    if (session.current !== null) void api.cancelDictation();
    session.current = null;
  }

  const begin = useCallback(async (language: DictationLocale, from: Partial<DictationState> = {}) => {
    const mine = { early: [] as DictationEvent[], off: false };
    pending.current = mine;
    asked.current = null;
    carry.current = from.final ?? "";
    setState({ ...OFF, ...from, phase: "starting" });
    try {
      const id = await api.startDictation(language);
      // A newer one has taken its place, in the app as well.
      if (pending.current !== mine) return;
      pending.current = null;
      if (mine.off || gone.current) {
        void api.cancelDictation();
        return;
      }
      session.current = id;
      mine.early.forEach((event) => take.current(event));
    } catch (err) {
      if (pending.current !== mine) return;
      pending.current = null;
      if (!mine.off) failed("start", String(err));
    }
    // failed() reads only refs and stable setters.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const start = useCallback(() => {
    held.current = false;
    return begin(locale);
  }, [begin, locale]);

  /** Goes on after a pause. What is heard now comes to `onDone` by itself: the words before it are in the box. */
  const resume = useCallback(async () => {
    if (now.current.phase === "paused") await begin(locale, { elapsed: now.current.elapsed });
  }, [begin, locale]);

  /**
   * Listens on in another language. What was heard so far is kept as the start of the same take, so
   * Stop keeps it and Cancel drops it with the rest. The helper drops the old session as the new
   * one starts, and its last events are ignored.
   */
  const relisten = useCallback(
    (value: DictationLocale) => {
      // Not while a session is still starting, nor once Stop has been pressed.
      if (session.current === null || now.current.phase === "finishing") return;
      const { final, volatile, since, elapsed } = now.current;
      const kept = joined(final, volatile);
      chooseLocale(value);
      session.current = null;
      // The switch keeps the words and the clock.
      void begin(languageFor(value).locale, kept ? { final: kept, since, elapsed } : { elapsed });
    },
    [begin],
  );

  /**
   * Stop and Pause. Before the microphone is on nothing is being said: the start is called off, and
   * there is only what was heard in another language to keep. Pressed again while the words are
   * waited for, the app is not told twice.
   */
  function halt(ask: "pause" | "stop") {
    const { phase } = now.current;
    if (phase === "finishing") {
      if (ask === "stop") asked.current = ask;
    } else if (phase === "listening" && session.current !== null) {
      asked.current = ask;
      finishUp();
    } else if (phase === "starting" || phase === "preparing") {
      const kept = carry.current;
      drop();
      asked.current = ask;
      ended(ask === "stop" || kept ? { type: "done", reason: "stop" } : { type: "cancelled" }, kept);
    }
  }

  // halt() reads only refs and stable setters.
  // eslint-disable-next-line react-hooks/exhaustive-deps
  const pause = useCallback(() => halt("pause"), []);

  /** Ends a pause: its words are in the box already. Anything but a pause goes on as it was. */
  const endPause = useCallback(() => {
    if (now.current.phase !== "paused") return;
    held.current = false;
    setState((s) => (s.phase === "paused" ? OFF : s));
  }, []);

  const stop = useCallback(() => {
    endPause();
    halt("stop");
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [endPause]);

  /** Drops what was heard since the start, or since Continue. What a pause put in the box is the box's to take out. */
  const cancel = useCallback(() => {
    drop();
    carry.current = "";
    asked.current = null;
    held.current = false;
    setState(OFF);
  }, []);

  return { ...state, language: languageFor(locale), chooseLocale, relisten, active: state.phase !== "off", start, stop, pause, resume, endPause, cancel };
}
