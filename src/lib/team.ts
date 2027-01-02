// Ruddy's team: who it may ask, and for what. The usual team is the one Settings has, for every
// project or for one. A thread keeps the one it was last given, and a message can carry one for
// its turn alone.

import { EFFORT_NAMES, LEVEL_ORDER, SECTION_AT, isOlder, resolvePick } from "./options";
import type { AgentOptions, AgentStatus, How, ModelOption, RunOptions, Team, TeamMember, TeamShown, TeamWords, ThreadSummary } from "./types";

/**
 * Whether a thread has something to be answered: it waits on it, or asked it in passing and went on.
 * Of one that is done the app says what it asked in passing only while that is with Ruddy (team.rs `still_asks`).
 */
const asks = (thread: Pick<ThreadSummary, "status" | "wants">) => thread.status === "waiting" || Boolean(thread.wants?.asyncAsk);

/** Whether what a thread asks is with Ruddy: it was asked to answer for its agents. */
export function withRuddy(thread: Pick<ThreadSummary, "status" | "wants">): boolean {
  return asks(thread) && thread.wants?.with === "ruddy";
}

/** Whether a thread needs an answer of yours. One whose request is with Ruddy does not, until Ruddy leaves it. */
export function needsYou(thread: Pick<ThreadSummary, "status" | "wants">): boolean {
  return asks(thread) && !withRuddy(thread);
}

/** What an agent can be asked for, in the groups the Team panel's "+" lists them in. */
export const CAPABILITIES: { name: string; caps: string[] }[] = [
  { name: "Code", caps: ["writes code", "fixes bugs", "writes tests", "reviews code", "refactors", "designs systems", "optimizes code", "builds frontends", "automates tasks"] },
  { name: "Check", caps: ["reviews video", "reviews visuals", "playtests", "tests the app", "fact-checks", "spots sabotage", "trims bloat", "audits security", "reviews copy"] },
  { name: "Make", caps: ["makes pictures", "makes diagrams", "makes video", "makes sound", "makes 3D models", "designs UI", "makes SVGs", "makes animations", "makes slides", "makes charts"] },
  { name: "Look up", caps: ["searches the web", "reads long files", "analyses data", "explores codebases", "watches video"] },
  { name: "Computer", caps: ["uses the computer", "uses apps", "uses a browser", "takes screenshots", "clicks and types", "records screen"] },
  { name: "Words", caps: ["writes articles", "writes docs", "plans the work", "translates", "edits writing", "brainstorms", "writes copy", "writes specs"] },
  { name: "Manner", caps: ["fast", "cheap", "careful", "creative"] },
];

const LISTED = new Set(CAPABILITIES.flatMap((group) => group.caps));
/** Each listed one by its lower case: "designs ui" is "designs UI". */
const SPELLED = new Map([...LISTED].map((cap) => [cap.toLowerCase(), cap]));

/** Whether a tag is one of the listed ones. Any other is the user's own words. */
export function isListed(tag: string): boolean {
  return LISTED.has(tag);
}

/** The ones Settings offers before any is asked for. */
export const COMMON = ["writes code", "makes pictures", "uses the computer", "writes tests", "reviews code", "searches the web", "writes docs"];

/** Where Save as usual keeps a team: as the project's own, or for every project. */
export type UsualFor = "project" | "every";

/** What a ready-made team asks of one agent, and on what. */
export interface PresetMember {
  tags: string[];
  /**
   * The model it is given, or several, newest first: the first the agent lists. Left out, or with none
   * listed, it keeps its own.
   */
  model?: string | string[];
  /** The reasoning for it, or the nearest lower level the model takes. */
  effort?: string;
  /** Full control: its own Full access, and on Codex any app without asking. */
  full?: boolean;
}

/** A ready-made team for a kind of work: who is asked, for what, and on what. */
export interface Preset {
  id: string;
  name: string;
  /** A line drawing on a 24 by 24 grid. */
  icon: string;
  /** By agent. An agent that is not named is not asked. */
  members: Record<string, PresetMember>;
}

/** What the ready-made teams run each agent on, the one to take first. */
const CODEX_TOP = ["gpt-6.3-astra", "gpt-6.2-astra"];
const AGY_TOP = ["gemini-4-neon", "gemini-4-carbon"];
const GROK_TOP = ["grok-4.7", "grok-4.6"];
const DSH_PRO = ["deepseek-account/deepseek-v4-pro", "deepseek-account/deepseek-flash"];
const DSH_FLASH = ["deepseek-account/deepseek-flash", "deepseek-account/deepseek-v4-pro"];

/**
 * The Team panel's Start from row. A tag only says whom Ruddy asks: it gives no agent a power it
 * lacks. It gives the model it names where the agent lists it; each agent keeps its own words.
 * Full control is the preset's to say, so picking another takes it away.
 */
