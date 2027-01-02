// Mirrors src-tauri/src/model.rs, git.rs and agents.rs.

export type Status = "idle" | "working" | "waiting" | "failed";

export interface Project {
  id: string;
  name: string;
  path: string;
  addedAt: number;
}

/** A folder the user has run Claude Code in, offered on the start screen. `at` is when, in ms (0 if not known). */
export interface RecentFolder {
  path: string;
  name: string;
  at: number;
}

/** `elsewhere`: answered on the phone, which was asked as well. */
/** Questions an agent asks the user, and the answers once given: one per question, in order. */
export interface Ask {
  questions: Question[];
  answers?: string[];
}

export interface Question {
  question: string;
  /** A short label for it, a word or two. */
  header: string;
  multiSelect: boolean;
  options: { label: string; description: string; preview?: string }[];
}

export type ApprovalState = "pending" | "allowed" | "alwaysAllowed" | "denied" | "expired" | "elsewhere";
/** How something the agent left running in the background stands. */
export type BackgroundState = "running" | "done" | "failed" | "stopped";

/** `file` goes by its path (a song, a video, a file too big to send): the agent opens it from disk. */
export type AttachmentKind = "image" | "pdf" | "text" | "file";

/** A file sent along with a message. */
export interface Attachment {
  kind: AttachmentKind;
  name: string;
  /** `image/png`, `application/pdf`, `text/plain` and so on. */
  mediaType: string;
  /** Base64 for images and PDFs; the text itself for text; the absolute path for a file. */
  data: string;
  /** A few words for the card, e.g. "3 pages". */
  detail: string;
  /** A small preview of an image, as a data URL. */
  thumb: string | null;
}

/**
 * What a sent message keeps of an attachment: enough to show it. The whole of it is
 * kept apart, and comes back from `api.messageAttachments`.
 */
export type AttachmentRef = Pick<Attachment, "kind" | "name" | "detail" | "thumb"> & {
  /** A text's first few lines, for its card. Missing on messages sent before cards had them. */
  preview?: string;
};

/**
 * A message sent while the agent worked. `queued`: sent now, handed to the agent, which has not
 * read it yet. `held`: queued, kept until the turn ends and then sent as the next one. `notSent`:
 * the run ended first, or it was taken back to be changed.
 */
export type FollowUp = "queued" | "held" | "notSent";

/** A step's counts, shown at the end of its line (details.rs). Only what the step has is set. */
export interface Marks {
  added?: number;
  removed?: number;
  lines?: number;
  found?: number;
  steps?: number;
}

/** A command a step ran (outputs.rs). What it printed is kept apart: `api.stepOutput`. */
export interface Ran {
  /** The whole command, as the agent ran it. */
  command: string;
  /** The code it left with, where its agent said. */
  code?: number;
  /** How long it ran, in milliseconds. */
  ms?: number;
  stopped?: boolean;
  /** How much of what it printed is kept, in bytes. None: nothing. */
  bytes?: number;
  /** Only the end of what it printed was kept. */
  cut?: boolean;
}

/** A picture a step returned. The app keeps it as a file; the step carries only this much of it. */
export interface Picture {
  /** Its file name in the thread's pictures folder. */
  file: string;
  /** `image/png`, `image/jpeg` and so on. */
  mediaType: string;
  /** In pixels. 0 when the size could not be read. */
  width: number;
  height: number;
  bytes: number;
}

/** Something a step made that the Page tab can show. */
export type Page =
  /** A Claude artifact the agent published, at its claude.ai address. */
  | { kind: "artifact"; url: string; title: string | null; version: number | null }
  /** An HTML or SVG file the agent wrote, by its full path. */
  | { kind: "file"; path: string }
  /** A document the agent wrote for the user to read, such as Antigravity's walkthrough, as it was written. */
  | { kind: "doc"; title: string; path: string; text: string };

/** Where a step on an agent's checklist stands. */
export type TodoState = "pending" | "in_progress" | "done";

/** One of the steps on an agent's checklist. */
export interface Todo {
  title: string;
  status: TodoState;
}

