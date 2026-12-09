// The Status and Usage cards: what Ruddy itself knows, put in front of what the agent
// reports, and how a limit's reset is said.

import { EFFORT_NAMES, modelName, modesFor, pickedModel } from "./options";
import type { AgentOptions, Report, ReportRow, ReportSection, RunOptions } from "./types";

export interface OwnStatus {
  /** The open thread's title, when the card is about one. */
  thread: string | null;
  agentName: string;
  version: string | null;
  offered: AgentOptions | null;
  picked: RunOptions;
  /** The model the thread's agent said it ran on last. */
  ranOn: string | null;
  folder: string;
}

/** The part of the Status card Ruddy fills in itself: the thread, and what the next message goes with. */
export function ownStatus(own: OwnStatus): ReportSection {
  const rows: ReportRow[] = [];
  if (own.thread) rows.push({ label: "Thread", value: own.thread });
  rows.push({ label: "Agent", value: own.version ? `${own.agentName} ${own.version}` : own.agentName });
  if (own.offered) {
    const model = pickedModel(own.picked, own.offered);
    rows.push({ label: "Model", value: model?.name ?? "Default" });
    const ran = own.ranOn ? (modelName(own.ranOn, own.offered) ?? own.ranOn) : null;
    if (ran && ran !== model?.name) rows.push({ label: "Last ran on", value: ran });
    const levels = model?.efforts ?? [];
    if (levels.length > 0) {
      const level = own.picked.effort && levels.includes(own.picked.effort) ? own.picked.effort : null;
      rows.push({ label: "Reasoning", value: level ? (EFFORT_NAMES[level] ?? level) : "Default" });
    }
    const mode = own.picked.mode ?? own.offered.defaultMode;
    const named = modesFor(model, own.offered).find((option) => option.value === mode)?.name;
    if (named) rows.push({ label: "Access", value: named });
    if (model?.fast && own.picked.speed === "fast") rows.push({ label: "Speed", value: "Fast" });
  }
  rows.push({ label: "Folder", value: own.folder });
  return { title: own.thread ? "This thread" : "Next thread", rows };
}

/** When a limit starts again: "resets in 3 h 20 min", "resets Fri 4 Dec, 17:00". */
export function resetWords(at: number, now = Date.now()): string {
  const minutes = Math.round((at - now) / 60000);
  if (minutes <= 0) return "resets now";
  if (minutes < 60) return `resets in ${minutes} min`;
  if (minutes < 24 * 60) {
    const rest = minutes % 60;
    return rest ? `resets in ${Math.floor(minutes / 60)} h ${rest} min` : `resets in ${Math.floor(minutes / 60)} h`;
  }
  const when = new Date(at);
  const day = when.toLocaleDateString(undefined, { weekday: "short", day: "numeric", month: "short" });
  return `resets ${day}, ${when.toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" })}`;
}

/** A report as plain lines, for copying. */
export function reportText(sections: ReportSection[], now = Date.now()): string {
  return sections
    .map((section) => {
      const lines = section.rows.map((row) => {
        const reset = row.resetsAt ? `, ${resetWords(row.resetsAt, now)}` : "";
        return row.label ? `${row.label}: ${row.value}${reset}` : row.value;
      });
      return [section.title, ...lines].join("\n");
    })
    .join("\n\n");
}

/** Every section a card shows: Ruddy's own first, then the agent's. */
export function allSections(own: ReportSection[], report: Report | undefined): ReportSection[] {
  return [...own, ...(report?.sections ?? [])];
}
