import type { AgentOptions, ModeOption, ModelOption, RunOptions } from "./types";
import { prefs } from "./prefs";

const KEY = "ruddy:run-options";
const AGENT_KEY = "ruddy:agent";
const STARRED_KEY = "ruddy:starred-models";
const RUDDY_KEY = "ruddy:leads";

export const NOTHING_PICKED: RunOptions = { model: null, effort: null, mode: null, speed: null };

export const EFFORT_NAMES: Record<string, string> = {
  off: "Off",
  minimal: "Minimal",
  low: "Low",
  medium: "Medium",
  high: "High",
  xhigh: "Extra high",
  max: "Max",
  ultra: "Ultra",
  persistent: "Persistent",
};

/** Past this many models, the picker folds an agent's older ones away. */
export const SECTION_AT = 8;

/** Where an agent's picks are kept. Claude Code's keep the place they had before there was a second agent. */
function keyFor(agent: string): string {
  return agent === "claude" ? KEY : `${KEY}:${agent}`;
}

/** One agent's picks from last time. They apply to every project until changed. */
export function storedOptions(agent = "claude"): RunOptions {
  try {
    const saved: unknown = JSON.parse(prefs.getItem(keyFor(agent)) ?? "null");
    if (saved && typeof saved === "object") {
      const pick = (key: keyof RunOptions) => {
        const value = (saved as Record<string, unknown>)[key];
        return typeof value === "string" && value ? value : null;
      };
      return { model: pick("model"), effort: pick("effort"), mode: pick("mode"), speed: pick("speed") };
    }
  } catch {
    // Unreadable picks are the same as none.
  }
  return NOTHING_PICKED;
}

export function storeOptions(picked: RunOptions, agent = "claude") {
  try {
    const { model, effort, mode, speed } = picked;
    prefs.setItem(keyFor(agent), JSON.stringify({ model, effort, mode, speed }));
  } catch {
    // Remembering the picks is a nicety; carry on without it.
  }
}

/** The agent whose model was picked last. A new thread starts on it. */
export function storedAgent(): string {
  try {
    return prefs.getItem(AGENT_KEY) || "claude";
  } catch {
    return "claude";
  }
}

export function storeAgent(agent: string) {
  try {
    prefs.setItem(AGENT_KEY, agent);
  } catch {
    // As above.
  }
}

/** Whether the model picked last was picked for Ruddy to lead with. A new thread starts the same way. Until a pick is made, Ruddy leads. */
export function storedRuddy(): boolean {
  try {
    return prefs.getItem(RUDDY_KEY) !== "off";
  } catch {
    return true;
  }
}

export function storeRuddy(on: boolean) {
  try {
    prefs.setItem(RUDDY_KEY, on ? "on" : "off");
  } catch {
    // As above.
  }
}

export function pickedModel(picked: RunOptions, offered: AgentOptions): ModelOption | undefined {
  return offered.models.find((m) => m.value === picked.model) ?? offered.models[0];
}

/** The modes that work with a model. Claude Code's `auto` needs a model that supports it. */
export function modesFor(model: ModelOption | undefined, offered: AgentOptions): ModeOption[] {
  return offered.modes.filter((mode) => mode.value !== "auto" || model?.autoMode);
}

/** Drops picks the agent does not offer, or that do not go with the picked model. */
export function fit(picked: RunOptions, offered: AgentOptions): RunOptions {
  const model = pickedModel(picked, offered);
  const effort = picked.effort && model?.efforts.includes(picked.effort) ? picked.effort : null;
  const mode = modesFor(model, offered).some((m) => m.value === picked.mode) ? picked.mode : null;
  const speed = picked.speed === "fast" && model?.fast ? "fast" : null;
  return { model: model?.value ?? null, effort, mode, speed };
}

/** A readable name for a model id a thread reported, e.g. `claude-opus-5-5` → "Opus 5.5". Default is never the name: it names the model. */
export function modelName(id: string | null, offered: AgentOptions | null): string | null {
  if (!id) return null;
  return offered?.models.find((m) => m.value !== null && (m.resolved === id || m.value === id))?.name ?? id;
}

