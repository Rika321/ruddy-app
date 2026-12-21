// What a step read, changed, found or returned, and a helper agent's own steps (details.rs).
// Read from Claude Code's own record when a step is opened; the step's line carries only counts.

import { createContext } from "react";
import type { Marks } from "./types";

type ToolState = "running" | "ok" | "error";

export type HelperItem =
  | { kind: "note"; text: string }
  | { kind: "thought"; text: string }
  | { kind: "step"; id: string; name: string; summary: string; state: ToolState; marks?: Marks };

export type Detail =
  | { type: "read"; path: string; from: number; lines: string[]; total?: number | null; cut: boolean }
  | { type: "diff"; path: string; added: number; removed: number; hunks: { oldStart: number; newStart: number; lines: string[] }[]; cut: boolean }
  | { type: "helper"; task: string; items: HelperItem[]; said?: string | null; running: boolean }
  | { type: "text"; text: string; cut: boolean }
  | { type: "nothing" };

/** Reads a step's detail. Given by the thread view for Claude Code's threads; without it, steps open as before. */
export const StepDetailContext = createContext<((stepId: string) => Promise<Detail | null>) | null>(null);

/** What a step's line says at its end: "+1 −4", "9 lines", "3 found", "4 steps". */
export function marksWords(marks: Marks | undefined): { added?: string; removed?: string; plain?: string } | null {
  if (!marks) return null;
  if (marks.added !== undefined || marks.removed !== undefined) {
    return { added: `+${marks.added ?? 0}`, removed: marks.removed ? `−${marks.removed}` : undefined };
  }
  const one = (n: number, word: string, many = `${word}s`) => `${n} ${n === 1 ? word : many}`;
  if (marks.lines !== undefined) return { plain: one(marks.lines, "line") };
  if (marks.found !== undefined) return { plain: `${marks.found} found` };
  if (marks.steps !== undefined) return { plain: one(marks.steps, "step") };
  return null;
}
