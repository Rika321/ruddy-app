// Shapes the flat list of thread items into what the thread view draws:
// one turn per prompt, with the agent's steps apart from its final answer.

import { isBusy } from "./format.ts";
import type { Ask, Halt, Item, Question, Thread, ThreadSummary } from "./types";

export type UserItem = Extract<Item, { kind: "user" }>;
export type TextItem = Extract<Item, { kind: "text" }>;
/** Questions Codex asked in passing: it goes on without the answer. */
export type AskingItem = TextItem & { ask: Ask };
/** What the agent thought, with words. */
export type ThoughtItem = Extract<Item, { kind: "thought" }>;
export type ToolItem = Extract<Item, { kind: "tool" }>;
export type ApprovalItem = Extract<Item, { kind: "approval" }>;
export type NoticeItem = Extract<Item, { kind: "notice" }>;
/** Where Ruddy asked another agent for a part of the work. */
export type AskedItem = Extract<Item, { kind: "asked" }>;
/** What the agent left running when its turn ended. */
export type BackgroundItem = Extract<Item, { kind: "background" }>;
export type ChecklistItem = Extract<Item, { kind: "checklist" }>;
/** What a finished turn closes on. */
export type ClosingItem = TextItem | AskedItem | BackgroundItem;

export interface Turn {
  key: string;
  /** Null only for items that came before any prompt. */
  user: UserItem | null;
  /** Steps and interim notes. They stay where they are, in order, once the turn is over. */
  work: Item[];
  /** A plan the finished turn ended on. It is the answer then. */
  plan: ApprovalItem | null;
  /**
   * What a finished turn closes on, in order: the answer's text, the agents Ruddy asked as it said
   * so, and what it left running in the background.
   */
  closing: ClosingItem[];
  /** Closing notices, such as an error or "Stopped.". */
  tail: NoticeItem[];
  /** The agent is still on this turn, or waiting on the user. */
  live: boolean;
  startedAt: number;
  /**
   * When the agent's turn began. A message it read along the way is drawn as a turn of its own,
   * but the agent's turn began with the message that came before it.
   */
  since: number;
  endedAt: number;
}

/** A message sent now that the agent has been handed and has not read yet. It shows at the end of the thread. */
export type UnreadItem = UserItem & { followUp: "queued" };

export function isUnread(item: Item): item is UnreadItem {
  return item.kind === "user" && item.followUp === "queued" && !isChange(item);
}

/**
 * A change of the team made while Ruddy worked (`team.rs` `CHANGE`). No message of yours: it is
 * never queued over the box nor changed there, and shows in the turn it was made in.
 */
export function isChange(item: Item): boolean {
  return item.kind === "user" && item.by === "change";
}

/** Resume: Ruddy has the agent go on where it was stopped. No message of yours, it shows none. */
export function isResume(item: Item): boolean {
  return item.kind === "user" && item.by === "resume";
}

/** A message that waits over the composer: queued for the end of the turn, or never sent. */
export type WaitingItem = UserItem & { followUp: "held" | "notSent" };

export function isWaiting(item: Item): item is WaitingItem {
  return item.kind === "user" && (item.followUp === "held" || item.followUp === "notSent") && !isChange(item);
}

export function isAsking(item: Item): item is AskingItem {
  return item.kind === "text" && Boolean(item.ask?.questions.length);
}

/** Messages nobody wrote as an answer: a loop's, a team's reports and changes, Resume. */
const NO_ANSWER = new Set(["loop", "team", "change", "resume"]);

/**
 * The questions asked in passing that nobody has answered, by item id. The next message is the
 * answer. One the agent reads late moves down past what was asked since, so it answers only what
 * had been asked when it was sent.
 */
export function openAsks(items: readonly Item[]): Set<string> {
  const open = new Set<string>();
  let answered = -Infinity;
  for (let index = items.length - 1; index >= 0; index--) {
    const item = items[index];
    if (item.kind === "user" && item.followUp !== "notSent" && !NO_ANSWER.has(item.by ?? "")) answered = Math.max(answered, item.at);
    else if (isAsking(item) && item.at > answered) open.add(item.id);
  }
  return open;
}