export type Item =
  | {
      kind: "user";
      id: string;
      at: number;
      text: string;
      attachments?: AttachmentRef[];
      /** Set on a message sent while the agent was working, until the agent reads it. */
      followUp?: FollowUp;
      /** Codex accepted the message into a turn already in progress. */
      steered?: boolean;
      /** Where the agent's own record stood before this message's turn: a fork can be cut here. Missing on a first turn. */
      after?: string;
      /** Codex's id of the turn the message started or joined. Missing on older messages, and with other agents. */
      turnId?: string;
      /** A command of Ruddy's own the message was sent under, as it was typed: `/loop 10m`. The agent got the words, not this. */
      lead?: string;
      /**
       * Who sent it, when that was not you: `loop` for a message the thread's loop sent again,
       * `ruddy` for the brief Ruddy wrote an agent it asked, `team` for the reports of agents that
       * finished (`about` names their threads), `change` for a change of the team made while Ruddy
       * worked, which tells it so, `resume` for Resume, which shows no message.
       */
      by?: string;
      /** With `by: "phone"`: the device it came from, as Ruddy names it ("iPhone"). */
      device?: string;
      /** With `by: "team"`: the threads of the agents whose reports these are. */
      about?: string[];
      /** What was different about the team for this message's turn, a few words each: `dsh:+ makes pictures`. */
      teamNote?: string[];
      /** The whole team the message went out with, agent by agent, to show with `teamNote`. Older messages have none. */
      teamShown?: TeamShown[];
    }
  /** `ask`: questions the agent asked in passing (Codex), which `text` says in words. Your next message is the answer. */
  | { kind: "text"; id: string; at: number; text: string; ask?: Ask }
  /** What the agent thought; `ms`: about how long. Empty `text` when it came without words; `redacted`: its words were kept back. */
  | { kind: "thought"; id: string; at: number; text: string; ms?: number; redacted?: boolean }
  | {
      kind: "tool";
      id: string;
      at: number;
      name: string;
      summary: string;
      state: "running" | "ok" | "error";
      /** What the step returned to look at: a screenshot, or an image file it read. */
      pictures?: Picture[];
      /** Local paths of the files this step delivered to the user. */
      sentFiles?: string[];
      /** A page the step published or wrote, to open in the Page tab. */
      page?: Page;
      /** The app on the computer the step was taken in, by name. */
      app?: string;
      /** A command: what it was, and how it ended. What it printed is read when its card opens. */
      run?: Ran;
      /** What opening the step shows, counted (details.rs). */
      marks?: Marks;
    }
  | {
      kind: "approval";
      id: string;
      at: number;
      tool: string;
      title: string;
      detail: string;
      canAlways: boolean;
      /** The agent is asking to go ahead with a plan, not to use a tool. */
      plan: boolean;
      /** What the "always" answer is called, when it is not a rule saved for the project. */
      alwaysLabel?: string;
      /** What the "always" answer does, when that needs saying. Words between backticks are code. */
      alwaysNote?: string;
      /** What saying yes does, when the request itself does not say. Words between backticks are code. */
      note?: string;
      /** The app on the computer it asks to use, by name: then yes lets it use the app for the thread. */
      app?: string;
      /** Not a step to allow: questions for the user, answered by picking (Claude's AskUserQuestion). */
      ask?: Ask;
      state: ApprovalState;
    }
  /** `halt`: what a stop cut off, on the "Stopped." a turn ended on. */
  | { kind: "notice"; id: string; at: number; text: string; halt?: Halt }
  /** Ruddy asked another agent for a part of the work here: `thread` is that agent's own thread. */
  | { kind: "asked"; id: string; at: number; thread: string; name: string; agent: string }
  /**
   * A command or helper the agent left running when its turn ended (`runner.rs`). `at` is when the
   * turn ended, `since` when the work began, `task` the agent's own id for it.
   */
  | {
      kind: "background";
      id: string;
      at: number;
      task: string;
      what: string;
      command?: string;
      since: number;
      state: BackgroundState;
      endedAt?: number;
    }
  /** The agent began a turn of its own, with no message: work it left in the background had ended. */
  | { kind: "woke"; id: string; at: number }
  /** The steps the agent set out for its work, as it last ticked them off: one a turn (Antigravity's, Grok Build's). */
  | { kind: "checklist"; id: string; at: number; steps: Todo[] };

/** What a stop cut off: the thread is a checkpoint to go on from there (model.rs). */
export interface Halt {
  /** The step the agent was on, by its id, and as the thread words it. Neither when it was on none. */
  step?: string;
  during?: string;
  /** How long that step had run, or without one the turn. 0 for a stop from before Ruddy kept it. */
  ms: number;
  /** Stop was pressed twice: the agent was ended at once. */
  forced?: boolean;
  /** The thread went on from here since. */
  resumed?: boolean;
}

/** Stop was pressed, and the agent is ending its turn. Pressed again, it is ended at once. */
export interface Stopping {
  step?: string;
  forced?: boolean;
}

export interface ThreadSummary {
  id: string;
  projectId: string;
  title: string;
  agent: string;
  parentId: string | null;
  parentTitle: string | null;
  /** The parent's message this fork was cut before. Null for a fork of the whole thread. */
  forkedAt?: string | null;
  createdAt: number;
  lastActiveAt: number;
  /** When you last sent a message in this thread. */
  lastPromptAt?: number;
  status: Status;
  preview: string;
  /** Listed under Pinned, above the projects. */
  pinned?: boolean;
  /** Out of the projects column until it is brought back. */
  archived?: boolean;
  /** Something happened in it that has not been seen. */
  unread?: boolean;
  /** The agent has said what its session is called: its id can be copied. */
  session?: boolean;
  /** The agent's own command can carry it on in Terminal. */
  terminal?: boolean;
  /** Ruddy leads it: it may ask other agents for parts of the work. */
  ruddy?: boolean;
  /** Ruddy asked for it from another thread: that thread, and the short name it goes by there. */
  asked?: Asked | null;
  /** The model it ran on last, as the agent names it. */
  model?: string | null;
  /** The step it is on, while it works. */
  now?: string | null;
  /** The approval it waits on, to be answered from the thread that asked for it. */
  wants?: Wants | null;
  /** When the turn it is on began, and how long its last finished turn took, in ms. */
  since?: number | null;
  took?: number | null;
  /** The pictures of its last turn's steps, newest last, six at most. */
  shots?: Picture[];
  /** How many of the things its agent left running in the background still run. */
  background?: number;
  /** Its last message came from the phone. */
  phone?: boolean;
  /** The stop it stands at, for Resume to go on from. */
  stopped?: Halt | null;
  stopping?: Stopping | null;
  /** Its agent no longer has the session: it can go on in a new one. */
  sessionLost?: boolean;
  /** When it was archived, in ms. */
  archivedAt?: number | null;
  /** Its command output and step details were removed to save space; the chat stays. */
  logsCleaned?: boolean;
}

