import { useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore } from "react";
import type { CSSProperties, ClipboardEvent, DragEvent, KeyboardEvent, MouseEvent as ReactMouseEvent, ReactNode, RefObject } from "react";
import { api, inApp } from "../lib/api";
import type { Loaded } from "../lib/api";
import {
  MAX_ATTACHMENTS,
  fromFile,
  insertSpeech,
  isLongPaste,
  isPaste,
  joined,
  lines,
  pasteTooLong,
  pasted,
  prepare,
  previewOf,
  screenshotName,
} from "../lib/attachments";
import { matchChoices, matchCommands, offNote, parseLoop, readBox } from "../lib/commands";
import type { Command } from "../lib/commands";
import { faceOf, listenedFor, useDictation, useVoice } from "../lib/dictation";
import type { BoxFace } from "../lib/dictation";
import { useGiveWay } from "../lib/giveWay";
import { clearDraft, getDraft, keepDraft, onDraftChange } from "../lib/drafts";
import { addQuote, clearQuotes, formatQuotedMessage, leavesQuotes, quotesOf, removeQuote, watchQuotes } from "../lib/quotes";
import { setKindAt } from "../lib/assemble";
import { outgoingTeam } from "../lib/team";
import type { TeamSetup } from "../lib/team";
import { TeamBoxContext } from "../lib/teamBox";
import { keepTeamDraft, teamDrafts } from "../lib/teamDrafts";
import type { TeamDraft } from "../lib/teamDrafts";
import type { Attachment, AttachmentKind, DictationLocale, How, ScreenshotProblem } from "../lib/types";
import { CommandMenu, SlashIcon } from "./CommandMenu";
import type { KindPick, Stage } from "./CommandMenu";
import { Icon } from "./Icon";
import type { IconName } from "./Icon";
import { LanguageButton } from "./LangMark";
import { placeFor, placeStyle, usePlace, wholeHeight } from "./ModelPicker";
import type { Place } from "./ModelPicker";
import { PasteCard } from "./PasteCard";
import { TextSheet } from "./TextSheet";
import "../waiting.css";
import "../boxlook.css";
import "../quote.css";
import "../stopresume.css";
import { isMac, keys, SYSTEM_SETTINGS } from "../lib/platform";

interface Props {
  /** Doubles as the placeholder and the accessible name. */
  label: string;
  disabled?: boolean;
  /** What the box starts with: the message a fork is cut before, to send as it is or changed. */
  initialText?: string;
  /** And the files and pastes that message carried. */
  initialAttachments?: Attachment[];
  /**
   * The place whose draft this box holds: `thread:<id>`, or `new:<project id>` for a
   * project's new thread. What is typed is kept there until it is sent, and comes back
   * when the box is shown again. Left out, nothing is kept (a fork being written).
   */
  draftKey?: string;
  /** ⌘⌥↩ sends the message in a fork of the thread, as in Claude Code. */
  canFork?: boolean;
  /** The model, thinking and mode pickers, shown under the text. */
  controls?: ReactNode;
  /** How full the thread's context is: a ring beside the mic. */
  meter?: ReactNode;
  /** Who Ruddy may ask: the model picker's Ruddy tab changes it, and a message Ruddy leads takes it along. */
  teamSetup?: TeamSetup | null;
  /** The project folder. Files in it are mentioned with @ rather than attached. */
  projectPath: string;
  /** Resolves to whether the message was accepted; it stays in the box otherwise. `how` says what it is besides its words. */
  onSend(text: string, attachments: Attachment[], inFork: boolean, how?: How): Promise<boolean>;
  /** Asks the thread's agent a question on the side. Left out where there is no thread to ask. */
  onSide?(question: string): void;
  /** Does something to the thread's loop or goal: `loop-stop`. */
  onDo?(action: string): void;
  /** Given while the agent works on this thread: Stop shows beside Send, which hands the agent a follow-up. */
  onStop?: () => void;
  /** Stop was pressed, and the agent is ending its turn: the next press ends it at once. */
  stopping?: boolean;
  /**
   * Given where the thread was stopped: with nothing in the box, its round button and ↩ let the
   * thread go on, with the agents that were stopped too (`all`). Words typed say how to go on.
   */
  resume?: { all: boolean; run(): Promise<void> } | null;
  /** What "/" lists: Ruddy's own, the picks, and what the agent in use lists for itself. */
  commands?: Command[];
  /** The agent the next message goes to, as people call it. */
  agentName?: string;
  /**
   * Given while the agent works on this thread. `now` if it takes a message as it works: ↩ sends
   * one now, and ⌘↩ or Queue leaves it for the end of the turn. An agent that takes none can
   * only be left one: Queue is its one button, and says why when pointed at. `agent` is the
   * thread's agent, as people call it.
   */
  midTurn?: { now: boolean; agent: string };
  /** A waiting message put in the box to be changed. What was in the box comes back after it. */
  edit?: { id: string; text: string; attachments: Attachment[] } | null;
  /** The changed message was taken. */
  onEditEnd?(): void;
  /** Leaves the message as it was. */
  onEditCancel?(): void;
  /** Filled in by the box: takes words picked in the thread over it as a quote, and the keyboard with them. */
  quoteRef?: RefObject<((text: string) => void) | null>;
}

/** An attachment on its way in (`ready` is null), or ready to go. */
interface Card {
  id: number;
  kind: AttachmentKind;
  name: string;
  ready: Attachment | null;
}

interface Notice {
  text: string;
  action?: { label: string; run(): void };
}

let nextCard = 1;
/** Names the quotes of a box that keeps no draft. */
let nextBox = 1;

const cardsOf = (attachments: Attachment[]): Card[] =>
  attachments.map((attachment) => ({ id: nextCard++, kind: attachment.kind, name: attachment.name, ready: attachment }));

/** The first long paste that turns into a card says how to keep one as text instead; later ones do not. */
let toldAboutPlainPaste = false;

function clockOf(ms: number): string {
  const seconds = Math.max(0, Math.floor(ms / 1000));
  return `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, "0")}`;
}

/** The label on a file card: the file's extension, or what the attachment is. */
function sheetLabel(card: Card): string {
  if (card.kind === "pdf") return "PDF";
  const ext = card.name.includes(".") ? card.name.split(".").pop() ?? "" : "";
  return ext && ext.length <= 4 ? ext.toUpperCase() : card.kind === "file" ? "FILE" : "TXT";
}

/** Room for the whole list of commands. With less above the box, and more below, it opens below. */
const COMMANDS_ROOMY = 370;
/** A box narrower than this has the kinds across the top of the list. */
const COMMANDS_WIDE = 520;

/** Where the + menu goes: over the box, under it, or over the draft, wherever it fits whole. */
function menuPlace(menu: HTMLElement): Place {
  const whole = wholeHeight(menu);
  return placeFor(menu, whole, 0, whole);
}

/** A box nobody sees, in which the height of the words is measured. */
let sizer: HTMLTextAreaElement | null = null;
const SIZED_BY = ["font", "letterSpacing", "wordSpacing", "lineHeight", "padding", "border", "boxSizing", "whiteSpace", "wordBreak", "overflowWrap", "tabSize", "textIndent", "textTransform"] as const;

/**
 * How tall the box must be for its words. Measured apart, never by letting the box itself fall
 * to one line for a moment: the thread over it would be given that room, and WebKit cuts a
 * view at the thread's end back by as much at once. The thread then jumped at every letter typed.
 */
function heightFor(el: HTMLTextAreaElement): number {
  const style = getComputedStyle(el);
  // Not laid out (no width to wrap in): the box's own measure, as before.
  if (!el.offsetWidth) {
    el.style.height = "auto";
    return el.scrollHeight;
  }
  if (!sizer) {
    sizer = document.createElement("textarea");
    sizer.rows = 1;
    sizer.tabIndex = -1;
    sizer.setAttribute("aria-hidden", "true");
    Object.assign(sizer.style, { position: "fixed", top: "0", left: "-9999px", height: "0", minHeight: "0", maxHeight: "none", visibility: "hidden", overflow: "hidden", pointerEvents: "none", resize: "none" });
  }
  if (!sizer.isConnected) document.body.appendChild(sizer);
  for (const key of SIZED_BY) sizer.style[key] = style[key];
  sizer.style.width = style.width;
  sizer.value = el.value;
  return sizer.scrollHeight;
}

const FIELDS = "input, textarea, select, [contenteditable]";

/** Whether `at` is a field other than `box`. */
function otherField(at: Element | null, box: Element): boolean {
  return at !== null && at !== box && at.matches(FIELDS);
}

/** Whether ↩ and Esc there are its own while the box dictates: another field, a menu or a dialog. */
function hasOwnKeys(at: EventTarget | null): boolean {
  return at instanceof Element && at.closest(`${FIELDS}, dialog, [role="dialog"], [role="menu"]`) !== null;
}