/** The message that answers questions asked in passing. `named`: each answer goes under its question, where one alone would not say which it answers. */
export function askReply(questions: readonly Question[], answers: readonly string[], named: boolean): string {
  if (!named) return answers.join("\n");
  return questions.map(({ question }, index) => `${question}\n${answers[index]}`).join("\n\n");
}

/** What Claude Code's turn ends on when it gives way to a message sent while it wrote (`runner.rs` `CUT_SHORT`). */
export const CUT_SHORT_NOTICE = "Cut short to take your message.";

/** What a turn says where a step was left running in the background for a message sent now (`runner.rs` `LEFT_RUNNING`). */
export const LEFT_RUNNING_NOTICE = "Left a step running in the background to take your message.";

/**
 * Whether a message joined a turn already under way. Use Codex's confirmation when available.
 * A step, an approval, or a notice that the agent made way for the message also signals ongoing work.
 */
function readMidTurn(before: Item | undefined, sameTurn: boolean): boolean {
  if (!before) return false;
  if (sameTurn) return true;
  // A turn the agent began itself is on before it has said anything.
  if (before.kind === "tool" || before.kind === "checklist" || before.kind === "user" || before.kind === "woke") return true;
  if (before.kind === "notice") return before.text === CUT_SHORT_NOTICE || before.text === LEFT_RUNNING_NOTICE;
  return before.kind === "approval" && !before.plan;
}

/**
 * The newest checklist of the turn under way. A message the agent read along the way starts a
 * part of its own, and the checklist, updated in place, stays in the part it began in.
 */
export function liveChecklist(turns: Turn[]): ChecklistItem | undefined {
  for (let index = turns.length - 1; index >= 0 && turns[index].live; index--) {
    const { work } = turns[index];
    for (let at = work.length - 1; at >= 0; at--) {
      const item = work[at];
      if (item.kind === "checklist") return item;
    }
  }
  return undefined;
}

export function toTurns(thread: Thread): Turn[] {
  const chunks: { key: string; at: number | null; user: UserItem | null; rest: Item[]; joins: boolean }[] = [];
  let before: Item | undefined;
  const carried = thread.carried ?? 0;
  for (const [index, item] of thread.items.entries()) {
    // A fork's own first message starts a turn of its own: what came before it was copied from
    // another thread, and a turn there that was cut short for a message went on there.
    if (index === carried && carried > 0) before = undefined;
    // Drawn apart until the agent reads them and they take their place: what was sent now
    // under the turn the agent is on, what is queued or was never sent over the composer.
    if (isUnread(item) || isWaiting(item)) continue;
    // A change of the team is a line among the steps of the turn it was made in, read or not.
    if (isChange(item)) {
      if (chunks.length === 0) chunks.push({ key: `lead-${thread.id}`, at: null, user: null, rest: [], joins: false });
      chunks[chunks.length - 1].rest.push(item);
      continue;
    }
    // A turn the agent began itself, once what it left in the background had ended: no message heads it.
    if (item.kind === "woke") {
      chunks.push({ key: item.id, at: item.at, user: null, rest: [], joins: false });
    } else if (item.kind === "user") {
      const previous = chunks[chunks.length - 1]?.user;
      // Older Codex history uses the last completed turn to identify follow-ups after a progress update.
      const sameCodexTurn = thread.agent === "codex" && before?.kind === "text" && item.after !== undefined && item.after === previous?.after;
      const joins = readMidTurn(before, item.steered ?? sameCodexTurn);
      chunks.push({ key: item.id, at: item.at, user: item, rest: [], joins });
    } else {
      if (chunks.length === 0) chunks.push({ key: `lead-${thread.id}`, at: null, user: null, rest: [], joins: false });
      chunks[chunks.length - 1].rest.push(item);
    }
    before = item;
  }

  // The turn the agent is on starts at its first message, not at one it read along the way:
  // every part of it is live while it works.
  let first = chunks.length - 1;
  while (first > 0 && chunks[first].joins) first--;
  const busy = isBusy(thread);
  let since = thread.createdAt;

  return chunks.map(({ key, at, user, rest, joins }, index) => {
    const last = index === chunks.length - 1;
    const live = busy && index >= first;

    let end = rest.length;
    while (end > 0 && rest[end - 1].kind === "notice") end--;
    let start = end;
    // Until the turn is over, no text counts as the answer yet. An agent Ruddy asked while
    // it answered stays with the answer, where it was asked, and so does what it left running.
    if (!live) while (start > 0 && isClosing(rest[start - 1])) start--;
    // A plan nobody carried out is the last thing the agent said: not yet, or never answered.
    // So is a step the user denied, where the agent ended its turn on it (Antigravity does).
    const ending = !live && start === end && start > 0 ? rest[start - 1] : null;
    const plan = ending?.kind === "approval" && (ending.plan || ending.state === "denied") ? ending : null;

    const startedAt = at ?? rest[0]?.at ?? thread.createdAt;
    if (!joins) since = startedAt;
    const lastAt = rest.length > 0 ? rest[rest.length - 1].at : startedAt;
    return {
      key,
      user,
      work: rest.slice(0, plan ? start - 1 : start),
      plan,
      closing: rest.slice(start, end) as ClosingItem[],
      tail: rest.slice(end) as NoticeItem[],
      live,
      startedAt,
      since,
      endedAt: last ? Math.max(lastAt, thread.lastActiveAt) : lastAt,
    };
  });
}