/** A level the agent picks itself: what Default's reasoning is when its settings name none. */
export const AUTO_LEVEL = "auto";

/** Every level any agent lists, lowest first, for finding the nearest one a model takes. */
const LEVEL_ORDER = ["off", "none", "minimal", "low", "medium", "high", "xhigh", "max", "ultra", "persistent"];

/** What a pick runs on, as far as Ruddy can tell: the model and level, and whether each is picked or the agent's own. */
export interface ResolvedPick {
  /** The listed model it runs on, never the entry for Default. Null when the agent's is not listed or not known. */
  model: ModelOption | null;
  /** That model's name, or the id the agent gave. Null when not known. */
  name: string | null;
  /** The level it runs at: one of the model's, `auto` when the agent picks, null when the model takes none. */
  effort: string | null;
  /** "High", or "Auto". Null when the model takes no level. */
  effortName: string | null;
  /** A model was picked, and is passed. */
  ownModel: boolean;
  /** A level was picked that the model takes, and is passed. */
  ownEffort: boolean;
  /** Nothing is passed: the agent's own setting decides both. */
  follows: boolean;
  /** "Opus 5.5 · High", "Opus 5.5 · Auto", "Haiku 4.5". Null while the model is not known. */
  words: string | null;
}

/** The level Default comes to on a model: the agent's own where the model takes it, else the nearest lower one. */
function defaultLevel(level: string | null | undefined, levels: string[]): string | null {
  if (!levels.length) return null;
  if (!level) return AUTO_LEVEL;
  if (levels.includes(level)) return level;
  const at = LEVEL_ORDER.indexOf(level);
  for (let i = at; i >= 0; i--) if (levels.includes(LEVEL_ORDER[i])) return LEVEL_ORDER[i];
  return levels[0];
}

/** "High" for `high`, "Auto" for the agent's own pick. */
export function effortLabel(level: string | null): string | null {
  if (!level) return null;
  return level === AUTO_LEVEL ? "Auto" : (EFFORT_NAMES[level] ?? level);
}

/**
 * The model and level a pick runs on. Null in either means "pass nothing": the agent's own setting, which
 * `offered` names (`defaultModel`, `defaultEffort`). An agent that lists no entry for Default runs on its
 * first model when nothing is picked, as `fit` gives it. Null while the agent has listed nothing.
 */
export function resolvePick(pick: { model?: string | null; effort?: string | null }, offered: AgentOptions | null | undefined): ResolvedPick | null {
  if (!offered) return null;
  const listed = offered.models.filter((m) => m.value !== null);
  const own = offered.models.find((m) => m.value === null);
  const byId = (id: string) => listed.find((m) => m.value === id) ?? listed.find((m) => m.resolved === id);
  let model: ModelOption | null;
  let name: string | null;
  if (pick.model) {
    model = listed.find((m) => m.value === pick.model) ?? null;
    name = model?.name ?? pick.model;
  } else {
    const id = offered.defaultModel ?? own?.resolved ?? null;
    model = id ? (byId(id) ?? null) : own ? null : (listed[0] ?? null);
    name = model?.name ?? id;
  }
  // Default's levels are those of the model it stands for, as the agent lists them on its Default entry.
  const levels = (!pick.model && own ? own.efforts : model?.efforts) ?? [];
  const ownEffort = Boolean(pick.effort && levels.includes(pick.effort));
  const effort = ownEffort ? (pick.effort ?? null) : defaultLevel(offered.defaultEffort, levels);
  const effortName = effortLabel(effort);
  const ownModel = Boolean(pick.model);
  return {
    model,
    name,
    effort,
    effortName,
    ownModel,
    ownEffort,
    follows: !ownModel && !ownEffort,
    words: name ? (effortName ? `${name} · ${effortName}` : name) : null,
  };
}