export const PRESETS: Preset[] = [
  {
    id: "code",
    name: "Code",
    icon: "M9 7 4 12l5 5M15 7l5 5-5 5",
    members: {
      claude: { tags: ["writes code", "designs systems", "reviews code"], model: "opus", effort: "xhigh" },
      codex: { tags: ["writes code", "fixes bugs", "refactors"], model: CODEX_TOP, effort: "high" },
      agy: { tags: ["writes code", "explores codebases", "reviews code"], model: AGY_TOP, effort: "high" },
      grok: { tags: ["explores codebases", "fixes bugs", "fast"], model: GROK_TOP, effort: "high" },
      dsh: { tags: ["writes tests", "fast"], model: DSH_PRO, effort: "high" },
    },
  },
  {
    id: "svg",
    name: "SVG & Icons",
    icon: "M12 21 6.5 12.5 9 5h6l2.5 7.5zM12 21v-7M12 12.4v.1M8.5 2.5h7",
    members: {
      claude: { tags: ["makes SVGs", "designs UI", "writes code"], model: "opus", effort: "xhigh" },
      agy: { tags: ["makes SVGs", "makes diagrams", "creative"], model: AGY_TOP, effort: "high" },
      codex: { tags: ["reviews visuals", "takes screenshots", "uses a browser"], model: CODEX_TOP, effort: "high" },
    },
  },
  {
    id: "ui",
    name: "UI & Frontend",
    icon: "M5 4h14a2 2 0 0 1 2 2v12a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2zM3 9h18M9 9v11",
    members: {
      claude: { tags: ["builds frontends", "designs UI", "makes SVGs"], model: "opus", effort: "xhigh" },
      agy: { tags: ["designs UI", "makes pictures", "creative"], model: AGY_TOP, effort: "high" },
      codex: { tags: ["uses a browser", "tests the app", "reviews visuals"], model: CODEX_TOP, effort: "high" },
      dsh: { tags: ["writes tests", "optimizes code"], model: DSH_FLASH, effort: "high" },
    },
  },
  {
    id: "game",
    name: "Game maker",
    icon: "M7 8h10a4 4 0 0 1 4 4v1.5a2.5 2.5 0 0 1-4.6 1.4L15 13H9l-1.4 1.9A2.5 2.5 0 0 1 3 13.5V12a4 4 0 0 1 4-4zM8 10.5v3M6.5 12h3M15.5 11.2v.1M17.5 12.8v.1",
    members: {
      claude: { tags: ["writes code", "plans the work", "makes sound"], model: "opus", effort: "xhigh" },
      codex: { tags: ["makes pictures", "playtests", "reviews visuals"], model: CODEX_TOP, effort: "high" },
      agy: { tags: ["makes pictures", "makes animations", "uses a browser"], model: AGY_TOP, effort: "high" },
      dsh: { tags: ["writes tests", "fixes bugs"], model: DSH_FLASH, effort: "high" },
    },
  },
  {
    id: "animation",
    name: "Animation",
    icon: "M9 8h10a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H9a2 2 0 0 1-2-2v-8a2 2 0 0 1 2-2zM3 15V6a2 2 0 0 1 2-2h11M12.5 11.5v5l4-2.5z",
    members: {
      claude: { tags: ["makes animations", "writes code", "makes video", "makes sound"], model: "opus", effort: "max" },
      agy: { tags: ["makes pictures", "makes SVGs", "plans the work", "creative"], model: AGY_TOP, effort: "high" },
      codex: { tags: ["reviews visuals", "reviews video", "takes screenshots"], model: CODEX_TOP, effort: "high" },
    },
  },
  {
    // Claude Code writes the code, cuts the video and the rest; Codex draws, with the computer to
    // itself; Antigravity writes the words. DeepSeek Harness is not asked.
    id: "movie",
    name: "Movie maker",
    icon: "M4 10h16v9a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1zM4 10l-.6-3.4a1 1 0 0 1 .8-1.2l13.8-2.4a1 1 0 0 1 1.2.8L19.6 6zM8.6 4.6l2 4M13.6 3.7l2 4",
    members: {
      claude: { tags: ["writes code", "makes video", "makes sound", "plans the work"], model: "opus", effort: "max" },
      codex: { tags: ["makes pictures", "uses the computer", "uses apps", "reviews video"], model: CODEX_TOP, effort: "max", full: true },
      agy: { tags: ["writes articles", "makes pictures", "searches the web"], model: AGY_TOP, effort: "high" },
    },
  },
  {
    id: "slides",
    name: "Slides & Deck",
    icon: "M3 4h18M4.5 4v10a1.5 1.5 0 0 0 1.5 1.5h12a1.5 1.5 0 0 0 1.5-1.5V4M12 15.5V18M8 21l4-3 4 3M8.5 11.5l2.5-2.5 2 2 2.5-3",
    members: {
      agy: { tags: ["plans the work", "writes copy", "searches the web"], model: AGY_TOP, effort: "high" },
      claude: { tags: ["makes slides", "makes SVGs", "makes charts"], model: "opus", effort: "high" },
      codex: { tags: ["makes pictures", "reviews visuals", "fact-checks"], model: CODEX_TOP, effort: "high" },
    },
  },
  {
    // Antigravity writes; Claude Code edits it; Codex draws for it and checks the facts.
    id: "writing",
    name: "Writing",
    icon: "M4 20l4-1 11-11-3-3L5 16zM14 7l3 3M4 20h16",
    members: {
      agy: { tags: ["writes articles", "searches the web", "plans the work"], model: AGY_TOP, effort: "high" },
      claude: { tags: ["writes docs", "edits writing", "careful"], model: "opus", effort: "high" },
      codex: { tags: ["makes pictures", "makes diagrams", "fact-checks"], model: CODEX_TOP, effort: "high" },
    },
  },
  {
    id: "research",
    name: "Research",
    icon: "M10.5 4a6.5 6.5 0 1 1 0 13 6.5 6.5 0 0 1 0-13zM15.5 15.5 20 20",
    members: {
      claude: { tags: ["searches the web", "reads long files", "fact-checks"], model: "opus", effort: "high" },
      agy: { tags: ["searches the web", "reads long files", "writes articles"], model: AGY_TOP, effort: "xhigh" },
      grok: { tags: ["searches the web", "fact-checks", "fast"], model: GROK_TOP, effort: "high" },
      dsh: { tags: ["analyses data", "makes charts"], model: DSH_PRO, effort: "max" },
    },
  },
  {
    id: "data",
    name: "Data & Viz",
    icon: "M4 4v14a2 2 0 0 0 2 2h14M9 16v-4M13.5 16V7M18 16v-6",
    members: {
      dsh: { tags: ["analyses data", "writes code", "optimizes code"], model: DSH_PRO, effort: "max" },
      claude: { tags: ["makes charts", "makes diagrams", "writes docs"], model: "opus", effort: "high" },
      agy: { tags: ["reads long files", "searches the web", "fact-checks"], model: AGY_TOP, effort: "high" },
    },
  },
  {
    id: "qa",
    name: "Bug Hunt & QA",
    icon: "M12 8a5 5 0 0 1 5 5v2a5 5 0 0 1-10 0v-2a5 5 0 0 1 5-5zM9 8.5a3 3 0 0 1 6 0M12 12v8M8.5 3l1.6 2.6M15.5 3l-1.6 2.6M7 14H3M21 14h-4M7.5 10.5 4.5 8.5M16.5 10.5l3-2M7.8 17.5 5 20M16.2 17.5 19 20",
    members: {
      codex: { tags: ["fixes bugs", "uses a browser", "tests the app", "takes screenshots"], model: CODEX_TOP, effort: "xhigh" },
      claude: { tags: ["explores codebases", "fixes bugs", "audits security"], model: "opus", effort: "xhigh" },
      grok: { tags: ["explores codebases", "fixes bugs", "fast"], model: GROK_TOP, effort: "high" },
      dsh: { tags: ["writes tests", "fast"], model: DSH_PRO, effort: "high" },
    },
  },
  {
    id: "review",
    name: "Review",
    icon: "M12 3.5 19 6v5.5c0 4.2-2.9 7.6-7 9-4.1-1.4-7-4.8-7-9V6zM9 12l2.2 2.2L15.5 10",
    members: {
      claude: { tags: ["reviews code", "audits security", "careful"], model: "opus", effort: "xhigh" },
      codex: { tags: ["reviews code", "fixes bugs", "trims bloat"], model: CODEX_TOP, effort: "xhigh" },
      agy: { tags: ["reviews code", "reviews visuals", "fact-checks"], model: AGY_TOP, effort: "high" },
      grok: { tags: ["reviews code", "fact-checks", "fast"], model: GROK_TOP, effort: "high" },
    },
  },
];

