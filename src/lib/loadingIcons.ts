import drawn from "../assets/loading-icons.json";

/**
 * The little pictures beside the live line under a running turn ("Treading softly for 6m"):
 * Codex's Critters set, after the phrases' stars, roads, ships, candles and teacups.
 */
export const LOADING_VIEWBOX: string = drawn.viewBox;
export const LOADING_ICONS: Record<string, string> = drawn.icons;

const names = Object.keys(LOADING_ICONS);
const picked = new Map<number, string>();

/** One drawn at random for a turn, kept for it by when it began; never the same twice in a row. */
export function loadingIconFor(since: number): string {
  const kept = picked.get(since);
  if (kept) return kept;
  const last = [...picked.values()].pop();
  let name: string;
  do name = names[Math.floor(Math.random() * names.length)];
  while (name === last && names.length > 1);
  picked.set(since, name);
  if (picked.size > 64) picked.delete(picked.keys().next().value!);
  return name;
}
