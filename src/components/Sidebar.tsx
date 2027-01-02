import { Fragment, useCallback, useEffect, useRef, useState } from "react";
import type { KeyboardEvent as ReactKeyboardEvent, MouseEvent as ReactMouseEvent, ReactNode } from "react";
import { footLine } from "../lib/agents";
import { useBrowserStatus } from "../lib/browser";
import { draftWords, newDraft, threadDraft, useDrafts } from "../lib/drafts";
import type { Draft } from "../lib/drafts";
import { AGENT_NAMES, hash, projectLabel } from "../lib/format";
import { SIDEBAR } from "../lib/panels";
import { usePhone } from "../lib/phone";
import { needsYou as waitsOnYou } from "../lib/team";
import { pausedBy, stoppedAt } from "../lib/turns";
import type { Theme } from "../lib/theme";
import type { AgentStatus, Project, ThreadSummary } from "../lib/types";
import { AgentLogo } from "./AgentLogo";
import { BrowsersLine } from "./Browsers";
import { Icon } from "./Icon";
import { Logo } from "./Logo";
import { PickerFloat } from "./PickerFloat";
import { ResizeHandle } from "./ResizeHandle";
import { RowMenu, rowMenuLines } from "./RowMenu";
import { SettingsNav } from "./SettingsNav";
import type { SettingsPage } from "../lib/settingsPages";
import type { Line, RowAction } from "./RowMenu";
import type { Showing } from "./ResizeHandle";
import { UsageLine } from "./UsageLine";
import type { Usage } from "./UsageLine";
import "../sections.css";
import "../drafts.css";
import "../phone.css";
import "../stopresume.css";
import { CliUpdateDot, UpdatePill } from "./Updates";
import { useEdges } from "../lib/scrollEdges";
import { keys, addsToPick } from "../lib/platform";
import { prefs } from "../lib/prefs";

interface Props {
  projects: Project[];
  /** Every thread in every project. */
  threads: ThreadSummary[];
  /** The open project. */
  activeId: string | null;
  /** The open thread, or null on the project's home. */
  threadId: string | null;
  agents: AgentStatus[] | null;
  /** Agents switched off in Settings. */
  off?: string[];
  theme: Theme;
  /** Settings is what the card shows. Its pages then take the projects' place here. */
  settingsOpen?: boolean;
  /** The page of Settings on show, and the way to another. */
  settingsPage?: SettingsPage;
  onSettingsPage?(page: SettingsPage): void;
  /** Back to the threads, from Settings. */
  onCloseSettings?(): void;
  /** A fork of this thread is being written: it shows under its thread until it is sent. */
  forkDraft?: { parentId: string } | null;
  /** Opens a project's home. */
  onSelect(projectId: string): void;
  onOpen(projectId: string, threadId: string): void;
  /** New thread: the open project's home, with the box ready. */
  onNew(): void;
  onAdd(): void;
  onToggleTheme(): void;
  onSettings?(): void;
  /** Opens Settings at the phone. */
  onPhone?(): void;
  /** What the menu on a thread, or on several picked threads, does. Rename is done here, in place. */
  onRowAction(action: RowAction, threadIds: string[]): void;
  onRename(threadId: string, title: string): void;
  /** Discards a project's new-thread draft, by its key (`new:<project id>`), from the × on its row. */
  onDiscardDraft(key: string): void;
  /** A drag of the sidebar's edge can take it out of sight, and close it. */
  showing: Showing;
  /** How much of each plan is used, for the line over the foot, and whether its popover is open. */
  usage?: Usage;
  usageOpen?: boolean;
  onUsage?(): void;
  /** Threads whose side chat is answering, or has an answer that was not seen yet. */
  sideMarks?: Record<string, SideMark>;
  /** Windows: the sidebar's own button ends its top row. On macOS App.tsx keeps it beside the window buttons. */
  toggleButton?: ReactNode;
}

export type SideMark = "answering" | "new";

/** How many of a project's threads show before the row that holds the rest. */
const SHOWN = 5;

/** The projects folded away, remembered between runs, as Claude Code remembers its folded groups. */
const FOLDED = "ruddy:folded-projects";
/** The threads whose forks are folded away. */
const FOLDED_FORKS = "ruddy:folded-forks";

function rememberedFolds(key: string): string[] {
  try {
    const saved: unknown = JSON.parse(prefs.getItem(key) ?? "[]");
    return Array.isArray(saved) ? saved.filter((id): id is string => typeof id === "string") : [];
  } catch {
    return [];
  }
}

function rememberFolds(key: string, ids: string[]) {
  try {
    prefs.setItem(key, JSON.stringify(ids));
  } catch {
    // Remembering is a nicety; the folds still work for this run.
  }
}

const MIN = 60_000;
const HOUR = 60 * MIN;
const DAY = 24 * HOUR;

/** A short "how long ago" for a thread's row: now, 5 min, 3 h, 2 days, 3 weeks. */
function short(at: number, now = Date.now()): string {
  const gap = Math.max(0, now - at);
  if (gap < MIN) return "now";
  if (gap < HOUR) return `${Math.floor(gap / MIN)} min`;
  if (gap < DAY) return `${Math.floor(gap / HOUR)} h`;
  if (gap < 14 * DAY) {
    const days = Math.floor(gap / DAY);
    return days === 1 ? "1 day" : `${days} days`;
  }
  return `${Math.floor(gap / (7 * DAY))} weeks`;
}

/** How long a worker has been at it, or took, in the row's words: 45 s, 6 min, 2 h. */
function span(ms: number): string {
  const seconds = Math.max(0, Math.floor(ms / 1000));
  if (seconds < 60) return `${seconds} s`;
  if (seconds < 3600) return `${Math.floor(seconds / 60)} min`;
  return `${Math.floor(seconds / 3600)} h`;
}

/** How many soft colours a project's folder picks from (.side-folder.c0 to .c4 in sections.css). */
const TINTS = 5;

/** Whether a thread waits on you. One being stopped waits on nobody any more. */
const needsYou = (thread: ThreadSummary) => waitsOnYou(thread) && !thread.stopping;

/** How a thread stands, by shape as well as colour (.dot in styles.css). */
function dotClass(thread: ThreadSummary): string {
  if (needsYou(thread)) return "dot bad live";
  // One whose request is with Ruddy is still under way, as far as you are concerned.
  if (thread.status === "working" || thread.status === "waiting") return "dot good live";
  if (thread.status === "failed") return "dot bad failed";
  return stoppedAt(thread) ? "dot halted" : "dot off";
}

/** A thread with what hangs under it: the threads Ruddy asked for from it, and the forks cut from it. */
interface Row {
  thread: ThreadSummary;
  /** When the thread was created or the user last sent a message to its group. */
  recentAt: number;
  /** Its own workers, in the order they were asked. */
  asked: ThreadSummary[];
  forks: ThreadSummary[];
  /** Each fork's own workers, by the fork's id: they hang under the fork, not under this thread. */
  owned: Map<string, ThreadSummary[]>;
}

