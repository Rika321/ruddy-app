// How full a thread's context is, for the ring in the box and the card it opens: the count each
// agent last said (`Thread.tokens`, kept by the backend's context.rs), said the same way for all.

import type { ContextFigures, ContextPart, Tokens } from "./types";

/** From here the number is written beside the ring and the ring turns amber, as in Claude Code’s own app. */
export const WARN_AT = 75;
/** From here it is red, and a line under the box says when the agent compacts by itself. */
export const FULL_AT = 90;

/** The agents whose conversation Ruddy can have compacted when asked: all six. */
const COMPACTS = new Set(["claude", "codex", "agy", "grok", "dsh", "pi"]);

export function canCompact(agent: string): boolean {
  return COMPACTS.has(agent);
}

export type Tone = "calm" | "warn" | "full";

export interface ContextCount {
  used: number;
  window: number;
  /** Of the window, rounded, 0 to 100. */
  percent: number;
  tone: Tone;
  /** Where the agent compacts by itself, when that is known. */
  compactsAt: number | null;
  /** The conversation was compacted and the agent has not counted it again yet. */
  recounting: boolean;
}

/** Tokens as people say them: 950, 42.1k, 812k, 1M. */
export function tokensShort(count: number): string {
  if (count < 1000) return String(Math.max(0, Math.round(count)));
  const short = (value: number, unit: string) => `${(Math.round(value * 10) / 10).toFixed(1).replace(/\.0$/, "")}${unit}`;
  if (count < 999_500) return short(count / 1000, "k");
  return short(count / 1_000_000, "M");
}

/**
 * How full the thread is, or null when there is nothing to draw: no count yet, or no window to
 * measure it against. Nothing is drawn before an agent's first count, as in VS Code and Zed.
 */
export function contextOf(tokens: Tokens | null | undefined): ContextCount | null {
  const window = tokens?.window ?? 0;
  if (!tokens || window <= 0) return null;
  const used = tokens.context ?? 0;
  const recounting = used <= 0;
  const percent = Math.min(100, Math.max(0, Math.round((used / window) * 100)));
  const tone: Tone = recounting ? "calm" : percent >= FULL_AT ? "full" : percent >= WARN_AT ? "warn" : "calm";
  return { used, window, percent, tone, compactsAt: tokens.compactsAt ?? null, recounting };
}

/** "Claude Code compacts by itself at 967k", or that the agent does not say. */
export function compactWords(count: ContextCount, agentName: string): string {
  return count.compactsAt ? `${agentName} compacts by itself at ${tokensShort(count.compactsAt)}` : `${agentName} does not say when it compacts`;
}

/** What the ring says when pointed at: how full, in tokens, and when the agent compacts. */
export function tipLines(count: ContextCount, agentName: string): string[] {
  if (count.recounting) return ["Compacted", `${agentName} counts again with its next reply`];
  return [`${count.percent}% of the context used`, `${tokensShort(count.used)} of ${tokensShort(count.window)} tokens`, compactWords(count, agentName)];
}

/** The ring's name for a screen reader: its value in words, and what a press does. */
export function ringLabel(count: ContextCount): string {
  if (count.recounting) return "Context: compacted, counted again with the next reply. Shows more";
  return `Context: ${count.percent}% used, ${tokensShort(count.used)} of ${tokensShort(count.window)} tokens. Shows what fills it`;
}

/**
 * The card's line under the bar. `lead` is what is in use, and is all the card writes; `rest`, when
 * the agent will compact, is the line's tooltip and goes into the copied text.
 */
export function cardSentence(count: ContextCount, agentName: string): { lead: string; rest: string } {
  if (count.recounting) return { lead: "Compacted.", rest: `${agentName} says how full it is again with its next reply.` };
  const lead = `In use: ${tokensShort(count.used)} of ${tokensShort(count.window)} (${count.percent}%).`;
  if (!count.compactsAt) return { lead, rest: `${compactWords(count, agentName)}.` };
  const left = count.compactsAt - count.used;
  return {
    lead,
    rest: left > 0 ? `${compactWords(count, agentName)}, ${tokensShort(left)} from now.` : `${agentName} compacts it by itself before its next request.`,
  };
}

/** One stretch of the card's bar, as a share of the window. */
export interface Stretch {
  name: string;
  tokens: number;
  /** `used`, `free`, or `buffer` for what the agent keeps free to compact in. */
  kind: "used" | "free" | "buffer";
  /** Of the window, 0 to 100. */
  share: number;
}

/**
 * What fills the context, for the card's bar and its key: the agent's own parts where it names
 * them (Claude Code), else what is in use as one; then the free space; then what is kept for
 * compacting, past the point where the agent compacts by itself.
 */
export function stretches(count: ContextCount, figures?: ContextFigures | null): Stretch[] {
  const window = figures?.window ?? count.window;
  const named: ContextPart[] = figures?.parts ?? [];
  const used = named.filter((part) => part.kind !== "buffer");
  const kept = named.find((part) => part.kind === "buffer")?.tokens ?? (count.compactsAt ? Math.max(0, window - count.compactsAt) : 0);
  const inUse = figures?.used ?? count.used;
  const parts: Stretch[] = used.length > 0
    ? used.map((part) => ({ name: part.name, tokens: part.tokens, kind: "used", share: 0 }))
    : inUse > 0
      ? [{ name: "In use", tokens: inUse, kind: "used", share: 0 }]
      : [];
  const free = Math.max(0, window - inUse - kept);
  parts.push({ name: "Free", tokens: free, kind: "free", share: 0 });
  if (kept > 0) parts.push({ name: "Kept free", tokens: kept, kind: "buffer", share: 0 });
  return parts.map((part) => ({ ...part, share: window > 0 ? (part.tokens / window) * 100 : 0 }));
}

/** The card's words, for copying. */
export function contextText(count: ContextCount, agentName: string, parts: Stretch[]): string {
  const { lead, rest } = cardSentence(count, agentName);
  const lines = parts.map((part) => `${part.name}: ${tokensShort(part.tokens)}`);
  return ["Context", `${lead} ${rest}`, ...lines].join("\n");
}
