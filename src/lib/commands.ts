// What "/" offers in the composer: Ruddy's own actions, the settings a message goes with, and
// what the agent in use lists for itself. One list, built again whenever something it shows changes.

import { EFFORT_NAMES, fit, modesFor, pickedModel } from "./options";
import { canAnswerAside } from "./side";
import type { Theme } from "./theme";
import type { AgentOptions, CommandOption, Repeat, RunOptions } from "./types";
import { isMac, keys } from "./platform";

export type CommandKind = "thread" | "run" | "agent" | "app";

export type CommandIconName =
  | "goal"
  | "loop"
  | "btw"
  | "met"
  | "pause"
  | "compact"
  | "status"
  | "mcp"
  | "usage"
  | "context"
  | "undo"
  | "rename"
  | "copy"
  | "export"
  | "fork"
  | "plus"
  | "stop"
  | "model"
  | "reasoning"
  | "plan"
  | "access"
  | "fast"
  | "skill"
  | "panel"
  | "settings"
  | "sidebar"
  | "theme"
  | "dot";

/** One of a command's settings: a model, a level, a mode. */
export interface Choice {
  id: string;
  name: string;
  desc: string;
  picked: boolean;
  pick(): void;
}

export interface Command {
  id: string;
  kind: CommandKind;
  name: string;
  /** What it does, or what it is set to now. */
  desc: string;
  /** What starts a message that means it, as it is written: `/goal`, `$imagegen`. */
  typed: string;
  /** Other words after the slash that find it. */
  aliases: string[];
  /** Shown at the row's end in place of `typed`: a shortcut, or whose command it is. */
  hint?: string;
  icon: CommandIconName;
  /** Done at once, by Ruddy. */
  run?(): void;
  /** Opens its settings in place. */
  choices?(): Choice[];
  /** Goes to the agent, as a message that starts with `typed`. */
  words?: {
    /** What to write after it, shown grey until something is. */
    ghost: string;
    /** A line under the box, only where the words after the command change what is sent. */
    note?: string;
    /** The same, once it depends on the words after the command. */
    noteFor?(rest: string): string;
  };
  /** Ruddy does it itself: a loop it keeps, or a question asked on the side. */
  via?: "loop" | "side";
  /**
   * Done by Ruddy with the words written after it: a thread's new title. Gives back what is wrong
   * with those words when it cannot be done with them, and they then stay in the box.
   */
  runWith?(rest: string): string | void;
  /** Done by Ruddy when nothing is written after it. With words it is `runWith`'s, or goes to the agent. */
  runBare?(): void;
  /** What to say when ↩ is pressed with no words after a command that needs them. */
  needs?: string;
  /** Why it cannot be picked just now, in a few words for its row. */
  off?: string;
  /** The same as a sentence. */
  why?: string;
  /**
   * The agent takes it only between turns, and it is at work: sent now it would read as plain
   * words, so it is queued for the end of this turn, whichever way it is sent.
   */
  queued?: boolean;
}

/** Why a command that is `off` cannot be picked, as a sentence. */
export function offNote(command: Command): string {
  return command.why ?? `${command.name} cannot be picked here.`;
}

/** What a row says in place of what it does, when it is queued for the end of the turn. */
export const AFTER_THIS_TURN = "After this turn";

