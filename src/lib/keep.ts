import { fit, modelKey } from "./options";
import type { AgentOptions, RunOptions } from "./types";
import { prefs } from "./prefs";

/**
 * What stays as you move between threads and models (candidate A of the box mocks, "Picks that stay").
 * A thread keeps its own model, level, speed and mode, as Claude Code binds a model to its session;
 * a model keeps the level it was last used with, as T3 Code keeps options per model.
 */

/** A thread's own picks: what its next message goes with. */
export interface Kept extends RunOptions {
  agent: string;
  ruddy?: boolean;
}

const THREADS = "ruddy:thread-picks";
const LEVELS = "ruddy:model-levels";
/** Set once the picks that agents' threads Ruddy asked for took from the agent's last pick are let go. */
const MENDED = "ruddy:asked-picks-mended";

function read(key: string): Record<string, unknown> {
  try {
    const saved: unknown = JSON.parse(prefs.getItem(key) ?? "null");
    return saved && typeof saved === "object" && !Array.isArray(saved) ? (saved as Record<string, unknown>) : {};
  } catch {
    // Unreadable is the same as nothing kept.
    return {};
  }
}

function write(key: string, value: unknown) {
  try {
    prefs.setItem(key, JSON.stringify(value));
  } catch {
    // Keeping them is a nicety; carry on without it.
  }
}

const text = (value: unknown) => (typeof value === "string" && value ? value : null);

/** Every thread's own picks, by thread id. */
export function storedThreadPicks(): Record<string, Kept> {
  const out: Record<string, Kept> = {};
  for (const [id, value] of Object.entries(read(THREADS))) {
    if (!value || typeof value !== "object") continue;
    const v = value as Record<string, unknown>;
    const agent = text(v.agent);
    if (!agent) continue;
    out[id] = {
      agent,
      model: text(v.model),
      effort: text(v.effort),
      mode: text(v.mode),
      speed: text(v.speed),
      ...(v.ruddy === true ? { ruddy: true } : {}),
    };
  }
  return out;
}

export function storeThreadPicks(all: Record<string, Kept>) {
  write(THREADS, all);
}

/** The level last used with a model. Null is Default, picked on purpose; undefined is none kept yet. */
export function levelFor(agent: string, model: string | null): string | null | undefined {
  const all = read(LEVELS);
  const key = modelKey(agent, model);
  if (!(key in all)) return undefined;
  return text(all[key]);
}

export function keepLevel(agent: string, model: string | null, effort: string | null) {
  const all = read(LEVELS);
  const key = modelKey(agent, model);
  if (all[key] === effort) return;
  write(LEVELS, { ...all, [key]: effort });
}

/**
 * The model in the agent's list that a thread last ran on, as the agent named it (`claude-opus-5-5`).
 * An alias that resolves to it (`opus`) is preferred, the one already picked first of all.
 * Undefined when the list has none of that name.
 */
export function modelFromRun(ran: string | null | undefined, offered: AgentOptions | null | undefined, now: string | null): string | null | undefined {
  if (!ran || !offered) return undefined;
  const id = ran.replace(/\[[^\]]*\]$/, "");
  // Default names the model it runs on too, but a thread that ran on it is kept on the model it named.
  const hits = offered.models.filter((m) => m.value !== null && (m.resolved === id || m.value === id));
  if (!hits.length) return undefined;
  return (hits.find((m) => m.value === now) ?? hits.find((m) => m.resolved === id) ?? hits[0]).value;
}

/**
 * What a thread's next message goes with: its own picks, fitted to what the agent offers now. A thread
 * Ruddy asked for starts from what Ruddy started it with, as Ruddy's own messages to it go with that.
 * A thread from before picks were kept starts from the model it last ran on, at the level last used
 * with that model, and otherwise from the agent's last pick.
 */
export function threadOptions(
  kept: Kept | undefined,
  agent: string,
  ran: string | null | undefined,
  last: RunOptions,
  offered: AgentOptions | null | undefined,
  started?: RunOptions | null,
): RunOptions {
  if (kept && kept.agent === agent) {
    const { agent: _agent, ruddy: _ruddy, ...options } = kept;
    return offered ? fit(options, offered) : options;
  }
  if (started && (!started.agent || started.agent === agent)) {
    const options: RunOptions = { model: started.model ?? null, effort: started.effort ?? null, mode: started.mode ?? null, speed: started.speed ?? null };
    return offered ? fit(options, offered) : options;
  }
  const model = modelFromRun(ran, offered, last.model);
  if (model === undefined) return last;
  const level = levelFor(agent, model);
  const guess: RunOptions = { ...last, model, effort: level !== undefined ? level : last.effort };
  return offered ? fit(guess, offered) : guess;
}

/**
 * Until 2026-12-15 a thread Ruddy asked for kept, when first opened, the agent's last pick and the level
 * last used with its model (Claude's Extra high, Codex's persistent) in place of what Ruddy started it
 * with. Whether those picks are still to be let go, once.
 */
export function askedPicksMended(): boolean {
  try {
    return prefs.getItem(MENDED) === "yes";
  } catch {
    return true;
  }
}

export function markAskedPicksMended() {
  try {
    prefs.setItem(MENDED, "yes");
  } catch {
    // As above: a nicety.
  }
}

const HOME = "ruddy:home-picked";

/**
 * A project's home starts from its newest thread's picks (the user, 2026-12-18), until a pick is
 * made there: by project id, the newest thread at the time of that pick. A thread started after it
 * is where the home starts from again.
 */
export function storedHomePicks(): Record<string, string> {
  const out: Record<string, string> = {};
  for (const [project, value] of Object.entries(read(HOME))) {
    const id = text(value);
    if (id) out[project] = id;
  }
  return out;
}

export function storeHomePicks(all: Record<string, string>) {
  write(HOME, all);
}
