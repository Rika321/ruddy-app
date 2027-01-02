import { Fragment, useEffect, useMemo, useRef, useState } from "react";
import { RunStrip } from "./RunStrip";
import type { ReactNode, RefObject } from "react";
import { useEdges } from "../lib/scrollEdges";
import { api } from "../lib/api";
import { threadDraft } from "../lib/drafts";
import { AGENT_NAMES, isBusy } from "../lib/format";
import { MediaScopeContext } from "../lib/media";
import { phoneAsks, usePhone } from "../lib/phone";
import type { MediaScope } from "../lib/media";
import { PictureAccessContext, threadShots } from "../lib/pictures";
import { StepOutputContext } from "../lib/outputs";
import { StepDetailContext } from "../lib/details";
import { LogsCleanedContext } from "./StepDetail";
import "../storage.css";
import "../quote.css";
import type { PictureAccess } from "../lib/pictures";
import { BeforeRedraw, FollowContext, useFollow } from "../lib/follow";
import { withRuddy as isWithRuddy } from "../lib/team";
import { haltOf, isAsking, isChange, isResume, isUnread, isWaiting, liveChecklist, openAsks, pausedBy, stoppedMessage, toTurns } from "../lib/turns";
import type { UserItem } from "../lib/turns";
import { readBox, type Command } from "../lib/commands";
import type { Answer, Attachment, How, Project, Thread, ThreadSummary } from "../lib/types";
import { CommandWords } from "./CommandMenu";
import { ChecklistOverBox, PlanOverBox, planWaiting } from "./Checklist";
import { Composer } from "./Composer";
import { ForkLine } from "./ForkMark";
import { PictureViewer } from "./Pictures";
import { TeamContext, TeamStrip } from "./TeamCards";
import type { TeamAccess } from "./TeamCards";
import { askingReply, ReplyAnswers } from "./ReplyAnswers";
import { Icon } from "./Icon";
import { OpenedWith } from "./Said";
import { Checkpoint, StepLine, TurnView, UserMessage } from "./Turn";
import { TurnNav } from "./TurnNav";
import { WaitingTray } from "./WaitingTray";
import { kindAt, kindMatching, readKinds } from "../lib/assemble";
import { musingKindFor } from "../lib/musings";
import { keys } from "../lib/platform";
import { normalizeQuote } from "../lib/quotes";
import { LEAST, navTurns, sameNav } from "../lib/turnNav";
import type { NavTurn } from "../lib/turnNav";

interface Props {
  project: Project;
  /** The thread. For a fork that is being written (`draft`), what it would start with. */
  thread: Thread;
  error: ReactNode;
  /** The model, thinking and mode pickers for the composer. */
  controls: ReactNode;
  /** Given when the next message goes to Ruddy: the team it may ask, for the composer's Team button. */
  teamSetup?: import("../lib/team").TeamSetup | null;
  /** The destination when the chosen model starts a separate thread. */
  elsewhere?: string | null;
  /** The thread this one was forked from, while it is still in Ruddy. For a draft, the thread being forked. */
  parent?: { id: string; title: string } | null;
  /** The threads forked from this one. */
  forks?: ThreadSummary[];
  /** A fork that is not sent yet: the box starts with the message it was cut before. */
  draft?: { text: string; attachments: Attachment[] } | null;
  /** Sends a message here, or (`inFork`) in a fork of this thread. For a draft, it is the fork's first. */
  onReply(text: string, attachments: Attachment[], inFork: boolean, how?: How): Promise<boolean>;
  /** Does something to the thread's loop or goal, from the strip over the composer. */
  onDo?(action: string): void;
  onAnswer(approvalId: string, answer: Answer): void;
  onStop(threadId: string): void;
  /** Lets a thread go on where it was stopped: this one, or one it asked. */
  onResume?(threadId: string, how: "resume" | "resume-all" | "resume-manager"): Promise<void>;
  /** Starts a fork cut before the message with this id. */
  onFork?(messageId: string): void;
  onOpenThread?(threadId: string): void;
  /** What "/" lists in the composer, and the agent it names. */
  commands?: Command[];
  agentName?: string;
  /** The words that start a command for this thread's agent, so a sent one is shown as one. */
  commandWords?: ReadonlySet<string>;
  /** A card to show over the composer: the status or the usage that was asked for. `id` tells one asking from the next. */
  card?: { id: number; node: ReactNode } | null;
  /** How full the thread's context is: the ring beside the mic, with Compact on it near the end. */
  meter?: ReactNode;
  /** `/btw` or `/side`: a question for the thread's side chat, or none to open it. */
  onSide?(question: string): void;
  /** Every thread's summary, by id: a thread Ruddy leads draws the threads it asked from theirs. */
  threads?: Record<string, ThreadSummary>;
  /** A readable name for a model, as an agent reported it. */
  modelLabel?(agent: string, model: string): string | null;
  /** Answers an approval in another thread: one Ruddy asked from here. */
  onAnswerIn?(threadId: string, approvalId: string, answer: Answer): void;
  /** Answers the questions such a thread waits on. False when it could not. */
  onAnswerQuestionsIn?(threadId: string, approvalId: string, answers: string[]): Promise<boolean>;
  /** Sends such a thread a message. False when it could not be sent. */
  onSendIn?(threadId: string, text: string): Promise<boolean>;
}

