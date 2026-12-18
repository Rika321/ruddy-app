// The team changed in the model picker for the next message from a place (a thread, or a project's
// new thread), kept until that message goes or the change is undone. Leaving the place, or the app
// closing, keeps it, as the box keeps its words; Start from's kind of work is kept beside it
// (assemble.ts), so the two always agree.

import type { Team } from "./types";
import { prefs } from "./prefs";

export interface TeamDraft {
  /** The team as it was changed. Null while it is the one in force. */
  team: Team | null;
  /** What was changed is for the next message only. */
  once: boolean;
}

const KEY = "ruddy:team-drafts";
/** Only the latest few hundred places are kept. */
const KEPT = 300;

function readAll(): Record<string, TeamDraft> {
  try {
    const text = prefs.getItem(KEY);
    const all = text ? (JSON.parse(text) as unknown) : {};
    return all && typeof all === "object" && !Array.isArray(all) ? (all as Record<string, TeamDraft>) : {};
  } catch {
    return {};
  }
}

/** Every place's change, as it was kept. */
export function teamDrafts(): Record<string, TeamDraft> {
  return readAll();
}

/** Keeps a place's change, or forgets it when nothing is changed. Gives back every place's. */
export function keepTeamDraft(key: string, draft: TeamDraft | null): Record<string, TeamDraft> {
  const all = readAll();
  // Kept again, a place goes last: the oldest are the ones let go.
  delete all[key];
  if (draft && (draft.team !== null || draft.once)) all[key] = draft;
  const keys = Object.keys(all);
  for (const old of keys.slice(0, Math.max(0, keys.length - KEPT))) delete all[old];
  try {
    prefs.setItem(KEY, JSON.stringify(all));
  } catch {
    // A full or closed store: the change is kept for this window only.
  }
  return all;
}