export interface CommandContext {
  /** The agent the next message goes to, and what people call it. */
  agent: string;
  agentName: string;
  offered: AgentOptions | null;
  picked: RunOptions;
  /** A thread is open, not a project's home, and the next message goes to it. */
  inThread: boolean;
  /** The open thread has a reply to copy. */
  canCopy: boolean;
  /** The open thread has a turn to take back. */
  canUndo: boolean;
  /** The open thread's loop, if it has one. */
  loop: Repeat | null;
  /** The agent is at work on the open thread, or waits there for an answer. */
  busy: boolean;
  canFork: boolean;
  /** The theme picked in Settings; null follows the Mac. */
  theme: Theme | null;
  reviewOpen: boolean;
  sidebarOpen: boolean;
  onPick(next: RunOptions): void;
  onNewThread(): void;
  onFork(): void;
  onStop(): void;
  /** Takes the open thread's last turn out of the conversation. */
  onUndo(): void;
  onSettings(): void;
  onReview(): void;
  onSidebar(): void;
  onTheme(theme: Theme | null): void;
  /** Opens the card that says what the agent and the thread are, or what has been used. */
  onStatus(): void;
  onUsage(): void;
  /** Opens the card that says which MCP servers the agent has, and how each stands. */
  onMcp(): void;
  /** Opens the card that says how full the open thread's context is, and what fills it. */
  onContext(): void;
  /** Sets where the open thread's agent compacts by itself: at so many tokens, or where it does on its own (null). */
  onAutoCompact(at: number | null): void;
  onRename(title: string): void;
  onCopy(): void;
  onExport(): void;
}

/**
 * What an agent lists that Ruddy leaves out. Some Ruddy does itself, under its own name (a
 * model, a level, a new thread). Some only change the agent's own terminal or its settings.
 * Some need a process that outlives the turn, which a run in Ruddy does not have.
 * Two of Claude Code's work and are left out all the same: `ultrareview` bills for each review
 * as soon as it is sent, and `advisor` is one Claude Code says it is about to take away.
 */
const LEFT_OUT: Record<string, string[]> = {
  claude: [
    "advisor",
    "agents",
    "auto-mode-setup",
    "autocompact",
    "clear",
    "color",
    "compact",
    "config",
    "context",
    "design",
    "design-consent",
    "design-revoke",
    "effort",
    "extra-usage",
    "fast",
    "focus",
    "goal",
    "heapdump",
    "list-agents",
    "loop",
    "mcp",
    "model",
    "rename",
    "send-to-project",
    "team-onboarding",
    "ultrareview",
    "usage",
    "usage-credits",
    "workflow-launch-exec",
  ],
  // Its goal is the Goal row, and its compaction the Compact row.
  codex: ["goal", "compact"],
  // The same two, which are all of its own commands a thread in Ruddy can use.
  dsh: ["goal", "compact"],
  // Its compaction is the Compact row.
  pi: ["compact"],
  // Its goal is the Goal row, and its compaction the Compact row. Plan, Usage and Schedule it does not list.
  agy: ["goal", "compact"],
  // Its goal, compaction, side question, loop and MCP servers are rows of Ruddy's, and so is all it says
  // of itself. The rest are its terminal's own: sessions, panels, keys and how it looks.
  grok: [
    "agents-dashboard",
    "always-approve",
    "auto",
    "auto-review",
    "btw",
    "changelog",
    "clear",
    "compact",
    "compact-mode",
    "config-agents",
    "connectors",
    "context",
    "context-window",
    "copy",
    "cost",
    "dashboard",
    "delete",
    "density",
    "docs",
    "doctor",
    "edit-prompt",
    "effort",
    "exit",
    "expand",
    "export",
    "feedback",
    "find",
    "fork",
    "full",
    "fullscreen",
    "goal",
    "history",
    "home",
    "hooks",
    "hooks-add",
    "hooks-list",
    "hooks-remove",
    "hooks-trust",
    "hooks-untrust",
    "import-claude",
    "info",
    "jump",
    "login",
    "logout",
    "loop",
    "marketplace",
    "mcp",
    "mcps",
    "minimal",
    "ml",
    "model",
    "models",
    "multiline",
    "new",
    "personas",
    "pin",
    "plan",
    "plan-view",
    "plugins",
    "privacy",
    "quit",
    "rc",
    "release-notes",
    "remote",
    "remote-control",
    "rename",
    "resume",
    "rewind",
    "session-info",
    "sessions",
    "settings",
    "show-plan",
    "side",
    "skills",
    "status",
    "team",
    "theme",
    "timeline",
    "timestamps",
    "title",
    "tree",
    "tutorial",
    "undo",
    "unpin",
    "usage",
    "view-plan",
    "vim-mode",
    "welcome",
    "workflows",
  ],
};