function isClosing(item: Item): item is ClosingItem {
  return item.kind === "text" || item.kind === "asked" || item.kind === "background";
}

/**
 * A turn's closing run as it is drawn: stretches of text, of agents that were asked, and of what
 * was left running in the background. Questions asked in passing are each a card of their own.
 */
export type ClosingRow =
  | { kind: "text"; key: string; items: TextItem[] }
  | { kind: "ask"; key: string; items: [AskingItem] }
  | { kind: "asked"; key: string; items: AskedItem[] }
  | { kind: "background"; key: string; items: BackgroundItem[] };

export function groupClosing(items: ClosingItem[]): ClosingRow[] {
  const rows: ClosingRow[] = [];
  for (const item of items) {
    const previous = rows[rows.length - 1];
    if (isAsking(item)) rows.push({ kind: "ask", key: item.id, items: [item] });
    else if (previous?.kind === item.kind) (previous.items as ClosingItem[]).push(item);
    else if (item.kind === "text") rows.push({ kind: "text", key: item.id, items: [item] });
    else if (item.kind === "asked") rows.push({ kind: "asked", key: item.id, items: [item] });
    else rows.push({ kind: "background", key: item.id, items: [item] });
  }
  return rows;
}

/** What a turn that was stopped ends on, whichever agent it is (`model.rs` `STOPPED`). */
export const STOPPED_NOTICE = "Stopped.";

/** Whether a thread's summary says its last turn was stopped. */
export function wasStopped(thread: { status: string; preview: string }): boolean {
  return thread.status === "idle" && thread.preview.trim() === STOPPED_NOTICE;
}

/** What a stop says where Ruddy has not kept what it cut off: that there was one. */
const BARE: Halt = { ms: 0 };

/** The stop a thread stands at (`Thread::halted` in model.rs): none while it works, or once it went on. */
export function haltOf(thread: Pick<Thread, "status" | "items">): Halt | null {
  if (thread.status !== "idle") return null;
  for (let at = thread.items.length - 1; at >= 0; at--) {
    const item = thread.items[at];
    // What was never sent waits over the box, and does not carry the thread on.
    if (item.kind === "user" && item.followUp) continue;
    return item.kind === "notice" && item.text === STOPPED_NOTICE ? (item.halt ?? BARE) : null;
  }
  return null;
}

