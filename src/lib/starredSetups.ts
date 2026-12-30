// Starred Manager setups (B of the starred-manager mocks, mockups/starred-manager): the star on
// the Manager row in the model picker's Ruddy tab keeps the Manager (its agent, model, reasoning,
// speed and access) with the Workers as they are, apart from kinds of work. The Starred tab lists
// them over the starred models. Kept in prefs, so in ~/.ruddy/window.json in the app and in
// localStorage in the browser preview.

import { prefs } from "./prefs.ts";
import type { Team, TeamMember } from "./types";

export const STARRED_SETUPS_KEY = "ruddy:starred-setups";

export interface SetupLead {
  agent: string;
  model: string | null;
  effort: string | null;
  speed: "fast" | null;
  mode: string | null;
}

export interface StarredSetup {
  id: string;
  name: string;
  lead: SetupLead;
  team: Team;
}

const TEXTS = ["instructions", "answering", "assembleSystem", "forkNote"] as const;

const text = (v: unknown): string | null => (typeof v === "string" ? v : null);

function memberFrom(raw: unknown): TeamMember | null {
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) return null;
  const m = raw as Record<string, unknown>;
  const member: TeamMember = {
    on: m.on === true,
    tags: Array.isArray(m.tags) ? m.tags.filter((t): t is string => typeof t === "string") : [],
  };
  if ("model" in m) member.model = text(m.model);
  if ("effort" in m) member.effort = text(m.effort);
  if (text(m.reads)) member.reads = text(m.reads);
  if (text(m.brief)) member.brief = text(m.brief);
  if (m.full === true) member.full = true;
  if (m.speed === "fast") member.speed = "fast";
  return member;
}

function teamFrom(raw: unknown): Team | null {
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) return null;
  const t = raw as Record<string, unknown>;
  const members: Record<string, TeamMember> = {};
  if (t.members && typeof t.members === "object" && !Array.isArray(t.members)) {
    for (const [id, m] of Object.entries(t.members as Record<string, unknown>)) {
      const member = memberFrom(m);
      if (member) members[id] = member;
    }
  }
  const team: Team = { members };
  for (const key of TEXTS) if (text(t[key])) team[key] = text(t[key]);
  if (t.answers === false) team.answers = false;
  return team;
}

function setupFrom(raw: unknown): StarredSetup | null {
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) return null;
  const s = raw as Record<string, unknown>;
  const id = text(s.id);
  const name = text(s.name)?.trim();
  const l = s.lead && typeof s.lead === "object" && !Array.isArray(s.lead) ? (s.lead as Record<string, unknown>) : null;
  const agent = l ? text(l.agent) : null;
  const team = teamFrom(s.team);
  if (!id || !name || !l || !agent || !team) return null;
  return {
    id,
    name,
    lead: { agent, model: text(l.model), effort: text(l.effort), speed: l.speed === "fast" ? "fast" : null, mode: text(l.mode) },
    team,
  };
}

/** The setups kept, oldest first. What cannot be read is left out. */
export function starredSetups(): StarredSetup[] {
  try {
    const saved: unknown = JSON.parse(prefs.getItem(STARRED_SETUPS_KEY) ?? "[]");
    if (!Array.isArray(saved)) return [];
    const seen = new Set<string>();
    const out: StarredSetup[] = [];
    for (const raw of saved) {
      const setup = setupFrom(raw);
      if (setup && !seen.has(setup.id)) {
        seen.add(setup.id);
        out.push(setup);
      }
    }
    return out;
  } catch {
    return [];
  }
}

function keep(list: StarredSetup[]): StarredSetup[] {
  try {
    prefs.setItem(STARRED_SETUPS_KEY, JSON.stringify(list));
  } catch {
    // A nicety; carry on without it.
  }
  return list;
}

function newId(taken: StarredSetup[]): string {
  for (;;) {
    const id = `s${Date.now().toString(36)}${Math.random().toString(36).slice(2, 6)}`;
    if (!taken.some((s) => s.id === id)) return id;
  }
}

/** Keeps a setup as it is now; a copy, so later changes to the team do not reach it. */
export function addStarredSetup(setup: Omit<StarredSetup, "id">): { setups: StarredSetup[]; added: StarredSetup } {
  const now = starredSetups();
  const added = setupFrom({ ...JSON.parse(JSON.stringify(setup)), id: newId(now) });
  if (!added) return { setups: now, added: { ...setup, id: "" } };
  return { setups: keep([...now, added]), added };
}

export function removeStarredSetup(id: string): StarredSetup[] {
  return keep(starredSetups().filter((s) => s.id !== id));
}

/** An empty name keeps the one it had. */
export function renameStarredSetup(id: string, name: string): StarredSetup[] {
  const words = name.trim().replace(/\s+/g, " ").slice(0, 60);
  const now = starredSetups();
  if (!words) return now;
  return keep(now.map((s) => (s.id === id ? { ...s, name: words } : s)));
}

/** "Opus 5.5 + 3", or "Opus 5.5" with no workers; " 2", " 3" after a name already taken. */
export function defaultSetupName(modelLabel: string, workerCount: number, existing: StarredSetup[]): string {
  const base = workerCount > 0 ? `${modelLabel} + ${workerCount}` : modelLabel;
  const taken = new Set(existing.map((s) => s.name));
  if (!taken.has(base)) return base;
  for (let n = 2; ; n++) if (!taken.has(`${base} ${n}`)) return `${base} ${n}`;
}

function written(v: string | null | undefined): string | null {
  return v && v.trim() ? v : null;
}

function sameTags(a: string[], b: string[]): boolean {
  return a.length === b.length && a.every((t) => b.includes(t));
}

const OFF: TeamMember = { on: false, tags: [] };

/** The same worker, as far as asking it goes: what an agent that is off was for is not looked at. */
function sameAsked(a: TeamMember, b: TeamMember): boolean {
  if (a.on !== b.on) return false;
  if (!a.on) return true;
  return (
    sameTags(a.tags, b.tags) &&
    (a.model ?? null) === (b.model ?? null) &&
    (a.effort ?? null) === (b.effort ?? null) &&
    written(a.reads) === written(b.reads) &&
    written(a.brief) === written(b.brief) &&
    Boolean(a.full) === Boolean(b.full) &&
    (a.speed === "fast") === (b.speed === "fast")
  );
}

/**
 * Whether the Manager and team now are the setup kept: the same lead, the same workers switched on
 * for the same work (of the agents `askableIds`, and any other the setup switched on), the same
 * texts of its own and Answers requests.
 */
export function sameSetup(setup: StarredSetup, lead: SetupLead, team: Team, askableIds: string[]): boolean {
  const l = setup.lead;
  if (
    l.agent !== lead.agent ||
    (l.model ?? null) !== (lead.model ?? null) ||
    (l.effort ?? null) !== (lead.effort ?? null) ||
    (l.speed === "fast") !== (lead.speed === "fast") ||
    (l.mode ?? null) !== (lead.mode ?? null)
  ) {
    return false;
  }
  const ids = new Set([...askableIds, ...Object.keys(setup.team.members).filter((id) => setup.team.members[id]?.on)]);
  for (const id of ids) if (!sameAsked(setup.team.members[id] ?? OFF, team.members[id] ?? OFF)) return false;
  return TEXTS.every((key) => written(setup.team[key]) === written(team[key])) && (setup.team.answers !== false) === (team.answers !== false);
}