/** The word each agent that answers on the side has for it (`side.ts`). */
const SIDE_WORD: Record<string, string> = { claude: "/btw", codex: "/side" };
const SIDE_WORDS = ["btw", "side", "aside"];

/** Agents that say what a thread has used and how much of the plan is. */
const SAYS_USAGE = new Set(["claude", "codex", "agy", "grok", "pi"]);

/** The ones of them that know of no plan: Pi runs on the user's own providers. */
const NO_PLAN = new Set(["pi"]);

/** Agents that can take a thread's last turn back. Codex and Grok Build do, each in its own record; files stay as they are. */
const UNDOES = new Set(["codex", "grok"]);

/** Agents that say which MCP servers they have. */
const SAYS_MCP = new Set(["claude", "codex", "agy", "grok", "pi"]);

/** Agents whose auto-compact point Ruddy sets itself. Claude Code has a command of its own for it. */
const POINT_BY_RUDDY = new Set(["codex", "agy", "grok", "pi"]);

/** Commands an agent takes only between turns, though it takes messages in the middle of one. */
const BETWEEN_TURNS: Record<string, string[]> = { codex: ["/compact", "/review", "/init"], grok: ["/compact"], dsh: ["/compact"], pi: ["/compact"] };

/** Agents on which a goal is worked towards and cannot be planned: there Plan and a goal do not go together. */
const NO_GOAL_IN_PLAN = new Set(["dsh"]);

const NO_THREAD = "Open a thread first";

/** Why a command that works on a thread cannot be picked where there is none. */
function insideOnly(what: string): string {
  return `${what} works inside a thread. Open one, or send a message to start one.`;
}

/** A loop's pace when the message names none, and the least and most there is, in seconds. */
export const LOOP_USUAL = 600;
const LOOP_SHORTEST = 60;
const LOOP_LONGEST = 7 * 24 * 60 * 60;
const LOOP_ENDS = ["stop", "off", "clear", "cancel", "end", "none"];
const UNIT: Record<string, number> = { s: 1, m: 60, h: 3600, d: 86400 };

/** What the words after `/loop` ask for. */
export type LoopPlan = { stop: true } | { problem: string } | { text: string; every: number; lead: string; rounded: boolean };

/** Reads the words after `/loop`: a time (5m, 2h, 90s) and what to send, or a word that ends the loop. */
export function parseLoop(rest: string): LoopPlan {
  const words = rest.trim();
  if (LOOP_ENDS.includes(words.toLowerCase())) return { stop: true };
  const timed = /^(\d+(?:\.\d+)?)\s?(s|secs?|seconds?|m|mins?|minutes?|h|hrs?|hours?|d|days?)(?=\s|$)\s*/i.exec(words);
  let every = LOOP_USUAL;
  let lead = "/loop";
  let text = words;
  let rounded = false;
  if (timed) {
    const asked = Math.round(Number(timed[1]) * UNIT[timed[2][0].toLowerCase()]);
    every = Math.min(LOOP_LONGEST, Math.max(LOOP_SHORTEST, asked));
    rounded = every !== asked;
    lead = `/loop ${timed[1]}${timed[2][0].toLowerCase()}`;
    text = words.slice(timed[0].length);
  }
  if (!text.trim()) return { problem: "Write what the loop should send, after the time." };
  return { text: text.trim(), every, lead, rounded };
}

/** A pace in words: every 10 min, every 2 hours. */
export function everyWords(secs: number): string {
  const many = (n: number, one: string, more: string) => (n === 1 ? `every ${one}` : `every ${n} ${more}`);
  if (secs % 86400 === 0) return many(secs / 86400, "day", "days");
  if (secs % 3600 === 0) return many(secs / 3600, "hour", "hours");
  if (secs % 60 === 0) return many(secs / 60, "minute", "min");
  return `every ${secs} s`;
}