/** The same, from a thread's summary. */
export function stoppedAt(thread: Pick<ThreadSummary, "status" | "preview" | "stopped">): Halt | null {
  if (thread.status !== "idle") return null;
  return thread.stopped ?? (wasStopped(thread) ? BARE : null);
}

/** The agents a thread asked for that your stop paused, which its Resume all takes along (`team::paused`). */
export function pausedBy(threads: Record<string, ThreadSummary>, lead: string): ThreadSummary[] {
  return Object.values(threads)
    .filter(({ asked, archived, ...thread }) => asked?.by === lead && asked.stopped === "user" && !asked.restarting && !archived && stoppedAt(thread))
    .sort((a, b) => a.createdAt - b.createdAt);
}

/** What a stop interrupted: a command speaks for itself (`npm test`), any other step needs its verb ("Read" `shop.ts`). */
export function duringOf(halt: Halt): { verb: string | null; words: string; code: boolean } | null {
  if (!halt.during) return null;
  const { verb, detail, code } = stepLabel(halt.during);
  if (!code || !detail) return { verb: null, words: halt.during, code: false };
  return { verb: verb === "Ran" ? null : verb, words: detail, code: true };
}

/**
 * The message whose turn was stopped, for a fork cut before it: the last one you wrote, though the
 * turn may have been resumed since. None where the turn began on something nobody wrote.
 */
export function stoppedMessage(turns: Pick<Turn, "user">[]): UserItem | null {
  for (let at = turns.length - 1; at >= 0; at--) {
    const { user } = turns[at];
    if (user && isResume(user)) continue;
    return user && user.by !== "team" && user.by !== "loop" ? user : null;
  }
  return null;
}

/** What a thread that was at work says once Ruddy opens again (`store.rs` `CLOSED`). */
export const CLOSED_NOTICE = "Ruddy was closed while this was running.";

/** Whether a thread's summary says its last turn ended because Ruddy closed, not because it was done. */
export function wasClosed(thread: { status: string; preview: string }): boolean {
  return thread.status === "idle" && thread.preview.trim() === CLOSED_NOTICE;
}

/** A length of time in one unit, for a row with little room: `40s`, `3m`, `2h`. */
export function brief(ms: number): string {
  const total = Math.max(0, Math.floor(ms / 1000));
  if (total < 60) return `${total}s`;
  if (total < 3600) return `${Math.floor(total / 60)}m`;
  return `${Math.floor(total / 3600)}h`;
}

/**
 * A step in which Ruddy answered an agent's request: the app words it so once the answer is
 * given (team.rs). `[1]` is Allowed or Denied, `[2]` the agent's name, `[3]` what it asked for.
 */
export function answerStep(tool: ToolItem): RegExpExecArray | null {
  return tool.name === "Bash" ? /^(Allowed|Denied) (\S+): (.+)$/.exec(tool.summary) : null;
}

/**
 * A turn's work as the thread draws it: each note the agent wrote along the way, with the steps it
 * took after it, or steps with no note before them. What it thought sits among them, in `lines`,
 * and is not one of its steps. Anything else keeps a place of its own, in order.
 */
export type WorkPart =
  | { kind: "note"; key: string; note: TextItem | null; tools: ToolItem[]; lines: (ToolItem | ThoughtItem)[] }
  | { kind: "ask"; key: string; item: AskingItem }
  | { kind: "item"; key: string; item: Exclude<Item, ToolItem | TextItem | ThoughtItem> };

