// How much of each agent's plan is used, for the Usage line at the projects' foot and its popover
// (components/UsageLine.tsx). The app asks the agents and keeps what they said (src-tauri/src/usage.rs);
// here is what is shown of it: a row for each agent that is on, and the words and lengths in it.

import { AGENT_NAMES } from "./format.ts";
import { prefs } from "./prefs.ts";
import type { AgentStatus, AgentUsage, UsageCredits, UsageView, UsageWindow } from "./types";

const MIN = 60_000;
const HOUR = 60;
const DAY = 24 * HOUR;

/** As the context ring has it (context.ts): amber from here, red from there, by what is used. */
export const WARN_AT = 75;
export const FULL_AT = 90;

/** How old what an agent said may be when the window is looked at again before it is asked anew. */
export const STALE_AFTER = 5 * MIN;

/** The agents that have a plan to ask about. */
const PLAN_AGENTS = ["claude", "codex", "agy", "grok"];

export const NO_USAGE: UsageView = { seq: 0, agents: [], asking: [] };

// ---- Used or Left ----

/** Whether the numbers say what is used or what is left. */
export type UsageMode = "used" | "left";

const MODE = "ruddy:usage-mode";

export function storedUsageMode(): UsageMode {
  return prefs.getItem(MODE) === "left" ? "left" : "used";
}

export function storeUsageMode(mode: UsageMode) {
  prefs.setItem(MODE, mode);
}

// ---- The agents ----

/** How an agent stands here. `waiting`: it has not said yet whether it is signed in. */
export type UsageState = "plan" | "no_plan" | "signed_out" | "missing" | "unknown" | "waiting";

export interface UsageRow {
  id: string;
  name: string;
  state: UsageState;
  /** The plan, or what the sign-in is: `Max`, `Google AI Pro`, `API key`. */
  badge: string | null;
  /** What it said last, in the states where that is shown. */
  usage: AgentUsage | null;
  asking: boolean;
}

/** Whether its sign-in pays for what it uses, so there is nothing to ask: a key, a cloud's models, or the harness and Pi. */
function paysAsItGoes(agent: AgentStatus): boolean {
  if (!PLAN_AGENTS.includes(agent.id)) return true;
  if (agent.id === "claude") return !!agent.plan && !agent.plan.startsWith("Claude ");
  return (agent.id === "codex" || agent.id === "grok") && agent.plan === "API key";
}

function stateOf(agent: AgentStatus | undefined, usage: AgentUsage | undefined): UsageState {
  if (agent && !agent.installed) return "missing";
  if (agent?.signedIn === false) return "signed_out";
  if (agent && paysAsItGoes(agent)) return agent.signedIn === null ? "unknown" : "no_plan";
  if (usage?.status === "no_plan" || usage?.status === "signed_out") return usage.status;
  // What was kept from before shows at once, before the agent has said anything.
  if (usage) return "plan";
  if (!agent) return "waiting";
  return agent.signedIn === null ? "unknown" : "plan";
}

/** What the sign-in is, in the fewest words: the agent's name is beside it. */
function badgeOf(agent: AgentStatus | undefined, usage: AgentUsage | undefined, state: UsageState): string | null {
  if (state === "no_plan") {
    // A plan it said before is not what it is signed in with now.
    const said = usage?.status === "no_plan" ? usage.planLabel : null;
    return said ?? (agent?.keySource ? "API key" : (agent?.plan ?? null));
  }
  if (state !== "plan") return null;
  return usage?.planLabel ?? agent?.plan?.replace(/^Claude (?=.)/, "") ?? null;
}

/** A row for every agent that is on, in the order Ruddy lists them. */
export function usageRows(agents: AgentStatus[] | null, off: string[], view: UsageView): UsageRow[] {
  const known = Object.keys(AGENT_NAMES);
  const others = (agents ?? []).filter((agent) => !known.includes(agent.id)).map((agent) => agent.id);
  return [...known, ...others]
    .filter((id) => !off.includes(id))
    .flatMap((id) => {
      const agent = agents?.find((one) => one.id === id);
      if (agent && !agent.supported) return [];
      const usage = view.agents.find((one) => one.agentId === id);
      const state = stateOf(agent, usage);
      return {
        id,
        name: agent?.name ?? AGENT_NAMES[id],
        state,
        badge: badgeOf(agent, usage, state),
        usage: state === "plan" ? (usage ?? null) : null,
        asking: state === "plan" && view.asking.includes(id),
      };
    });
}