/** Reads the words after `/autocompact`: a number of tokens (400k, 1m, 200000), or auto. */
export function parseAutoCompact(rest: string): { at: number | null } | { problem: string } {
  const words = rest.trim().toLowerCase();
  if (words === "auto" || words === "default") return { at: null };
  const said = /^(\d+(?:\.\d+)?)\s?(k|m)?(?:\s?tokens?)?$/.exec(words.replace(/[,_](?=\d{3}(?!\d))/g, ""));
  const at = said ? Math.round(Number(said[1]) * (said[2] === "m" ? 1_000_000 : said[2] === "k" ? 1000 : 1)) : 0;
  if (at <= 0 || !Number.isSafeInteger(at)) return { problem: "Write a number of tokens, like 400k, or auto." };
  return { at };
}

function loopNote(rest: string): string {
  const plan = parseLoop(rest);
  if ("stop" in plan) return "Ends this thread’s loop.";
  const every = "problem" in plan ? LOOP_USUAL : plan.every;
  const least = "rounded" in plan && plan.rounded ? " A minute is the least, a week the most." : "";
  return `Sent now, then again ${everyWords(every)} while Ruddy is open, until you end the loop. Start with a time (5m, 2h) for another pace.${least}`;
}

/** Agents that take a command only as a turn's first message. A follow-up reaches them as plain words, or waits for the turn to end. */
const FIRST_MESSAGE_ONLY = new Set(["claude", "agy", "grok"]);

function listed(offered: AgentOptions | null): CommandOption[] {
  return offered?.commands ?? [];
}

/** Agents whose list for a project is all they have there, and not only what the project adds. */
const WHOLE_IN_PROJECT = new Set(["agy", "grok"]);

/** What an agent offers in a project: what it lists anywhere, and the project's own commands after it. */
export function withProjectCommands(agent: string, offered: AgentOptions | null, theirs: CommandOption[] | undefined): AgentOptions | null {
  if (!offered || !theirs?.length) return offered;
  if (WHOLE_IN_PROJECT.has(agent)) return { ...offered, commands: theirs };
  const known = new Set(listed(offered).map((command) => command.typed));
  const added = theirs.filter((command) => !known.has(command.typed));
  return added.length ? { ...offered, commands: [...listed(offered), ...added] } : offered;
}

/** The agent's own commands that a row is made of, in its order. */
function agentsOwn(agent: string, offered: AgentOptions | null): CommandOption[] {
  const out = new Set(LEFT_OUT[agent] ?? []);
  return listed(offered).filter((command) => !command.name.startsWith("_") && !out.has(command.name));
}