/** The level itself where the model takes it, else the nearest lower one, else its first. Null where it takes none. */
function levelFor(wanted: string, levels: string[]): string | null {
  if (levels.includes(wanted)) return wanted;
  const lower = LEVEL_ORDER.slice(0, Math.max(0, LEVEL_ORDER.indexOf(wanted))).reverse();
  return lower.find((level) => levels.includes(level)) ?? levels[0] ?? null;
}

/**
 * The model and reasoning a preset gives an agent: the first it names that the agent lists (or its
 * first, where the agent has not said yet), at the level it names or the nearest lower one the model
 * takes. Nothing, where it names none or the agent lists none of them.
 */
export function presetModel(wants: PresetMember, offered: AgentOptions | null | undefined): Partial<TeamMember> {
  const named = typeof wants.model === "string" ? [wants.model] : (wants.model ?? []);
  if (!named.length) return {};
  if (!offered) return { model: named[0], effort: wants.effort ?? null };
  const listed = modelsFor(offered);
  for (const value of named) {
    const model = listed.find((one) => one.value === value);
    if (model) return { model: value, effort: wants.effort ? levelFor(wants.effort, model.efforts) : null };
  }
  return {};
}

/** A team made a ready-made one, over the agents `ids` and the ones it names. */
export function withPreset(team: Team, preset: Preset, ids: string[], offered: Offered = {}): Team {
  const members = { ...team.members };
  for (const id of new Set([...ids, ...Object.keys(preset.members)])) {
    const wants = preset.members[id];
    members[id] = wants
      ? { ...memberOf(team, id), on: true, tags: [...wants.tags], ...presetModel(wants, offered[id]), full: wants.full === true }
      : { ...memberOf(team, id), on: false, full: false };
  }
  return { ...team, members };
}

/** Whether a team is a ready-made one, as far as the agents that can be asked go. */
export function isPreset(team: Team, preset: Preset, ids: string[], offered: Offered = {}): boolean {
  if (ids.length === 0) return false;
  return ids.every((id) => {
    const member = memberOf(team, id);
    const wants = preset.members[id];
    if (!wants) return !member.on;
    const given = presetModel(wants, offered[id]);
    const onModel = !("model" in given) || (member.model === given.model && (member.effort ?? null) === (given.effort ?? null));
    return member.on && sameTags(member.tags, wants.tags) && onModel && Boolean(member.full) === (wants.full === true);
  });
}