/** The thread a thread hangs under: the one that asked for it, or the one it was forked from. */
function parentOf(thread: ThreadSummary, byId: Map<string, ThreadSummary>): ThreadSummary | undefined {
  const asker = thread.asked ? byId.get(thread.asked.by) : undefined;
  return asker ?? (thread.parentId ? byId.get(thread.parentId) : undefined);
}

/** The thread at the top of the family a thread is in. */
function rootOf(thread: ThreadSummary, byId: Map<string, ThreadSummary>): ThreadSummary {
  let at = thread;
  for (let hops = 0; hops < 50; hops++) {
    const parent = parentOf(at, byId);
    if (!parent) break;
    at = parent;
  }
  return at;
}

/** Everything under a row's thread, as the column lists it, its forks' workers included. */
const under = (row: Row) => [...row.asked, ...row.forks, ...[...row.owned.values()].flat()];
/** A fork as a row of its own: what hangs under it is its workers. */
const forkRow = (row: Row, fork: ThreadSummary): Row => ({ thread: fork, recentAt: 0, asked: row.owned.get(fork.id) ?? [], forks: [], owned: new Map() });
const holds = (row: Row, id: string | null) => row.thread.id === id || under(row).some((thread) => thread.id === id);
const promptTime = (thread: ThreadSummary) => thread.lastPromptAt ?? thread.createdAt;

/**
 * A project's threads, most recently prompted first, with the workers and forks
 * of each thread below it. Only messages from the user move a group. A fork
 * of a fork sits under the same thread, and a fork's own workers under the fork,
 * so the list is never more than three deep.
 * A thread Ruddy asked for is listed on its own only when the thread that asked is gone.
 */
function rowsOf(own: ThreadSummary[]): Row[] {
  const byId = new Map(own.map((thread) => [thread.id, thread]));
  const rows = new Map<string, Row>();
  for (const thread of own) {
    const root = rootOf(thread, byId);
    const row: Row = rows.get(root.id) ?? { thread: root, recentAt: promptTime(root), asked: [], forks: [], owned: new Map() };
    if (thread.id !== root.id) {
      if (thread.asked) {
        // A worker hangs under the thread that leads it: the root, or a fork (a worker's worker goes with its lead).
        let lead = parentOf(thread, byId);
        for (let hops = 0; lead && lead.id !== root.id && lead.asked && hops < 50; hops++) lead = parentOf(lead, byId);
        if (lead && lead.id !== root.id) row.owned.set(lead.id, [...(row.owned.get(lead.id) ?? []), thread]);
        else row.asked.push(thread);
      } else row.forks.push(thread);
      row.recentAt = Math.max(row.recentAt, thread.lastPromptAt ?? 0);
    }
    rows.set(root.id, row);
  }
  for (const row of rows.values()) {
    row.asked.sort((a, b) => a.createdAt - b.createdAt);
    row.forks.sort((a, b) => promptTime(b) - promptTime(a) || b.createdAt - a.createdAt);
    for (const workers of row.owned.values()) workers.sort((a, b) => a.createdAt - b.createdAt);
  }
  return [...rows.values()].sort((a, b) => b.recentAt - a.recentAt || b.thread.createdAt - a.thread.createdAt);
}

/** What a thread goes by in the column: the name Ruddy gave one it asked for, or its title. */
const nameOf = (thread: ThreadSummary) => thread.asked?.name ?? thread.title;

/** "the 3 agents", "the fork", "the 2 agents and 1 fork": what hangs under a thread, for its arrow. */
function underWords(asked: number, forks: number): string {
  const agents = `${asked === 1 ? "agent" : "agents"}`;
  const cuts = `${forks === 1 ? "fork" : "forks"}`;
  if (asked && forks) return `the ${asked} ${agents} and ${forks} ${cuts}`;
  if (asked) return asked === 1 ? "the agent" : `the ${asked} agents`;
  return forks === 1 ? "the fork" : `the ${forks} forks`;
}

/** Whether a thread's agent is at work, a request of its own or a restart on new options included. */
const atWork = (thread: ThreadSummary) =>
  thread.status === "working" || thread.status === "waiting" || (thread.status === "idle" && Boolean(thread.asked?.restarting));

/** The time now, read again every so often while something counts from it. */
function useNow(counting: boolean, every: number): number {
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    if (!counting) return;
    setNow(Date.now());
    const tick = window.setInterval(() => setNow(Date.now()), every);
    return () => window.clearInterval(tick);
  }, [counting, every]);
  return now;
}

/** Two people: the agents a thread asked. */
function TeamIcon() {
  return (
    <svg className="i small" viewBox="0 0 24 24" aria-hidden="true">
      <circle cx="9" cy="8" r="3.2" />
      <path d="M3 19c.6-3.2 3-5 6-5s5.4 1.800 6 5" />
      <path d="M16 5.200a3.200 3.200 0 0 1 0 5.600M18 14.500c1.700.7 2.700 2.300 3 4.500" />
    </svg>
  );
}

/** What a row hands back to the column: clicks, the menu's ways in, and renaming. */
interface RowCalls {
  click(thread: ThreadSummary, event: ReactMouseEvent): void;
  context(thread: ThreadSummary, event: ReactMouseEvent): void;
  key(thread: ThreadSummary, event: ReactKeyboardEvent<HTMLButtonElement>): void;
  more(thread: ThreadSummary, button: HTMLElement, keyboard: boolean): void;
  draft(text: string): void;
  commit(): void;
  cancel(): void;
}

/** A thread as the column draws it, with what the column knows of it besides: what is folded away under it. */
type RowOf = (thread: ThreadSummary, current: boolean, hidden?: Row, fork?: boolean) => ReactNode;

interface ThreadRowProps {
  thread: ThreadSummary;
  current: boolean;
  /** Its own row, when what hangs under it is folded away. */
  hidden?: Row;
  /** Listed as a fork under its thread: the fork mark takes the place of an agent's. */
  fork?: boolean;
  /** Picked with ⌘- or ⇧-click, for a menu over several. */
  picked: boolean;
  /** Its menu is open: it is ringed, not opened. */
  menuOn: boolean;
  /** Being renamed: the row is a field holding this. */
  renaming: string | null;
  /** Words are in its box and not sent: a pencil takes the place of how long ago. */
  drafted: boolean;
  /** Its side chat is answering, or has an answer you have not seen. */
  side?: SideMark;
  calls: RowCalls;
}

/** The pencil of a draft, in place of a row's time or on a folded project. */
function DraftMark({ title, said }: { title: string; said: string }) {
  return (
    <span className="when side-pen" title={title}>
      <Icon name="draft" small />
      <span className="sr-only">, {said}</span>
    </span>
  );
}

/**
 * One thread in the column: its state, its title, how long ago. A thread whose agents are
 * folded away says how many there are, and in green how many of them are at work; folded forks
 * are counted in terracotta when one waits on you. A badge at its end says what waits on you: the
 * thread, and its folded agents.
 * Under the pointer or the focus a ⋯ takes the place of how long ago; it, a right-click
 * and Shift+F10 open the thread's menu.
 * A thread Ruddy asked for shows its agent's mark and the name Ruddy gave it, then how long it
 * has worked, or took.
 */