/** Every command the "/" list holds now, in the order it shows them unfiltered. */
export function buildCommands(ctx: CommandContext): Command[] {
  const { offered, picked, agentName } = ctx;
  const has = (typed: string) => listed(offered).some((command) => command.typed === typed);
  // A command for the agent cannot be handed to one that reads it as plain words mid-turn,
  // and some an agent takes only between turns: those are queued for the end of the turn.
  const heldFor = (typed: string): { queued?: boolean } =>
    ctx.busy && typed.startsWith("/") && (FIRST_MESSAGE_ONLY.has(ctx.agent) || (BETWEEN_TURNS[ctx.agent] ?? []).includes(typed)) ? { queued: true } : {};
  // What works on a thread is listed where there is none too, and says why it cannot be picked.
  const needsThread = (what: string) => (ctx.inThread ? {} : { off: NO_THREAD, why: insideOnly(what) });
  const all: Command[] = [];

  // This thread
  if (ctx.busy) {
    all.push({ id: "stop", kind: "thread", name: "Stop", desc: "Stop the agent", typed: "/stop", aliases: [], hint: keys("⌘."), icon: "stop", run: ctx.onStop });
  }
  if (has("/goal")) {
    const planning = NO_GOAL_IN_PLAN.has(ctx.agent) && (picked.mode ?? offered?.defaultMode) === "plan";
    all.push({
      id: "goal",
      kind: "thread",
      name: "Goal",
      desc: "Keep working until something is true",
      typed: "/goal",
      aliases: [],
      icon: "goal",
      words: { ghost: "what must be true" },
      ...(planning
        ? { off: "Not in Plan", why: "A goal is worked towards, not planned. Pick the access it should have in place of Plan, then set it." }
        : heldFor("/goal")),
    });
  }
  all.push({
    id: "loop",
    kind: "thread",
    name: "Loop",
    desc: ctx.loop ? `Sending again ${everyWords(ctx.loop.every)}. /loop stop ends it` : "Send a message again on a timer",
    typed: "/loop",
    aliases: [],
    icon: "loop",
    words: { ghost: "[10m] what to send again", note: loopNote(""), noteFor: loopNote },
    via: "loop",
  });
  if (canAnswerAside(ctx.agent)) {
    // Each agent has its own word for it, and either word finds it.
    const word = SIDE_WORD[ctx.agent] ?? "/btw";
    all.push({
      id: "btw",
      kind: "thread",
      name: "Side question",
      desc: "Ask on the side; the work goes on",
      typed: word,
      aliases: SIDE_WORDS.filter((alias) => `/${alias}` !== word),
      icon: "btw",
      words: { ghost: "your question" },
      via: "side",
      ...needsThread("A side question"),
    });
  }
  if (has("/compact")) {
    all.push({
      id: "compact",
      kind: "thread",
      name: "Compact",
      desc: "Shorten the conversation so far",
      typed: "/compact",
      aliases: ["compaction", "summarize", "summarise"],
      icon: "compact",
      words: { ghost: listed(offered).find((command) => command.typed === "/compact")?.hint ?? "" },
      ...heldFor("/compact"),
      ...needsThread("Compact"),
    });
  }
  all.push({
    id: "status",
    kind: "thread",
    name: "Status",
    desc: ctx.inThread ? "The session, the model and how full the context is" : `${agentName}, its sign-in and what the next thread runs on`,
    typed: "/status",
    // Where there is no MCP card the word still opens this one, and is not sent as a message.
    aliases: SAYS_MCP.has(ctx.agent) ? ["info", "about"] : ["info", "about", "mcp"],
    icon: "status",
    run: ctx.onStatus,
  });
  if (SAYS_MCP.has(ctx.agent)) {
    all.push({
      id: "mcp",
      kind: "thread",
      name: "MCP",
      desc: `${agentName}’s MCP servers, and how each one stands`,
      typed: "/mcp",
      aliases: ["servers"],
      icon: "mcp",
      run: ctx.onMcp,
    });
  }
  all.push({
    id: "context",
    kind: "thread",
    name: "Context",
    desc: "How full this thread’s context is, and what fills it",
    typed: "/context",
    aliases: ["window", "tokens"],
    icon: "context",
    run: ctx.onContext,
    ...needsThread("Context"),
  });
  // Claude Code's own, as Claude's app has it: alone it opens the Context card, where the window
  // is picked; with a size or "auto" it goes to Claude Code, which saves it for the model.
  // For the others Ruddy sets the same point the card does, and nothing is sent.
  const byRuddy = POINT_BY_RUDDY.has(ctx.agent);
  if (byRuddy || has("/autocompact")) {
    all.push({
      id: "autocompact",
      kind: "thread",
      name: "Auto-compact",
      desc: "Set when auto-compact runs",
      typed: "/autocompact",
      aliases: [],
      icon: "context",
      words: { ghost: "[auto|<tokens>]" },
      runBare: ctx.onContext,
      ...(byRuddy
        ? {
            runWith: (rest: string) => {
              const asked = parseAutoCompact(rest);
              if ("problem" in asked) return asked.problem;
              ctx.onAutoCompact(asked.at);
            },
          }
        : heldFor("/autocompact")),
      ...needsThread("Auto-compact"),
    });
  }
  if (SAYS_USAGE.has(ctx.agent)) {
    all.push({
      id: "usage",
      kind: "thread",
      name: "Usage",
      desc: NO_PLAN.has(ctx.agent) ? "What this thread has used" : ctx.inThread ? "What this thread has used, and your plan’s limits" : "Your plan’s limits",
      typed: "/usage",
      aliases: ["cost", "stats", "limits", "quota"],
      icon: "usage",
      run: ctx.onUsage,
    });
  }
  if (ctx.inThread && UNDOES.has(ctx.agent)) {
    all.push({
      id: "undo",
      kind: "thread",
      name: "Undo last turn",
      desc: "Take it out of the conversation; your files stay as they are",
      typed: "/undo",
      aliases: ["revert"],
      icon: "undo",
      run: ctx.onUndo,
      ...(ctx.busy
        ? { off: "While it works", why: `${agentName} is at work in this thread. Stop it first, then undo.` }
        : ctx.canUndo
          ? {}
          : { off: "No turn yet", why: "There is no turn in this thread to undo yet." }),
    });
  }
  all.push({
    id: "rename",
    kind: "thread",
    name: "Rename",
    desc: "Give this thread another title",
    typed: "/rename",
    aliases: ["title", "name"],
    icon: "rename",
    words: { ghost: "new title" },
    runWith: ctx.onRename,
    needs: "Write the new title after /rename.",
    ...needsThread("Rename"),
  });
  all.push({
    id: "copy",
    kind: "thread",
    name: "Copy last reply",
    desc: "Copy the agent’s last reply as Markdown",
    typed: "/copy",
    aliases: [],
    icon: "copy",
    run: ctx.onCopy,
    ...(ctx.inThread && !ctx.canCopy ? { off: "No reply yet", why: "There is no reply in this thread to copy yet." } : needsThread("Copy")),
  });
  all.push({
    id: "export",
    kind: "thread",
    name: "Export",
    desc: "Save this thread as a Markdown file",
    typed: "/export",
    aliases: ["save"],
    icon: "export",
    run: ctx.onExport,
    ...needsThread("Export"),
  });
  if (ctx.inThread && ctx.canFork) {
    all.push({
      id: "fork",
      kind: "thread",
      name: "Fork thread",
      desc: "Carry on in a copy; this one stays as it is",
      typed: "/fork",
      aliases: ["branch"],
      icon: "fork",
      run: ctx.onFork,
    });
  }
  all.push({
    id: "new",
    kind: "thread",
    name: "New thread",
    desc: "Start a new thread in this project",
    typed: "/new",
    aliases: ["clear", "reset"],
    hint: keys("⌘N"),
    icon: "plus",
    run: ctx.onNewThread,
  });

  // How it runs
  if (offered) {
    const model = pickedModel(picked, offered);
    const change = (next: Partial<RunOptions>) => ctx.onPick(fit({ ...picked, ...next }, offered));
    if (offered.models.length > 1) {
      all.push({
        id: "model",
        kind: "run",
        name: "Model",
        desc: model?.name ?? "Default",
        typed: "/model",
        aliases: [],
        icon: "model",
        choices: () =>
          offered.models.map((option, index) => ({
            id: option.value ?? `default-${index}`,
            name: option.name,
            desc: option.description,
            picked: option.value === (model?.value ?? null),
            pick: () => change({ model: option.value }),
          })),
      });
    }
    const levels = model?.efforts ?? [];
    if (levels.length > 0) {
      const level = picked.effort && levels.includes(picked.effort) ? picked.effort : null;
      const nameOf = (id: string) => EFFORT_NAMES[id] ?? id;
      all.push({
        id: "reasoning",
        kind: "run",
        name: "Reasoning",
        desc: level ? nameOf(level) : "Default",
        typed: "/reasoning",
        aliases: ["effort", "thinking"],
        icon: "reasoning",
        choices: () => [
          { id: "default", name: "Default", desc: "the model’s own level", picked: level === null, pick: () => change({ effort: null }) },
          ...levels.map((id) => ({ id, name: nameOf(id), desc: "", picked: id === level, pick: () => change({ effort: id }) })),
        ],
      });
    }
    const modes = modesFor(model, offered);
    const mode = picked.mode ?? offered.defaultMode;
    if (modes.some((option) => option.value === "plan")) {
      const planning = mode === "plan";
      all.push({
        id: "plan",
        kind: "run",
        name: "Plan mode",
        desc: planning ? "Turn plan mode off" : "Turn plan mode on",
        typed: "/plan",
        aliases: [],
        icon: "plan",
        // Off goes back to the agent's usual mode, not to whichever one was picked before.
        run: () => change({ mode: planning ? null : "plan" }),
      });
    }
    if (modes.length > 1) {
      all.push({
        id: "access",
        kind: "run",
        name: "Access",
        desc: modes.find((option) => option.value === mode)?.name ?? "Default",
        typed: "/access",
        aliases: ["permissions", "mode", "approvals"],
        icon: "access",
        choices: () =>
          modes.map((option) => ({
            id: option.value,
            name: option.name,
            desc: option.description,
            picked: option.value === mode,
            pick: () => change({ mode: option.value }),
          })),
      });
    }
    if (model?.fast) {
      const fast = picked.speed === "fast";
      all.push({
        id: "fast",
        kind: "run",
        name: "Fast",
        desc: fast ? "On" : "Off",
        typed: "/fast",
        aliases: ["speed"],
        icon: "fast",
        run: () => change({ speed: fast ? null : "fast" }),
      });
    }
  }

  // The agent's own
  for (const command of agentsOwn(ctx.agent, offered)) {
    all.push({
      id: `agent:${command.typed}`,
      kind: "agent",
      name: command.name,
      desc: command.description,
      typed: command.typed,
      aliases: [],
      hint: agentName,
      icon: "skill",
      words: { ghost: command.hint },
      ...heldFor(command.typed),
    });
  }

  // Ruddy
  all.push({
    id: "review",
    kind: "app",
    name: "Review panel",
    desc: ctx.reviewOpen ? "Hide what changed" : "Show what changed",
    typed: "/diff",
    aliases: ["review-panel", "changes"],
    icon: "panel",
    run: ctx.onReview,
  });
  all.push({
    id: "settings",
    kind: "app",
    name: "Settings",
    desc: "Agents, sign-ins and the look",
    typed: "/settings",
    aliases: ["config", "login", "logout", "account"],
    hint: keys("⌘,"),
    icon: "settings",
    run: ctx.onSettings,
  });
  all.push({
    id: "sidebar",
    kind: "app",
    name: ctx.sidebarOpen ? "Hide sidebar" : "Show sidebar",
    desc: ctx.sidebarOpen ? "Give the thread the whole window" : "Bring the projects back",
    typed: "/sidebar",
    aliases: [],
    hint: keys("⌘B"),
    icon: "sidebar",
    run: ctx.onSidebar,
  });
  const themes: [Theme | null, string, string][] = [
    [null, isMac ? "Match the Mac" : "Match Windows", isMac ? "light or dark as the Mac is" : "light or dark as Windows is"],
    ["light", "Light", ""],
    ["dark", "Dark", ""],
  ];
  all.push({
    id: "theme",
    kind: "app",
    name: "Theme",
    desc: themes.find(([value]) => value === ctx.theme)?.[1] ?? themes[0][1],
    typed: "/theme",
    aliases: ["appearance"],
    icon: "theme",
    choices: () => themes.map(([value, name, desc]) => ({ id: value ?? "system", name, desc, picked: value === ctx.theme, pick: () => ctx.onTheme(value) })),
  });
  return all;
}