export function partsOf(items: Item[]): WorkPart[] {
  const parts: WorkPart[] = [];
  for (const item of items) {
    const last = parts[parts.length - 1];
    if (isAsking(item)) parts.push({ kind: "ask", key: item.id, item });
    else if (item.kind === "text") parts.push({ kind: "note", key: item.id, note: item, tools: [], lines: [] });
    else if (item.kind !== "tool" && item.kind !== "thought") parts.push({ kind: "item", key: item.id, item });
    else if (last?.kind === "note") {
      last.lines.push(item);
      if (item.kind === "tool") last.tools.push(item);
    } else parts.push({ kind: "note", key: item.id, note: null, tools: item.kind === "tool" ? [item] : [], lines: [item] });
  }
  return parts;
}

type Kind = "read" | "change" | "run" | "search" | "web" | "helper" | "shot" | "browser" | "page" | "app" | "lookup" | "other";

const KINDS: Record<string, Kind> = {
  Read: "read",
  Edit: "change",
  MultiEdit: "change",
  Write: "change",
  NotebookEdit: "change",
  Bash: "run",
  Grep: "search",
  Glob: "search",
  WebFetch: "web",
  WebSearch: "web",
  Task: "helper",
  Agent: "helper",
  Artifact: "page",
  ToolSearch: "lookup",
  // A step an agent took in an app on the computer that Ruddy let go ahead (apps.rs).
  App: "app",
};

/** Tools from other servers go by many names, so one that takes screenshots is known by its name saying so. */
export function takesScreenshots(name: string): boolean {
  return /screenshot/i.test(name);
}

/** The user's own Chrome (chrome.rs): its tools, as the browser step each is most like. */
const CHROME_STEPS: Record<string, string> = {
  computer: "click",
  form_input: "fill_form",
  javascript_tool: "evaluate",
  read_console_messages: "console_messages",
  upload_image: "file_upload",
};

/**
 * What a browser tool does, from its name: `navigate` for `mcp__ruddy-browser__browser_navigate`.
 * Null for any other tool. The browser Ruddy gives each run (browser.rs) names its tools this way,
 * and so does one the user set up themself. The user's own Chrome names them otherwise.
 */
export function browserStep(name: string): string | null {
  const chrome = /^mcp__claude-in-chrome__([a-z_]+)$/.exec(name)?.[1];
  if (chrome) return CHROME_STEPS[chrome] ?? chrome;
  return /^mcp__.+__browser_([a-z_]+)$/.exec(name)?.[1] ?? null;
}

function kindOf(name: string): Kind {
  return KINDS[name] ?? (takesScreenshots(name) ? "shot" : browserStep(name) ? "browser" : "other");
}

const plural = (n: number, one: string, many = `${one}s`) => `${n} ${n === 1 ? one : many}`;

const PHRASES: Record<Kind, (n: number) => string> = {
  read: (n) => `read ${plural(n, "file")}`,
  change: (n) => `changed ${plural(n, "file")}`,
  run: (n) => `ran ${plural(n, "command")}`,
  search: (n) => `ran ${plural(n, "search", "searches")}`,
  web: (n) => `used the web ${plural(n, "time")}`,
  helper: (n) => `started ${plural(n, "helper")}`,
  shot: (n) => `took ${plural(n, "screenshot")}`,
  browser: (n) => `used the browser ${plural(n, "time")}`,
  lookup: () => "looked up tools",
  page: (n) => `used artifacts ${plural(n, "time")}`,
  app: (n) => `used ${plural(n, "app")}`,
  other: (n) => `used ${plural(n, "tool")}`,
};

/** One line for a run of steps, naming its two most common kinds: "Read 3 files and ran 2 commands". */
export function summarize(tools: ToolItem[]): string {
  const seen = new Map<Kind, Set<string>>();
  for (const tool of tools) {
    const kind = kindOf(tool.name);
    if (!seen.has(kind)) seen.set(kind, new Set());
    // Files are counted once however often they were touched; everything else counts each use.
    // Apps are counted once too, however many steps were taken in each.
    seen.get(kind)!.add(kind === "read" || kind === "change" ? tool.summary : kind === "app" ? (tool.app ?? tool.summary) : tool.id);
  }
  const top = [...seen.entries()]
    .map(([kind, set]) => ({ kind, count: set.size }))
    // Looking up tools is only named when a run did nothing else.
    .sort((a, b) => Number(a.kind === "lookup") - Number(b.kind === "lookup") || b.count - a.count)
    .slice(0, 2);
  const text = top.map(({ kind, count }) => PHRASES[kind](count)).join(" and ");
  return text.charAt(0).toUpperCase() + text.slice(1);
}