/** The agents to ask: on, signed in, and with a plan. */
export function toAsk(agents: AgentStatus[] | null, off: string[]): string[] {
  return (agents ?? [])
    .filter((agent) => agent.supported && agent.installed && agent.signedIn === true && !off.includes(agent.id) && !paysAsItGoes(agent))
    .map((agent) => agent.id);
}

/** Of `ids`, those that said nothing yet, or not lately, or whose limit has started again since. */
export function staleOf(ids: string[], view: UsageView, now: number): string[] {
  return ids.filter((id) => {
    const usage = view.agents.find((one) => one.agentId === id);
    return !usage?.fetchedAt || now - usage.fetchedAt > STALE_AFTER || usage.windows.some((window) => isOver(window, now));
  });
}

/**
 * Whose sign-in an agent's plan is, to tell when it changes. Null where it did not say. It is only
 * compared, and never kept: it can hold an email.
 */
export function accountOf(agent: AgentStatus): string | null {
  if (!PLAN_AGENTS.includes(agent.id)) return null;
  if (!agent.installed || agent.signedIn === false) return "out";
  if (agent.signedIn !== true) return null;
  return JSON.stringify([agent.email ?? null, agent.plan ?? null, agent.keySource ?? null]);
}

/**
 * The agents whose plan is another account's than the one known, or nobody's: what they said is let
 * go of. `known` is brought up to date. An agent seen for the first time is only let go of when it
 * is signed out: what was kept from the last run is not its plan any more.
 */
export function changedAccounts(agents: AgentStatus[] | null, known: Map<string, string>): string[] {
  const changed: string[] = [];
  for (const agent of agents ?? []) {
    const account = accountOf(agent);
    const before = known.get(agent.id);
    if (account === null || account === before) continue;
    known.set(agent.id, account);
    if (before !== undefined || account === "out") changed.push(agent.id);
  }
  return changed;
}

// ---- A limit ----

export type Tone = "calm" | "warn" | "full";

/** Its colour goes by what is used, also where what is left is shown. */
export function toneOf(used: number): Tone {
  return used >= FULL_AT ? "full" : used >= WARN_AT ? "warn" : "calm";
}

/** The number shown for so much used. */
export function shown(used: number, mode: UsageMode): number {
  return mode === "used" ? used : 100 - used;
}

/** It has started again since it was said: how much is used now nobody knows. */
export function isOver(window: UsageWindow, now: number): boolean {
  return window.resetsAt !== null && window.resetsAt <= now;
}

/** How much of the window's time is gone, 0 to 100. Null where its length or its end is not known. */
export function goneOf(window: UsageWindow, now: number): number | null {
  if (window.resetsAt === null || !window.windowMins || isOver(window, now)) return null;
  const left = (window.resetsAt - now) / (window.windowMins * MIN);
  return Math.round(Math.min(1, Math.max(0, 1 - left)) * 100);
}

/** Where the pace tick stands on the meter: the time gone, or the time left. */
export function tickAt(window: UsageWindow, mode: UsageMode, now: number): number | null {
  const gone = goneOf(window, now);
  return gone === null ? null : shown(gone, mode);
}

/** The limit nearest to its end, of all the plans shown. Those that have started again are left out. */
export function tightest(rows: UsageRow[], now: number): { row: UsageRow; window: UsageWindow } | null {
  let top: { row: UsageRow; window: UsageWindow } | null = null;
  for (const row of rows)
    for (const window of row.usage?.windows ?? [])
      if (!isOver(window, now) && (!top || window.usedPercent > top.window.usedPercent)) top = { row, window };
  return top;
}

// ---- Words ----

/** "48m", "2h 14m", "3d 6h" */
export function span(minutes: number): string {
  const all = Math.max(1, Math.round(minutes));
  const two = (big: number, unit: string, small: number, rest: string) => (small ? `${big}${unit} ${small}${rest}` : `${big}${unit}`);
  if (all < HOUR) return `${all}m`;
  if (all < DAY) return two(Math.floor(all / HOUR), "h", all % HOUR, "m");
  return two(Math.floor(all / DAY), "d", Math.floor((all % DAY) / HOUR), "h");
}