/** Every word that starts a command for an agent, as the agent spells it. For telling one in a sent message. */
export function commandWords(offered: AgentOptions | null): ReadonlySet<string> {
  return new Set(listed(offered).map((command) => command.typed.toLowerCase()));
}

/** The first word of a message, if it is one of `words`. */
export function leadWord(text: string, words: ReadonlySet<string>): string | null {
  const first = /^\S+/.exec(text)?.[0];
  return first && words.has(first.toLowerCase()) ? first : null;
}

const SIGILS = "/$";

function bare(typed: string): string {
  return SIGILS.includes(typed[0]) ? typed.slice(1) : typed;
}

/** What the first word of the box names, read as a command. */
export interface Box {
  /** The box holds a slash and a word still being written: the list shows, narrowed by this. */
  listing: string | null;
  /** The command the first word is, whole. */
  command: Command | null;
  /** The first word itself, as it is written, when it is a command. */
  word: string;
  /** What follows the first word. */
  rest: string;
  /** Whether a space follows the first word: its words, or its choices, are being written. */
  spaced: boolean;
  /** A slash and a name that is no command here, with words after it. */
  unknown: string | null;
}

export function readBox(text: string, commands: Command[]): Box {
  const none: Box = { listing: null, command: null, word: "", rest: "", spaced: false, unknown: null };
  if (!text || !SIGILS.includes(text[0])) return none;
  const word = /^\S+/.exec(text)?.[0] ?? "";
  const spaced = text.length > word.length;
  const rest = text.slice(word.length).replace(/^\s+/, "");
  const lower = word.toLowerCase();
  const command =
    commands.find((c) => c.typed.toLowerCase() === lower) ??
    (lower[0] === "/" ? commands.find((c) => c.aliases.includes(lower.slice(1)) || (c.typed[0] !== "/" && bare(c.typed).toLowerCase() === lower.slice(1))) : undefined) ??
    null;
  // Only a slash opens the list, and only until a space is typed.
  const listing = text[0] === "/" && !spaced ? word.slice(1) : null;
  // A name with words after it that is no command: said, so nobody thinks it was one. A path is not a name.
  const unknown = !command && spaced && /^\/[a-z][\w:-]*$/i.test(word) ? word : null;
  return { listing, command, word: command ? word : "", rest, spaced, unknown };
}