/** What a ready-made team asks of an agent, for its tooltip: "writes code · makes video · Opus 5.5 · Max". */
export function presetWords(wants: PresetMember, offered: AgentOptions | null | undefined): string {
  const given = presetModel(wants, offered);
  const model = "model" in given ? modelWords(given as TeamMember, offered) : null;
  return [...wants.tags, ...(model ? [model] : []), ...(wants.full ? [FULL_LABEL.toLowerCase()] : [])].join(" · ");
}

/** What the switch for full control is called, and what it does on this agent. */
export const FULL_LABEL = "Full control";
export function fullTitle(agent: string): string {
  if (agent === "codex") return "Full access, and any app on the computer without asking";
  return "Full access, whatever Ruddy’s own mode";
}

/**
 * How freely each agent's modes let it work, lowest first, as team.rs `level` has them: asks (0),
 * edits (1), auto (2), full access (3). Plan has none.
 */
const MODE_LEVELS: Record<string, Record<string, number>> = {
  claude: { default: 0, acceptEdits: 1, auto: 2, bypassPermissions: 3 },
  codex: { "read-only": 0, auto: 2, "full-access": 3 },
  agy: { default: 0, "accept-edits": 1, auto: 2, "full-access": 3 },
  grok: { default: 0, acceptEdits: 1, auto: 2, bypassPermissions: 3 },
  dsh: { "read-only": 0, "workspace-write": 2, "danger-full-access": 3 },
  pi: { read: 0, ask: 0, full: 3 },
};

/** The mode an agent's run takes when given none, as team.rs `usual_mode`. Claude Code's is taken as Ask first. */
const USUAL_MODES: Record<string, string> = { claude: "default", codex: "auto", agy: "default", grok: "default", dsh: "workspace-write", pi: "ask" };

/**
 * The mode a worker works in, as team.rs `mode_of` decides it: with full control, its freest; else, on
 * the manager's agent, the manager's mode; else its freest mode at the manager's level, never below its
 * usual one. Claude Code's Auto needs a model that has it (`autoOk`), else Accept edits.
 * Returns the mode's value, its usual one included.
 */
export function workerMode(leadAgent: string, leadMode: string | null, agent: string, full: boolean, autoOk: boolean): string | null {
  const levels = MODE_LEVELS[agent];
  const usual = USUAL_MODES[agent];
  if (!levels || !usual) return null;
  const at = (level: number): string => {
    const wanted = Math.max(level, levels[usual] ?? 0);
    let best: string | null = null;
    for (const [mode, l] of Object.entries(levels)) {
      if (l > wanted) continue;
      if (best === null || l > levels[best] || (l === levels[best] && mode === usual)) best = mode;
    }
    if (agent === "claude" && best === "auto" && !autoOk) return at(1);
    return best ?? usual;
  };
  if (full) return at(3);
  if (agent === leadAgent) {
    if (agent === "claude" && leadMode === "auto" && !autoOk) return "acceptEdits";
    return leadMode ?? usual;
  }
  const leadLevel = MODE_LEVELS[leadAgent]?.[leadMode ?? USUAL_MODES[leadAgent] ?? ""];
  return leadLevel === undefined ? usual : at(leadLevel);
}

/** The note a message keeps when it changed that: `codex:full control`, `codex:full control off`. */
export const FULL_NOTE = "full control";

export type Offered = Record<string, AgentOptions | null | undefined>;

/** What the composer is given when its message goes to Ruddy. */
export interface TeamSetup {
  /** Tells one place a message goes from another. Changes made for one are not carried to the next. */
  key: string;
  /** The usual team here: the project's own, or the one for every project. */
  usual: Team;
  /** The project the message goes to, which Save as usual can keep a team for. */
  project: { id: string; name: string } | null;
  /** The thread's own team, when one was set for it. */
  own: Team | null;
  /**
   * While Ruddy works in the thread: the team in force for its turn, which a change is applied to
   * at once (`team.rs` `team_apply`). Also one changed for this turn only.
   */
  now?: Team | null;
  /** The workers this thread's Ruddy has at work, which a change of their agent can move or stop. */
  atWork?: AtWork[];
  /** Puts a changed team in force now, while Ruddy works. */
  /** False where Ruddy's turn had ended: nothing was changed, and the next message takes it along. */
  onApply?(team: Team, scope: string, note: string[], shown: TeamShown[], workers: ForWorker[]): Promise<boolean>;
  /**
   * For a new thread: the team the project's newest thread kept, also where a usual team was
   * saved, which it starts from as if picked again. Reset still goes back to the usual one.
   */
  carried?: Team | null;
  /** Ruddy's usual words: what a text is until the user writes one. */
  words: TeamWords;
  /** The agents Ruddy can ask now: installed, signed in and switched on. Null until they have said. */
  agents: AgentStatus[] | null;
  /** What each agent has listed, for the model and reasoning it is given. */
  offered: Offered;
  /** Saves a team as the usual one, for this project or every project. */
  onUsual(team: Team, where: UsualFor): Promise<void>;
  /**
   * Ruddy leads the next message, so it takes the team along. The team shows in the model picker's
   * Ruddy tab either way, to be set before a model is picked for Ruddy to lead with.
   */
  leads: boolean;
}