/** Words picked in the thread, and where their Quote button goes in its scrolling box. */
interface Picked {
  text: string;
  x: number;
  y: number;
  below: boolean;
}

const FIELDS = "input, textarea, select, [contenteditable]";
/** The room the Quote button takes over or under the words, and half its width. */
const CHIP_ROOM = 44;
const CHIP_HALF = 52;

/** The rail of your messages in the lane's left padding (TurnNav.tsx): the button keeps clear of it. */
const RAIL = 24;

/** The words picked in `list`, or null: none, or some that reach outside it or into a field. */
function pickedIn(box: HTMLElement, list: HTMLElement, railed: boolean): Picked | null {
  const selection = window.getSelection();
  if (!selection || selection.isCollapsed || selection.rangeCount === 0) return null;
  const range = selection.getRangeAt(0);
  if (!list.contains(range.startContainer)) return null;
  if (!list.contains(range.endContainer)) {
    // Three clicks on the last line end the pick at the start of what comes after the thread.
    const past = document.createRange();
    past.setStartAfter(list);
    past.setEnd(range.endContainer, range.endOffset);
    if (past.toString().trim()) return null;
  }
  const common = range.commonAncestorContainer;
  if ((common instanceof Element ? common : common.parentElement)?.closest(`button, ${FIELDS}`)) return null;
  // Words picked in a field are not in the page's own range: the field has the keyboard then.
  const active = document.activeElement;
  if (active && list.contains(active) && active.matches(FIELDS)) return null;
  const text = normalizeQuote(selection.toString());
  if (!text) return null;

  const words = range.getBoundingClientRect();
  const frame = box.getBoundingClientRect();
  const top = words.top - frame.top;
  const bottom = Math.min(words.bottom, list.getBoundingClientRect().bottom) - frame.top;
  const x = Math.min(Math.max(words.left + words.width / 2 - frame.left, CHIP_HALF + (railed ? RAIL : 0)), Math.max(CHIP_HALF, box.clientWidth - CHIP_HALF));
  const above = top >= CHIP_ROOM || bottom <= 0;
  const below = !above && bottom + CHIP_ROOM <= box.clientHeight;
  // Words taller than the view leave no room on either side: over them, at the foot of the view.
  const y = above ? top : below ? bottom : box.clientHeight - 8;
  return { text, x, y: y + box.scrollTop, below };
}

/**
 * The Quote button over words picked in the thread. Q does the same, and Esc lets the words go.
 * It is drawn in the thread's scrolling box, so it moves with them.
 */