function ThreadRow({ thread, current, hidden, fork, picked, menuOn, renaming, drafted, side, calls }: ThreadRowProps) {
  const halted = stoppedAt(thread);
  /** In place of its time: where Stop has got to, or that it left the thread for you to resume. */
  const word = thread.stopping ? "Stopping" : halted ? "Stopped" : null;
  /** Said, not shown: its mark shows it. The badge says what waits on you. */
  const state = word || needsYou(thread) ? null : thread.status === "waiting" ? "waiting on Ruddy" : thread.status === "working" ? "working" : null;
  const forks = hidden?.forks.length ?? 0;
  // A fork waits on you when it does, or when one of its own workers does.
  const forkWaits = (hidden?.forks.some(needsYou) || [...(hidden?.owned.values() ?? [])].flat().some(needsYou)) ?? false;
  const agents = hidden?.asked.length ?? 0;
  const activeAgents = hidden?.asked.filter(atWork).length ?? 0;
  const waitingAgents = hidden?.asked.filter(needsYou).length ?? 0;
  /** What waits on you here: the thread itself, and its agents while they are folded away. */
  const waits = waitingAgents + (needsYou(thread) ? 1 : 0);
  const asked = thread.asked ?? null;
  // Among a thread's many agents, the ones at work stand out and the finished ones step back.
  const stands = !asked ? "" : atWork(thread) ? "at-work" : thread.status === "failed" ? "failed" : "finished";
  const name = nameOf(thread);
  const agentName = AGENT_NAMES[thread.agent] ?? thread.agent;
  const counting = Boolean(asked && thread.status === "working" && thread.since);
  const now = useNow(counting, 15_000);
  // As on its card: how long it has been at it, or how long its last turn took.
  const time = !asked ? short(thread.lastActiveAt) : counting ? span(now - (thread.since ?? now)) : thread.took ? span(thread.took) : short(thread.lastActiveAt);
  if (renaming !== null)
    return (
      <div className="side-rename">
        <span className={dotClass(thread)} aria-hidden="true" />
        <input
          aria-label="Thread title"
          value={renaming}
          maxLength={80}
          autoFocus
          onFocus={(event) => event.currentTarget.select()}
          onChange={(event) => calls.draft(event.target.value)}
          onKeyDown={(event) => {
            if (event.key === "Enter") {
              event.preventDefault();
              calls.commit();
            } else if (event.key === "Escape") {
              event.preventDefault();
              event.stopPropagation();
              calls.cancel();
            }
          }}
          onBlur={calls.commit}
        />
      </div>
    );
  return (
    <div className={["side-row", picked ? "picked" : "", menuOn ? "menu-on" : ""].filter(Boolean).join(" ")}>
      <button
        type="button"
        className={["side-thread", asked ? "asked" : "", stands, fork && !asked ? "is-fork" : "", thread.unread ? "unread" : "", thread.archived ? "archived" : ""].filter(Boolean).join(" ")}
        data-thread={thread.id}
        aria-current={current ? "page" : undefined}
        aria-keyshortcuts="Shift+F10"
        title={asked ? `${name} · ${agentName}` : thread.title}
        onClick={(event) => calls.click(thread, event)}
        onContextMenu={(event) => calls.context(thread, event)}
        onKeyDown={(event) => calls.key(thread, event)}
      >
        <span className={dotClass(thread)} aria-hidden="true" />
        {asked && <AgentLogo agent={thread.agent} size={14} />}
        {fork && !asked && (
          <span className="fork-mark" title="Fork">
            <Icon name="fork" small />
          </span>
        )}
        <span className="title">{name}</span>
        {fork && !asked && <span className="sr-only">, fork</span>}
        {asked && <span className="sr-only">, {agentName}</span>}
        {agents > 0 && (
          <span className={activeAgents > 0 ? "side-fork-count good" : "side-fork-count"} title={activeAgents > 0 ? `${activeAgents} of ${agents} working` : undefined}>
            <TeamIcon />
            <span aria-hidden="true">{activeAgents > 0 ? `${activeAgents}/${agents}` : agents}</span>
            <span className="sr-only">
              , {activeAgents > 0 && `${activeAgents} of `}
              {agents} {agents === 1 ? "agent" : "agents"}
              {activeAgents > 0 && " working"}
            </span>
          </span>
        )}
        {forks > 0 && (
          <span className={forkWaits ? "side-fork-count need" : "side-fork-count"}>
            <Icon name="fork" small />
            {forks}
            <span className="sr-only">
              {forks === 1 ? " fork" : " forks"}
              {forkWaits ? ", waiting on you" : ""}
            </span>
          </span>
        )}
        {side && (
          <span className="row-side" title={side === "new" ? "Side chat: a new answer" : "Side chat: answering"}>
            <Icon name="side" small />
            {side === "new" && <span className="new" aria-hidden="true" />}
            <span className="sr-only">, {side === "new" ? "a new answer on the side" : "answering on the side"}</span>
          </span>
        )}
        {thread.phone && (
          <span className="row-phone" title="Last message from your phone">
            <Icon name="phone" small />
            <span className="sr-only">, last message from your phone</span>
          </span>
        )}
        {(thread.background ?? 0) > 0 && (
          <span className="row-bg" title={`${thread.background} running in the background`}>
            <Icon name="terminal" small />
            {(thread.background ?? 0) > 1 && thread.background}
            <span className="sr-only">, {thread.background} running in the background</span>
          </span>
        )}
        {thread.unread && <span className="sr-only">, unread</span>}
        {thread.status === "failed" && !word && <span className="sr-only">, failed</span>}
        {waits > 0 && (
          <span
            className="side-badge"
            title={waits > waitingAgents ? "Waiting on you" : waitingAgents === 1 ? "An agent needs you" : `${waitingAgents} agents need you`}
          >
            {waits}
            <span className="sr-only"> waiting on you</span>
          </span>
        )}
        {thread.archived ? (
          <span className="archived-mark" title="Archived">
            <Icon name="archive" small />
            <span className="sr-only">, archived</span>
          </span>
        ) : word && !drafted ? (
          <span className="when sr-word" title={halted ? [halted.during && `During ${halted.during}`, time].filter(Boolean).join(" · ") : undefined}>
            <span className="sr-only">, </span>
            {word}
          </span>
        ) : needsYou(thread) ? (
          drafted && <DraftMark title="Draft" said="draft" />
        ) : asked ? (
          <>
            {(state ?? word) && <span className="sr-only">, {state ?? word}</span>}
            {drafted ? <DraftMark title="Draft" said="draft" /> : <span className="when">{time}</span>}
          </>
        ) : state ? (
          <>
            <span className="sr-only">{state}</span>
            {drafted && <DraftMark title="Draft" said="draft" />}
          </>
        ) : drafted ? (
          <DraftMark title="Draft" said="draft" />
        ) : activeAgents > 0 ? null : (
          // How many of its agents are at work says more than how long ago, and leaves the title its room.
          <span className="when">{time}</span>
        )}
      </button>
      <button
        type="button"
        className="side-row-more"
        aria-label={`More for ${name}`}
        aria-haspopup="menu"
        aria-expanded={menuOn}
        onClick={(event) => calls.more(thread, event.currentTarget, event.detail === 0)}
      >
        <Icon name="more" small />
      </button>
    </div>
  );
}