/** The commands a typed word finds, best first. An empty word finds them all, in their own order. */
export function matchCommands(commands: Command[], typed: string): Command[] {
  const want = typed.trim().toLowerCase();
  if (!want) return commands;
  const rank = (command: Command): number => {
    const own = bare(command.typed).toLowerCase();
    if (own === want || command.aliases.includes(want)) return 0;
    if (own.startsWith(want)) return 1;
    if (command.name.toLowerCase().startsWith(want)) return 1;
    if (command.aliases.some((alias) => alias.startsWith(want))) return 2;
    const parts = `${command.name} ${own}`.toLowerCase().split(/[\s:._-]+/);
    return parts.some((part) => part.startsWith(want)) ? 3 : -1;
  };
  return commands
    .map((command, index) => ({ command, index, rank: rank(command) }))
    .filter((found) => found.rank >= 0)
    .sort((a, b) => a.rank - b.rank || a.index - b.index)
    .map((found) => found.command);
}

/** A command's settings that a typed word finds: the start of any word of a name. */
export function matchChoices(choices: Choice[], typed: string): Choice[] {
  const want = typed.trim().toLowerCase();
  if (!want) return choices;
  return choices.filter((choice) => `${choice.name} ${choice.id}`.toLowerCase().split(/[\s:._-]+/).some((part) => part.startsWith(want)));
}

export const KIND_ORDER: CommandKind[] = ["thread", "run", "agent", "app"];

export function kindName(kind: CommandKind, agentName: string): string {
  return kind === "thread" ? "This thread" : kind === "run" ? "How it runs" : kind === "agent" ? agentName : "Ruddy";
}