/** What the agent runs on with nothing picked: its own model and level. */
export function cliDefault(offered: AgentOptions | null | undefined): ResolvedPick | null {
  return resolvePick({}, offered);
}

/** The level Default comes to on the picked model, for "Default (High)". Null when the model takes none. */
export function defaultEffortName(pick: { model?: string | null }, offered: AgentOptions | null | undefined): string | null {
  return resolvePick({ model: pick.model ?? null, effort: null }, offered)?.effortName ?? null;
}

/** An agent's name where there is little room, as in "Claude picks". */
const SHORT_NAMES: Record<string, string> = { claude: "Claude", codex: "Codex", agy: "Antigravity", dsh: "DeepSeek", pi: "Pi" };

/**
 * Reasoning's Default in words: "Auto · Claude picks" where the agent has no level set and picks one
 * itself, "Max · from Codex" where it has one; and the same as a sentence. Null when the model takes none.
 */
export function defaultEffortWords(
  agent: { id: string; name: string },
  pick: { model?: string | null },
  offered: AgentOptions | null | undefined,
): { words: string; title: string } | null {
  const now = resolvePick({ model: pick.model ?? null, effort: null }, offered);
  if (!now?.effortName) return null;
  const short = SHORT_NAMES[agent.id] ?? agent.name;
  if (now.effort === AUTO_LEVEL) return { words: `Auto · ${short} picks`, title: `${agent.name} has no level set, so it picks one itself` };
  return { words: `${now.effortName} · from ${short}`, title: `${agent.name} runs at ${now.effortName} by itself` };
}

/** A chip's tooltip: where Default comes from, or what was picked and what Default would be. */
export function pickTitle(agentName: string, pick: { model?: string | null; effort?: string | null }, offered: AgentOptions | null | undefined): string | undefined {
  const now = resolvePick(pick, offered);
  if (!now) return undefined;
  const usual = cliDefault(offered);
  const from = offered?.defaultSource;
  const auto = now.effort === AUTO_LEVEL ? `\n${agentName} picks its own reasoning level.` : "";
  if (now.follows) return `Default: ${agentName}’s own setting${usual?.words ? `\n${usual.words}${from ? ` · ${from}` : ""}` : ""}${auto}`;
  return `Yours: ${now.words ?? "picked"}${usual?.words ? `\nDefault would be ${usual.words}` : ""}${auto}`;
}

/** "Opus" for "Opus 4.8": the line a model belongs to. */
function line(model: ModelOption): string {
  return model.name.trim().split(/\s+/)[0]?.toLowerCase() ?? "";
}

/**
 * A pinned version of a line that also has a "latest" alias, such as `claude-opus-4-8` next to `opus`.
 * Models with no alias in their line are never older, so a new line is not hidden by accident.
 */
export function isOlder(model: ModelOption, all: ModelOption[]): boolean {
  if (!model.value || !/\d/.test(model.value)) return false;
  return all.some((other) => other.value !== null && !/\d/.test(other.value) && line(other) === line(model));
}

/** The key a model is stored under: agent and model value. The agent's default model has an empty value. */
export function modelKey(agentId: string, value: string | null): string {
  return `${agentId}:${value ?? ""}`;
}

function readList(key: string): string[] {
  try {
    const saved: unknown = JSON.parse(prefs.getItem(key) ?? "[]");
    return Array.isArray(saved) ? saved.filter((v): v is string => typeof v === "string") : [];
  } catch {
    return [];
  }
}

function writeList(key: string, list: string[]) {
  try {
    prefs.setItem(key, JSON.stringify(list));
  } catch {
    // A nicety; carry on without it.
  }
}

export function starredModels(): string[] {
  return readList(STARRED_KEY);
}

export function toggleStarred(key: string): string[] {
  const now = starredModels();
  const next = now.includes(key) ? now.filter((k) => k !== key) : [...now, key];
  writeList(STARRED_KEY, next);
  return next;
}