interface FamiliesProps {
  rows: Row[];
  threadId: string | null;
  /** The thread a fork is being written from. */
  drafting: string | null;
  /** Its section is folded: the fork being written shows under the header instead. */
  sectionFolded: boolean;
  forksFolded: Record<string, boolean>;
  isCurrent(id: string): boolean;
  draftRow: ReactNode;
  onToggleForks(threadId: string, fold: boolean): void;
  rowOf: RowOf;
}

/**
 * Threads with what hangs under each, on a line from its dot, as Claude Code nests sessions:
 * first the threads Ruddy asked for from it, then the forks cut from it, each fork with
 * the fork mark and its own workers a step further in.
 */
function Families({ rows, threadId, drafting, sectionFolded, forksFolded, isCurrent, draftRow, onToggleForks, rowOf }: FamiliesProps) {
  /** A thread with a fold of its own: its row on a line, and what hangs under it in a group below. */
  const family = (row: Row, kids: ReactNode[], count: number, fork: boolean, extra: ReactNode = null) => {
    const isFolded = forksFolded[row.thread.id] ?? false;
    // Folded away, they stay out of sight, unless one of them is the thread on screen.
    const showKids = !isFolded || under(row).some((kid) => kid.id === threadId);
    const words = underWords(row.asked.length, row.forks.length);
    const kinds = row.asked.length && row.forks.length ? "agents and forks" : row.asked.length ? "agents" : "forks";
    return (
      <Fragment key={row.thread.id}>
        <div className={count > 0 ? "side-line has-forks" : "side-line"}>
          {count > 0 && (
            <button
              type="button"
              className="side-fold"
              aria-expanded={showKids}
              aria-label={`${showKids ? "Hide" : "Show"} ${words} of ${row.thread.title}`}
              title={`${showKids ? "Hide" : "Show"} ${kinds}`}
              onClick={() => onToggleForks(row.thread.id, !isFolded)}
            >
              <Caret />
            </button>
          )}
          {rowOf(row.thread, isCurrent(row.thread.id), showKids ? undefined : row, fork)}
        </div>
        {((showKids && count > 0) || extra) && (
          <div
            className={fork ? "side-forks of-fork" : "side-forks"}
            role="group"
            aria-label={`${row.asked.length ? (row.forks.length ? "Agents and forks" : "Agents") : "Forks"} of ${row.thread.title}`}
          >
            {showKids && kids}
            {extra}
          </div>
        )}
      </Fragment>
    );
  };
  return (
    <>
      {rows.map((row) => {
        const draftHere = drafting !== null && holds(row, drafting) && !sectionFolded;
        const kids = [
          ...row.asked.map((kid) => <Fragment key={kid.id}>{rowOf(kid, isCurrent(kid.id))}</Fragment>),
          ...row.forks.map((fork) => {
            const own = forkRow(row, fork);
            const workers = own.asked.map((kid) => <Fragment key={kid.id}>{rowOf(kid, isCurrent(kid.id))}</Fragment>);
            return family(own, workers, own.asked.length, true);
          }),
        ];
        return family(row, kids, row.asked.length + row.forks.length, false, draftHere ? draftRow : null);
      })}
    </>
  );
}

/** A project's state at the end of its row: how many threads wait on you, or that one is working. */
function ProjectState({ threads }: { threads: ThreadSummary[] }) {
  const waiting = threads.filter(needsYou).length;
  if (waiting)
    return (
      <span className="side-badge" title={`${waiting} waiting on you`}>
        {waiting}
        <span className="sr-only"> waiting on you</span>
      </span>
    );
  if (threads.some((t) => t.status === "working" || t.status === "waiting"))
    return (
      <span className="side-work" title="working">
        <i />
        <i />
        <i />
        <span className="sr-only">working</span>
      </span>
    );
  return null;
}

/**
 * The agents Ruddy works through, in one line: the ready ones by their marks
 * (each named in its tooltip), or the first one and what it needs. The rest
 * (every agent, the tools, the version) is in Settings, which this opens.
 */
function Status({ agents, off, onOpen }: { agents: AgentStatus[] | null; off: string[]; onOpen?(): void }) {
  const browser = useBrowserStatus();
  // Only an agent Ruddy can run, and that is switched on, has a place on this line.
  const lines = (agents ?? [])
    .filter((agent) => agent.supported && !off.includes(agent.id))
    .map((agent) => ({ id: agent.id, ...footLine(agent) }));
  const ready = lines.filter((line) => line.ready);
  const first = ready[0] ?? lines[0];
  const shown = ready.length ? ready : first ? [first] : [];
  const names = shown.map((line) => line.name).join(", ");
  const words = agents === null ? "Checking…" : shown.length ? null : "No agent is on";
  const needsSignIn = first?.note === "sign in";

  return (
    <button
      type="button"
      className="side-agents"
      aria-label={`${[words ?? names, first?.note].filter(Boolean).join(", ")}. Open Settings`}
      onClick={onOpen}
    >
      {/* The ready agents' faces say they are ready; the dot stays for checking, none on, or one that needs something. */}
      {(words || !first?.ready) && (
        <span className={first?.ready ? "dot good" : needsSignIn ? "dot bad" : "dot off"} aria-hidden="true" />
      )}
      {words ? (
        <span className="name">{words}</span>
      ) : (
        <span className="marks">
          {shown.map((line) => (
            <span key={line.id} className={`mark ${line.id}`} title={line.name}>
              <AgentLogo agent={line.id} size={12} />
            </span>
          ))}
        </span>
      )}
      {first?.note ? (
        <span className={needsSignIn ? "note bad" : "note"}>· {first.note}</span>
      ) : (
        // With one agent the line has room for it. The browser's state is in Settings.
        first && ready.length < 2 && browser?.ready && <span className="also">· Browser</span>
      )}
    </button>
  );
}

/** A project's folder, in a soft colour picked from its name (mockups/sidebar/round3, the plain folder). */
export function ProjectFolder({ name }: { name: string }) {
  return (
    <svg className={`side-folder c${hash(name) % TINTS}`} viewBox="0 0 24 24" aria-hidden="true">
      <path d="M2.4 8.6c0-3.3 1.5-4.8 4.8-4.8H9c1.6 0 2.3.7 3.2 1.9l.8 1h3.8c3.3 0 4.8 1.6 4.8 4.8v3.9c0 3.3-1.6 4.9-4.9 4.9H7.3c-3.3 0-4.9-1.6-4.9-4.9Z" />
    </svg>
  );
}