/** Why a thread exists, when Ruddy asked for it. */
export interface Asked {
  /** The thread Ruddy leads. */
  by: string;
  /** What Ruddy calls it there: `art`, `tests`. */
  name: string;
  /** What it was asked to do, as Ruddy wrote it. */
  brief: string;
  /** How its last request was answered. */
  last?: Answered | null;
  /** The model, level and mode it was started with: its own box starts from them. */
  options?: RunOptions | null;
  /** Its step was stopped to start again on other options: it is at work, not done. */
  restarting?: boolean;
  /** Who stopped its last turn, if anyone did: `user`, or `ruddy` for the thread that asked. */
  stopped?: string | null;
  /** In the thread itself: the requests Ruddy answered, by id. */
  ruddy?: string[];
  /** In the thread itself: the request Ruddy was last told of, and the one it left alone. */
  told?: string | null;
  left?: string | null;
  /** The same for the questions it asked in passing, by id: several can be open at once. */
  toldAsks?: string[];
  leftAsks?: string[];
}

/** How a request of an agent Ruddy asked was answered. */
export interface Answered {
  /** The request. */
  id: string;
  /** What it asked for, in a line: a command, a file. */
  what: string;
  allowed: boolean;
  /** Who answered: `ruddy`, or `you`. */
  by: string;
  /** It asked a question: it was answered or skipped, not allowed or denied. */
  question?: boolean;
  /** What Ruddy said when it denied. */
  why?: string | null;
  at: number;
}

/** An approval a thread waits on, or a question it has, enough of it to answer from elsewhere. */
export interface Wants {
  id: string;
  title: string;
  detail: string;
  canAlways: boolean;
  /** The app on the computer it asks to use, by name. */
  app?: string;
  /** The questions, where it asks some. */
  ask?: Ask | null;
  /**
   * They were asked in passing: the thread does not wait, and the answer is its next message. Once
   * it is done, they are here only while they are with Ruddy.
   */
  asyncAsk?: boolean;
  /**
   * Where it stands when Ruddy may answer it: with Ruddy, or left to you by a Ruddy that was
   * told of it and ended its turn. Left out, you are the one to answer.
   */
  with?: "ruddy" | "left";
}

/** What one agent is to Ruddy's team. */
export interface TeamMember {
  /** Ruddy may ask it. */
  on: boolean;
  /** What it is asked for, in the user's words: "writes code", "makes pictures". */
  tags: string[];
  /** The model and reasoning it runs on when asked. Null leaves the agent on its own settings. */
  model?: string | null;
  effort?: string | null;
  /** The line Ruddy reads about it, when the user wrote one. Left out, the tags joined. */
  reads?: string | null;
  /** Put before every brief Ruddy writes for it, when the user wrote one. Left out, Ruddy's usual words. */
  brief?: string | null;
  /** Full control: its own Full access whatever Ruddy's mode, and on Codex any app without asking. */
  full?: boolean;
  /** `fast` asks for the agent's fast output, where its model has one. Left out, standard. */
  speed?: "fast" | null;
}

/** Who Ruddy may ask and for what: the usual team (Settings), or one set for a thread or a turn. */
export interface Team {
  /** By agent: `claude`, `codex`, `agy`, `grok`, `dsh`, `pi`. */
  members: Record<string, TeamMember>;
  /** What Ruddy is told about handing work off, when the user changed it. */
  instructions?: string | null;
  /** What Ruddy is told about answering its workers' requests, when the user changed it. */
  answering?: string | null;
  /** What the manager is told when it picks the workers, when the user changed it. */
  assembleSystem?: string | null;
  /** What a fork's first message is given, when the user changed it. */
  forkNote?: string | null;
  /** Ruddy may answer what the agents it asked want allowed. It may unless this says false. */
  answers?: boolean;
}

/** Ruddy's usual words, for the Advanced view: what a text is when the user has not written one. */
export interface TeamWords {
  instructions: string;
  answering: string;
  /** With `{LISTED}` where the listed tags go. */
  assembleSystem: string;
  /** With `{agents}` where the agents asked in the other thread are named. */
  forkNote: string;
  /** All that is put before a message to Ruddy, around `{instructions}`, `{swarm}`, `{answering}` and `{call}`. */
  message: string;
  /** The same where Ruddy does not answer requests. */
  messageQuiet: string;
  /** All a worker is given, around `{title}`, `{start}` and `{brief}`. */
  handoff: string;
  /** By agent: what is put before a brief. */
  briefs: Record<string, string>;
}

/** What an agent is asked to draft of Ruddy's prompts, as `team_draft_prompts` takes it. */
export interface DraftAsk {
  agent: string;
  /** Null leaves the agent on its own. */
  model: string | null;
  effort: string | null;
  fast: boolean;
  /** The project the prompts are for, where they are for one: the agent is given a short look at it. */
  projectId: string | null;
  /** The prompts it may write, by key: `instructions`, `codex-brief`. */
  keys: string[];
  /** The goal, the rules and what the prompts say now. */
  text: string;
}

export interface Drafted {
  drafts: { key: string; text: string; why: string }[];
  ms: number;
}

