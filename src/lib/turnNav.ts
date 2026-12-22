// The messages you sent in a thread, as the rail beside it (TurnNav.tsx) lists them.

import { splitLeadingQuotes } from "./quotes.ts";
import type { Turn } from "./turns";

export interface NavTurn {
  id: string;
  at: number;
  /** The message's own words on one line; the names of what it carried, if it had none. */
  words: string;
  files: { image: boolean; name: string }[];
}

/** Under this many messages a thread has no rail. */
export const LEAST = 3;
/** The most dots in sight at once: in a longer thread they slide. */
export const DOTS = 15;

/** Messages nobody wrote: what a loop sent again, the reports of a team, a change of the team. */
const NOT_YOURS = new Set(["loop", "team", "change"]);

export function navTurns(turns: Pick<Turn, "user">[]): NavTurn[] {
  const out: NavTurn[] = [];
  for (const { user } of turns) {
    if (!user || (user.by && NOT_YOURS.has(user.by))) continue;
    const files = (user.attachments ?? []).map((file) => ({ image: file.kind === "image", name: file.name }));
    const { quotes, rest } = splitLeadingQuotes(user.text);
    const said = [user.lead, rest.trim() || quotes.join(" ")].filter(Boolean).join(" ").replace(/\s+/g, " ").trim();
    out.push({ id: user.id, at: user.at, words: said || files.map((file) => file.name).join(", ") || "…", files });
  }
  return out;
}

/** Whether two lists show the same, so a thread that streams a reply does not redraw its rail. */
export function sameNav(a: NavTurn[], b: NavTurn[]): boolean {
  return (
    a.length === b.length &&
    a.every((turn, i) => turn.id === b[i].id && turn.at === b[i].at && turn.words === b[i].words && turn.files.length === b[i].files.length)
  );
}

/** The first dot in sight of `shown`, with the one at `to` in the middle where there is room. */
export function firstDot(count: number, shown: number, to: number): number {
  return Math.max(0, Math.min(count - shown, to - (shown >> 1)));
}

/** The day a message was sent, as the list heads it. */
export function dayOf(at: number, now = Date.now()): string {
  const day = new Date(at);
  const today = new Date(now);
  const midnight = (date: Date) => new Date(date.getFullYear(), date.getMonth(), date.getDate()).getTime();
  // Rounded: a day the clocks change on is 23 or 25 hours long.
  const back = Math.round((midnight(today) - midnight(day)) / 86_400_000);
  if (back <= 0) return "Today";
  if (back === 1) return "Yesterday";
  if (back < 7) return day.toLocaleDateString([], { weekday: "long" });
  return day.toLocaleDateString([], { month: "short", day: "numeric", ...(day.getFullYear() === today.getFullYear() ? {} : { year: "numeric" }) });
}

/** Whether a message, or the name of something it carried, has these words. */
export function holds(turn: NavTurn, query: string): boolean {
  const q = query.toLowerCase();
  return turn.words.toLowerCase().includes(q) || turn.files.some((file) => file.name.toLowerCase().includes(q));
}

/**
 * A row's words round what was looked for. A match far along the line is brought into sight,
 * and an English word is never begun in its middle.
 */
export function around(words: string, query: string): { before: string; hit: string; after: string } {
  const at = query ? words.toLowerCase().indexOf(query.toLowerCase()) : -1;
  if (at < 0) return { before: words, hit: "", after: "" };
  let from = at > 16 ? at - 12 : 0;
  if (from > 0 && /\w/.test(words[from - 1])) while (from < at && /\w/.test(words[from])) from++;
  return {
    before: (from > 0 ? "…" : "") + words.slice(from, at).replace(/^\s+/, ""),
    hit: words.slice(at, at + query.length),
    after: words.slice(at + query.length),
  };
}