const NOBODY: TeamMember = { on: false, tags: [] };

/** Whether Ruddy may answer what the agents it asked want allowed, and what they ask. It may unless the team says no. */
export function answersOf(team: Team): boolean {
  return team.answers !== false;
}

/** What the switch for it is called, and what it does, for the places that show it. */
export const ANSWERS_LABEL = "Ruddy answers requests";
export const ANSWERS_TITLE = "Ruddy may allow or deny what the agents it asked want to do, and answer their questions. You see every request and can answer first.";

/** The note a message keeps when it changed that: `ruddy:answers`, `ruddy:answers off`. */
export const ANSWERS_NOTE = "answers";

/** An agent's place on a team. One that is not named is not asked. */
export function memberOf(team: Team, id: string): TeamMember {
  return team.members[id] ?? NOBODY;
}

export function withMember(team: Team, id: string, change: Partial<TeamMember>): Team {
  return { ...team, members: { ...team.members, [id]: { ...memberOf(team, id), ...change } } };
}

/** The agents that can be asked now, in the order Ruddy lists them. Null until they have said who is signed in. */
export function askable(agents: AgentStatus[] | null, off: string[]): AgentStatus[] | null {
  return agents?.filter((a) => a.supported && a.installed && a.signedIn !== false && !off.includes(a.id)) ?? null;
}

/** A tag as it is kept: a listed one as it is spelled, any other in lower case, single spaces, no longer than a few words. */
export function tagOf(words: string): string {
  const tag = words.trim().toLowerCase().replace(/\s+/g, " ").slice(0, 48);
  return SPELLED.get(tag) ?? tag;
}

/** A text the user wrote, or null for one left as it comes: an emptied field is left as it comes. */
export function written(text: string | null | undefined): string | null {
  return text && text.trim() ? text : null;
}

/** The team's own texts, and what a message's note calls each: `ruddy:instructions`. */
export const TEAM_TEXTS = [
  { key: "instructions", note: "instructions" },
  { key: "answering", note: "permission rules" },
  { key: "assembleSystem", note: "worker picker prompt" },
  { key: "forkNote", note: "fork note" },
] as const;

export type TeamTextKey = (typeof TEAM_TEXTS)[number]["key"];

function sameText(a: Team, b: Team, key: TeamTextKey): boolean {
  return written(a[key]) === written(b[key]);
}

/** A project's own team with every project's texts where it has none of its own, as `team.rs` `usual_for` has it. */
export function resolvedTeam(own: Team | null | undefined, every: Team): Team {
  if (!own) return every;
  const team: Team = { ...own, members: { ...own.members } };
  for (const { key } of TEAM_TEXTS) team[key] = written(own[key]) ?? written(every[key]);
  for (const [id, member] of Object.entries(own.members)) {
    const theirs = every.members[id];
    if (theirs) team.members[id] = { ...member, brief: written(member.brief) ?? written(theirs.brief), reads: written(member.reads) ?? written(theirs.reads) };
  }
  return team;
}

/**
 * A project's team as it is kept: a text that is every project's is left out, so it follows that
 * one as it changes. Null where nothing of its own is left. `team.rs` `set_usual` does the same.
 */
export function ownTeam(team: Team, every: Team): Team | null {
  const own: Team = { ...team, members: { ...team.members } };
  for (const { key } of TEAM_TEXTS) own[key] = sameText(team, every, key) ? null : written(team[key]);
  for (const [id, member] of Object.entries(team.members)) {
    const theirs = every.members[id];
    if (!theirs) continue;
    own.members[id] = {
      ...member,
      brief: written(member.brief) === written(theirs.brief) ? null : written(member.brief),
      reads: written(member.reads) === written(theirs.reads) ? null : written(member.reads),
    };
  }
  return sameTeam(resolvedTeam(own, every), every) ? null : own;
}

/**
 * A thread's team, to be kept as a project's. A thread that leaves a text out has Ruddy's words
 * there; a project that does has every project's. So Ruddy's words are written out where they differ.
 */
export function asProjectTeam(team: Team, every: Team, words: TeamWords): Team {
  const out: Team = { ...team, members: { ...team.members } };
  for (const { key } of TEAM_TEXTS) if (!written(team[key]) && written(every[key])) out[key] = words[key];
  for (const [id, member] of Object.entries(team.members)) {
    if (!written(member.brief) && written(every.members[id]?.brief)) out.members[id] = { ...member, brief: words.briefs[id] ?? null };
  }
  return out;
}

function sameTags(a: string[], b: string[]): boolean {
  return a.length === b.length && a.every((tag) => b.includes(tag));
}

function sameMember(a: TeamMember, b: TeamMember): boolean {
  return (
    a.on === b.on &&
    sameTags(a.tags, b.tags) &&
    (a.model ?? null) === (b.model ?? null) &&
    (a.effort ?? null) === (b.effort ?? null) &&
    written(a.reads) === written(b.reads) &&
    written(a.brief) === written(b.brief) &&
    Boolean(a.full) === Boolean(b.full) &&
    isFast(a) === isFast(b)
  );
}