/** What the Thread menu in the menu bar is told of the open thread. */
export interface OpenThreadMenu {
  pinned: boolean;
  unread: boolean;
  archived: boolean;
  busy: boolean;
  /** Stop was pressed: the next press forces it. */
  stopping: boolean;
  /** Resume can carry it on, with the agents it leads that were stopped too (`paused`). */
  stopped: boolean;
  paused: boolean;
  session: boolean;
  terminal: boolean;
}

export interface Thread {
  id: string;
  projectId: string;
  title: string;
  agent: string;
  sessionId: string | null;
  /** The model the agent said it ran on last, e.g. `claude-opus-5-5`. */
  model: string | null;
  /** The thread this one was forked from. */
  parentId: string | null;
  /** The parent's message this fork was cut before. */
  forkedAt?: string | null;
  /** How many of its first items came over from the parent. */
  carried?: number;
  createdAt: number;
  lastActiveAt: number;
  status: Status;
  items: Item[];
  /** The thread's loop, while it has one. */
  repeat?: Repeat | null;
  /** The thread's goal, while it has one. */
  goal?: Goal | null;
  /** What the thread has used and how full its context is, as its agent last said. */
  tokens?: Tokens | null;
  /** Since when Claude Code has been compacting the conversation, while it does. */
  compacting?: number | null;
  pinned?: boolean;
  archived?: boolean;
  unread?: boolean;
  /** Ruddy leads it. `own` is the team set for this thread alone, when one was; `now` the one in force for the turn under way. */
  team?: { own?: Team | null; now?: Team | null } | null;
  /** Ruddy asked for it from another thread. */
  asked?: Asked | null;
  /** Apps on the computer its agent may use without asking, allowed for this thread. */
  apps?: ComputerApp[];
  stopping?: Stopping | null;
  /** Its agent no longer has the session: it can go on in a new one. */
  sessionLost?: boolean;
  /** When it was archived, in ms. */
  archivedAt?: number | null;
  /** Its command output and step details were removed to save space; the chat stays. */
  logsCleaned?: boolean;
}

/** An app on the computer: what the agent named it by, and its name as people know it. */
export interface ComputerApp {
  id: string;
  name: string;
}

/** Whether Codex can use this Mac's apps itself, through ChatGPT.app (apps.rs). */
export interface CodexComputerUseStatus {
  ready: boolean;
  /** How it stands, in a few words: "Ready", "Needs ChatGPT.app". */
  label: string;
  /** Where it comes from, or what to do for it. */
  detail: string;
}

/** A phone that can reach Codex on this Mac. */
export interface PhoneDevice {
  id: string;
  name: string;
  model: string;
  platform: string;
  lastSeen: number | null;
}

/** A phone paired with Grok Build's remote control, known by its key. */
export interface GrokPhoneDevice {
  thumbprint: string;
  label: string;
  lastSeen: number | null;
}

/** A phone asking to pair with Grok Build, and the code of its request. */
export interface GrokPhoneApproval {
  challengeId: string;
  label: string;
  code: string;
}

/** The phone, as Settings shows it (`phone.rs`). */
export interface PhoneView {
  codex: boolean;
  claude: boolean;
  agy: boolean;
  grok: boolean;
  keepGoing: boolean;
  agyKeepGoing: boolean;
  /** Codex's remote control: off, starting, connecting, connected, errored, noServer, noCodex. */
  codexState: string;
  codexError: string | null;
  serverName?: string | null;
  serverVersion: string | null;
  cliVersion: string | null;
  devices: PhoneDevice[];
  updating: boolean;
  /** Claude Code threads the Claude app reaches now. */
  claudeThreads: number;
  claudeError: string | null;
  /** Antigravity's remote control: off, starting, connected, errored, noAgy. */
  agyState: string;
  agyError: string | null;
  /** The name the phone shows this computer by. */
  agyInstance: string | null;
  /** The link that opens this computer on a phone. Null on an account that pairs each phone with a code. */
  agyUrl: string | null;
  /** The account the phone has to be signed in to. */
  agyAccount: string | null;
  agyVersion: string | null;
  /** Turns it knows to be under way, those of other Antigravity processes (Ruddy's) among them. */
  agyActiveTurns: number;
  /** Grok Build's remote control: off, starting, connected, elsewhere, otherAccount, errored, noGrok. */
  grokState: string;
  grokError: string | null;
  /** The name the phone shows this computer by. */
  grokName: string | null;
  grokDevices: GrokPhoneDevice[];
  /** Phones asking to pair, for the user to let in or turn away. */
  grokApprovals: GrokPhoneApproval[];
  /** The account a take-over would enrol this computer under, when it is under another. */
  grokTakeOverAs: string | null;
}

/** A code to pair a phone with. */
export interface Pairing {
  code: string;
  expiresAt: number | null;
}

/** A link that opens this computer's Antigravity on a phone, and the code a Business account needs with it. */
export interface AgyPairing {
  url: string | null;
  code: string | null;
  pairingRequired: boolean;
}

/** How many tokens a thread has used, and how full its context is, as its agent last counted them. */
export interface Tokens {
  input: number;
  cached?: number;
  output: number;
  /** What the conversation took up at the agent's last reply, and the most the model takes. */
  context?: number;
  window?: number | null;
  /** Where the agent compacts the conversation by itself, when that is known. */
  compactsAt?: number | null;
}

/** One line of a Status or Usage card: a name and what it is, or a sentence on its own. */
export interface ReportRow {
  label?: string;
  value: string;
  /** How much of something is used, 0 to 100. Drawn as a bar. */
  percent?: number;
  /** When it starts again from nothing, in milliseconds since 1970. */
  resetsAt?: number;
}

