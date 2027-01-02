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

export const AGENT_NAMES: Record<string, string> = { claude: "Claude Code", codex: "Codex", agy: "Antigravity", grok: "Grok Build", dsh: "DeepSeek Harness", pi: "Pi" };

export function hash(text: string): number {
  let h = 0;
  for (let i = 0; i < text.length; i++) h = (h * 31 + text.charCodeAt(i)) >>> 0;
  return h;
}

/** Words that stay as they are written here when a folder name is turned into a project's label. */
const KEPT_WORDS: Record<string, string> = Object.fromEntries(
  ["API", "UI", "UX", "AI", "CLI", "SDK", "P2P", "iOS", "macOS", "URL", "HTTP", "JSON", "CSS", "HTML", "MCP", "LLM", "ID", "DB", "CI", "PR", "JS", "TS", "3D", "GPU"].map(
    (word) => [word.toLowerCase(), word],
  ),
);

/**
 * A project folder's name as words for its label in the column: "dev-movie" is "Dev Movie",
 * "api_gateway" "API Gateway", "myApp" "My App". Split on - _ . and spaces, and where camelCase
 * turns; each word gets a capital, and the words in KEPT_WORDS keep their own spelling.
 * Only the label: everywhere else the folder goes by its own name.
 */
export function projectLabel(folder: string): string {
  const words = folder
    .replace(/([a-z0-9])([A-Z])/g, "$1 $2")
    .replace(/([A-Z]+)([A-Z][a-z])/g, "$1 $2")
    .split(/[-_.\s]+/)
    .filter(Boolean)
    .map((word) => KEPT_WORDS[word.toLowerCase()] ?? word.charAt(0).toUpperCase() + word.slice(1));
  return words.length ? words.join(" ") : folder;
}