/**
 * Whether two teams ask the same workers for the same work on the same models, as far as the
 * agents `ids` go: what a kind of work sets. Their texts, and what an agent that is off was for, are not looked at.
 */
export function sameWorkers(a: Team, b: Team, ids: string[]): boolean {
  return ids.every((id) => {
    const one = memberOf(a, id);
    const other = memberOf(b, id);
    if (one.on !== other.on) return false;
    if (!one.on) return true;
    return (
      sameTags(one.tags, other.tags) &&
      (one.model ?? null) === (other.model ?? null) &&
      (one.effort ?? null) === (other.effort ?? null) &&
      Boolean(one.full) === Boolean(other.full) &&
      isFast(one) === isFast(other)
    );
  });
}

export function sameTeam(a: Team, b: Team): boolean {
  const ids = new Set([...Object.keys(a.members), ...Object.keys(b.members)]);
  for (const id of ids) if (!sameMember(memberOf(a, id), memberOf(b, id))) return false;
  return TEAM_TEXTS.every(({ key }) => sameText(a, b, key)) && answersOf(a) === answersOf(b);
}

/** A team as it is sent and saved: emptied texts are left out. */
function tidy(team: Team): Team {
  const members: Record<string, TeamMember> = {};
  for (const [id, member] of Object.entries(team.members)) {
    members[id] = {
      ...member,
      reads: written(member.reads),
      brief: written(member.brief),
      full: member.full || undefined,
      speed: isFast(member) ? "fast" : undefined,
    };
  }
  // Said only where it is not so, as the app keeps it.
  const texts = Object.fromEntries(TEAM_TEXTS.map(({ key }) => [key, written(team[key])]));
  return { ...team, members, ...texts, answers: answersOf(team) ? undefined : false };
}

/** A team with only these agents on it. What is kept of the others stays, switched off. */
function onlyThose(team: Team, ids: string[]): Team {
  const members: Record<string, TeamMember> = {};
  for (const [id, member] of Object.entries(team.members)) {
    members[id] = member.on && !ids.includes(id) ? { ...member, on: false } : member;
  }
  return { ...team, members };
}

export function levelName(level: string): string {
  return EFFORT_NAMES[level] ?? level;
}

/** The models a member can be given: the agent's own, without the entry that stands for its default. */
export function modelsFor(offered: AgentOptions | null | undefined): ModelOption[] {
  return offered?.models.filter((model) => model.value !== null) ?? [];
}

/**
 * An older model, to fold away in a long list: a dated one Claude Code lists beside its alias, or one
 * Codex itself calls legacy or previous generation.
 */
export function isOlderModel(model: ModelOption, all: ModelOption[]): boolean {
  return isOlder(model, all) || /^(legacy|previous generation)\b/i.test(model.description ?? "");
}

/** A long list of an agent's models, the newer apart from the older ones that fold away. A short list keeps them all. */
export function foldModels(models: ModelOption[]): { newer: ModelOption[]; older: ModelOption[] } {
  if (models.length <= SECTION_AT) return { newer: models, older: [] };
  const older = models.filter((model) => isOlderModel(model, models));
  return { newer: models.filter((model) => !older.includes(model)), older };
}

/**
 * The reasoning levels to pick from: the given model's, or while none is given those of the model the agent
 * runs on by itself (its Default entry's, else the model it names), else the first model's.
 */
export function levelsFor(member: TeamMember, offered: AgentOptions | null | undefined): string[] {
  const models = modelsFor(offered);
  if (member.model) return (models.find((model) => model.value === member.model) ?? models[0])?.efforts ?? [];
  const own = offered?.models.find((model) => model.value === null);
  return own?.efforts ?? resolvePick({}, offered)?.model?.efforts ?? models[0]?.efforts ?? [];
}

/** Whether a member is given its agent's fast output. */
export function isFast(member: TeamMember): boolean {
  return member.speed === "fast";
}

/** Whether the model a member runs on has a fast output: the one it is given, or else its agent's default. */
export function canBeFast(member: TeamMember, offered: AgentOptions | null | undefined): boolean {
  return Boolean(offered?.models.find((model) => model.value === (member.model ?? null))?.fast);
}

/** "V4.1 Pro · High · Fast": the model, reasoning and speed a member is given. Null while it is left on its own settings. */
export function modelWords(member: TeamMember, offered: AgentOptions | null | undefined): string | null {
  const fast = isFast(member) ? " · Fast" : "";
  if (!member.model) return member.effort ? `Default · ${levelName(member.effort)}${fast}` : fast ? `Default${fast}` : null;
  const name = offered?.models.find((model) => model.value === member.model)?.name ?? member.model;
  return (member.effort ? `${name} · ${levelName(member.effort)}` : name) + fast;
}

/**
 * A model for a member, with the level it had where the model takes it, or High, or the model's
 * middle one. Fast stays where the new model has a fast output (`offered` says it of the default).
 */