export interface ReportSection {
  title: string;
  rows: ReportRow[];
}

/** The cards an agent is asked for: `/status`, `/usage`, `/context` and `/mcp`. */
export type ReportKind = "status" | "usage" | "context" | "mcp";

/** What an agent says of itself and of a thread, when asked for its status, its usage or its MCP servers. */
export interface Report {
  sections: ReportSection[];
  /** For the Context card: how full the thread is, and what fills it where the agent says. */
  context?: ContextFigures;
}

/** One part of what fills a thread's context, as the agent names it. */
export interface ContextPart {
  name: string;
  tokens: number;
  /** `buffer` is what the agent keeps free to compact in. */
  kind: "used" | "buffer";
}

/** How full a thread's context is: the count, and what fills it where the agent says (Claude Code). */
export interface ContextFigures {
  used: number;
  window?: number | null;
  compactsAt?: number | null;
  parts: ContextPart[];
  /** Who chose the window, where the agent says: Claude Code's `autocompactSource` (`settings` is the user, with /autocompact). */
  source?: string | null;
  /** Points the card offers to compact at, the largest first, where they depend on the model's window (Codex, Grok Build, Pi). */
  sizes?: number[];
}

/** A message Ruddy sends again on a timer until it is stopped. */
export interface Repeat {
  text: string;
  /** Seconds from one sending to the next. */
  every: number;
  /** When it is sent next, if the thread is idle then. */
  nextAt: number;
  /** How many times it has been sent, the first one counted. */
  runs: number;
  since: number;
  /** Why it is not counting down: `closed`, `stopped` or `failed`. */
  held?: string | null;
}

/** What the agent keeps working towards, as the agent itself reports it. */
export interface Goal {
  text: string;
  state: "active" | "paused" | "met" | "stuck";
  since: number;
  tokens: number;
  secs: number;
  /** Why it is paused or stuck. */
  note?: string | null;
}

/** What a message is besides its words, when Ruddy does something with it itself. */
export interface How {
  /** The command it was typed under, shown with it: `/loop 10m`. */
  lead?: string;
  /** Seconds between sendings: the message starts the thread's loop. */
  every?: number;
  /** Sent while the agent works, to wait for the turn to end and start the next one. */
  queue?: boolean;
  /** A command to be run now by an agent at work that takes one only where a message begins: the agent ends its turn for it. */
  cut?: boolean;
  /** The waiting message this one takes the place of: one that is sent after all, or was changed. */
  replaces?: string;
  /** In a thread Ruddy leads: the team for this message's turn, when it is not the usual one. */
  team?: Team;
  /**
   * `thread` keeps `team` for the thread's later turns too; `usual` puts the thread back on the
   * usual team, which it then follows as it changes. Left out, it is for this turn only.
   */
  teamScope?: "turn" | "thread" | "usual";
  /** What is different about `team`, to show with the message: `dsh:+ makes pictures`. */
  teamNote?: string[];
  /** The whole of `team`, as the message shows it, when it carries a `teamNote`. */
  teamShown?: TeamShown[];
  /** The agent no longer has the thread's session: start a new one for this message, from a summary. */
  freshSession?: boolean;
}

/** One agent as a message's team had it: whether it was asked, for what, and on which model. */
export interface TeamShown {
  agent: string;
  on: boolean;
  tags?: string[];
  /** The model, reasoning and speed it was given, in words: "Opus 5.5 · Max". Left out, its own. */
  model?: string;
  /** Full control: its own Full access, and on Codex any app without asking. */
  full?: boolean;
}

/** A fork before it is sent: what it would start with, and the message it is cut before. */
/** What an export saved: the file, the same put shortly (`~/…`), and the app that opens it. */
export interface Saved {
  path: string;
  shown: string;
  app: string | null;
}

export interface ForkDraft {
  /** The thread as the fork would have it: its items up to the cut. */
  thread: Thread;
  /** The message the fork is cut before, to send as it is or changed. Empty for a fork of everything. */
  text: string;
  /** What that message carried, files and pastes, to go back in the box with it. */
  attachments: Attachment[];
  /** The message the cut fell before, when it fell before one. */
  at: string | null;
}

export interface ThreadEvent {
  summary: ThreadSummary;
  thread: Thread;
}

export interface AppData {
  projects: Project[];
  threads: ThreadSummary[];
  /** The usual team, as Settings has it. */
  team: Team;
  /** The projects with a usual team of their own, by project id. */
  projectTeams?: Record<string, Team>;
  teamWords: TeamWords;
}

/** The thread a message went to. */
export interface Sent {
  threadId: string;
}

export type Answer = "once" | "always" | "deny";

/** What the pickers under the composer are set to. `null` leaves that choice to the agent's own settings. */
export interface RunOptions {
  /** The agent a new thread runs on, e.g. `codex`. Left out, it is Claude Code. A thread keeps the agent it was started with. */
  agent?: string | null;
  model: string | null;
  /** How hard the agent thinks, e.g. `high`. */
  effort: string | null;
  /** What the agent may do without asking, e.g. `plan`. */
  mode: string | null;
  /** `fast` asks for the agent's fast output. `null` or `standard` leaves it off. */
  speed: string | null;
  /** A new thread is led by Ruddy: `agent` and `model` say what leads it, and it may ask other agents. */
  ruddy?: boolean;
}