function QuoteChip({ box, list, railed, onQuote }: { box: RefObject<HTMLDivElement | null>; list: RefObject<HTMLDivElement | null>; railed: boolean; onQuote(text: string): void }) {
  const [picked, setPicked] = useState<Picked | null>(null);

  function letGo() {
    window.getSelection()?.removeAllRanges();
    setPicked(null);
  }

  function quote(words: Picked) {
    letGo();
    onQuote(words.text);
  }

  useEffect(() => {
    let held = false;
    let queued = 0;
    const read = () => {
      queued = 0;
      setPicked(!held && box.current && list.current ? pickedIn(box.current, list.current, railed) : null);
    };
    const soon = () => {
      if (!queued) queued = requestAnimationFrame(read);
    };
    // While the mouse is still picking, the button would be in its way.
    const onDown = (event: PointerEvent) => {
      if (!(event.target instanceof Element && event.target.closest(".quote-chip"))) held = true;
    };
    const onUp = () => {
      held = false;
      soon();
    };
    // The thread grew or a step was folded: the words are somewhere else now.
    const sizes = new ResizeObserver(() => {
      if (!window.getSelection()?.isCollapsed) soon();
    });
    if (list.current) sizes.observe(list.current);
    document.addEventListener("selectionchange", soon);
    window.addEventListener("pointerdown", onDown, true);
    window.addEventListener("pointerup", onUp, true);
    window.addEventListener("pointercancel", onUp, true);
    return () => {
      cancelAnimationFrame(queued);
      sizes.disconnect();
      document.removeEventListener("selectionchange", soon);
      window.removeEventListener("pointerdown", onDown, true);
      window.removeEventListener("pointerup", onUp, true);
      window.removeEventListener("pointercancel", onUp, true);
    };
  }, [box, list, railed]);

  // Heard before the window's other keys: Esc lets the words go and does nothing else.
  useEffect(() => {
    if (!picked) return;
    const onKey = (event: KeyboardEvent) => {
      if (event.defaultPrevented || event.isComposing || event.metaKey || event.ctrlKey || event.altKey) return;
      if (event.target instanceof Element && event.target.closest(`${FIELDS}, dialog, [role="dialog"], [role="menu"]`)) return;
      const q = event.key.toLowerCase() === "q" && !event.shiftKey;
      if (!q && event.key !== "Escape") return;
      event.preventDefault();
      event.stopImmediatePropagation();
      if (q) quote(picked);
      else letGo();
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  });

  if (!picked) return null;
  return (
    <button
      type="button"
      className={picked.below ? "quote-chip below" : "quote-chip"}
      style={{ left: picked.x, top: picked.y }}
      title={`Quote  ${keys("Q")}`}
      onMouseDown={(event) => event.preventDefault()}
      onClick={() => quote(picked)}
    >
      <Icon name="quote" small />
      Quote
    </button>
  );
}

/**
 * The agent no longer has this thread's session: Ruddy has the chat, and it goes on in a new one,
 * with a summary or without. Over the box while that is only known, and at the thread's end once
 * the agent would not go on with it (`refused`, with what it said).
 */
function SessionCard({ agent, refused, resetting, trouble, onReset }: { agent: string; refused: string | null; resetting: "fresh" | "summary" | null; trouble: string | null; onReset(withSummary: boolean): void }) {
  const name = AGENT_NAMES[agent] ?? agent;
  // Claude Code clears its old sessions, and says nothing of it.
  const cleared = refused === null && agent === "claude";
  return (
    <div className="sto-expired" role="status">
      <span className="sto-tile" aria-hidden="true">
        <Icon name={resetting === "summary" ? "wand" : "clock"} />
      </span>
      {resetting === "summary" ? (
        <div className="sto-words">
          <b>
            Writing a summary{" "}
            <span className="set-dots" aria-hidden="true">
              <i />
              <i />
              <i />
            </span>
          </b>
          <span>From Ruddy’s copy of the chat</span>
        </div>
      ) : (
        <div className="sto-words">
          <b>{refused !== null ? `${name} could not resume this session` : `${name} no longer has this session`}</b>
          <span
            title={
              cleared
                ? "Claude Code removes sessions older than 30 days (cleanupPeriodDays in its settings). Ruddy keeps its own copy of the chat."
                : `${refused ? `${refused}\n` : ""}Ruddy keeps its own copy of the chat.`
            }
          >
            {trouble ?? (cleared ? "It clears sessions after 30 days" : "Ruddy still has the chat")}
          </span>
        </div>
      )}
      {resetting !== "summary" && (
        <div className="sto-acts">
          <button type="button" className="set-btn quiet" disabled={resetting !== null} onClick={() => onReset(false)}>
            Start fresh
          </button>
          <button type="button" className="set-btn primary" disabled={resetting !== null} onClick={() => onReset(true)}>
            Continue with a summary
          </button>
        </div>
      )}
    </div>
  );
}

const NO_THREADS: Record<string, ThreadSummary> = {};

const NO_WORDS: ReadonlySet<string> = new Set();

/**
 * One thread. Its title, agent and state sit in the top bar; Stop is there and in the composer while it runs.
 * A message sent now while it runs goes to the running agent, and shows at the bottom until it is read.
 * One that is queued waits over the composer for the turn to end, with those that were never sent.
 * A fork begins with what it took from its thread, above a line; a fork being written ends on that line.
 */
export function ThreadView(props: Props) {
  const { project, thread, error, controls } = props;
  const draft = props.draft ?? null;
  const busy = !draft && isBusy(thread);
  const end = useRef<HTMLDivElement>(null);
  const scroller = useRef<HTMLDivElement>(null);
  // The thread follows its end as replies stream in, so only the top edge fades.
  const scrollerEdges = useEdges(scroller, { foot: false });
  const list = useRef<HTMLDivElement>(null);
  /** The box's own way in for words picked here to be quoted. */
  const toBox = useRef<((text: string) => void) | null>(null);
  const turns = toTurns(thread);
  // The newest message sent here: one sent now moves near the top, with room for the reply under it.
  const sent = useMemo(() => {
    for (let at = thread.items.length - 1; at >= 0; at--) {
      const item = thread.items[at];
      if (item.kind === "user" && !isWaiting(item) && !isChange(item) && !isResume(item) && item.by !== "loop" && item.by !== "team") return item.id;
    }
    return null;
  }, [thread.items]);
  const { away, jump, follow, going } = useFollow(scroller, list, end, { threadId: draft ? `${thread.id}:fork` : thread.id, busy, sent });
  // What the thread said before it was opened is shown whole; what the agent says after that comes a step at a time.
  // eslint-disable-next-line react-hooks/exhaustive-deps
  const openedWith = useMemo(() => ({ ids: new Set(thread.items.map((item) => item.id)) }), [thread.id, draft]);
  // With the phone on for this thread's agent, an approval is asked on the phone as well.
  const alsoOnPhone = phoneAsks(usePhone(), thread.agent);
  // Your messages, for the rail beside the thread: the same list until one of them changes, so a reply
  // that streams in does not draw it again.
  const listed = useRef<NavTurn[]>([]);
  const said = navTurns(turns.filter(({ user }) => !user || !isResume(user)));
  if (!sameNav(listed.current, said)) listed.current = said;
  const nav = listed.current;
  /** Where its list goes when it is pinned. */
  const [dock, setDock] = useState<HTMLElement | null>(null);
  // What was sent now and the agent has not read yet shows at the end of the thread.
  const unread = thread.items.filter(isUnread);
  // A finished thread whose last reply asks something gets buttons that answer it.
  const closing = !draft && thread.status === "idle" && unread.length === 0 ? askingReply(turns[turns.length - 1]) : null;
  // Questions Codex asked in passing have a card of their own to answer on.
  const asking = closing && !isAsking(closing) ? closing : null;
  const asks = useMemo(() => (draft ? undefined : openAsks(thread.items)), [draft, thread.items]);
  // What is queued for the end of the turn, or was never sent, waits over the composer.
  const waiting = draft ? [] : thread.items.filter(isWaiting);
  // Antigravity's and Grok Build's plan waits for its answer over the box, once the turn is over, and the
  // checklist of the turn under way stays in sight there.
  const overBox = thread.agent === "agy" || thread.agent === "grok";
  const plan = !draft && overBox && thread.status === "waiting" ? planWaiting(thread.items) : null;
  const checklist = busy && !plan ? liveChecklist(turns) : undefined;
  /** DeepSeek Harness reads nothing while an ordinary turn runs: there a message can only be left to wait. */
  const takesNow = thread.agent !== "dsh";
  /** A waiting command the agent takes only between turns, while it works: it can only be queued. */
  const afterTurn = (item: UserItem) => busy && Boolean(readBox(item.text.trim(), props.commands ?? []).command?.queued);
  /**
   * Compact, queued for Claude Code while it works on a turn: it can be run now. Claude Code then
   * ends the turn for it, and a command it was on is left running in the background.
   */
  const cutFor = (item: UserItem) =>
    !draft && thread.status === "working" && !thread.compacting && thread.agent === "claude" && item.followUp === "held" && readBox(item.text.trim(), props.commands ?? []).command?.id === "compact"
      ? { label: "Compact now", title: "Ends this turn to compact. A command that is running is left running." }
      : null;
  /** The waiting message that is in the box to be changed. */
  const [editing, setEditing] = useState<{ threadId: string; id: string; text: string; attachments: Attachment[] } | null>(null);
  /** The row a button is at work on, and what went wrong with the last one. */
  const [pending, setPending] = useState<string | null>(null);
  const [trouble, setTrouble] = useState<string | null>(null);
  const editingNow = useRef(editing);
  editingNow.current = editing;
  useEffect(() => {
    setEditing(null);
    setPending(null);
    setTrouble(null);
    // Left behind with the thread, a message that was being changed waits again as it was.
    return () => {
      const left = editingNow.current;
      if (left) api.threadDo(left.threadId, `waiting-free:${left.id}`).catch(() => {});
    };
  }, [thread.id]);
  // Once it no longer waits it is no longer being changed: it was saved, or it is gone.
  const editingId = editing?.id ?? null;
  const editingWaits = editingId !== null && waiting.some((item) => item.id === editingId);
  useEffect(() => {
    if (editingId !== null && !editingWaits) setEditing(null);
  }, [editingId, editingWaits]);

  /** What a waiting message carried, read back whole: its row keeps only the names. */
  function filesOf(item: UserItem): Promise<Attachment[]> {
    return item.attachments?.length ? api.messageAttachments(item.id) : Promise.resolve([]);
  }

  /** One thing a row does to its message. A row cannot be asked twice while it is at it. */
  async function onRow(item: UserItem, act: () => Promise<unknown>) {
    setPending(item.id);
    setTrouble(null);
    try {
      await act();
    } catch (err) {
      setTrouble(String(err));
    }
    setPending(null);
  }

  /** Sends a waiting message after all: now if the agent is at work, or else as the next turn. */
  function sendWaiting(item: UserItem) {
    const queue = afterTurn(item) ? { queue: true } : {};
    void onRow(item, async () => props.onReply(item.text, await filesOf(item), false, { replaces: item.id, lead: item.lead, ...queue }));
  }

  /** Has the agent end the turn it is on to run a queued command now. */
  function cutWaiting(item: UserItem) {
    void onRow(item, async () => props.onReply(item.text, await filesOf(item), false, { replaces: item.id, lead: item.lead, cut: true }));
  }

  /** Puts a waiting message in the box. Held back meanwhile, it is not sent if the turn ends first. */
  function editWaiting(item: UserItem) {
    void onRow(item, async () => {
      const attachments = await filesOf(item);
      // One at a time: the one that was in the box waits again as it was.
      if (editing) await api.threadDo(editing.threadId, `waiting-free:${editing.id}`);
      await api.threadDo(thread.id, `waiting-hold:${item.id}`);
      setEditing({ threadId: thread.id, id: item.id, text: item.text, attachments });
    });
  }

  function cancelEdit() {
    if (!editing) return;
    api.threadDo(editing.threadId, `waiting-free:${editing.id}`).catch(() => {});
    setEditing(null);
  }

  function removeWaiting(item: UserItem) {
    void onRow(item, () => api.threadDo(thread.id, `waiting-drop:${item.id}`));
  }
  // The agent may no longer have this thread's session (Claude Code clears old ones): a note over
  // the box offers a fresh one, and a message sent meanwhile starts one from a summary.
  const [expired, setExpired] = useState(false);
  const [resetting, setResetting] = useState<"fresh" | "summary" | null>(null);
  const [resetTrouble, setResetTrouble] = useState<string | null>(null);
  useEffect(() => {
    setExpired(false);
    setResetting(null);
    setResetTrouble(null);
    if (draft) return;
    let live = true;
    api.threadSessionExpired(thread.id).then(
      (gone) => live && setExpired(gone),
      () => {},
    );
    return () => {
      live = false;
    };
  }, [thread.id, draft]);

  // The thread on screen now: an answer that comes after a switch is not the new thread's.
  const shownId = useRef(thread.id);
  shownId.current = thread.id;

  /** Resolves to whether the thread has let its session go. */
  async function resetSession(withSummary: boolean): Promise<boolean> {
    const at = thread.id;
    let done = false;
    setResetting(withSummary ? "summary" : "fresh");
    setResetTrouble(null);
    try {
      await api.threadResetSession(at, withSummary);
      done = true;
      if (shownId.current === at) setExpired(false);
    } catch (err) {
      if (shownId.current === at) setResetTrouble(String(err));
    }
    if (shownId.current === at) setResetting(null);
    return done;
  }

  /** A message sent while the note shows goes on in a new session, from a summary. */
  async function send(text: string, attachments: Attachment[], inFork: boolean, how?: How): Promise<boolean> {
    const fresh = (expired || Boolean(thread.sessionLost)) && !inFork && !draft;
    const sentOk = await props.onReply(text, attachments, inFork, fresh ? { ...how, freshSession: true } : how);
    if (sentOk && fresh) setExpired(false);
    return sentOk;
  }

  // Where a stop left the thread: its last turn ends on the way on from there, and the box's round
  // button is that while nothing is written. One whose session its agent will not go on with goes
  // on in a new one instead, and says so in the same place.
  const halt = draft ? null : haltOf(thread);
  const lost = !draft && !busy && (Boolean(thread.sessionLost) || (expired && halt !== null));
  const pausedHere = useMemo(() => (props.threads ? pausedBy(props.threads, thread.id).map((one) => one.asked?.name ?? one.title) : []), [props.threads, thread.id]);
  const onResume = props.onResume;
  const canResume = halt !== null && !lost && !props.elsewhere && onResume !== undefined;

  /** What the lost session's card does. With a summary, the agent goes on with it at once. */
  async function goOnWithout(withSummary: boolean) {
    const at = thread.id;
    if (!(await resetSession(withSummary))) return;
    if (withSummary) await onResume?.(at, "resume");
    // Fresh, it waits for your words.
    else if (shownId.current === at) window.dispatchEvent(new Event("ruddy:focus-box"));
  }

  // The pictures the steps returned, oldest first, and the one that is opened over the window.
  const shots = useMemo(() => threadShots(thread), [thread]);
  const [viewing, setViewing] = useState<string | null>(null);
  const at = viewing === null ? -1 : shots.findIndex((shot) => shot.key === viewing);
  const pictures = useMemo<PictureAccess>(
    () => ({ url: (picture) => api.pictureUrl(thread.id, picture), open: (shot) => setViewing(shot.key) }),
    [thread.id],
  );
  const readOutput = useMemo(() => (stepId: string) => api.stepOutput(thread.id, stepId), [thread.id]);
  // Steps open to what they did: Claude Code's from its own record, other agents' as kept (details.rs).
  const readDetail = useMemo(() => (stepId: string) => api.stepDetail(thread.id, stepId), [thread.id]);

  // The files a reply names are looked for again with each turn and when one ends: the agent may have made them since.
  const media = useMemo<MediaScope>(
    () => ({ projectId: project.id, root: project.path, stamp: `${turns.length}:${busy}` }),
    [project.id, project.path, turns.length, busy],
  );

  // The first message a fork sent itself: the line goes above it.
  const carried = thread.carried ?? 0;
  const firstOwn = !draft && carried > 0 ? thread.items[carried]?.id : undefined;
  const firstMessage = thread.items.find((item) => item.kind === "user")?.id;
  const forkable = !draft;
  const forksAt = useMemo(() => {
    const by: Record<string, ThreadSummary[]> = {};
    for (const fork of props.forks ?? []) {
      if (fork.forkedAt) by[fork.forkedAt] = [...(by[fork.forkedAt] ?? []), fork];
    }
    return by;
  }, [props.forks]);

  useEffect(() => setViewing(null), [thread.id]);

  // What the cards of the agents Ruddy asked here read and do: each agent's thread as it is now.
  const { threads: summaries = NO_THREADS, modelLabel, onAnswerIn, onAnswerQuestionsIn, onSendIn, onOpenThread, onStop } = props;
  const team = useMemo<TeamAccess>(() => {
    const named: TeamAccess["named"] = {};
    for (const item of thread.items) if (item.kind === "asked") named[item.thread] = { name: item.name, agent: item.agent };
    return {
      owner: draft ? null : thread.id,
      threads: summaries,
      named,
      modelLabel: (agent, model) => modelLabel?.(agent, model) ?? null,
      open: (id) => onOpenThread?.(id),
      stop: onStop,
      resume: (id, how) => void onResume?.(id, how ?? "resume"),
      answer: (id, approvalId, answer) => onAnswerIn?.(id, approvalId, answer),
      answerQuestions: async (id, approvalId, answers) => (await onAnswerQuestionsIn?.(id, approvalId, answers)) ?? false,
      sendTo: async (id, text) => (await onSendIn?.(id, text)) ?? false,
    };
  }, [draft, thread.id, thread.items, summaries, modelLabel, onAnswerIn, onAnswerQuestionsIn, onSendIn, onOpenThread, onStop, onResume]);
  /** Ruddy leads this thread: it may have asked other agents, which the tray over the box counts. */
  const led = !draft && Boolean(thread.team || summaries[thread.id]?.ruddy);
  // The live line's phrases follow the thread's kind of work: the one picked for it, or for the
  // thread that asked for it, else the one its team is, else what its workers are asked for.
  // The usual team counts only where Ruddy leads: a thread of one agent keeps the old crafts.
  const { teamSetup } = props;
  const musingKind = useMemo(() => {
    let name = kindAt(thread.id) ?? (thread.asked?.by ? kindAt(thread.asked.by) : null);
    const activeTeam = thread.team?.now ?? thread.team?.own ?? (led ? teamSetup?.usual : null) ?? null;
    if (!name && activeTeam && teamSetup?.agents) {
      name = kindMatching(activeTeam, teamSetup.agents.map((a) => a.id), teamSetup.offered, readKinds());
    }
    return musingKindFor(name, activeTeam);
    // Read again as the thread runs: a kind picked, or a team changed, shows on its next turn's line.
  }, [thread.id, thread.asked?.by, thread.team, led, teamSetup?.usual, teamSetup?.agents, teamSetup?.offered, thread.status]);
  // Of a thread Ruddy asked for: the request or the question that is with Ruddy now, as its card says too.
  const own = summaries[thread.id];
  const withRuddy = own && isWithRuddy(own) ? (own.wants?.id ?? null) : null;
  const asyncWithRuddy = Boolean(own && own.wants?.asyncAsk && isWithRuddy(own));

  // A fork from before the stop is cut before the message whose turn was stopped, where one can be.
  const cutOff = halt && forkable && props.onFork && thread.sessionId ? stoppedMessage(turns) : null;
  const beforeStop = cutOff?.after && cutOff.id !== firstMessage ? cutOff.id : null;
  // What the agent said as it would not go on: the card stands where that was.
  const last = thread.items[thread.items.length - 1];
  const refusal = thread.status === "failed" && last?.kind === "notice" ? last.text : null;
  const sessionCard = (
    <SessionCard agent={thread.agent} refused={thread.sessionLost ? (refusal ?? "") : null} resetting={resetting} trouble={resetTrouble} onReset={(withSummary) => void (lost ? goOnWithout(withSummary) : resetSession(withSummary))} />
  );
  const ending = lost ? (
    sessionCard
  ) : halt && onResume ? (
    <Checkpoint
      halt={halt}
      paused={led ? pausedHere : null}
      onFork={beforeStop ? () => props.onFork?.(beforeStop) : undefined}
      onResume={(how) => onResume(thread.id, how)}
    />
  ) : undefined;

  return (
    <PictureAccessContext.Provider value={pictures}>
     <StepOutputContext.Provider value={readOutput}>
     <StepDetailContext.Provider value={readDetail}>
     <LogsCleanedContext.Provider value={!draft && Boolean(thread.logsCleaned)}>
     <MediaScopeContext.Provider value={media}>
      <CommandWords.Provider value={props.commandWords ?? NO_WORDS}>
      <TeamContext.Provider value={team}>
      <FollowContext.Provider value={follow}>
      <OpenedWith.Provider value={openedWith}>
      <main className="col main conversation">
        <BeforeRedraw follow={follow} />
        <aside className="tn-dock" ref={setDock} aria-label="Your messages" />
        <div className="tn-main">
        <div className="tn-area">
        <div className="scroll" ref={scrollerEdges} data-follow="">
          <div className="items" ref={list} aria-live="polite">
            {turns.map((turn, index) => {
              const asked = turn.user;
              // A fork is cut where the agent's own record can be: before a message that is not the first.
              const from = forkable && asked?.after && asked.id !== firstMessage ? asked.id : null;
              return (
                <Fragment key={turn.key}>
                  {asked && asked.id === firstOwn && <ForkLine parent={props.parent ?? null} onOpen={props.onOpenThread} />}
                  <TurnView
                    turn={turn}
                    project={project}
                    // The turn the agent is on may go on past a message it read: the newest part is where it works.
                    working={!draft && turn.live && index === turns.length - 1 && (thread.status === "working" || Boolean(thread.stopping))}
                    stopping={!draft && Boolean(thread.stopping)}
                    ending={index === turns.length - 1 ? ending : undefined}
                    failed={!draft && thread.status === "failed" && index === turns.length - 1}
                    compacting={draft ? null : thread.compacting}
                    musingKind={musingKind}
                    musingThread={thread.id}
                    onAnswer={props.onAnswer}
                    onAnswerQuestions={draft ? undefined : (approvalId, answers) => api.answerQuestions(thread.id, approvalId, answers)}
                    openAsks={asks}
                    // With another agent picked, a message would start a thread of its own.
                    onAnswerAsk={draft || props.elsewhere ? undefined : (text) => send(text, [], false)}
                    answeredByRuddy={thread.asked?.ruddy}
                    withRuddy={withRuddy}
                    asyncWithRuddy={asyncWithRuddy}
                    forks={asked && !draft ? forksAt[asked.id] : undefined}
                    onFork={from && props.onFork ? () => props.onFork?.(from) : undefined}
                    onOpenFork={props.onOpenThread}
                    onStopBackground={draft ? undefined : (task) => api.threadDo(thread.id, `background-stop:${task}`)}
                    alsoOnPhone={alsoOnPhone}
                    planOverBox={overBox}
                    checklistOverBox={Boolean(checklist) && turn.live}
                    answers={
                      asking && index === turns.length - 1 ? (
                        <ReplyAnswers threadId={thread.id} itemId={asking.id} onSend={(text) => props.onReply(text, [], false)} />
                      ) : undefined
                    }
                  />
                </Fragment>
              );
            })}
            {unread.map((item) => (
              <section key={item.id} className="turn">
                <UserMessage item={item} />
              </section>
            ))}
            {draft && <ForkLine parent={props.parent ?? null} draft onOpen={props.onOpenThread} />}
            <div ref={end} />
          </div>
          <QuoteChip key={draft ? "fork" : thread.id} box={scroller} list={list} railed={nav.length >= LEAST} onQuote={(text) => toBox.current?.(text)} />
        </div>
        <TurnNav key={draft ? "fork" : thread.id} turns={nav} box={scroller} list={list} going={going} onLatest={jump} dock={dock} />
        </div>

        <div className="foot">
          {/* Scrolled back while the agent works, a button brings the newest words back. */}
          <button
            type="button"
            className={away ? "latest on" : "latest"}
            tabIndex={away ? 0 : -1}
            aria-hidden={!away}
            title="Back to the newest"
            onClick={jump}
          >
            <Icon name="down" small />
            Latest
            {busy && <span className="latest-dot" aria-hidden="true" />}
          </button>
          {error}
          {props.card?.node}
          {!draft && props.onDo && <RunStrip thread={thread} onDo={props.onDo} />}
          {led && <TeamStrip threadId={thread.id} />}
          {waiting.length > 0 && (
            <WaitingTray
              items={waiting}
              busy={busy}
              takesNow={takesNow}
              afterTurn={afterTurn}
              cut={cutFor}
              onCut={cutWaiting}
              editing={editingId}
              pending={pending}
              problem={trouble}
              onSend={sendWaiting}
              onEdit={editWaiting}
              onRemove={removeWaiting}
            />
          )}
          {plan && <PlanOverBox item={plan} onAnswer={props.onAnswer} />}
          {checklist && <ChecklistOverBox steps={checklist.steps} />}
          {expired && !lost && !draft && sessionCard}
          <Composer
            // Each thread has its own box, with what was typed in it and not sent.
            key={draft ? "fork" : thread.id}
            draftKey={draft ? undefined : threadDraft(thread.id)}
            label={
              props.elsewhere
                ? `Start a new thread on ${props.elsewhere}`
                : draft
                  ? "Send to start the fork"
                  : thread.status === "waiting"
                    ? "Answer above, or add a follow-up"
                    : thread.status === "working"
                      ? "Add a follow-up for the agent"
                      : canResume
                        ? "Resume, or say what to change"
                        : led || props.teamSetup?.leads
                          ? "Reply to Ruddy"
                          : thread.asked
                            ? `Reply to ${thread.asked.name}`
                            : "Reply in this thread"
            }
            initialText={draft?.text}
            initialAttachments={draft?.attachments}
            canFork={forkable && !props.elsewhere}
            controls={controls}
            teamSetup={props.teamSetup}
            projectPath={project.path}
            onSend={send}
            onStop={busy ? () => props.onStop(thread.id) : undefined}
            stopping={Boolean(thread.stopping)}
            resume={canResume ? { all: led && pausedHere.length > 0, run: () => onResume(thread.id, led && pausedHere.length > 0 ? "resume-all" : "resume") } : null}
            midTurn={busy && !props.elsewhere ? { now: takesNow, agent: AGENT_NAMES[thread.agent] ?? thread.agent } : undefined}
            edit={editing}
            onEditEnd={() => setEditing(null)}
            onEditCancel={cancelEdit}
            quoteRef={toBox}
            commands={props.commands}
            agentName={props.agentName}
            onSide={draft ? undefined : props.onSide}
            onDo={props.onDo}
            meter={draft ? undefined : props.meter}
          />
        </div>
        </div>
      </main>
      </OpenedWith.Provider>
      </FollowContext.Provider>
      </TeamContext.Provider>
      </CommandWords.Provider>
     </MediaScopeContext.Provider>
     </LogsCleanedContext.Provider>
     </StepDetailContext.Provider>
     </StepOutputContext.Provider>
      {at >= 0 && (
        <PictureViewer
          shots={shots}
          at={at}
          head={<StepLine tool={shots[at].tool} />}
          onStep={(by) => setViewing(shots[(at + by + shots.length) % shots.length].key)}
          onClose={() => setViewing(null)}
        />
      )}
    </PictureAccessContext.Provider>
  );
}