/** How the backend opens each step's summary, and whether what follows is code or a path. */
const VERBS: [string, boolean][] = [
  // What the browser's steps say (browser.rs). These come first: some open like the plainer ones below.
  // "Opened an artifact" is a whole step of its own, not an address that was opened.
  ["Opened an artifact ", false],
  ["Opened a tab ", true],
  ["Opened ", true],
  ["Read the page ", true],
  ["Read the console ", true],
  ["Read the network requests ", true],
  ["Took a screenshot of ", false],
  ["Took a screenshot ", true],
  ["Clicked ", false],
  ["Double-clicked ", false],
  ["Typed in ", false],
  ["Filled in ", false],
  // A step in an app on the computer (apps.rs): the app's name is not code.
  ["Pressed a key in ", false],
  ["Pressed ", true],
  ["Pointed at ", false],
  ["Picked from ", false],
  ["Dragged ", false],
  ["Dropped onto ", false],
  ["Waited for ", false],
  ["Resized the page to ", true],
  ["Switched the page to ", false],
  ["Ran a script on the page ", true],
  ["Searched the page for ", false],
  ["Used the browser to ", false],
  ["Edited ", true],
  ["Wrote ", true],
  ["Read ", true],
  ["Ran ", true],
  ["Searched the web for ", false],
  ["Searched for ", true],
  ["Fetched ", true],
  ["Started a helper: ", false],
  ["Published ", false],
  ["Used ", true],
];

export interface StepLabel {
  verb: string;
  detail: string;
  /** The detail is a path, command or pattern, so it is set in the code font. */
  code: boolean;
  /** Words after the detail, in the plain font: "in your Chrome". */
  after?: string;
}

/** How a step in the user's own Chrome ends (chrome.rs). */
const IN_CHROME = " in your Chrome";

export function stepLabel(summary: string): StepLabel {
  // "Opened example.com in your Chrome": the address in the code font, the rest not.
  if (summary.endsWith(IN_CHROME) && summary.length > IN_CHROME.length) {
    const label = stepLabel(summary.slice(0, -IN_CHROME.length));
    return label.detail ? { ...label, after: IN_CHROME.trim() } : { verb: summary, detail: "", code: false };
  }
  // A step with nothing to add says only what it did: "Read the page" is not "Read" and a file.
  if (VERBS.some(([verb]) => summary === verb.trimEnd())) return { verb: summary, detail: "", code: false };
  for (const [verb, code] of VERBS) {
    if (summary.startsWith(verb) && summary.length > verb.length) {
      return { verb: verb.trim().replace(/:$/, ""), detail: summary.slice(verb.length), code };
    }
  }
  return { verb: summary, detail: "", code: false };
}

/** `12s`, `3m 05s`, `1h 02m`. */
export function elapsed(ms: number): string {
  const total = Math.max(0, Math.round(ms / 1000));
  const two = (n: number) => String(n).padStart(2, "0");
  const hours = Math.floor(total / 3600);
  const minutes = Math.floor(total / 60) % 60;
  if (hours > 0) return `${hours}h ${two(minutes)}m`;
  if (minutes > 0) return `${minutes}m ${two(total % 60)}s`;
  return `${total}s`;
}

/** The time of day, with the date in front when it was not today. */
export function clock(at: number, now = Date.now()): string {
  const date = new Date(at);
  const time = date.toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
  if (date.toDateString() === new Date(now).toDateString()) return time;
  return `${date.toLocaleDateString([], { month: "short", day: "numeric" })}, ${time}`;
}