export function withModel(member: TeamMember, model: ModelOption | null, offered?: AgentOptions | null): Partial<TeamMember> {
  const speed = isFast(member) ? { speed: (model ? model.fast : canBeFast({ ...member, model: null }, offered)) ? ("fast" as const) : null } : {};
  if (!model) return { model: null, effort: null, ...speed };
  const levels = model.efforts;
  const effort =
    member.effort && levels.includes(member.effort)
      ? member.effort
      : levels.includes("high")
        ? "high"
        : (levels[Math.floor(levels.length / 2)] ?? null);
  return { model: model.value, effort, ...speed };
}

/** A reasoning level for a member, in place: the model stays as it is, the agent's own while none is given. Null is Default. */
export function withLevel(level: string | null): Partial<TeamMember> {
  return { effort: level };
}

/** Back to the agent's own model and level: nothing is passed. Fast stays where the default model has it. */
export function withDefault(member: TeamMember, offered: AgentOptions | null | undefined): Partial<TeamMember> {
  return withModel(member, null, offered);
}

/**
 * What a member's chip says: the model and level it runs on, named even when they are its agent's own
 * ("Opus 5.5 · High"), and whether they are. Null while the agent has listed nothing.
 */
export function resolvedWords(member: TeamMember, offered: AgentOptions | null | undefined): { words: string; follows: boolean } | null {
  const now = resolvePick(member, offered);
  if (!now?.words) return null;
  return { words: now.words + (isFast(member) ? " · Fast" : ""), follows: now.follows };
}

/** The line Ruddy reads about a member: the user's, or its tags. */
export function readsOf(member: TeamMember): string {
  return written(member.reads) ?? member.tags.join(" · ");
}

/** What is put before every brief for an agent: the user's, or Ruddy's usual words. */
export function briefOf(member: TeamMember, id: string, words: TeamWords): string {
  return member.brief ?? words.briefs[id] ?? "";
}

/** Whether a text of the team is the user's own, and not what it would be anyway. */
export function isOwn(text: string | null | undefined, usual: string): boolean {
  return text !== null && text !== undefined && text !== usual;
}

/**
 * What is different about a team, a few words each, to show with the message that carries it:
 * `dsh:+ makes pictures`, `codex:off`, `dsh:V4.1 Pro · High`. Every change is kept: one cut
 * short hides an agent's changes from the message that made them.
 */
export function teamNote(edited: Team, base: Team, ids: string[], offered: Offered): string[] {
  const out: string[] = [];
  // Who answers a request comes first: it is kept whatever else changed.
  if (answersOf(edited) !== answersOf(base)) out.push(`ruddy:${ANSWERS_NOTE}${answersOf(edited) ? "" : " off"}`);
  for (const id of ids) {
    const now = memberOf(edited, id);
    const was = memberOf(base, id);
    if (now.on !== was.on) out.push(`${id}:${now.on ? "on" : "off"}`);
    // What an agent that is not asked would have done is not news.
    if (!now.on) continue;
    for (const tag of now.tags) if (!was.tags.includes(tag)) out.push(`${id}:+ ${tag}`);
    for (const tag of was.tags) if (!now.tags.includes(tag)) out.push(`${id}:− ${tag}`);
    if ((now.model ?? null) !== (was.model ?? null) || (now.effort ?? null) !== (was.effort ?? null) || isFast(now) !== isFast(was)) {
      out.push(`${id}:${modelWords(now, offered[id]) ?? "Default"}`);
    }
    if (Boolean(now.full) !== Boolean(was.full)) out.push(`${id}:${FULL_NOTE}${now.full ? "" : " off"}`);
    if (written(now.reads) !== written(was.reads)) out.push(`${id}:reads`);
    if (written(now.brief) !== written(was.brief)) out.push(`${id}:brief`);
  }
  for (const { key, note } of TEAM_TEXTS) if (!sameText(edited, base, key)) out.push(`ruddy:${note}`);
  return out;
}

/**
 * The note that says how long a message's changes last, when it is longer than its turn:
 * `ruddy:@thread`, `ruddy:@always`. Kept with the others, as the message has no other place for it.
 */
export const SCOPE_NOTE = "ruddy:@";

export interface Outgoing {
  /** What the message carries of the team. Empty when the team in force is the one to use. */
  how: Pick<How, "team" | "teamScope" | "teamNote" | "teamShown">;
}

/** The whole team as a message shows it: each agent that can be asked, in the order Ruddy lists them. */
export function shownTeam(team: Team, ids: string[], offered: Offered): TeamShown[] {
  return ids.map((id) => {
    const member = memberOf(team, id);
    if (!member.on) return { agent: id, on: false };
    const model = modelWords(member, offered[id]);
    return { agent: id, on: true, tags: [...member.tags], ...(model ? { model } : {}), ...(member.full ? { full: true } : {}) };
  });
}

/**
 * The team a place shows before anything is changed there: the one in force while Ruddy works,
 * the thread's own, the one carried over, or the usual one.
 */
export function startingTeam(setup: Pick<TeamSetup, "now" | "own" | "carried" | "usual">): Team {
  return setup.now ?? setup.own ?? setup.carried ?? setup.usual;
}

/**
 * How many changes a draft makes to the team in force, as the bar that applies them counts them:
 * an agent each, and one each for Ruddy's own texts and for whether it answers requests.
 */