export interface ModelOption {
  value: string | null;
  name: string;
  description: string;
  /** The full model id this option stands for, as a thread reports it after a run. */
  resolved: string | null;
  /** Thinking levels this model takes, lowest first. Empty if it has none. */
  efforts: string[];
  autoMode: boolean;
  /** Whether the model can run in the agent's fast mode. */
  fast: boolean;
  /** The heading the picker lists this model under, for an agent whose models come in groups: Pi's come from several providers. */
  group?: string | null;
}

export interface ModeOption {
  value: string;
  name: string;
  description: string;
  /** Nothing is asked first, so the picker marks it. */
  risky: boolean;
}

/** Something the agent can be asked for by name: one of its own commands, a skill, a saved prompt. */
export interface CommandOption {
  /** The name alone, as the agent lists it: `code-review`. */
  name: string;
  /** What starts a message that asks for it, as the agent spells it: `/code-review`, `$imagegen`. */
  typed: string;
  description: string;
  /** What the agent says goes after it. Empty if it says nothing. */
  hint: string;
}

/** What the pickers offer for one agent, as the agent itself lists it. */
export interface AgentOptions {
  models: ModelOption[];
  modes: ModeOption[];
  /** The mode the agent uses when none is picked. */
  defaultMode: string | null;
  /** What the agent lists that a message can ask for by name. */
  commands?: CommandOption[];
  /** The model Default runs on: a listed model's `value` where one matches, else the id the agent gave. */
  defaultModel?: string | null;
  /** The reasoning level Default runs at. Left out when the agent's settings name none: it picks itself (Auto). */
  defaultEffort?: string | null;
  /** Where those came from, in a few words or a path: `~/.claude/settings.json`. */
  defaultSource?: string | null;
}

/** What is left of one family of Antigravity's models, as `agy usage` says, in percent. */
export interface AgyQuota {
  /** Gemini, or Claude and GPT. */
  name: string;
  week: number | null;
  hours: number | null;
  /** When each is full again, in milliseconds since 1970. A full one has none. */
  weekResetsAt: number | null;
  hoursResetsAt: number | null;
}

/** One limit of an agent's plan (usage.rs). */
export interface UsageWindow {
  /** In a row: `5h`, `7d Opus`, `Gemini 5h`. */
  label: string;
  /** In full: `5-hour window`, `This week · Opus`. */
  name: string;
  /** The model or the family of models it is for, where it is not for all of them. */
  group: string | null;
  /** 0 to 100, whichever way the agent counts. */
  usedPercent: number;
  /** How long it is. Null where that is not known, or not always the same. */
  windowMins: number | null;
  /** When it starts again from nothing, in milliseconds since 1970. */
  resetsAt: number | null;
}

/** What is used beside the plan: Claude Code's extra usage this month, or Codex's credits. */
export interface UsageCredits {
  /** Money used this month, and the most that may be. */
  used: number | null;
  limit: number | null;
  /** The currency of both, e.g. `USD`. */
  currency: string | null;
  /** Credits that are left. */
  balance: number | null;
  unlimited: boolean;
}

/** One agent's plan, as it said it last. */
export interface AgentUsage {
  agentId: string;
  status: "ok" | "no_plan" | "signed_out" | "error";
  /** `Max`, `Pro`. */
  planLabel: string | null;
  windows: UsageWindow[];
  credits: UsageCredits | null;
  /** When it said so, in milliseconds since 1970. */
  fetchedAt: number | null;
  /** Why it did not say when it was asked last. The windows are then those from before. */
  error: string | null;
}

/** Every plan that is known, and the agents being asked now. */
export interface UsageView {
  /** Goes up with every change: of two views, the one with the higher number is the newer. */
  seq: number;
  agents: AgentUsage[];
  asking: string[];
}

export interface AgentStatus {
  id: string;
  name: string;
  installed: boolean;
  signedIn: boolean | null;
  supported: boolean;
  hint: string | null;
  /** The agent's own version, e.g. `2.1.292`. */
  version?: string | null;
  /** Where its executable is, with the home folder written as `~`. */
  path?: string | null;
  /** Who is signed in, when the agent says. Shown in Settings; nothing keeps it. */
  email?: string | null;
  /** What the sign-in is, in a word or two: `Claude Max`, `ChatGPT`, `API key`. */
  plan?: string | null;
  /** The environment variable an API key comes from, when one is set. */
  keySource?: string | null;
  /** The app the agent is signed in and out from, when it has no command for either, e.g. `DeepSeek Harness`. Settings opens it. */
  app?: string | null;
  /** The agent signs in to model providers, several at once, and Settings has a page for them: Pi. */
  providers?: boolean;
  /** Where its command was found: chosen in Settings, Ruddy's PATH, the shell's, a usual folder, inside its app. */
  source?: CommandSource | null;
  /** The command chosen for it in Settings, with the home folder written as `~`. Null: Ruddy finds it. */
  chosen?: string | null;
  /** What is wrong with the chosen command, when it is no longer there. */
  problem?: string | null;
}

/** Which step found an agent's command (find.rs). */
export type CommandSource = "chosen" | "ruddy" | "shell" | "folder" | "app";

/** What the app reports about a sign-in it started (signin.rs), tagged with the agent and the attempt. */
export type SignInEvent = { agent: string; session: number } & (
  | { type: "started"; command: string }
  | { type: "line"; text: string }
  /** What the agent printed after its last whole line: a question it waits on. Empty once there is none. */
  | { type: "prompt"; text: string }
  | { type: "link"; url: string }
  /** The page the agent opened to sign in on. It comes back to the agent by itself. */
  | { type: "page"; url: string }
  | { type: "ended"; ok: boolean; cancelled: boolean; message: string | null }
);