/** The arrow that takes the folder's place under the pointer: it points down while the project is open. */
function Caret() {
  return (
    <svg className="caret" viewBox="0 0 12 12" aria-hidden="true">
      <path d="M4 2.2 8.6 6 4 9.8z" />
    </svg>
  );
}

interface SectionMenuProps {
  project: Project;
  open: boolean;
  /** The project's header, which it opens under, or over where there is no room. */
  line(): HTMLElement | null;
  /** Every project is folded: the last item opens them all instead. */
  allFolded: boolean;
  /** How many of its threads are archived, and whether they show. */
  archived: number;
  showArchived: boolean;
  onToggleArchived(): void;
  /** `refocus`: give the focus back to the button that opens it. */
  onClose(refocus: boolean): void;
  onNew(): void;
  onFoldOthers(): void;
  onFoldAll(): void;
  onOpenAll(): void;
}

/**
 * A project's ⋯ (also on a right-click of its header): New thread, Fold others, Fold all, and its
 * archived threads. Drawn over the page, so a column narrower than the menu does not cut it.
 */
function SectionMenu({ project, open, line, allFolded, archived, showArchived, onClose, ...act }: SectionMenuProps) {
  const pick = (run: () => void) => () => {
    onClose(false);
    run();
  };
  if (!open) return null;
  return (
    <PickerFloat id={project.id} anchor={line} align="right" className="proj-menu thread-menu side-menu" label={project.name} onClose={onClose}>
      <button type="button" role="menuitem" data-item="" onClick={pick(act.onNew)}>
        <Icon name="compose" small />
        <span className="what">New thread</span>
      </button>
      <button type="button" role="menuitem" data-item="" onClick={pick(act.onFoldOthers)}>
        <Icon name="others" small />
        <span className="what">Fold others</span>
      </button>
      {allFolded ? (
        <button type="button" role="menuitem" data-item="" onClick={pick(act.onOpenAll)}>
          <Icon name="unfold" small />
          <span className="what">Open all</span>
        </button>
      ) : (
        <button type="button" role="menuitem" data-item="" onClick={pick(act.onFoldAll)}>
          <Icon name="fold" small />
          <span className="what">Fold all</span>
        </button>
      )}
      {archived > 0 && (
        <button type="button" role="menuitem" data-item="" onClick={pick(act.onToggleArchived)}>
          <Icon name="archive" small />
          <span className="what">{showArchived ? "Hide archived" : `Show archived (${archived})`}</span>
        </button>
      )}
    </PickerFloat>
  );
}

interface SectionProps {
  project: Project;
  /** The project's threads, newest first, each with its forks. */
  rows: Row[];
  threadId: string | null;
  settingsOpen?: boolean;
  /** The thread a fork is being written from, when it is in this project. */
  drafting: string | null;
  /** The project's home is what the card shows. */
  home: boolean;
  folded: boolean;
  /** Every thread shows, not just the newest few. */
  all: boolean;
  /** Threads whose forks are folded away. */
  forksFolded: Record<string, boolean>;
  /** What was typed for its new thread and not sent: a row of its own at the top. */
  homeDraft?: Draft;
  /** How many of its threads have a draft, besides the one on screen: a folded header shows a pencil for them. */
  threadDrafts: number;
  menuOpen: boolean;
  allFolded: boolean;
  archived: number;
  showArchived: boolean;
  onToggleArchived(): void;
  rowOf: RowOf;
  onToggle(): void;
  onToggleAll(): void;
  onToggleForks(threadId: string, fold: boolean): void;
  onMenu(open: boolean): void;
  onNew(): void;
  onFoldOthers(): void;
  onFoldAll(): void;
  onOpenAll(): void;
  onOpen(threadId: string): void;
  onDiscardDraft(): void;
}

interface NewDraftRowProps {
  project: Project;
  draft: Draft;
  current: boolean;
  onOpen(): void;
  onDiscard(): void;
}

/**
 * A project's new thread with words typed and not sent, at the top of its threads (candidate B
 * of the drafts mocks, as T3 Code lists one): a pencil, its first words, Draft, and × under the pointer.
 */
function NewDraftRow({ project, draft, current, onOpen, onDiscard }: NewDraftRowProps) {
  const words = draftWords(draft);
  return (
    <div className="side-row side-draft-row">
      <button type="button" className="side-thread new-draft" aria-current={current ? "page" : undefined} title={words} onClick={onOpen}>
        <span className="side-pen" aria-hidden="true">
          <Icon name="draft" small />
        </span>
        <span className="title">{words}</span>
        <span className="sr-only">, new thread</span>
        <span className="when">Draft</span>
      </button>
      <button type="button" className="side-row-more" aria-label={`Discard the new thread draft in ${project.name}`} title="Discard draft" onClick={onDiscard}>
        <Icon name="close" small />
      </button>
    </div>
  );
}

/**
 * One project, as a section like Claude Code's folder groups (candidate B of the
 * fold mocks): a header with an arrow that folds and opens it, + and ⋯ beside it
 * under the pointer, then its newest threads and a row for the rest: "N more", or "Tuck away".
 */