/** What Esc closes wherever the keyboard is: an open menu, list or dialog, and the rows picked in the projects. */
const CLOSES_ON_ESC = '[role="menu"], [role="listbox"], [role="dialog"], [role="alertdialog"], dialog[open], .side-row.picked';

/** Whether Esc is for something else first: what it closes, or the wide review that covers the box. */
function escIsTaken(box: Element | null): boolean {
  const seen = (el: Element | null) => el !== null && el.getClientRects().length > 0;
  return !seen(box) || [...document.querySelectorAll(CLOSES_ON_ESC)].some(seen);
}

/** Whether the key is still the input method's. WebKit marks the one that ends a word with the code 229 alone. */
const composing = (event: globalThis.KeyboardEvent) => event.isComposing || event.keyCode === 229;

/** The newest of the loudness samples, as many as the recorder has bars. */
const BARS = 9;

/** Icons on one spot, of which one shows: it turns into the next as the button does. */
function Faces({ names, now }: { names: IconName[]; now: IconName }) {
  return names.map((name) => (
    <span key={name} className={name === now ? "sr-face on" : "sr-face"}>
      <Icon name={name} />
    </span>
  ));
}

/**
 * A button that turns into another in place. Whether a press was meant for what it was a moment ago: the
 * second of a double click, or one on Stop just as the turn ends by itself.
 */
function useTurned(now: string) {
  const turned = useRef({ now, at: -Infinity });
  useLayoutEffect(() => {
    if (turned.current.now !== now) turned.current = { now, at: performance.now() };
  }, [now]);
  return (event: ReactMouseEvent) => performance.now() - turned.current.at < (event.detail > 1 ? 600 : 250);
}

/** Keeps the keyboard, and the cursor, where they are while a button is pressed. */
const stay = (event: ReactMouseEvent) => event.preventDefault();

/** ↩ held down presses a button once: it may be another button by the time the key repeats. */
const once = (event: KeyboardEvent<HTMLButtonElement>) => {
  if (event.repeat && event.key === "Enter") event.preventDefault();
};