export function changeCount(draft: Team, base: Team, ids: string[]): number {
  const agents = ids.filter((id) => !sameMember(memberOf(draft, id), memberOf(base, id))).length;
  return agents + TEAM_TEXTS.filter(({ key }) => !sameText(draft, base, key)).length + Number(answersOf(draft) !== answersOf(base));
}

/** A worker at work for the thread Ruddy leads: its thread, the name Ruddy gave it, and what it runs on. */
export interface AtWork {
  thread: string;
  name: string;
  agent: string;
  /** The model it works on, as its agent names it, or its options' one. */
  model: string | null;
  options: RunOptions | null;
}

/** What becomes of a worker when a change is applied: it finishes, is moved to the new options, or is stopped. */
export type WorkerChoice = "keep" | "move" | "stop";

/** As `team.rs` `ForWorker`: the user's choice for one worker. */
export interface ForWorker {
  thread: string;
  to: WorkerChoice;
}

/** The workers at work for a thread Ruddy leads, from the threads it asked. */
export function atWorkFor(threads: ThreadSummary[], lead: string): AtWork[] {
  return threads
    .filter((t) => t.asked?.by === lead && (t.status === "working" || t.status === "waiting"))
    .map((t) => ({ thread: t.id, name: t.asked?.name ?? t.title, agent: t.agent, model: t.model ?? t.asked?.options?.model ?? null, options: t.asked?.options ?? null }));
}

/** Whether a change of an agent's place reaches its workers at work, as `team.rs` `touches`: taken off, or a new model, reasoning, speed or control. */
function touches(was: TeamMember, now: TeamMember): boolean {
  if (was.on && !now.on) return true;
  return (
    now.on &&
    ((now.model ?? null) !== (was.model ?? null) || (now.effort ?? null) !== (was.effort ?? null) || isFast(now) !== isFast(was) || Boolean(now.full) !== Boolean(was.full))
  );
}

/** Claude Code takes new options in the middle of its turn; the others start their step again. */
export const SWITCHES = new Set(["claude"]);

/**
 * What a worker at work can be given when its agent's place changes, first the one it gets unless
 * the user picks another. Nothing, where the change does not reach it. A permission taken away
 * never waits: where the team now gives it a lower mode than the one it works in, it has no Let
 * it finish (`team.rs` `fate` holds to that whatever is sent).
 */
export function workerChoices(worker: AtWork, was: TeamMember, now: TeamMember, lead: { agent: string; mode: string | null } | null): WorkerChoice[] {
  if (!touches(was, now)) return [];
  const levels = MODE_LEVELS[worker.agent] ?? {};
  const working = levels[worker.options?.mode ?? ""];
  const given = lead ? workerMode(lead.agent, lead.mode, worker.agent, Boolean(now.full), true) : null;
  // On Codex, full control is every app without asking too, which its run holds from its start.
  const appsTaken = worker.agent === "codex" && Boolean(was.full) && !now.full;
  const taken = appsTaken || (working !== undefined && given !== null && (levels[given] ?? working) < working);
  const other: WorkerChoice = now.on ? "move" : "stop";
  return taken ? [other] : ["keep", other];
}

/** The name of the model a member is given, short: "Opus 5.5", or Default. */
export function givenModel(member: TeamMember, offered: AgentOptions | null | undefined): string {
  if (!member.model) return "Default";
  return offered?.models.find((model) => model.value === member.model)?.name ?? member.model;
}

/**
 * What a message to Ruddy takes along. `draft` is the team as the panel has it, or null while
 * nothing was changed there. The team in force is the thread's own, or else the usual one.
 * What was changed stays with the thread, as its model does, unless it is for `once` this message.
 */
export function outgoingTeam(setup: TeamSetup, draft: Team | null, once: boolean): Outgoing {
  // While Ruddy works, what is in force is the team of its turn, also one changed for that turn only.
  // Nothing changed then, a message takes no team along: it would undo a change for this turn only.
  if (setup.now && !draft) return { how: {} };
  const base = setup.now ?? setup.own ?? setup.usual;
  // A team carried over from the project's newest thread goes as a change of this thread's own.
  const edited = tidy(draft ?? startingTeam(setup));
  const changed = !sameTeam(edited, base);
  // An agent that cannot be asked now is not on the team that goes out, whatever is kept of it.
  const ids = setup.agents?.map((a) => a.id) ?? null;
  const sent = ids ? onlyThose(edited, ids) : edited;
  // A thread whose team is the usual one again has none of its own from now on: it follows the
  // usual one as that changes. One saved as the usual team gets there too.
  const usualAgain = !once && setup.own !== null && sameTeam(edited, tidy(setup.usual));
  if (!usualAgain && sameTeam(sent, base)) return { how: {} };
  const listed = ids ?? Object.keys(edited.members);
  const changes = changed ? teamNote(edited, base, listed, setup.offered) : [];
  const lasting = changed && !once;
  // A change kept for longer than the turn says so first.
  const note = lasting && changes.length ? [`${SCOPE_NOTE}thread`, ...changes] : changes;
  const teamScope = usualAgain ? "usual" : lasting ? "thread" : "turn";
  // With what changed goes the whole team, so the message can show who was asked and for what.
  const shown = note.length ? { teamNote: note, teamShown: shownTeam(edited, listed, setup.offered) } : {};
  return { how: { team: sent, teamScope, ...shown } };
}