function Section({ project, rows, threadId, settingsOpen, drafting, home, folded, all, forksFolded, homeDraft, threadDrafts, menuOpen, rowOf, ...props }: SectionProps) {
  const line = useRef<HTMLDivElement>(null);
  const head = useRef<HTMLButtonElement>(null);
  const more = useRef<HTMLButtonElement>(null);

  const own = rows.flatMap((row) => [row.thread, ...under(row)]);
  const empty = rows.length === 0 && !homeDraft;
  // With a draft, its row is the project's home in the column, not the header.
  const homeHere = home && !settingsOpen;
  const newDraftRow = homeDraft && (
    <NewDraftRow
      project={project}
      draft={homeDraft}
      current={homeHere}
      onOpen={props.onNew}
      onDiscard={() => {
        props.onDiscardDraft();
        head.current?.focus();
      }}
    />
  );
  // Folded, the header says how many drafts are inside, but not one on screen.
  const draftsInside = folded ? threadDrafts + (homeDraft && !homeHere ? 1 : 0) : 0;
  // The open thread always shows, even when it is older than the newest few.
  const shown = all ? rows : rows.filter((row, index) => index < SHOWN || holds(row, threadId) || holds(row, drafting));
  const shownSet = all ? null : new Set(shown);
  const tucked = shownSet ? rows.filter((row) => !shownSet.has(row)) : [];
  const hidden = tucked.length;
  /** How many of those out of sight wait on you: with the badges in sight they come to the header's count. */
  const hiddenNeeds = tucked.flatMap((row) => [row.thread, ...under(row)]).filter(needsYou).length;
  const isCurrent = (id: string) => id === threadId && !settingsOpen && drafting === null;
  // Folded, the section still shows the thread on screen (or the fork being written), so you never lose your place.
  const kept = folded && !settingsOpen ? (drafting !== null ? null : own.find((thread) => thread.id === threadId)) : undefined;
  const keptDraft = folded && !settingsOpen && drafting !== null;

  const openMenu = (event: ReactMouseEvent) => {
    event.preventDefault();
    props.onMenu(true);
  };

  const draftRow = (
    <button type="button" className="side-thread draft" aria-current={settingsOpen ? undefined : "page"}>
      <span className="dot draft" aria-hidden="true" />
      <span className="title">Fork of {own.filter((thread) => thread.id === drafting).map(nameOf)}</span>
      <span className="when">draft</span>
    </button>
  );

  return (
    <div className="side-sec">
      <div ref={line} className={["side-sec-line", home && !homeDraft ? "here" : "", menuOpen ? "menu-open" : ""].filter(Boolean).join(" ")}>
        <button
          ref={head}
          type="button"
          className="side-sec-head"
          aria-expanded={empty ? undefined : !folded}
          aria-current={home && !homeDraft ? "page" : undefined}
          onClick={empty ? props.onNew : props.onToggle}
          onContextMenu={openMenu}
          title={project.name}
        >
          <span className="side-lead" aria-hidden="true">
            <ProjectFolder name={project.name} />
            {!empty && <Caret />}
          </span>
          <span className="name">{projectLabel(project.name)}</span>
          {draftsInside > 0 && (
            <DraftMark title={draftsInside === 1 ? "1 draft" : `${draftsInside} drafts`} said={draftsInside === 1 ? "1 draft" : `${draftsInside} drafts`} />
          )}
          {folded && rows.length > 0 && <span className="count">{rows.length}</span>}
          <ProjectState threads={own} />
        </button>
        <span className="side-sec-tools">
          <button type="button" className="side-sec-tool" aria-label={`New thread in ${project.name}`} title="New thread" onClick={props.onNew}>
            <Icon name="plus" small />
          </button>
          <button
            ref={more}
            type="button"
            className="side-sec-tool"
            aria-label={`${project.name} menu`}
            aria-haspopup="menu"
            aria-expanded={menuOpen}
            onClick={() => props.onMenu(!menuOpen)}
          >
            <Icon name="more" small />
          </button>
        </span>
        <SectionMenu
          project={project}
          // Settings puts the projects out of sight, and their menu with them.
          open={menuOpen && !settingsOpen}
          line={() => line.current}
          allFolded={props.allFolded}
          archived={props.archived}
          showArchived={props.showArchived}
          onToggleArchived={props.onToggleArchived}
          onClose={(refocus) => {
            props.onMenu(false);
            if (refocus) more.current?.focus();
          }}
          onNew={props.onNew}
          onFoldOthers={props.onFoldOthers}
          onFoldAll={props.onFoldAll}
          onOpenAll={props.onOpenAll}
        />
      </div>

      {kept && rowOf(kept, true)}
      {keptDraft && draftRow}
      {folded && homeHere && newDraftRow}

      {!empty && (
        <div className={folded ? "side-sec-fold folded" : "side-sec-fold"}>
          <div className="side-sec-rows" inert={folded}>
            {!(folded && homeHere) && newDraftRow}
            <Families
              rows={shown}
              threadId={threadId}
              drafting={drafting}
              sectionFolded={folded}
              forksFolded={forksFolded}
              isCurrent={isCurrent}
              draftRow={draftRow}
              onToggleForks={props.onToggleForks}
              rowOf={rowOf}
            />
            {(hidden > 0 || all) && rows.length > SHOWN && (
              <button
                type="button"
                className="side-more"
                aria-expanded={all}
                title={all ? `Show the newest ${SHOWN}` : `Show all ${rows.length}`}
                onClick={props.onToggleAll}
              >
                <Icon name="stack" small />
                <span className="word">
                  {all ? "Tuck away" : `${hidden} more`}
                  <span className="sr-only">
                    {all ? " the older threads" : hidden === 1 ? " thread" : " threads"}
                    {hiddenNeeds > 0 && ","}
                  </span>
                </span>
                {hiddenNeeds > 0 && (
                  <span className="side-badge" title={`${hiddenNeeds} more waiting on you`}>
                    {hiddenNeeds}
                    <span className="sr-only"> waiting on you</span>
                  </span>
                )}
              </button>
            )}
          </div>
        </div>
      )}
    </div>
  );
}

/**
 * The projects column (layout A): the duck at the top, after the window
 * buttons and the sidebar button (App.tsx keeps that one in place whether the
 * column shows or not), New thread, every project as a section that folds and
 * opens on its own, and at the foot the agent in one line, Settings, and the
 * light or dark switch.
 */