/** How an agent's command was installed, and so who updates it (cli_update.rs). */
export type CliKind = "native" | "brewCask" | "brewFormula" | "npm" | "pnpm" | "bun" | "app" | "custom" | "unknown";

/** One agent's command: its version, the newest out, and how it is updated (cli_update.rs). */
export interface CliUpdate {
  agent: string;
  current: string | null;
  latest: string | null;
  /** The newest is newer than this copy. */
  newer: boolean;
  kind: CliKind;
  /** Ruddy can run the update itself. Never for a command inside an app or chosen in Settings. */
  canUpdate: boolean;
  /** The update as words: what Ruddy runs, or what to run by hand. */
  command: string | null;
  /** How it was installed, in a few words: `Homebrew cask`, `its own installer`, `the ChatGPT app`. */
  via: string;
  /** The app that owns it, for a command inside one. */
  app: string | null;
  /** When the newest version was last found, in milliseconds. */
  checkedAt: number | null;
}

/** What the app reports about an update it runs (cli_update.rs), tagged with the agent and the attempt. */
export type CliUpdateEvent = { agent: string; session: number } & (
  | { type: "started"; command: string }
  | { type: "line"; text: string }
  | { type: "ended"; ok: boolean; cancelled: boolean; message: string | null; version: string | null }
);

/** The browser each run is given (browser.rs): whether agents get it, and what is missing if not. */
export interface BrowserStatus {
  ready: boolean;
  /** A few words when there is something to say, e.g. "needs Node.js". */
  hint: string | null;
  /** The longer reason, for a tooltip. */
  detail: string | null;
}

/** The two switches of Settings › Browser (browser.rs), and what stands behind them. */
export interface BrowserSwitches {
  /** Agents get the hidden browser. */
  hidden: boolean;
  /** RUDDY_BROWSER=off keeps it off. */
  hiddenHeld: boolean;
  /** Claude Code uses the user's own Chrome, where that has Claude's extension. */
  chrome: boolean;
  /** RUDDY_CHROME=off keeps it off. */
  chromeHeld: boolean;
  /** Whether Claude's extension is in a browser of the user's. Unknown where the system does not let Ruddy look. */
  extension: "found" | "missing" | "unknown";
}

/** A hidden browser that is open now (browser/open.rs). */
export interface OpenBrowser {
  id: string;
  threadId: string;
  /** The thread's title, or what Ruddy called it when it asked for it. */
  name: string;
  agent: string;
  /** The page it is on, as it is shown: without what every address has, and cut. */
  address: string | null;
  /** The same whole, to open or copy. Null where it does not open in the user's own browser. */
  url: string | null;
  /** The other pages it has open, those that open in the user's own browser. */
  tabs: BrowserTab[];
  /** What closing it gives back, in MB. Null where the system does not say. */
  mb: number | null;
  /** In the middle of a step, between two, waiting for the user's yes to one, or not used. */
  doing: "step" | "used" | "waiting" | "unused";
  closing: boolean;
  /** When it was last used, in ms. */
  used: number;
  /** Why it stays open though nobody uses it: the agent typed on its page, or it downloads. */
  held: "text" | "download" | null;
}

/** One more page in a hidden browser. */
export interface BrowserTab {
  url: string;
  address: string;
}

/** What came of opening one page for the user (browser/open.rs). */
export interface PageOpened {
  url: string;
  /** In the browser; for a file in its app, or only shown in Finder where opening it would run it. Null if it failed. */
  how: "browser" | "app" | "finder" | null;
  error: string | null;
}

export interface OpenBrowsers {
  /** Those not used for longest first, those in use last. */
  browsers: OpenBrowser[];
  /** After how many seconds one that is not used is closed. */
  closeAfter: number;
}

export interface DiffLine {
  kind: "ctx" | "add" | "del" | "gap";
  /** The line's number before the change; null for an added line or a gap. */
  old?: number | null;
  /** Its number now; null for a removed line or a gap. */
  new?: number | null;
  /** Older backends sent one number instead: the new one, or the old one for a removed line. */
  no?: number | null;
  text: string;
}

export type FileStatus = "modified" | "added" | "deleted" | "renamed";

export interface FileDiff {
  path: string;
  /** Where the file was before it was renamed. */
  oldPath?: string | null;
  /** Older backends leave out status and binary; lib/diff.ts fills them in. */
  status?: FileStatus;
  /** Not text; a picture may still be previewed. */
  binary?: boolean;
  added: number;
  removed: number;
  /** Why there are no lines to show, e.g. a file too large to read. */
  note: string | null;
  truncated: boolean;
  /** How many lines the file has now, for the unchanged lines after the last change. */
  linesNow?: number | null;
  lines: DiffLine[];
  /** When it last changed, in milliseconds since the epoch: only in a folder without git (git.rs folder_review). */
  modified?: number | null;
  /** In a repository, "<modified ms>-<size>" of the file on disk (git.rs stamp). */
  stamp?: string | null;
}