export function Composer(props: Props) {
  const { label, disabled, initialText, initialAttachments, canFork, controls, projectPath, onSend, onStop, commands, agentName, onSide, onDo } = props;
  const { midTurn, onEditEnd, onEditCancel } = props;
  const edit = props.edit ?? null;
  const resume = props.resume ?? null;
  const draftKey = props.draftKey;
  // What was typed here before and not sent comes back.
  const [text, setText] = useState(() => initialText ?? getDraft(draftKey)?.text ?? "");
  // A fork's message comes back with what it carried, already made ready when it was first sent.
  const [cards, setCards] = useState<Card[]>(() => cardsOf(initialAttachments ?? getDraft(draftKey)?.attachments ?? []));
  /** This box, to tell its own changes to its draft from others'. */
  const self = useRef({});
  /**
   * The quotes over the words, kept by the place they are for (quotes.ts), so they are there after
   * another thread was opened. A waiting message being changed has its own: the box's step aside.
   */
  const [ownKey] = useState(() => `box:${nextBox++}`);
  const quoteKey = edit ? `edit:${edit.id}` : (draftKey ?? ownKey);
  const quotes = useSyncExternalStore(watchQuotes, () => quotesOf(quoteKey));
  /** The card whose text is open in the sheet. */
  const [opened, setOpened] = useState<number | null>(null);
  /** Until when a paste goes in as text: ⌘⇧V was just pressed. */
  const plainNext = useRef(0);
  const [sending, setSending] = useState(false);
  /** A message has gone, and the agent is not known to be at work on it yet. */
  const [sent, setSent] = useState(false);
  const [menuOpen, setMenuOpen] = useState(false);
  // The ⌄ joined to Send while a turn runs: Send now or Queue.
  const [sendMenu, setSendMenu] = useState(false);
  const [notice, setNotice] = useState<Notice | null>(null);
  const [dragging, setDragging] = useState(false);
  const [now, setNow] = useState(() => Date.now());
  const box = useRef<HTMLTextAreaElement>(null);
  const menu = useRef<HTMLDivElement>(null);
  const plus = useRef<HTMLButtonElement>(null);
  const sendList = useRef<HTMLDivElement>(null);
  const sendMore = useRef<HTMLButtonElement>(null);
  const cardsNow = useRef(cards);
  cardsNow.current = cards;
  /**
   * Send as soon as dictation has finished, for Send or Enter pressed while listening: queued or in
   * a fork, if so asked. `submit` is that moment's, for a box that has gone by then: its last props
   * are already the next thread's, and would send the message there.
   */
  const whenDone = useRef<{ queue: boolean; fork: boolean; submit: typeof submit } | null>(null);
  /** The box the cursor has been in. One never focused reports 0, which nobody chose. */
  const visited = useRef<HTMLTextAreaElement | null>(null);
  /** Where dictated words go: the selection as listening began, and the draft it was made in. */
  const spot = useRef<{ text: string; start: number; end: number } | null>(null);
  /** The box as it was before the first words of a take that was paused went in: Cancel puts it back. */
  const before = useRef<{ text: string; start: number; end: number } | null>(null);
  /** The selection the box gets once it is back in place of the live words. */
  const caretNext = useRef<{ start: number; end: number } | null>(null);
  /** Whether the Esc on its way is for something else first. */
  const escTaken = useRef(false);
  const live = useRef<HTMLParagraphElement>(null);
  const liveCursor = useRef<HTMLSpanElement>(null);
  /** What was in the box when a waiting message was put there to be changed. */
  const setAside = useRef<{ text: string; cards: Card[] } | null>(null);
  const pastes = useRef(0);
  const root = useRef<HTMLDivElement>(null);
  const mirror = useRef<HTMLDivElement>(null);
  /** The words Esc closed the list on. It opens again once they are others. */
  const [shut, setShut] = useState<string | null>(null);
  /** The kind of command picked on the list's rail. */
  const [kind, setKind] = useState<KindPick>("all");
  /** The row the arrow keys are on. */
  const [active, setActive] = useState(0);
  /** What was in the box when the slash button was pressed. It comes back after the pick. */
  const stash = useRef("");
  /**
   * The team as the Team panel changed it, and whether that is for the next message only. It
   * belongs to the place the message goes (`key`): another thread starts from its own team again.
   * It is kept for that place until the message goes, also when the box is left or the app closes.
   */
  const setup = props.teamSetup ?? null;
  const [teamEdits, setTeamEdits] = useState<Record<string, TeamDraft>>(teamDrafts);
  const teamNow = setup ? (teamEdits[setup.key] ?? null) : null;
  const setTeamEdit = (key: string, draft: TeamDraft | null) => setTeamEdits(keepTeamDraft(key, draft));

  // A cloud provider listens through Ruddy's own recorder, on Windows too, and finds the language itself.
  const voice = useVoice();
  const cloudVoice = voice.id !== "system";
  const dictation = useDictation({
    onDone(heard, reason, left) {
      const { start, end } = speechSpot();
      const next = insertSpeech(text, start, end, heard);
      // Only what was heard to its end goes: not the part before a failure, nor what a pause is for.
      const send = reason === "stop" || reason === "limit" ? whenDone.current : null;
      whenDone.current = null;
      // What was typed goes on Send, also when nothing was said after it.
      const goes = send && (heard || text.trim() || cards.length > 0 || quotes.length > 0);
      if (left) {
        // Another thread was opened meanwhile. Sent, the message still goes; else its words are kept.
        if (goes) void send.submit(next.text, send.fork, send.queue, heard);
        else keepHeard(heard);
        return;
      }
      spot.current = null;
      before.current ??= { text, start, end };
      setText(next.text);
      if (!heard && !goes) setNotice({ text: "No speech was heard." });
      else if (reason === "limit") setNotice({ text: "Listening stops after five minutes. What you said so far is in." });
      caretNext.current = heard ? { start: next.caret, end: next.caret } : { start, end };
      if (goes) void submit(next.text, send.fork, send.queue);
    },
    onError(code, message) {
      whenDone.current = null;
      // Nothing was kept (onDone would have used the spot): the box is as it was.
      if (spot.current) caretNext.current = speechSpot();
      spot.current = null;
      setNotice(
        code === "mic-denied"
          ? {
              text: `Ruddy can’t use the microphone. Allow it in ${SYSTEM_SETTINGS}, then try again.`,
              action: { label: `Open ${SYSTEM_SETTINGS}`, run: () => void api.openPrivacySettings("microphone") },
            }
          : { text: message },
      );
    },
  }, true);

  // Paused, the box is a box again, with the recorder beside Send. `listening` is the rest: the words come live.
  const recording = dictation.active;
  const paused = dictation.phase === "paused";
  const listening = recording && !paused;
  const row = useRef<HTMLDivElement>(null);
  useGiveWay(row);
  const preparing = cards.some((card) => !card.ready);
  const blocked = Boolean(disabled) || sending;
  const heard = joined(dictation.final, dictation.volatile);
  const canSend = !blocked && !preparing && (Boolean(text.trim()) || cards.length > 0 || quotes.length > 0 || (listening && (Boolean(heard) || dictation.phase === "listening" || dictation.phase === "finishing")));

  /** Nothing in the box to send, and nothing on its way in or out. */
  const bare = !recording && !edit && !(sent && !onStop) && !text.trim() && cards.length === 0 && quotes.length === 0;
  const face = faceOf({ bare, running: Boolean(onStop), stopped: resume !== null });
  const turned = useTurned(face);
  /** With nothing in it to send, the box lets a stopped thread go on. */
  const resumes = face === "resume" && !blocked;

  async function goOn() {
    if (!resumes) return;
    setSending(true);
    setNotice(null);
    await resume?.run();
    setSending(false);
  }

  // "/" and what it opens. All of it is read off the words in the box: a slash and a word being
  // written shows the list, a command with settings and a space after it shows those.
  const known = commands ?? [];
  const agentSaid = agentName ?? "the agent";
  const read = readBox(text, known);
  const canList = known.length > 0 && !blocked && !listening;
  const staged = canList && shut !== text && read.spaced && read.command?.choices ? read.command : null;
  const listed = canList && shut !== text && !staged && read.listing !== null;
  const found = listed ? matchCommands(known, read.listing ?? "") : [];
  const rows = kind === "all" ? found : found.filter((row) => row.kind === kind);
  const counts: Record<KindPick, number> = { all: found.length, thread: 0, run: 0, agent: 0, app: 0 };
  for (const row of found) counts[row.kind] += 1;
  const stage: Stage | null = staged ? { command: staged, choices: matchChoices(staged.choices?.() ?? [], read.rest) } : null;
  const menuShown = listed || stage !== null;
  // The line under the box: why the command cannot be sent now, what a loop will send and how
  // often, or that the word is no command here. What a command does is said in the list only.
  const underBox = read.command
    ? read.command.off
      ? offNote(read.command)
      : (read.command.words?.noteFor?.(read.rest) ?? read.command.words?.note ?? "")
    : read.unknown
      ? `${read.unknown} is not in Ruddy’s list. It goes to ${agentSaid} as you wrote it.`
      : "";
  // A command the agent takes only between turns can only be queued while it works.
  const queueOnly = Boolean(midTurn?.now && !edit && read.command?.queued && !(read.command.runBare && !read.rest.trim()));
  const size = stage ? stage.choices.length : rows.length;
  const at = Math.min(active, Math.max(0, size - 1));
  const stageKey = stage ? `${stage.command.id} ${read.rest}` : listed ? `/${read.listing} ${kind}` : "";

  // The keys start on the first row, or on the setting that is picked now.
  useEffect(() => {
    setActive(stage ? Math.max(0, stage.choices.findIndex((choice) => choice.picked)) : 0);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [stageKey]);

  // A list that opens again starts on every kind, and takes the place of the plus menu.
  useEffect(() => {
    if (listed) setMenuOpen(false);
    else setKind("all");
  }, [listed]);

  // Closed with Esc, the list stays closed only while the words are the ones it was closed on.
  // Once they are others it is forgotten, so the same words typed again open it again.
  useEffect(() => {
    if (shut !== null && shut !== text) setShut(null);
  }, [shut, text]);

  // A press anywhere outside the composer closes the list, as it would a menu.
  useEffect(() => {
    if (!menuShown) return;
    function away(event: MouseEvent) {
      if (root.current?.contains(event.target as Node)) return;
      // Words the slash button set aside come back; the box is not given the keyboard again.
      if (stash.current) setText(takeStash());
      else setShut(text);
    }
    document.addEventListener("mousedown", away);
    return () => document.removeEventListener("mousedown", away);
  });

  // Over the box where there is room, as wide as the box lets it be, and no taller than the room it
  // opens to (--cmd-room). Never over the draft, as the + menu may be: what is typed there finds its rows.
  const place = usePlace(menuShown, root, (el) => placeFor(el, COMMANDS_ROOMY, COMMANDS_WIDE, 0));
  const addPlace = usePlace(menuOpen, menu, menuPlace);
  const addPlaced = addPlace !== null;

  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
    const height = `${heightFor(el)}px`;
    if (el.style.height !== height) el.style.height = height;
  }, [text, listening]);

  // The box is back after dictation: the cursor goes where it belongs. Selected before it is
  // focused, so that a long draft scrolls to it.
  useLayoutEffect(() => {
    const el = box.current;
    if (listening || !el) return;
    // A take that was called off before a word was heard names no place: it is where its words would have gone.
    const caret = caretNext.current ?? (spot.current && speechSpot());
    caretNext.current = null;
    spot.current = null;
    if (!caret) return;
    // Put there for the user, it is where the next words go too, whether or not the box gets the keyboard.
    visited.current = el;
    el.setSelectionRange(caret.start, caret.end);
    // Not out of a field that is being typed in meanwhile.
    if (!otherField(document.activeElement, el)) el.focus();
  }, [text, listening, paused]);

  // The recorder's clock.
  useEffect(() => {
    if (dictation.phase !== "listening") return;
    setNow(Date.now());
    const timer = setInterval(() => setNow(Date.now()), 250);
    return () => clearInterval(timer);
  }, [dictation.phase]);

  // The round button stays Send until the agent is at work, and Stop takes its place.
  const running = Boolean(onStop);
  useEffect(() => {
    if (!sent) return;
    if (running) {
      setSent(false);
      return;
    }
    const timer = setTimeout(() => setSent(false), 1500);
    return () => clearTimeout(timer);
  }, [sent, running]);

  /** The selection in the box, or the end of a draft whose box the cursor was never in. */
  function selectionNow(): { start: number; end: number } {
    const el = box.current;
    if (!el || visited.current !== el) return { start: text.length, end: text.length };
    return { start: el.selectionStart, end: el.selectionEnd };
  }

  /** Where dictated words go. A draft that was swapped for another meanwhile gets them at its end. */
  function speechSpot(): { start: number; end: number } {
    const at = spot.current;
    if (!at || at.text !== text) return { start: text.length, end: text.length };
    return { start: at.start, end: at.end };
  }

  /** Words heard for a box that has gone: they join its draft, whatever that says by now. */
  function keepHeard(heard: string) {
    if (!draftKey || edit || !heard.trim()) return;
    const draft = getDraft(draftKey);
    const ready = cardsNow.current.flatMap((card) => (card.ready ? [card.ready] : []));
    const words = (draft?.text ?? "") === text ? insertSpeech(text, speechSpot().start, speechSpot().end, heard).text : joined(draft?.text ?? "", heard);
    keepDraft(draftKey, words, draft?.attachments ?? ready, self.current);
  }

  function focusEnd() {
    requestAnimationFrame(() => {
      const el = box.current;
      if (!el) return;
      el.focus();
      el.setSelectionRange(el.value.length, el.value.length);
    });
  }

  // New thread (⌘N) asks for the box, and a fork's first message starts in it, ready to change.
  useEffect(() => {
    if (initialText) focusEnd();
    window.addEventListener("ruddy:focus-box", focusEnd);
    return () => window.removeEventListener("ruddy:focus-box", focusEnd);
  }, []);

  /** Gives the box the keyboard, with its cursor where it was left. */
  function focusBox() {
    if (box.current && visited.current === box.current) box.current.focus();
    else focusEnd();
  }

  // Quotes that no draft keeps go with the box, or with the message that was being changed.
  useEffect(() => {
    if (quoteKey === draftKey) return;
    return () => clearQuotes(quoteKey);
  }, [quoteKey, draftKey]);

  // The thread over the box hands it the words that were picked to be quoted.
  const { quoteRef } = props;
  useEffect(() => {
    if (!quoteRef) return;
    const take = (words: string) => {
      addQuote(quoteKey, words);
      focusBox();
    };
    quoteRef.current = take;
    return () => {
      if (quoteRef.current === take) quoteRef.current = null;
    };
  }, [quoteRef, quoteKey]);

  /** The words were changed by hand. Emptied, the box has nothing left of a pause to go on from. */
  function change(next: string) {
    setText(next);
    if (paused && !next.trim() && cards.length === 0 && quotes.length === 0) dictation.endPause();
  }

  /** Puts words in the box, with the cursor after them. */
  function setBox(next: string) {
    change(next);
    requestAnimationFrame(() => {
      const el = box.current;
      if (!el) return;
      el.focus();
      el.setSelectionRange(next.length, next.length);
    });
  }

  function takeStash(): string {
    const kept = stash.current;
    stash.current = "";
    return kept;
  }

  function waits(command: Command) {
    setNotice({ text: offNote(command) });
  }

  /** A row of the list is picked: done at once, opened, or written into the box to be sent. */
  function pickRow(index: number) {
    const row = rows[index];
    if (!row) return;
    if (row.off) {
      waits(row);
      return;
    }
    setNotice(null);
    if (row.run) {
      row.run();
      setBox(takeStash());
    } else if (row.choices) {
      setBox(`${row.typed} `);
    } else {
      setBox(`${row.typed} ${takeStash()}`);
    }
  }

  function pickChoice(index: number) {
    const choice = stage?.choices[index];
    if (!choice) return;
    choice.pick();
    setBox(takeStash());
  }

  function closeList() {
    if (stash.current) setBox(takeStash());
    else setShut(text);
  }

  /** The slash button: the whole list, whatever is in the box. Those words wait, and come back. */
  function openList() {
    if (menuShown) {
      closeList();
      return;
    }
    setNotice(null);
    setShut(null);
    const begun = text.startsWith("/") && !/\s/.test(text);
    if (text && !begun) stash.current = text;
    setBox(begun ? text : "/");
  }

  /** `heard`: what was dictated, of a message whose box has gone. It is kept if the message does not go. */
  async function submit(words = text, inFork = false, queue = false, heard = "") {
    let body = words.trim();
    let how: How | undefined;
    let toQueue = queue;
    // A command in the box is done, not sent, unless it is one the agent is asked for.
    // A waiting message that is being changed is its words: no command is read from it.
    const asked = readBox(body, edit ? [] : known);
    if (asked.command) {
      const command = asked.command;
      if (command.off) {
        waits(command);
        return;
      }
      // Sent now it would reach the agent as plain words: it waits for the turn to end.
      if (command.queued && !inFork) toQueue = true;
      if (command.run || (command.runBare && !asked.rest.trim())) {
        (command.run ?? command.runBare)?.();
        setText("");
        return;
      }
      if (command.choices) {
        const hits = asked.rest ? matchChoices(command.choices(), asked.rest) : [];
        if (hits.length === 1) {
          hits[0].pick();
          setText("");
        } else {
          setShut(null);
          setBox(`${command.typed} ${asked.rest}`);
        }
        return;
      }
      if (command.runWith) {
        // Ruddy does it with the words after it: nothing is sent.
        if (!asked.rest.trim()) {
          setNotice({ text: command.needs ?? `Write what it needs after ${command.typed}.` });
          return;
        }
        const problem = command.runWith(asked.rest.trim());
        setNotice(problem ? { text: problem } : null);
        if (!problem) setText("");
        return;
      }
      if (command.via === "side") {
        // Asked on the side: it is answered in the thread's side chat, and is no message.
        // Alone, it opens the side chat, as Claude Code's /btw brings back the last answer.
        if (!asked.rest) {
          if (!onSide) {
            setNotice({ text: `Write the question after ${command.typed}.` });
            return;
          }
          setNotice(null);
          onSide("");
          setText("");
          return;
        }
        setNotice(null);
        const about = quotesOf(quoteKey);
        onSide?.(formatQuotedMessage([...about], asked.rest));
        if (onSide) clearQuotes(quoteKey, about);
        setText("");
        return;
      }
      if (command.via === "loop") {
        const plan = parseLoop(asked.rest);
        if ("stop" in plan) {
          onDo?.("loop-stop");
          setText("");
          return;
        }
        if ("problem" in plan) {
          setNotice({ text: plan.problem });
          return;
        }
        // The agent gets the words; Ruddy keeps the time, and sends them again.
        body = plan.text;
        how = { lead: plan.lead, every: plan.every };
      } else {
        // Written the way the agent spells it, whichever way it was typed.
        body = command.typed + body.slice(asked.word.length);
      }
    }
    const ready = cardsNow.current.flatMap((card) => (card.ready ? [card.ready] : []));
    // The quotes go before the words. A command is only read as one at the start of a message, so
    // there they go after it; one that takes no passage leaves them over the box.
    const begins = readBox(`${body} `, known);
    const quoted = leavesQuotes(begins.command?.typed ?? begins.unknown ?? "") ? [] : [...quotesOf(quoteKey)];
    if (blocked || ready.length < cardsNow.current.length || (!body && ready.length === 0 && quoted.length === 0)) return;
    if (quoted.length > 0) {
      body = begins.command || begins.unknown ? `${body}\n\n${formatQuotedMessage(quoted, "")}` : formatQuotedMessage(quoted, body);
    }
    // Changed, a waiting message goes back to where it stood. Queued, a new one is left for the
    // end of the turn. An agent that takes nothing as it works leaves every message for then.
    if (edit) how = { ...how, replaces: edit.id, queue: true };
    else if (toQueue && midTurn?.now) how = { ...how, queue: true };
    const forked = inFork && !edit;
    setSending(true);
    setNotice(null);
    let accepted = false;
    try {
      // To Ruddy, the message takes its team along where that is not the one in force, and the
      // thread keeps it. A fork starts from its thread's team: it carries none.
      if (setup?.leads && !forked) {
        const out = outgoingTeam(setup, teamNow?.team ?? null, teamNow?.once ?? false);
        if (out.how.team) how = { ...how, ...out.how };
      }
      accepted = await onSend(body, ready, forked, how);
    } catch (err) {
      setNotice({ text: String(err) });
    }
    setSending(false);
    if (!accepted && heard) keepHeard(heard);
    if (accepted) {
      clearQuotes(quoteKey, quoted);
      // After a changed message, what was in the box before it comes back (the effect below).
      if (edit) onEditEnd?.();
      else {
        setSent(true);
        setText("");
        setCards([]);
        // Also when the box has gone: a new thread opens in place of the project's page.
        if (draftKey) clearDraft(draftKey, self.current);
      }
      pastes.current = 0;
      // What was changed is the thread's team now, or (only this message) gone: the panel is back
      // to what is in force. A fork took no team along, so what was changed stays for the thread it was
      // changed in; so it does where Ruddy did not lead.
      if (!forked && setup?.leads) {
        // A new thread takes the kind of work along with its team, and so does a change for this
        // message only: the place it was picked in is back to the team in force.
        if (setup.key.startsWith("new:") || teamNow?.once) setKindAt(setup.key, null);
        setTeamEdit(setup.key, null);
      }
    }
  }

  /** Send, or (`queue`) Queue, or send in a fork. While dictation listens, it goes once the words are in. */
  function sendNow(queue = false, fork = false) {
    if (listening) {
      whenDone.current = { queue, fork, submit };
      dictation.stop();
      return;
    }
    // Paused with nothing to send, it stays paused.
    if (canSend) dictation.endPause();
    void submit(text, fork, queue);
  }

  function onKeyDown(event: KeyboardEvent<HTMLTextAreaElement>) {
    // While the list is open the arrows move in it, ↩ and Tab pick, and Esc closes it.
    if (menuShown && !event.nativeEvent.isComposing && !event.metaKey && !event.ctrlKey && !event.altKey) {
      if (event.key === "ArrowDown" || event.key === "ArrowUp") {
        event.preventDefault();
        if (size > 0) setActive((at + (event.key === "ArrowDown" ? 1 : size - 1)) % size);
        return;
      }
      if (event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        closeList();
        return;
      }
      if ((event.key === "Enter" && !event.shiftKey) || event.key === "Tab") {
        if (size > 0) {
          event.preventDefault();
          if (stage) pickChoice(at);
          else pickRow(at);
          return;
        }
        // Tab has nothing to pick. ↩ sends the words as they are.
        if (event.key === "Tab") {
          event.preventDefault();
          return;
        }
      }
    }
    // ⌘⇧V pastes as text, however long. In a browser the paste follows this key; in the app
    // Edit › Paste as Text sends the clipboard's text instead (`api.onPasteText`).
    if ((event.metaKey || event.ctrlKey) && event.shiftKey && event.key.toLowerCase() === "v") {
      plainNext.current = Date.now() + 1000;
      return;
    }
    // Esc drops a take that is paused, and only then what is under it.
    if (paused && event.key === "Escape") {
      if (event.repeat || composing(event.nativeEvent) || escTaken.current) return;
      event.preventDefault();
      cancelDictation();
      return;
    }
    // Esc leaves a waiting message that is being changed as it was.
    if (edit && event.key === "Escape" && !event.nativeEvent.isComposing) {
      event.preventDefault();
      onEditCancel?.();
      return;
    }
    // Enter sends; Shift+Enter breaks the line; Enter that confirms an IME word does neither.
    if (event.key !== "Enter" || event.shiftKey || composing(event.nativeEvent)) return;
    event.preventDefault();
    // Held down since the message before, or since Pause was pressed with it, it is no new press.
    if (event.repeat) return;
    if (resumes && !event.metaKey && !event.ctrlKey && !event.altKey) {
      void goOn();
      return;
    }
    sendByKey(event);
  }

  /** ⌘⌥↩ sends in a fork. ⌘↩ queues: while the agent works, the message waits for the turn to end. */
  function sendByKey(event: { metaKey: boolean; ctrlKey: boolean; altKey: boolean }) {
    const mod = event.metaKey || event.ctrlKey;
    sendNow(mod && !event.altKey, Boolean(canFork) && mod && event.altKey);
  }

  /** Puts cards up straight away, and fills each in once it is ready to send. Returns the cards' ids. */
  function add(items: Attachment[]): number[] {
    const room = MAX_ATTACHMENTS - cardsNow.current.length;
    if (items.length > room) setNotice({ text: `A message can carry ${MAX_ATTACHMENTS} attachments at most.` });
    const taken = items.slice(0, Math.max(0, room)).map((attachment) => ({ id: nextCard++, attachment }));
    if (taken.length === 0) return [];
    const fresh: Card[] = taken.map(({ id, attachment }) => ({ id, kind: attachment.kind, name: attachment.name, ready: null }));
    cardsNow.current = [...cardsNow.current, ...fresh];
    setCards((current) => [...current, ...fresh]);
    for (const { id, attachment } of taken) {
      prepare(attachment).then(
        (done) => setCards((current) => current.map((card) => (card.id === id ? { ...card, name: done.name, ready: done } : card))),
        (err) => {
          setCards((current) => current.filter((card) => card.id !== id));
          setNotice({ text: String(err) });
        },
      );
    }
    return taken.map(({ id }) => id);
  }

  function removeCard(id: number) {
    cardsNow.current = cardsNow.current.filter((card) => card.id !== id);
    setCards((current) => current.filter((card) => card.id !== id));
  }

  /** Takes a paste off its card and puts it in the box as words, where the cursor is. */
  function moveIntoBox(id: number) {
    const card = cardsNow.current.find((c) => c.id === id);
    if (!card?.ready) return;
    removeCard(id);
    setOpened(null);
    setNotice(null);
    putText(card.ready.data);
  }

  function addLoaded(loaded: Loaded[]) {
    const errors = loaded.flatMap((item) => (item.ok ? [] : [item.error]));
    if (errors.length > 0) setNotice({ text: errors.join(" ") });
    add(loaded.flatMap((item) => (item.ok ? [item.attachment] : [])));
  }

  function addFiles(files: File[]) {
    void Promise.all(
      files.map((file) =>
        fromFile(file, api.keepFile).then(
          (attachment): Loaded => ({ ok: true, attachment }),
          (error): Loaded => ({ ok: false, name: file.name, error: String(error) }),
        ),
      ),
    ).then(addLoaded);
  }

  function onPaste(event: ClipboardEvent<HTMLTextAreaElement>) {
    const files = Array.from(event.clipboardData.files);
    if (files.length > 0) {
      event.preventDefault();
      addFiles(files);
      return;
    }
    const words = event.clipboardData.getData("text/plain");
    // Right after ⌘⇧V the paste goes in as it is.
    if (plainNext.current > Date.now()) {
      plainNext.current = 0;
      return;
    }
    if (isLongPaste(words)) {
      event.preventDefault();
      const tooLong = pasteTooLong(words);
      if (tooLong) {
        setNotice({ text: tooLong });
        return;
      }
      pastes.current += 1;
      const [id] = add([pasted(words, pastes.current)]);
      if (id !== undefined && !toldAboutPlainPaste) {
        toldAboutPlainPaste = true;
        setNotice({ text: `A long paste goes in as a card. ${keys("⌘⇧V")} pastes it as text.`, action: { label: "Put it in the box", run: () => moveIntoBox(id) } });
      }
    }
  }

  /** Puts text in the box where the cursor is, as a paste would. */
  function putText(words: string) {
    const el = box.current;
    const start = el ? el.selectionStart : text.length;
    const end = el ? el.selectionEnd : text.length;
    const placed = text.slice(0, start) + words;
    setText(placed + text.slice(end));
    requestAnimationFrame(() => {
      el?.focus();
      el?.setSelectionRange(placed.length, placed.length);
    });
  }

  // Edit › Paste as Text (⌘⇧V) in the app: the clipboard's text, for the box that has the keys.
  const putRef = useRef(putText);
  putRef.current = putText;
  useEffect(
    () =>
      api.onPasteText((words) => {
        if (box.current && document.activeElement === box.current) putRef.current(words);
      }),
    [],
  );

  async function chooseFiles() {
    setMenuOpen(false);
    try {
      addLoaded(await api.chooseFiles());
    } catch (err) {
      setNotice({ text: String(err) });
    }
  }

  async function takeScreenshot() {
    setMenuOpen(false);
    setNotice(null);
    try {
      const shot = await api.screenshot();
      if (shot) add([{ ...shot, name: screenshotName(new Date()) }]);
    } catch (err) {
      const problem = err as Partial<ScreenshotProblem> | null;
      const text = problem?.message ?? String(err);
      setNotice(
        problem?.code === "screen-denied"
          ? { text, action: { label: `Open ${SYSTEM_SETTINGS}`, run: () => void api.openPrivacySettings("screen") } }
          : { text },
      );
    }
  }

  /** Mentions picked project files as @path; anything outside the project is attached instead. */
  async function mention() {
    setMenuOpen(false);
    try {
      const paths = await api.chooseProjectFiles(projectPath);
      const root = `${projectPath.replace(/\/+$/, "")}/`;
      const inside = paths.filter((path) => path.startsWith(root)).map((path) => `@${path.slice(root.length)}`);
      const outside = paths.filter((path) => !path.startsWith(root));
      if (inside.length > 0) insert(inside.join(" "));
      if (outside.length > 0) addLoaded(await api.readFiles(outside));
    } catch (err) {
      setNotice({ text: String(err) });
    }
  }

  /** Puts words where the cursor is, with a space either side. */
  function insert(words: string) {
    const el = box.current;
    // While dictation listens there is no box: the cursor is where its words go.
    const { start, end } = el ? { start: el.selectionStart, end: el.selectionEnd } : speechSpot();
    const head = text.slice(0, start);
    const tail = text.slice(end);
    const before = head && !/\s$/.test(head) ? " " : "";
    const after = /^\s/.test(tail) ? "" : " ";
    const placed = `${head}${before}${words}${after}`;
    setText(placed + tail);
    if (spot.current) spot.current = { text: placed + tail, start: placed.length, end: placed.length };
    requestAnimationFrame(() => {
      el?.focus();
      el?.setSelectionRange(placed.length, placed.length);
    });
  }

  // "Ask about this file" in the Review panel mentions the file here, where the cursor is.
  const insertRef = useRef(insert);
  insertRef.current = insert;
  useEffect(() => {
    const onMention = (event: Event) => {
      const path = (event as CustomEvent<unknown>).detail;
      if (typeof path === "string" && path) insertRef.current(`@${path}`);
    };
    window.addEventListener("ruddy:mention", onMention);
    return () => window.removeEventListener("ruddy:mention", onMention);
  }, []);

  /** Starts dictating, or goes on after a pause. The words go where the cursor is now. */
  function startDictation() {
    if (blocked || listening) return;
    // The shortcut comes without the press that closes what the row has open: it could not be used while the box listens.
    if (row.current?.querySelector('[aria-expanded="true"]')) document.body.dispatchEvent(new MouseEvent("mousedown", { bubbles: true }));
    setMenuOpen(false);
    setNotice(null);
    if (!isMac && !cloudVoice) {
      // Windows' own voice typing types into the box, so the box has to have the focus.
      // Its cursor stays where it was put.
      if (box.current && visited.current === box.current) box.current.focus();
      else focusEnd();
      api.voiceTyping().catch((error) => setNotice({ text: String(error) }));
      return;
    }
    spot.current = { text, ...selectionNow() };
    caretNext.current = null;
    whenDone.current = null;
    if (paused) {
      void dictation.resume();
      return;
    }
    before.current = null;
    void dictation.start();
  }

  /** Another language: what was heard is kept, and listening goes on in it, now or with Continue. */
  function switchLanguage(locale: DictationLocale) {
    if (locale === dictation.language.locale) return;
    if (paused) dictation.chooseLocale(locale);
    else dictation.relisten(locale);
  }

  /** Drops all that was dictated since the mic was pressed, with what was changed in it since. */
  function cancelDictation() {
    const was = before.current;
    whenDone.current = null;
    caretNext.current = was ? { start: was.start, end: was.end } : speechSpot();
    if (was) setText(was.text);
    before.current = null;
    spot.current = null;
    dictation.cancel();
  }

  /** Other words took the place of those in the box: a pause is over, and Cancel has nothing to put back. */
  function leavePause() {
    before.current = null;
    dictation.endPause();
  }

  // Keep the draft during commit. A passive effect could put dictated words back after
  // submit clears them, just before navigation unmounts this box. While editing a waiting
  // message, the draft is still what stepped aside for it.
  useLayoutEffect(() => {
    if (!draftKey || edit || setAside.current) return;
    keepDraft(draftKey, text, cards.flatMap((card) => (card.ready ? [card.ready] : [])), self.current);
  }, [draftKey, text, cards, edit]);

  // A draft changed from outside the box (discarded from its row, put back with Undo, read from
  // the last run) shows here at once, or once a waiting message being changed is done with.
  useEffect(() => {
    if (!draftKey) return;
    return onDraftChange((key, by) => {
      if (key !== draftKey || by === self.current) return;
      const draft = getDraft(key);
      const now = { text: draft?.text ?? "", cards: cardsOf(draft?.attachments ?? []) };
      if (setAside.current) {
        setAside.current = now;
        return;
      }
      leavePause();
      cardsNow.current = now.cards;
      setText(now.text);
      setCards(now.cards);
    });
  }, [draftKey]);

  // A waiting message comes into the box to be changed, and what was there steps aside for it.
  const editId = edit?.id ?? null;
  useEffect(() => {
    if (!edit) {
      const back = setAside.current;
      setAside.current = null;
      if (back) {
        leavePause();
        setText(back.text);
        setCards(back.cards);
      }
      return;
    }
    // The words being said are for the message in the box, not for the one that would take its place.
    if (listening) {
      onEditCancel?.();
      setNotice({ text: "Finish dictating first." });
      return;
    }
    leavePause();
    setAside.current ??= { text, cards: cardsNow.current };
    setText(edit.text);
    setCards(cardsOf(edit.attachments));
    setNotice(null);
    focusEnd();
    // Only when another message comes in, or it goes: the box is typed in meanwhile.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [editId]);

  // Shortcuts that work anywhere in the window while this composer is showing.
  useEffect(() => {
    // Looked up on the key's way down: what closes on it may be gone by the time it gets to the box.
    function onKeyDown(event: globalThis.KeyboardEvent) {
      if (event.key === "Escape") escTaken.current = escIsTaken(root.current);
    }
    function onKey(event: globalThis.KeyboardEvent) {
      if (event.defaultPrevented) return;
      const mod = event.metaKey || event.ctrlKey;
      if (onStop && mod && event.key === ".") {
        // ⌘. is the Mac's own "stop" key. Pressed again it forces the stop; held down it does not.
        event.preventDefault();
        if (!event.repeat) onStop();
      } else if (mod && event.shiftKey && event.code === "Space") {
        event.preventDefault();
        // Held down, it is one press.
        if (event.repeat) return;
        if (listening) dictation.pause();
        else startDictation();
      } else if (mod && !event.shiftKey && !event.altKey && event.key.toLowerCase() === "u" && !blocked) {
        event.preventDefault();
        void chooseFiles();
      } else if (mod && !(event.metaKey && event.ctrlKey) && !event.shiftKey && !event.altKey && event.key.toLowerCase() === "s" && !blocked) {
        event.preventDefault();
        void takeScreenshot();
      } else if (recording && !hasOwnKeys(event.target) && event.key === "Escape") {
        if (event.repeat || composing(event) || escTaken.current) return;
        event.preventDefault();
        cancelDictation();
      } else if (listening && !hasOwnKeys(event.target) && event.key === "Enter" && !event.shiftKey && !composing(event)) {
        // On one of the recorder's buttons it presses that. Held down since the mic or Continue was pressed with it, it is no new press.
        if (event.repeat || (event.target instanceof Element && event.target.closest(".recorder button"))) return;
        event.preventDefault();
        sendByKey(event);
      }
    }
    window.addEventListener("keydown", onKeyDown, true);
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("keydown", onKeyDown, true);
      window.removeEventListener("keydown", onKey);
    };
  });

  // The menu closes on a click elsewhere, and takes the keyboard while open.
  useEffect(() => {
    if (!menuOpen) return;
    function away(event: MouseEvent) {
      const target = event.target as Node;
      if (!menu.current?.contains(target) && !plus.current?.contains(target)) setMenuOpen(false);
    }
    document.addEventListener("mousedown", away);
    return () => document.removeEventListener("mousedown", away);
  }, [menuOpen]);
  useEffect(() => {
    if (addPlaced) menu.current?.querySelector<HTMLButtonElement>('[role="menuitem"]')?.focus();
  }, [addPlaced]);

  function onMenuKey(event: KeyboardEvent<HTMLDivElement>) {
    const items = Array.from(menu.current?.querySelectorAll<HTMLButtonElement>('[role="menuitem"]') ?? []);
    const at = items.indexOf(document.activeElement as HTMLButtonElement);
    if (event.key === "Escape") {
      event.preventDefault();
      setMenuOpen(false);
      plus.current?.focus();
    } else if (event.key === "ArrowDown") {
      event.preventDefault();
      items[(at + 1) % items.length]?.focus();
    } else if (event.key === "ArrowUp") {
      event.preventDefault();
      items[(at - 1 + items.length) % items.length]?.focus();
    }
  }

  // The send menu, like the + menu: closes on a click elsewhere, takes the keyboard while open, and
  // goes once the turn it queues behind is over.
  const splitSend = Boolean(midTurn?.now && !edit && !queueOnly && !recording && !bare);
  useEffect(() => {
    if (!sendMenu) return;
    if (!splitSend) {
      setSendMenu(false);
      return;
    }
    function away(event: MouseEvent) {
      const target = event.target as Node;
      if (!sendList.current?.contains(target) && !sendMore.current?.contains(target)) setSendMenu(false);
    }
    document.addEventListener("mousedown", away);
    sendList.current?.querySelector<HTMLButtonElement>('[role="menuitem"]')?.focus();
    return () => document.removeEventListener("mousedown", away);
  }, [sendMenu, splitSend]);

  function onSendMenuKey(event: KeyboardEvent<HTMLDivElement>) {
    const items = Array.from(sendList.current?.querySelectorAll<HTMLButtonElement>('[role="menuitem"]') ?? []);
    const at = items.indexOf(document.activeElement as HTMLButtonElement);
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      setSendMenu(false);
      sendMore.current?.focus();
    } else if (event.key === "ArrowDown") {
      event.preventDefault();
      items[(at + 1) % items.length]?.focus();
    } else if (event.key === "ArrowUp") {
      event.preventDefault();
      items[(at - 1 + items.length) % items.length]?.focus();
    }
  }

  // Files dragged over the window. In the app the window reports them; in a browser the box takes drag events.
  const onDrop = useRef<(paths: string[]) => void>(() => {});
  onDrop.current = (paths) => {
    if (!blocked && paths.length > 0) void api.readFiles(paths).then(addLoaded);
  };
  useEffect(() => {
    if (!inApp) return;
    return api.onFileDrag((event) => {
      if (event.type === "enter") setDragging(event.paths.length > 0);
      else if (event.type === "leave") setDragging(false);
      else if (event.type === "drop") {
        setDragging(false);
        onDrop.current(event.paths);
      }
    });
  }, []);

  function onDragOver(event: DragEvent<HTMLDivElement>) {
    if (inApp || blocked || !event.dataTransfer.types.includes("Files")) return;
    event.preventDefault();
    setDragging(true);
  }

  function onBrowserDrop(event: DragEvent<HTMLDivElement>) {
    if (inApp) return;
    event.preventDefault();
    setDragging(false);
    if (!blocked) addFiles(Array.from(event.dataTransfer.files));
  }

  const openedCard = opened === null ? null : (cards.find((card) => card.id === opened) ?? null);
  const levels = [...Array<number>(BARS).fill(0), ...dictation.levels].slice(-BARS);
  const { start: from, end: to } = speechSpot();
  const said = insertSpeech(text, from, to, heard);
  // Of the words put in, the last ones may still change.
  const unsettled = heard.trim().slice(dictation.final.trim().length);
  const settled = said.inserted.slice(0, said.inserted.length - unsettled.length);
  const language = dictation.language;
  const status = paused
    ? "Paused"
    : dictation.phase === "listening"
      ? "Listening"
      : (dictation.note?.message ?? (dictation.phase === "finishing" ? "Finishing" : "Starting"));
  const percent = dictation.note?.percent;
  // Once there is a clock it stays, so that nothing moves between a pause, its last words and Continue.
  const clocked = dictation.phase === "listening" || dictation.since !== null || dictation.elapsed > 0;
  const toggleTurned = useTurned(paused ? "continue" : dictation.phase === "listening" ? "pause" : "wait");
  // The round button at the end of the row, by what it is for now. The mic and Stop have buttons of their own beside it as Send.
  const faces: Record<BoxFace, { icon: IconName; label: string; title?: string; off: boolean; press(): void }> = {
    mic: {
      icon: "mic",
      label: "Dictate",
      title: isMac || cloudVoice ? `Dictate · ${cloudVoice ? voice.name : language.label}  ${keys("⌘⇧Space")}` : "Voice typing  Win+H",
      off: blocked,
      press: startDictation,
    },
    send: {
      icon: "send",
      label: midTurn ? "Send now" : "Send",
      title: midTurn ? `Send now  ${keys("↩")}` : canFork ? `Send  ${keys("↩")}     Send in a fork  ${keys("⌘⌥↩")}` : `Send  ${keys("↩")}`,
      off: !canSend,
      press: () => sendNow(),
    },
    stop: {
      icon: "stop",
      label: props.stopping ? "Force stop" : "Stop the agent",
      title: props.stopping ? "Force stop" : `Stop  ${keys("⌘.")}`,
      off: false,
      press: () => onStop?.(),
    },
    // Its tip is its own (.sr-tip).
    resume: { icon: "play", label: resume?.all ? "Resume all" : "Resume", off: blocked, press: () => void goOn() },
  };
  const round = faces[face];

  // In a long draft the words being heard stay in sight. Only the live words scroll, not the thread.
  useLayoutEffect(() => {
    const view = live.current?.getBoundingClientRect();
    const mark = liveCursor.current?.getBoundingClientRect();
    if (!live.current || !view || !mark) return;
    if (mark.bottom > view.bottom - 11) live.current.scrollTop += mark.bottom - view.bottom + 11;
    else if (mark.top < view.top + 11) live.current.scrollTop -= view.top + 11 - mark.top;
  }, [listening, text, heard]);

  return (
    <>
      <div
        ref={root}
        className={dragging ? "composer dropping" : "composer"}
        data-voice={paused ? "paused" : recording ? "listening" : undefined}
        style={place ? ({ "--cmd-room": `${place.height}px` } as CSSProperties) : undefined}
        onDragOver={onDragOver}
        onDragLeave={() => setDragging(false)}
        onDrop={onBrowserDrop}
      >
        {dragging && (
          <div className="drop-hint" aria-hidden="true">
            <Icon name="drop" />
            <strong>Drop to attach</strong>
            <span>Any file</span>
          </div>
        )}

        {menuOpen && (
          <div ref={menu} className={addPlace?.below ? "add-menu below" : "add-menu"} style={placeStyle(addPlace)} role="menu" aria-label="Add to this message" onKeyDown={onMenuKey}>
            <div className="add-items">
              <button
                type="button"
                role="menuitem"
                title="You can also paste, or drop files on the window."
                onClick={() => void chooseFiles()}
              >
                <Icon name="paperclip" />
                <span className="add-label">Files and images</span>
                <kbd>{keys("⌘U")}</kbd>
              </button>
              <button type="button" role="menuitem" title="Pick a window or drag over an area" onClick={() => void takeScreenshot()}>
                <Icon name="screenshot" />
                <span className="add-label">Screenshot</span>
                <kbd>{keys("⌘S")}</kbd>
              </button>
              <button type="button" role="menuitem" title="Adds @path for the agent to read" onClick={() => void mention()}>
                <Icon name="mention" />
                <span className="add-label">A file in this project</span>
              </button>
            </div>
          </div>
        )}

        {sendMenu && splitSend && (
          <div ref={sendList} className="add-menu send-menu" role="menu" aria-label="Send" onKeyDown={onSendMenuKey}>
            <div className="add-items">
              <button
                type="button"
                role="menuitem"
                title="The agent reads it after the step it is on"
                onClick={() => {
                  setSendMenu(false);
                  sendNow();
                }}
              >
                <Icon name="send" />
                <span className="add-label">Send now</span>
                <kbd>{keys("↩")}</kbd>
              </button>
              <button
                type="button"
                role="menuitem"
                title="Sent when this turn ends"
                onClick={() => {
                  setSendMenu(false);
                  sendNow(true);
                }}
              >
                <Icon name="list" />
                <span className="add-label">Queue</span>
                <kbd>{keys("⌘↩")}</kbd>
              </button>
            </div>
          </div>
        )}

        {menuShown && (
          <CommandMenu
            rows={rows}
            counts={counts}
            kind={kind}
            active={at}
            stage={stage}
            typed={read.listing ?? ""}
            agentName={agentSaid}
            below={place?.below ?? false}
            narrow={place?.narrow ?? false}
            onKind={setKind}
            onActive={setActive}
            onPick={(index) => (stage ? pickChoice(index) : pickRow(index))}
            onBack={() => stage && setBox(stage.command.typed)}
          />
        )}

        {cards.length > 0 && (
          <ul className="atts" aria-label="Attachments">
            {cards.map((card) => {
              const picture = card.kind === "image" && card.ready?.thumb;
              if (card.kind === "text" && card.ready) {
                const ready = card.ready;
                return (
                  <li key={card.id} className="att paste">
                    <PasteCard
                      name={card.name}
                      detail={ready.detail}
                      preview={previewOf(ready.data)}
                      paste={isPaste(ready)}
                      onOpen={() => setOpened(card.id)}
                      onRemove={() => {
                        removeCard(card.id);
                        box.current?.focus();
                      }}
                    />
                  </li>
                );
              }
              return (
                <li
                  key={card.id}
                  className={picture ? "att image" : "att file"}
                  title={card.ready?.kind === "file" ? card.ready.data : card.ready?.detail || card.name}
                >
                  {picture ? (
                    <img src={card.ready?.thumb ?? undefined} alt={card.name} />
                  ) : (
                    <>
                      <span className="att-sheet" data-kind={card.kind} aria-hidden="true">
                        {card.ready ? sheetLabel(card) : <span className="spinner" />}
                      </span>
                      <span className="att-words">
                        <span className="att-name">{card.name}</span>
                        <span className="att-detail">{card.ready ? card.ready.detail : "Getting it ready…"}</span>
                      </span>
                    </>
                  )}
                  <button
                    type="button"
                    className="unattach"
                    aria-label={`Remove ${card.name}`}
                    title="Remove"
                    onClick={() => setCards((current) => current.filter((c) => c.id !== card.id))}
                  >
                    <Icon name="close" small />
                  </button>
                </li>
              );
            })}
          </ul>
        )}

        {openedCard?.ready && (
          <TextSheet
            title={isPaste(openedCard.ready) ? "Pasted text" : openedCard.name}
            text={openedCard.ready.data}
            note="not sent yet"
            editing={{
              onChange: (data) =>
                setCards((current) =>
                  current.map((card) => (card.id === openedCard.id && card.ready ? { ...card, ready: { ...card.ready, data, detail: lines(data) } } : card)),
                ),
              onMove: () => moveIntoBox(openedCard.id),
              onRemove: () => {
                setOpened(null);
                removeCard(openedCard.id);
                box.current?.focus();
              },
            }}
            onClose={() => {
              setOpened(null);
              // Emptied, it has nothing left to send.
              if (!openedCard.ready?.data.trim()) removeCard(openedCard.id);
            }}
          />
        )}

        {edit && (
          <div className="editing-strip" role="status">
            <Icon name="pencil" small />
            <strong>{midTurn ? "Editing a queued message" : "Editing a message that was not sent"}</strong>
            <button type="button" className="run-act tap" title="Leave it as it was  Esc" onClick={() => onEditCancel?.()}>
              Cancel
            </button>
          </div>
        )}

        {quotes.length > 0 && (
          <ul className="quotes" aria-label="Quotes">
            {quotes.map((quote, index) => (
              <li key={index} className="quote-row">
                <Icon name="quote" small />
                <span className="quote-words" title={quote}>
                  {quote}
                </span>
                <button
                  type="button"
                  className="mini"
                  aria-label="Remove quote"
                  title="Remove"
                  onClick={() => {
                    removeQuote(quoteKey, index);
                    focusBox();
                  }}
                >
                  <Icon name="close" small />
                </button>
              </li>
            ))}
          </ul>
        )}

        <div className="entry">
          {listening ? (
            <p ref={live} className="live" aria-live="polite">
              {said.before}
              {settled}
              {unsettled && <span className="volatile">{unsettled}</span>}
              {!text && !heard && (
                <span className="volatile">{dictation.phase === "listening" ? "Listening…" : dictation.phase === "finishing" ? "Writing…" : "Getting the microphone ready…"}</span>
              )}
              <span ref={liveCursor} className="cursor" aria-hidden="true" />
              {said.after && <span>{said.after}</span>}
            </p>
          ) : (
            <>
              <div className="box-wrap">
                <textarea
                  ref={box}
                  rows={1}
                  className={read.command ? "has-cmd" : undefined}
                  aria-label={label}
                  aria-expanded={known.length > 0 ? menuShown : undefined}
                  placeholder={label}
                  value={text}
                  disabled={disabled}
                  onChange={(event) => {
                    const next = event.target.value;
                    // The slash the button put in was taken out again: the words it set aside come back.
                    if (!next && stash.current) setBox(takeStash());
                    else change(next);
                  }}
                  onFocus={(event) => {
                    visited.current = event.currentTarget;
                  }}
                  onKeyDown={onKeyDown}
                  onPaste={onPaste}
                  onScroll={(event) => {
                    if (mirror.current) mirror.current.scrollTop = event.currentTarget.scrollTop;
                  }}
                />
                {/* A command is drawn over the box, on the same lines: tinted, with what to write after it. */}
                {read.command && (
                  <div ref={mirror} className="cmd-mirror" aria-hidden="true">
                    <span className="cmd-word">{text.slice(0, read.word.length)}</span>
                    {text.slice(read.word.length)}
                    {read.command.words?.ghost && !read.rest && (
                      <span className="cmd-ghost">
                        {read.spaced ? "" : " "}
                        {read.command.words.ghost}
                      </span>
                    )}
                  </div>
                )}
              </div>
            </>
          )}
        </div>

        {!listening && !menuShown && underBox && <p className="cmd-note">{underBox}</p>}

        {notice && (
          <div className="composer-notice" role="status">
            <span>{notice.text}</span>
            {notice.action && (
              <button type="button" className="notice-act" onClick={notice.action.run}>
                {notice.action.label}
              </button>
            )}
            <button type="button" className="mini" aria-label="Dismiss" onClick={() => setNotice(null)}>
              <Icon name="close" small />
            </button>
          </div>
        )}

        <div className="controls" ref={row}>
          <button
            ref={plus}
            type="button"
            className="round plain add"
            aria-haspopup="menu"
            aria-expanded={menuOpen}
            aria-label="Add files, a screenshot or a project file"
            title="Add"
            disabled={blocked || listening}
            onClick={() => {
              // One menu at a time over the box.
              if (!menuOpen && menuShown) closeList();
              setMenuOpen(!menuOpen);
            }}
          >
            <Icon name="plus" />
          </button>
          {known.length > 0 && (
            <button
              type="button"
              className="round plain slash"
              aria-label="Commands"
              aria-expanded={menuShown}
              title="Commands  /"
              disabled={blocked || listening}
              onMouseDown={(event) => event.preventDefault()}
              onClick={openList}
            >
              <SlashIcon />
            </button>
          )}
          {/* The model picker shows Ruddy's manager and workers in its Ruddy tab, and their marks on its chip. */}
          <TeamBoxContext.Provider
            value={
              setup && {
                setup,
                draft: teamNow?.team ?? null,
                once: teamNow?.once ?? false,
                message: text,
                onDraft: (team) => setTeamEdit(setup.key, { team, once: teamNow?.once ?? false }),
                onOnce: (once) => setTeamEdit(setup.key, { team: teamNow?.team ?? null, once }),
                onApply: setup.onApply && (async (workers) => {
                  // As a message would take it along, without the message.
                  const { how: out } = outgoingTeam(setup, teamNow?.team ?? null, teamNow?.once ?? false);
                  // Ruddy's turn ended first: what was changed stays in the box, for the next message.
                  if (out.team && !(await setup.onApply?.(out.team, out.teamScope ?? "turn", out.teamNote ?? [], out.teamShown ?? [], workers))) return false;
                  if (teamNow?.once) setKindAt(setup.key, null);
                  setTeamEdit(setup.key, null);
                  return true;
                }),
              }
            }
          >
            {/* They stay in sight while it listens, but the box is not to be changed under the words. */}
            <fieldset className="ctl-set" role="presentation" disabled={listening}>
              {controls}
            </fieldset>
          </TeamBoxContext.Provider>
          {props.meter}
          {recording ? (
            <div className="recorder" role="status" aria-label={`Dictation: ${status}`}>
              <button type="button" className="rec-cancel" aria-label="Cancel and drop what was heard" title="Cancel  Esc" onMouseDown={stay} onClick={cancelDictation}>
                <Icon name="close" small />
              </button>
              {paused || dictation.phase === "listening" ? <span className="rec-dot" aria-hidden="true" /> : <span className="spinner small" aria-hidden="true" />}
              {clocked ? (
                <>
                  <span className="rec-clock" role="timer">{clockOf(listenedFor(dictation, now))}</span>
                  <span className="rec-slot" title={paused ? undefined : status}>
                    {paused ? (
                      <span className="rec-word">Paused</span>
                    ) : percent != null ? (
                      <span className="rec-word">{percent}%</span>
                    ) : (
                      <span className="rec-bars" aria-hidden="true">
                        {levels.map((level, index) => (
                          <span key={index} style={{ height: `${3 + level * 15}px` }} />
                        ))}
                      </span>
                    )}
                  </span>
                </>
              ) : (
                <span className="rec-clock rec-setup" title={status} aria-hidden="true">
                  <span className="rec-label">{dictation.note ? "Loading" : status}</span>
                  {percent == null ? "…" : <span className="rec-percent">{percent}%</span>}
                </span>
              )}
              {isMac && !cloudVoice && (
                <LanguageButton
                  locale={language.locale}
                  label={language.label}
                  disabled={dictation.phase === "finishing"}
                  onPick={switchLanguage}
                />
              )}
              <button
                type="button"
                className="rec-toggle"
                data-face={paused ? "continue" : "pause"}
                aria-label={paused ? "Continue dictating" : "Pause and keep the words"}
                title={`${paused ? "Continue" : "Pause"}  ${keys("⌘⇧Space")}`}
                disabled={paused ? blocked : dictation.phase !== "listening"}
                onMouseDown={stay}
                onKeyDown={once}
                onClick={(event) => {
                  if (toggleTurned(event)) return;
                  if (paused) startDictation();
                  else dictation.pause();
                }}
              >
                <Faces names={["pause", "mic"]} now={paused ? "mic" : "pause"} />
              </button>
            </div>
          ) : (
            face !== "mic" && (
              <button
                type="button"
                className="round plain mic"
                aria-label={faces.mic.label}
                title={faces.mic.title}
                disabled={faces.mic.off}
                onMouseDown={stay}
                onClick={faces.mic.press}
              >
                <Icon name="mic" />
              </button>
            )
          )}
          {onStop && face !== "stop" && !recording && (
            <button
              type="button"
              className={props.stopping ? "round send halt asked tap" : "round send halt tap"}
              aria-label={faces.stop.label}
              title={faces.stop.title}
              onClick={faces.stop.press}
            >
              <Icon name="stop" />
            </button>
          )}
          {edit && midTurn ? (
            <button key="save" type="button" className="save-btn tap" title="Save it to its place in the queue  ↩" disabled={!canSend} onClick={() => sendNow()}>
              Save
            </button>
          ) : midTurn && (!midTurn.now || queueOnly) && !edit && !bare ? (
            <button
              key="queue"
              type="button"
              className="save-btn tap"
              title={queueOnly ? "Sent when this turn ends  ↩" : `Sent when this turn ends  ↩\n${midTurn.agent} takes nothing while a turn runs.`}
              disabled={!canSend}
              onClick={() => sendNow()}
            >
              <Icon name="list" small />
              Queue
            </button>
          ) : (
            // One button for the one thing to do next: dictate, send, stop the agent, or let it go on.
            <button
              key="round"
              type="button"
              className={["round send sr-round tap", face === "stop" && "halt", face === "stop" && props.stopping && "asked"].filter(Boolean).join(" ")}
              data-face={face}
              aria-label={round.label}
              title={round.title}
              disabled={round.off}
              onMouseDown={face === "mic" ? stay : undefined}
              onKeyDown={once}
              onClick={(event) => {
                if (!turned(event)) round.press();
              }}
            >
              <Faces names={["mic", "send", "play", "stop"]} now={round.icon} />
              <span className="sr-tip" aria-hidden="true">
                {faces.resume.label}
                {`  ${keys("↩")}`}
              </span>
            </button>
          )}
          {splitSend && (
            <button
              ref={sendMore}
              type="button"
              className="send-more tap"
              aria-label="Send now or queue"
              aria-haspopup="menu"
              aria-expanded={sendMenu}
              title={`Queue  ${keys("⌘↩")}`}
              disabled={!canSend}
              onClick={() => setSendMenu(!sendMenu)}
            >
              <Icon name="down" small />
            </button>
          )}
        </div>
      </div>
    </>
  );
}
