import type { ThreadSummary } from "./types";

const MIN = 60_000;
const HOUR = 60 * MIN;
const DAY = 24 * HOUR;

export function ago(at: number, now = Date.now()): string {
  const gap = Math.max(0, now - at);
  if (gap < MIN) return "just now";
  if (gap < HOUR) return `${Math.floor(gap / MIN)} min ago`;
  if (gap < DAY) {
    const hours = Math.floor(gap / HOUR);
    return hours === 1 ? "1 hour ago" : `${hours} hours ago`;
  }
  if (gap < 2 * DAY) return "yesterday";
  if (gap < 14 * DAY) return `${Math.floor(gap / DAY)} days ago`;
  return `${Math.floor(gap / (7 * DAY))} weeks ago`;
}

export function isBusy(thread: Pick<ThreadSummary, "status">): boolean {
  return thread.status === "working" || thread.status === "waiting";
}

/** A reply's text with its Markdown marks taken out, for one-line previews. */
export function plain(text: string): string {
  return text
    .replace(/```[^\n]*\n?/g, " ")
    .replace(/!?\[([^\]]*)\]\([^)]*\)/g, "$1")
    .replace(/^\s{0,3}(#{1,6}|>|[-*+]|\d+[.)])\s+/gm, "")
    .replace(/\*\*|~~|`/g, "")
    .replace(/\*([^*\n]+)\*/g, "$1")
    .replace(/\s+/g, " ")
    .trim();
}

export const AGENT_NAMES: Record<string, string> = { claude: "Claude Code", codex: "Codex", agy: "Antigravity", dsh: "DeepSeek Harness", pi: "Pi" };

export function hash(text: string): number {
  let h = 0;
  for (let i = 0; i < text.length; i++) h = (h * 31 + text.charCodeAt(i)) >>> 0;
  return h;
}
