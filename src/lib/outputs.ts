// What a thread's commands printed. A step carries how its command ended (`run`); what it
// printed is kept apart (outputs.rs) and read when the card under the step opens.

import { createContext } from "react";
import { elapsed } from "./turns";
import type { ToolItem } from "./turns";

/** Reads what a step's command printed. Given by the thread view; without it, no card opens. */
export const StepOutputContext = createContext<((stepId: string) => Promise<string | null>) | null>(null);

/** Whether a step has a card to open: a command that is over. */
export function hasCard(tool: ToolItem): boolean {
  return !!tool.run && tool.state !== "running";
}

/** How long a command ran: `38ms`, `6.8s`, then as elsewhere, `12s`, `3m 05s`. */
export function took(ms: number): string {
  if (ms < 1_000) return `${Math.round(ms)}ms`;
  if (ms < 10_000) return `${(Math.round(ms / 100) / 10).toFixed(1)}s`;
  return elapsed(ms);
}

/** What the card's foot says of how the command ended, if anything. */
export function ending(tool: ToolItem): { word: string; tone: "good" | "bad" | "plain" } | null {
  const run = tool.run;
  if (!run) return null;
  if (run.stopped) return { word: "Stopped", tone: "plain" };
  if (run.code === 0) return { word: "Success", tone: "good" };
  if (run.code !== undefined) return { word: `Exit code ${run.code}`, tone: "bad" };
  if (tool.state === "error") return { word: "Did not finish", tone: "bad" };
  return null;
}