/** The end of a limit's row: how long until it starts again. Nothing used has no end; nothing said is nothing shown. */
export function resetShort(window: UsageWindow, now: number): string {
  if (window.resetsAt === null) return window.usedPercent === 0 ? "unused" : "";
  return isOver(window, now) ? "reset" : span((window.resetsAt - now) / MIN);
}

/** "resets in 2h 14m" */
export function resetLong(window: UsageWindow, now: number): string {
  const short = resetShort(window, now);
  return short === "" || short === "unused" || short === "reset" ? short : `resets in ${short}`;
}

/** "Resets Thu 3 Dec, 17:00", for the tooltip. */
export function resetDate(at: number): string {
  const when = new Date(at);
  const day = when.toLocaleDateString(undefined, { weekday: "short", day: "numeric", month: "short" });
  return `Resets ${day}, ${when.toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" })}`;
}

/** "just now", "2m ago", "3h ago", "4d ago" */
export function ageWords(at: number, now: number): string {
  const minutes = Math.floor((now - at) / MIN);
  if (minutes < 1) return "just now";
  if (minutes < HOUR) return `${minutes}m ago`;
  return minutes < DAY ? `${Math.floor(minutes / HOUR)}h ago` : `${Math.floor(minutes / DAY)}d ago`;
}

/** Beside the popover's title: how old the oldest number is, or that the first are on their way. */
export function updatedWords(rows: UsageRow[], now: number): string | null {
  const times = rows.flatMap((row) => (row.usage?.fetchedAt ? [row.usage.fetchedAt] : []));
  if (times.length) return `Updated ${ageWords(Math.min(...times), now)}`;
  return rows.some((row) => row.asking) ? "Asking…" : null;
}

/** What is used beside the plan, as a row: "Extra usage", "$4.20 of $50.00"; "Credits", "1,240". */
export function creditsRow(credits: UsageCredits, mode: UsageMode): { label: string; value: string } | null {
  if (credits.unlimited) return { label: "Credits", value: "Unlimited" };
  if (credits.balance !== null) return { label: "Credits", value: Math.round(credits.balance).toLocaleString("en-US") };
  if (credits.used === null) return null;
  const money = (amount: number) => {
    try {
      return amount.toLocaleString("en-US", { style: "currency", currency: credits.currency ?? "USD" });
    } catch {
      return `${amount.toFixed(2)} ${credits.currency}`;
    }
  };
  const { used, limit } = credits;
  if (limit === null) return { label: "Extra usage", value: `${money(used)} used` };
  return { label: "Extra usage", value: mode === "used" ? `${money(used)} of ${money(limit)}` : `${money(Math.max(0, limit - used))} left of ${money(limit)}` };
}

/** What an agent with no numbers says in their place. */
export const STATE_WORDS: Record<Exclude<UsageState, "plan">, string> = {
  no_plan: "No plan limits",
  signed_out: "Signed out",
  missing: "Not installed",
  unknown: "Sign-in unknown",
  waiting: "Checking…",
};

/** The plans as plain lines, for copying: only what the popover shows. */
export function usageSummary(rows: UsageRow[], mode: UsageMode, now: number): string {
  const lines = rows.map((row) => {
    const name = row.badge ? `${row.name} (${row.badge})` : row.name;
    if (row.state !== "plan") return `${name}: ${STATE_WORDS[row.state].toLowerCase()}`;
    const { usage } = row;
    const parts = (usage?.windows ?? []).map((window) => {
      if (isOver(window, now)) return `${window.label} reset`;
      const reset = resetLong(window, now);
      return `${window.label} ${shown(window.usedPercent, mode)}% ${mode}${reset ? ` (${reset})` : ""}`;
    });
    const credits = usage?.credits ? creditsRow(usage.credits, mode) : null;
    if (credits) parts.push(`${credits.label.toLowerCase()} ${credits.value}`);
    if (!parts.length) return `${name}: ${usage?.status === "ok" ? "no limits reported" : "not known"}`;
    const old = usage?.error && usage.fetchedAt ? `; ${ageWords(usage.fetchedAt, now)}` : "";
    return `${name}: ${parts.join(", ")}${old}`;
  });
  return ["Ruddy usage", ...lines].join("\n");
}