export function Sidebar({ projects, threads, activeId, threadId, agents, off, theme, settingsOpen, forkDraft, ...props }: Props) {
  /** What is typed in each box and not sent. */
  const drafts = useDrafts();
  /** A phone can reach the threads: Codex's, Antigravity's or Grok Build's remote is connected, or Claude Code's is on. */
  const phone = usePhone();
  const phoneOn =
    !!phone &&
    ((phone.codex && phone.codexState === "connected") ||
      (phone.claude && !phone.claudeError) ||
      (phone.agy && phone.agyState === "connected") ||
      (phone.grok && phone.grokState === "connected"));
  /** Projects folded away. Remembered; a project not listed is open. */
  const [folded, setFolded] = useState<string[]>(() => rememberedFolds(FOLDED));
  /** Projects whose whole thread list is showing, not just the newest few. */
  const [unfolded, setUnfolded] = useState<Record<string, boolean>>({});
  /** Threads whose forks are folded away. Remembered, as the projects' folds are. */
  const [forksFolded, setForksFolded] = useState<Record<string, boolean>>(() =>
    Object.fromEntries(rememberedFolds(FOLDED_FORKS).map((id) => [id, true])),
  );
  /** The project whose ⋯ menu is open. */
  const [menuFor, setMenuFor] = useState<string | null>(null);
  const active = projects.find((project) => project.id === activeId);

  /** The open thread menu: over which threads, the one it was opened on, and where. */
  const [rowMenu, setRowMenu] = useState<{ ids: string[]; target: string; at: { x: number; y: number }; flip?: number; keyboard: boolean } | null>(null);
  /** Threads picked with ⌘- or ⇧-click, and the one a ⇧-click counts from. */
  const [picked, setPicked] = useState<string[]>([]);
  const anchor = useRef<string | null>(null);
  /** The thread being renamed in place, with what its field holds. */
  const [renaming, setRenaming] = useState<{ id: string; draft: string; was: string } | null>(null);
  const renamingRef = useRef(renaming);
  renamingRef.current = renaming;
  /** Projects whose archived threads show in their section. */
  const [archivedShown, setArchivedShown] = useState<Record<string, boolean>>({});

  const byId = new Map(threads.map((thread) => [thread.id, thread]));
  const here = (ids: string[]) => ids.filter((id) => byId.has(id));
  const nameById = (id: string | null) => {
    const thread = id ? byId.get(id) : undefined;
    return thread ? nameOf(thread) : undefined;
  };
  const pickedNow = here(picked);

  /** A row's button, to give the focus back to. */
  const focusRow = (id: string) =>
    window.setTimeout(() => document.querySelector<HTMLElement>(`#sidebar [data-thread="${CSS.escape(id)}"]`)?.focus(), 0);

  const startRename = useCallback(
    (id: string) => {
      const thread = threads.find((t) => t.id === id);
      if (thread) setRenaming({ id, draft: thread.title, was: thread.title });
    },
    [threads],
  );

  // Thread › Rename Thread in the menu bar renames the open thread here.
  useEffect(() => {
    const onRename = (event: Event) => {
      const id = (event as CustomEvent<string>).detail;
      if (typeof id === "string") startRename(id);
    };
    window.addEventListener("ruddy:rename-thread", onRename);
    return () => window.removeEventListener("ruddy:rename-thread", onRename);
  }, [startRename]);

  // Esc lets go of the rows picked with ⌘- or ⇧-click, wherever the focus is. An open menu takes the first Esc.
  const anyPicked = pickedNow.length > 0;
  useEffect(() => {
    if (!anyPicked) return;
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape" && !event.defaultPrevented) setPicked([]);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [anyPicked]);

  const rowMenuRef = useRef(rowMenu);
  rowMenuRef.current = rowMenu;
  const closeRowMenu = useCallback((refocus: boolean) => {
    const open = rowMenuRef.current;
    // Back to the row at once, as Esc does in a menu: it is still there behind the menu.
    if (open && refocus) document.querySelector<HTMLElement>(`#sidebar [data-thread="${CSS.escape(open.target)}"]`)?.focus();
    setRowMenu(null);
  }, []);

  /** The rows as they are shown, top to bottom: what a ⇧-click picks between. */
  const shownOrder = () =>
    [...document.querySelectorAll<HTMLElement>("#sidebar [data-thread]")]
      .filter((row) => !row.closest("[inert]"))
      .map((row) => row.dataset.thread ?? "");

  const calls: RowCalls = {
    click(thread, event) {
      if (addsToPick(event)) {
        // As in Finder and Mail: ⌘ adds a row to what is picked, or takes it out. The open thread counts as picked.
        event.preventDefault();
        setPicked((was) => {
          const now = here(was);
          const base = now.length ? now : threadId && threadId !== thread.id && byId.has(threadId) ? [threadId] : [];
          return base.includes(thread.id) ? base.filter((id) => id !== thread.id) : [...base, thread.id];
        });
        anchor.current = thread.id;
        return;
      }
      if (event.shiftKey) {
        event.preventDefault();
        const order = shownOrder();
        const from = order.indexOf(anchor.current ?? threadId ?? thread.id);
        const to = order.indexOf(thread.id);
        setPicked(from < 0 || to < 0 ? [thread.id] : order.slice(Math.min(from, to), Math.max(from, to) + 1));
        return;
      }
      setPicked([]);
      anchor.current = thread.id;
      props.onOpen(thread.projectId, thread.id);
    },
    context(thread, event) {
      event.preventDefault();
      const several = pickedNow.length > 1 && pickedNow.includes(thread.id);
      if (!several) setPicked([]);
      setRowMenu({ ids: several ? pickedNow : [thread.id], target: thread.id, at: { x: event.clientX, y: event.clientY }, keyboard: false });
    },
    key(thread, event) {
      // The keys that open a context menu: Shift+F10, and the Menu key where there is one.
      if (!((event.key === "F10" && event.shiftKey) || event.key === "ContextMenu")) return;
      event.preventDefault();
      const box = event.currentTarget.getBoundingClientRect();
      const several = pickedNow.length > 1 && pickedNow.includes(thread.id);
      setRowMenu({ ids: several ? pickedNow : [thread.id], target: thread.id, at: { x: box.left + 24, y: box.bottom + 2 }, flip: box.top - 2, keyboard: true });
    },
    more(thread, button, keyboard) {
      if (rowMenu?.target === thread.id) {
        setRowMenu(null);
        return;
      }
      const box = button.getBoundingClientRect();
      const several = pickedNow.length > 1 && pickedNow.includes(thread.id);
      if (!several) setPicked([]);
      setRowMenu({ ids: several ? pickedNow : [thread.id], target: thread.id, at: { x: box.left, y: box.bottom + 4 }, flip: box.top - 4, keyboard });
    },
    draft: (text) => setRenaming((was) => (was ? { ...was, draft: text } : was)),
    commit() {
      const was = renamingRef.current;
      if (!was) return;
      renamingRef.current = null;
      setRenaming(null);
      const title = was.draft.trim().split(/\s+/).join(" ");
      if (title && title !== was.was) props.onRename(was.id, title);
      focusRow(was.id);
    },
    cancel() {
      const was = renamingRef.current;
      if (!was) return;
      renamingRef.current = null;
      setRenaming(null);
      focusRow(was.id);
    },
  };

  function pickAction(action: RowAction) {
    const open = rowMenu;
    setRowMenu(null);
    if (!open) return;
    setPicked([]);
    if (action === "rename") startRename(open.target);
    else props.onRowAction(action, open.ids);
  }

  const rowOf: RowOf = (thread, current, hidden, fork) => (
    <ThreadRow
      thread={thread}
      current={current}
      hidden={hidden}
      fork={fork}
      picked={pickedNow.length > 1 && pickedNow.includes(thread.id)}
      menuOn={rowMenu?.target === thread.id}
      renaming={renaming?.id === thread.id ? renaming.draft : null}
      // Not on the thread on screen: its words are in front of you.
      drafted={!current && drafts.has(threadDraft(thread.id))}
      // Not on the thread on screen: its head says so.
      side={current ? undefined : props.sideMarks?.[thread.id]}
      calls={calls}
    />
  );

  // Pinned threads, with what hangs under them, go above the projects; archived ones leave the column,
  // except the one on screen and those of a project whose archived threads are shown.
  const top = (thread: ThreadSummary) => rootOf(thread, byId);
  const listed = (thread: ThreadSummary) => !thread.archived || thread.id === threadId || (archivedShown[thread.projectId] ?? false);
  const isPinned = (thread: ThreadSummary) => !thread.archived && (thread.pinned || (!!top(thread).pinned && !top(thread).archived));
  const pinnedRows = rowsOf(threads.filter((thread) => listed(thread) && isPinned(thread)));
  const pinnedDraft = forkDraft && pinnedRows.some((row) => holds(row, forkDraft.parentId)) ? forkDraft.parentId : null;
  /** What the open thread menu is over, of the threads still here. */
  const menuThreads = rowMenu ? rowMenu.ids.map((id) => byId.get(id)).filter((t): t is ThreadSummary => !!t) : [];
  // A thread Ruddy asked for goes by the name Ruddy gave it, which is not the thread's own to change.
  const menuLines = (): Line[] => {
    const [one] = menuThreads;
    const lines = rowMenuLines(menuThreads, !!one && pausedBy(Object.fromEntries(byId), one.id).length > 0);
    return menuThreads.length === 1 && one.asked ? lines.filter((line) => line === "sep" || line.action !== "rename") : lines;
  };

  const fold = (ids: string[]) => {
    setFolded(ids);
    rememberFolds(FOLDED, ids);
  };
  const allIds = projects.map((project) => project.id);
  const toggleForks = (id: string, foldIt: boolean) =>
    setForksFolded((was) => {
      const next = { ...was, [id]: foldIt };
      rememberFolds(
        FOLDED_FORKS,
        Object.keys(next).filter((key) => next[key]),
      );
      return next;
    });
  const allFolded = projects.length > 0 && projects.every((project) => folded.includes(project.id));
  /** A project's home, with the box ready to type in, as ⌘N does for the open project. */
  const newIn = (projectId: string) => {
    props.onSelect(projectId);
    window.setTimeout(() => window.dispatchEvent(new Event("ruddy:focus-box")), 60);
  };

  // Settings' own pages are listed here while it is open.
  const settingsHere = Boolean(settingsOpen && props.onSettingsPage);
  const bodyRef = useEdges<HTMLDivElement>();

  return (
    <aside id="sidebar" className="col sidebar" aria-label={settingsHere ? "Settings" : "Projects"}>
      <div className="side-top" data-tauri-drag-region="deep">
        <span className="side-brand">
          <Logo />
          <span className="word">ruddy</span>
        </span>
        {props.toggleButton}
      </div>

      {settingsHere && props.onSettingsPage && (
        <SettingsNav
          page={props.settingsPage ?? "agents"}
          agents={agents}
          off={off ?? []}
          onPage={props.onSettingsPage}
          onClose={props.onCloseSettings ?? (() => props.onSettings?.())}
        />
      )}

      {active && !settingsHere && (
        <div className="side-new">
          <button
            type="button"
            className="new-thread"
            aria-label={`New thread in ${active.name}`}
            aria-keyshortcuts="Meta+N"
            onClick={props.onNew}
          >
            <Icon name="compose" small />
            <span className="word">New thread</span>
            <kbd>{keys("⌘N")}</kbd>
          </button>
        </div>
      )}

      {/* Kept while Settings is open, out of sight, so the projects come back as they were. */}
      <div ref={bodyRef} className="side-body" style={settingsHere ? { display: "none" } : undefined}>
        {pinnedRows.length > 0 && (
          <>
            <div className="side-head">
              <h2 className="label">Pinned</h2>
            </div>
            <div className="side-sec side-pinned">
              <div className="side-sec-rows">
                <Families
                  rows={pinnedRows}
                  threadId={threadId}
                  drafting={pinnedDraft}
                  sectionFolded={false}
                  forksFolded={forksFolded}
                  isCurrent={(id) => id === threadId && !settingsOpen && !forkDraft}
                  draftRow={
                    <button type="button" className="side-thread draft" aria-current={settingsOpen ? undefined : "page"}>
                      <span className="dot draft" aria-hidden="true" />
                      <span className="title">Fork of {nameById(pinnedDraft)}</span>
                      <span className="when">draft</span>
                    </button>
                  }
                  onToggleForks={toggleForks}
                  rowOf={rowOf}
                />
              </div>
            </div>
          </>
        )}
        <div className="side-head">
          <h2 className="label">Projects</h2>
          <button type="button" className="rb" aria-label="Add a project folder" onClick={props.onAdd}>
            <Icon name="plus" />
          </button>
        </div>

        {projects.map((project) => {
          const isActive = project.id === activeId;
          const rows = rowsOf(threads.filter((t) => t.projectId === project.id && listed(t) && !isPinned(t)));
          const archived = threads.filter((t) => t.projectId === project.id && t.archived).length;
          // The fork being written shows under its thread, in place of the thread on screen.
          const drafting = isActive && forkDraft ? forkDraft.parentId : null;
          const onScreen = isActive && !settingsOpen && !forkDraft ? threadId : null;
          const threadDrafts = rows
            .flatMap((row) => [row.thread, ...under(row)])
            .filter((thread) => thread.id !== onScreen && drafts.has(threadDraft(thread.id))).length;
          return (
            <Section
              key={project.id}
              project={project}
              rows={rows}
              threadId={isActive ? threadId : null}
              settingsOpen={settingsOpen}
              drafting={drafting}
              home={isActive && !threadId && !settingsOpen}
              folded={folded.includes(project.id)}
              all={unfolded[project.id] ?? false}
              forksFolded={forksFolded}
              homeDraft={drafts.get(newDraft(project.id))}
              threadDrafts={threadDrafts}
              menuOpen={menuFor === project.id}
              allFolded={allFolded}
              onToggle={() =>
                fold(folded.includes(project.id) ? folded.filter((id) => id !== project.id) : [...folded, project.id])
              }
              onToggleAll={() => setUnfolded((was) => ({ ...was, [project.id]: !(was[project.id] ?? false) }))}
              archived={archived}
              showArchived={archivedShown[project.id] ?? false}
              onToggleArchived={() => setArchivedShown((was) => ({ ...was, [project.id]: !(was[project.id] ?? false) }))}
              rowOf={rowOf}
              onToggleForks={toggleForks}
              onMenu={(open) => setMenuFor(open ? project.id : null)}
              onNew={() => newIn(project.id)}
              onFoldOthers={() => fold(allIds.filter((id) => id !== project.id))}
              onFoldAll={() => fold(allIds)}
              onOpenAll={() => fold([])}
              onOpen={(id) => props.onOpen(project.id, id)}
              onDiscardDraft={() => props.onDiscardDraft(newDraft(project.id))}
            />
          );
        })}
      </div>

      <UpdatePill />
      <BrowsersLine />
      {props.usage && <UsageLine usage={props.usage} open={Boolean(props.usageOpen)} onToggle={() => props.onUsage?.()} />}
      <footer className="side-foot">
        <Status agents={agents} off={off ?? []} onOpen={props.onSettings} />
        {phoneOn && (
          <button type="button" className="rb phone-on" aria-label="Phone: on" title="Your phone can reach these threads" onClick={props.onPhone ?? props.onSettings}>
            <Icon name="phone" />
          </button>
        )}
        <button
          type="button"
          className="rb"
          aria-label="Settings"
          aria-current={settingsOpen ? "page" : undefined}
          title={`Settings  ${keys("⌘,")}`}
          onClick={props.onSettings}
        >
          <Icon name="sliders" />
          {!settingsOpen && <CliUpdateDot />}
        </button>
        <button
          type="button"
          className="rb"
          aria-label={theme === "dark" ? "Switch to light theme" : "Switch to dark theme"}
          onClick={props.onToggleTheme}
        >
          <Icon name={theme === "dark" ? "sun" : "moon"} />
        </button>
      </footer>
      <ResizeHandle panel={SIDEBAR} edge="right" label="Resize projects" showing={props.showing} />
      {rowMenu && menuThreads.length > 0 && (
        <RowMenu
          lines={menuLines()}
          title={menuThreads.length > 1 ? `${menuThreads.length} threads` : undefined}
          label={nameById(rowMenu.target) ?? "Thread"}
          at={rowMenu.at}
          flip={rowMenu.flip}
          keyboard={rowMenu.keyboard}
          onPick={pickAction}
          onClose={closeRowMenu}
        />
      )}
    </aside>
  );
}
