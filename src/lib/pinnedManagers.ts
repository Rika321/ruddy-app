// Pinned managers (A of the manager-presets mocks, mockups/manager-presets): a Manager's agent,
// model and reasoning kept as one combo, so the Manager row in the picker's Ruddy tab switches to it
// in one click. Kept in prefs, so in ~/.ruddy/window.json in the app and in localStorage in the
// browser preview.

import { prefs } from "./prefs.ts";

export const PINNED_MANAGERS_KEY = "ruddy:pinned-managers";

export interface PinnedManager {
  agent: string;
  /** Null is the agent's default model. */
  model: string | null;
  /** Null is the agent's default reasoning. */
  effort: string | null;
}

const text = (v: unknown): string | null => (typeof v === "string" && v ? v : null);

function pinFrom(raw: unknown): PinnedManager | null {
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) return null;
  const p = raw as Record<string, unknown>;
  const agent = text(p.agent);
  if (!agent) return null;
  return { agent, model: text(p.model), effort: text(p.effort) };
}

/** Whether two combos are the same agent, model and reasoning. */
export function samePin(a: PinnedManager, b: PinnedManager): boolean {
  return a.agent === b.agent && (a.model ?? null) === (b.model ?? null) && (a.effort ?? null) === (b.effort ?? null);
}

/** Where the combo is among the pins, or -1. */
export function pinIndex(list: PinnedManager[], combo: PinnedManager): number {
  return list.findIndex((p) => samePin(p, combo));
}

export function isPinned(list: PinnedManager[], combo: PinnedManager): boolean {
  return pinIndex(list, combo) >= 0;
}

/** The pins kept, in the order they were pinned. What cannot be read, or comes twice, is left out. */
export function pinnedManagers(): PinnedManager[] {
  try {
    const saved: unknown = JSON.parse(prefs.getItem(PINNED_MANAGERS_KEY) ?? "[]");
    if (!Array.isArray(saved)) return [];
    const out: PinnedManager[] = [];
    for (const raw of saved) {
      const pin = pinFrom(raw);
      if (pin && !isPinned(out, pin)) out.push(pin);
    }
    return out;
  } catch {
    return [];
  }
}

function keep(list: PinnedManager[]): PinnedManager[] {
  try {
    prefs.setItem(PINNED_MANAGERS_KEY, JSON.stringify(list));
  } catch {
    // A nicety; carry on without it.
  }
  return list;
}

/** Pins a combo at the end; one already pinned stays where it is. */
export function addPinnedManager(combo: PinnedManager): PinnedManager[] {
  const now = pinnedManagers();
  const pin = pinFrom(combo);
  if (!pin || isPinned(now, pin)) return now;
  return keep([...now, pin]);
}

export function removePinnedManager(combo: PinnedManager): PinnedManager[] {
  const now = pinnedManagers();
  const next = now.filter((p) => !samePin(p, combo));
  return next.length === now.length ? now : keep(next);
}

export function togglePinnedManager(combo: PinnedManager): PinnedManager[] {
  return isPinned(pinnedManagers(), combo) ? removePinnedManager(combo) : addPinnedManager(combo);
}