export interface Review {
  isRepo: boolean;
  /** The branch checked out, if any. */
  branch?: string | null;
  files: FileDiff[];
  /** New files of the project's own past the limit, which are not listed. Older backends leave it out. */
  more?: LeftOut | null;
  /** Folders of installed packages, one row each after the project's own files. Older backends leave it out. */
  packages?: PackageFolder[];
  /** Where the branch stands against its remote, for the commit card. */
  state?: BranchState | null;
  /** The threads that changed each file, by path. Files no thread changed are left out. */
  owners?: Record<string, string[]>;
}

/** Where a project's branch stands, for the review's foot (commit.rs). */
export interface BranchState {
  /** The branch it pushes to, e.g. `origin/main`; null before its first push. */
  upstream?: string | null;
  /** Commits on no remote yet: what Push would send. */
  ahead: number;
  /** The remote a push goes to; null when the repository has none. */
  remote?: string | null;
  /** The repository's main branch. */
  main?: string | null;
  /** The last commit, while no remote has it and it can be undone. */
  last?: { hash: string; subject: string } | null;
}

/** A branch's pull request, as gh tells it. */
export interface PullRequest {
  number: number;
  url: string;
  /** OPEN, CLOSED or MERGED. */
  state: string;
}

/** New files left out of the review, and the folder holding more than half of them. */
export interface LeftOut {
  count: number;
  folder?: string | null;
}

/** A folder of installed packages (a Python virtual environment, node_modules), counted but not read. */
export interface PackageFolder {
  /** From the project folder, ending in a slash: ".venv/". */
  path: string;
  /** New files in it. With `capped`, where Ruddy stopped counting. */
  files: number;
  /** Too many new files to count: none are listed. */
  capped: boolean;
  /** Lines in its new text files, when they were few enough to read. */
  added?: number | null;
  packages: InstalledPackage[];
}

export interface InstalledPackage {
  name: string;
  version?: string | null;
  /** Its new files. */
  files: number;
  /** Lines in them, when they were few enough to read. */
  added?: number | null;
}

/** The new files of one package, read when its row is opened. */
export interface PackageFiles {
  files: FileDiff[];
  /** Files of the package left out past the limit. */
  more: number;
}

/** null lets the macOS speech helper follow the system language. */
export type DictationLocale = "zh-CN+en-US" | "zh-CN" | "en-US" | null;

/** What the dictation helper reports, tagged with the session it belongs to. */
export type DictationEvent = { session: number } & (
  | { type: "preparing"; message: string; progress?: number }
  | { type: "listening"; locale: string }
  | { type: "level"; value: number }
  | { type: "text"; final: string; volatile: string }
  | { type: "done"; text: string; reason: "stop" | "limit" }
  | { type: "cancelled" }
  /** `message` is whole. A cloud provider's comes in two parts as well, for Settings › Voice. */
  | { type: "error"; code: string; message: string; title?: string; detail?: string }
);

/** Who turns speech into text: "system", a cloud provider, or "custom" for a server of the user's own. */
export interface VoiceActive {
  id: string;
  /** Empty for the system. */
  name: string;
}

export interface VoiceProvider {
  id: string;
  name: string;
  /** The environment variable its key may be in. */
  env: string;
  /** Where to get a key. */
  keysUrl: string;
  models: { id: string; hint: string }[];
  model: string;
  /** Kept by Ruddy (with its last letters, when they could be read), or found in the environment. Never the key itself. */
  key: { from: "saved"; tail: string | null } | { from: "env" } | null;
}

export interface VoiceView {
  active: string;
  providers: VoiceProvider[];
  custom: { url: string; model: string; hasKey: boolean; tail: string | null } | null;
}

/** Why there is no screenshot. `screen-denied`: macOS keeps the screen from Ruddy until System Settings says otherwise. */
export interface ScreenshotProblem {
  code: "screen-denied" | "failed";
  message: string;
}

/** Why a key or a server was not saved, and the field it is about. */
export interface VoiceRefusal {
  field: "key" | "url" | "model";
  message: string;
}

/** How long before Storage's three rules act, in days. `null` is off (never, for deleting). */
export interface RetentionPolicy {
  autoArchiveDays: number | null;
  cleanLogsDays: number | null;
  autoDeleteDays: number | null;
}

/** What Ruddy keeps in ~/.ruddy, in bytes, and what the rules would do now. */
export interface StorageStats {
  threadsBytes: number;
  outputsBytes: number;
  picturesBytes: number;
  attachmentsBytes: number;
  activeThreads: number;
  archivedThreads: number;
  /** Archived threads whose logs are still there, and what removing them frees. */
  cleanableArchivedThreads: number;
  cleanableBytes: number;
  policy: RetentionPolicy;
  /** What the next tidy would archive, clean and delete under `policy`. */
  eligibleArchive: number;
  eligibleCleanLogs: number;
  eligibleDelete: number;
  /** What Clean up can free now, by kind: in archived threads, and in every thread not at work. */
  cleanableArchived: Cleanable;
  cleanableAll: Cleanable;
}

/** What Clean up can free in one scope, in bytes. Pasted files nothing keeps count in attachments. */
export interface Cleanable {
  threads: number;
  outputsBytes: number;
  picturesBytes: number;
  attachmentsBytes: number;
}

/** Which threads Clean up takes from. Threads at work are always skipped. */
export type CleanScope = "archived" | "all";

/** What Clean up removes. The chat text always stays. */
export interface CleanOptions {
  scope: CleanScope;
  outputs: boolean;
  pictures: boolean;
  attachments: boolean;
}

export interface CleanResult {
  threadsCleaned: number;
  bytesFreed: number;
}
