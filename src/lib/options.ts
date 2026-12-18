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

/** A readable name for a model id a thread reported, e.g. `claude-opus-5-5` → "Opus 5.5". */
export function modelName(id: string | null, offered: AgentOptions | null): string | null {
  if (!id) return null;
  return offered?.models.find((m) => m.resolved === id || m.value === id)?.name ?? id;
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
