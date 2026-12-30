// Kinds of work and Assemble, in the Team panel's Workers head. A kind is picked in Start from: a
// ready-made one, one you wrote before, or one you write there. Picking it puts in its own team.
// Assemble has the manager pick the workers again, for the kind, the message in the box and the
// project; a kind with no team yet keeps the manager's pick as its own. Save keeps the team you
// have in a kind (yours over a ready-made one), in ~/.ruddy/kinds.json.

import { PRESETS, TEAM_TEXTS, memberOf, modelsFor, resolvedTeam, sameTeam, sameWorkers, withPreset, written } from "./team";
import type { Offered, Preset, TeamTextKey } from "./team";
import type { Team, TeamMember } from "./types";
import { keepKinds, keptKinds, prefs } from "./prefs";

/** What the manager is asked, as `team_assemble` takes it. */
export interface AssembleAsk {
  leadAgent: string | null;
  leadModel: string | null;
  projectId: string;
  threadId: string | null;
  kind: string | null;
  message: string;
  /** The kind of work's or team's own picker prompt, if set. */
  system?: string | null;
  workers: AssembleOffer[];
}

export interface AssembleOffer {
  id: string;
  name: string;
  on: boolean;
  tags: string[];
  model: string | null;
  effort: string | null;
  models: { value: string; name: string; description: string | null; efforts: string[]; fast: boolean }[];
  defaultEfforts: string[];
  defaultFast: boolean;
}

/** What the manager gave one worker, already held to what the worker offers. */
export interface AssemblePick {
  agent: string;
  on: boolean;
  tags: string[];
  model: string | null;
  effort: string | null;
  fast: boolean;
  why: string;
}

export interface Assembled {
  workers: AssemblePick[];
  problems: string[];
  ms: number;
}

/** The manager: the agent and model Ruddy leads with, when one is picked. */
export interface Lead {
  agent: string;
  model: string | null;
  /** The mode it works in, which the workers work at (team.ts `workerMode`). Null is its agent's usual one. */
  mode?: string | null;
  /** "Opus 5.5", for the button's tooltip. */
  name: string;
}

/** What a kind of work keeps of a worker: whether it is asked, for what and on what, and the texts written for the kind. */
export type KindMember = Pick<TeamMember, "on" | "tags" | "model" | "effort" | "full" | "speed" | "brief" | "reads">;

/** The team a kind keeps. A text it leaves out is the usual team's. */
export interface KindTeam extends Partial<Record<TeamTextKey, string>> {
  members: Record<string, KindMember>;
}

/** A kind of work you wrote, and the team kept for it: none yet, until you keep one or Assemble gives it one. */
export interface OwnKind {
  name: string;
  team: KindTeam | null;
}

/**
 * The kinds you kept, as ~/.ruddy/kinds.json has them: your own team for a ready-made kind, by
 * its id, and the kinds you wrote, the latest first.
 */
export interface Kinds {
  mine: Record<string, KindTeam>;
  own: OwnKind[];
}

const PLACES = "ruddy:kind-at";
/** How many kinds you wrote with no team yet are kept, the latest first. One with a team is never let go. */
const KEPT = 12;

function read<T>(key: string, fallback: T): T {
  try {
    const text = prefs.getItem(key);
    return text ? (JSON.parse(text) as T) : fallback;
  } catch {
    return fallback;
  }
}

function write(key: string, value: unknown): void {
  prefs.setItem(key, JSON.stringify(value));
}

const isTeam = (team: unknown): team is KindTeam =>
  Boolean(team) && typeof team === "object" && Boolean((team as KindTeam).members) && typeof (team as KindTeam).members === "object";

/** The kinds you kept. */
export function readKinds(): Kinds {
  const kept = keptKinds() as Partial<Kinds> | null;
  const own = (Array.isArray(kept?.own) ? kept.own : [])
    .filter((k): k is OwnKind => Boolean(k) && typeof k.name === "string" && Boolean(k.name.trim()))
    .map((k) => ({ name: k.name, team: isTeam(k.team) ? k.team : null }));
  const mine = Object.fromEntries(Object.entries(kept?.mine && typeof kept.mine === "object" ? kept.mine : {}).filter(([, team]) => isTeam(team)));
  return { mine, own };
}

function keep(kinds: Kinds): Kinds {
  let empty = 0;
  const next = { mine: kinds.mine, own: kinds.own.filter((k) => k.team || ++empty <= KEPT) };
  keepKinds(next);
  return next;
}

/** The usual teams now, every project's first: a text that is theirs is not a kind's own. */
let usuals: Team[] = [];

/** Told by the app as they change: every project's team, and the open project's own over it. */
export function knowUsual(every: Team | null, project: Team | null): void {
  usuals = every ? (project ? [every, resolvedTeam(project, every)] : [every]) : [];
}

/** A text written for the kind: one that is no usual team's. */
function kindText(text: string | null | undefined, usual: (team: Team) => string | null | undefined): string | null {
  const own = written(text);
  return own && !usuals.some((team) => written(usual(team)) === own) ? own : null;
}

/** The team as a kind keeps it. */
export function kindTeamOf(team: Team): KindTeam {
  const members: Record<string, KindMember> = {};
  for (const [id, m] of Object.entries(team.members)) {
    const brief = kindText(m.brief, (usual) => usual.members[id]?.brief);
    const reads = kindText(m.reads, (usual) => usual.members[id]?.reads);
    members[id] = {
      on: m.on,
      tags: [...m.tags],
      model: m.model ?? null,
      effort: m.effort ?? null,
      full: Boolean(m.full),
      speed: m.speed ?? null,
      ...(brief && { brief }),
      ...(reads && { reads }),
    };
  }
  const kept: KindTeam = { members };
  for (const { key } of TEAM_TEXTS) {
    const own = kindText(team[key], (usual) => usual[key]);
    if (own) kept[key] = own;
  }
  return kept;
}

/** The texts to write for a kind, by key; null takes one away, and the usual team's is in force again. */
export interface KindTexts {
  team?: Partial<Record<TeamTextKey, string | null>>;
  members?: Record<string, { brief?: string | null; reads?: string | null }>;
}

/**
 * Writes texts for a kind that has a team, yours or ready-made: a ready-made one keeps its workers
 * as they are with them, and is Ruddy's again once the last is taken away.
 */
export function writeKindTexts(name: string, texts: KindTexts, base: Team, ids: string[], offered: Offered): Kinds {
  const kinds = readKinds();
  const preset = presetNamed(name);
  const had = keptTeam(name, kinds);
  const ready = preset ? withPreset(base, preset, ids, offered) : null;
  const was = had ?? (ready && kindTeamOf({ members: ready.members }));
  if (!was) return kinds;
  const next: KindTeam = { ...was, members: { ...was.members } };
  for (const { key } of TEAM_TEXTS) {
    const text = texts.team?.[key];
    if (text === undefined) continue;
    if (written(text)) next[key] = text as string;
    else delete next[key];
  }
  for (const [id, change] of Object.entries(texts.members ?? {})) {
    const member: KindMember = { ...(next.members[id] ?? { on: false, tags: [], model: null, effort: null, full: false, speed: null }) };
    for (const key of ["brief", "reads"] as const) {
      const text = change[key];
      if (text === undefined) continue;
      if (written(text)) member[key] = text;
      else delete member[key];
    }
    next.members[id] = member;
  }
  if (preset) {
    if (!hasTexts(next) && ready && sameWorkers(withKept(base, next, ids), ready, ids)) return forgetMine(preset);
    return keep({ ...kinds, mine: { ...kinds.mine, [preset.id]: next } });
  }
  return keep({ ...kinds, own: kinds.own.map((k) => (sameName(k.name, name) ? { ...k, team: next } : k)) });
}

function hasTexts(team: KindTeam): boolean {
  return TEAM_TEXTS.some(({ key }) => written(team[key])) || Object.values(team.members).some((m) => written(m.brief) || written(m.reads));
}

/** What the manager is told as it picks for a kind, where the kind has its own words for it. */
export function assembleSystemFor(kind: string | null): string | null {
  return kind ? written(keptTeam(kind, readKinds())?.assembleSystem) : null;
}

/** Keeps a kind you wrote, first in the list, with the team given (or, with none, the one it had). */
export function keepKind(name: string, team: Team | null): Kinds {
  const kinds = readKinds();
  const was = kinds.own.find((k) => sameName(k.name, name));
  const own = [{ name: was?.name ?? name, team: team ? kindTeamOf(team) : (was?.team ?? null) }, ...kinds.own.filter((k) => k !== was)];
  return keep({ ...kinds, own });
}

/** Keeps the team for a kind, where it is in the list: your own team for a ready-made one. */
export function keepTeamIn(name: string, team: Team): Kinds {
  const kinds = readKinds();
  const preset = presetNamed(name);
  if (preset) return keep({ ...kinds, mine: { ...kinds.mine, [preset.id]: kindTeamOf(team) } });
  if (!kinds.own.some((k) => sameName(k.name, name))) return keepKind(name, team);
  return keep({ ...kinds, own: kinds.own.map((k) => (sameName(k.name, name) ? { ...k, team: kindTeamOf(team) } : k)) });
}

/** Forgets your own team for a ready-made kind: picking it puts in Ruddy's again. */
export function forgetMine(preset: Preset): Kinds {
  const kinds = readKinds();
  const { [preset.id]: _gone, ...mine } = kinds.mine;
  return keep({ ...kinds, mine });
}

export function forgetKind(name: string): Kinds {
  const kinds = readKinds();
  return keep({ ...kinds, own: kinds.own.filter((k) => !sameName(k.name, name)) });
}

/** Puts a kind you deleted back where it was. */
export function restoreKind(kind: OwnKind, at: number): Kinds {
  const kinds = readKinds();
  const own = kinds.own.filter((k) => !sameName(k.name, kind.name));
  own.splice(Math.min(at, own.length), 0, kind);
  return keep({ ...kinds, own });
}

/** Whether a name is a kind's already, Ruddy's or yours (other than `but`). */
export function nameTaken(name: string, kinds: Kinds, but?: string): boolean {
  return Boolean(presetNamed(name)) || kinds.own.some((k) => sameName(k.name, name) && !(but && sameName(k.name, but)));
}

/** Gives a kind you wrote another name; null where the name is taken or empty. */
export function renameKind(from: string, to: string): Kinds | null {
  const name = kindOf(to);
  const kinds = readKinds();
  if (!name || nameTaken(name, kinds, from)) return null;
  return keep({ ...kinds, own: kinds.own.map((k) => (sameName(k.name, from) ? { ...k, name } : k)) });
}

/** A copy of a kind, kept first in your list under the next free name: Movie maker 2, Movie3. */
export function copyKind(name: string, team: Team): { kinds: Kinds; name: string } {
  const kinds = readKinds();
  const copy = nextName(name, kinds);
  return { kinds: keep({ ...kinds, own: [{ name: copy, team: kindTeamOf(team) }, ...kinds.own] }), name: copy };
}

/** The next free name after a kind's: "Movie maker" → "Movie maker 2", "Movie2" → "Movie3". */
export function nextName(name: string, kinds: Kinds): string {
  const [, stem, space, number] = /^(.*?)(\s?)(\d+)$/.exec(name) ?? [name, name, " ", "1"];
  for (let n = Number(number) + 1; ; n += 1) {
    const next = `${stem}${space}${n}`;
    if (!nameTaken(next, kinds)) return next;
  }
}

export function sameName(a: string, b: string): boolean {
  return a.trim().toLowerCase() === b.trim().toLowerCase();
}

/** A kind as it is written down: one line, a few words, its first letter capital. */
export function kindOf(words: string): string {
  const line = words.trim().replace(/\s+/g, " ").slice(0, 40);
  return line ? line.charAt(0).toUpperCase() + line.slice(1) : "";
}

/** The kind picked for a place (a thread, or a project's new thread), if any. */
export function kindAt(key: string): string | null {
  const places = read<Record<string, string>>(PLACES, {});
  return typeof places[key] === "string" ? places[key] : null;
}

export function setKindAt(key: string, kind: string | null): void {
  const places = read<Record<string, string>>(PLACES, {});
  if (kind) places[key] = kind;
  else delete places[key];
  // Only the latest few hundred places are kept.
  const keys = Object.keys(places);
  for (const old of keys.slice(0, Math.max(0, keys.length - 300))) delete places[old];
  write(PLACES, places);
}

/** The ready-made kind of that name. */
export function presetNamed(name: string | null): Preset | null {
  return name ? (PRESETS.find((p) => sameName(p.name, name)) ?? null) : null;
}

/** The team a kind keeps, where it keeps one: yours for a ready-made kind, or what a kind you wrote was given. */
export function keptTeam(name: string, kinds: Kinds): KindTeam | null {
  const preset = presetNamed(name);
  if (preset) return kinds.mine[preset.id] ?? null;
  return kinds.own.find((k) => sameName(k.name, name))?.team ?? null;
}

/** The team without a text another kind left on it as it was picked before: the usual one is there again. */
function withoutKinds(team: Team, kinds: Kinds): Team {
  const usual = usuals[usuals.length - 1];
  const kept = [...Object.values(kinds.mine), ...kinds.own.flatMap((k) => (k.team ? [k.team] : []))];
  const next = { ...team };
  for (const { key } of TEAM_TEXTS) {
    const now = written(team[key]);
    if (now && kept.some((kind) => kind[key] === now)) next[key] = written(usual?.[key]);
  }
  const members = { ...team.members };
  for (const [id, member] of Object.entries(members)) {
    const usualMember = usual?.members[id];
    let changed = false;
    const nextMember = { ...member };
    for (const field of ["brief", "reads"] as const) {
      const now = written(member[field]);
      if (now && kept.some((kind) => written(kind.members[id]?.[field]) === now)) {
        nextMember[field] = written(usualMember?.[field]);
        changed = true;
      }
    }
    if (changed) members[id] = nextMember;
  }
  next.members = members;
  return next;
}

/** A kept team over the team as it is: a text the kind has none of stays. An agent the kind never knew is not asked. */
function withKept(team: Team, kept: KindTeam, ids: string[]): Team {
  const members = { ...team.members };
  for (const id of new Set([...ids, ...Object.keys(kept.members)])) {
    const wants = kept.members[id];
    members[id] = wants ? { ...memberOf(team, id), ...wants, tags: [...wants.tags] } : { ...memberOf(team, id), on: false, full: false };
  }
  const next: Team = { ...team, members };
  for (const { key } of TEAM_TEXTS) if (written(kept[key])) next[key] = kept[key];
  return next;
}

/**
 * A kind's own team: the one you kept for it, else a ready-made one over the team as it is (each
 * worker keeps its model unless the kind names one). Null for a kind you wrote that has none yet.
 */
export function kindTeam(name: string, team: Team, ids: string[], offered: Offered, kinds: Kinds): Team | null {
  const kept = keptTeam(name, kinds);
  const base = withoutKinds(team, kinds);
  if (kept) return withKept(base, kept, ids);
  const preset = presetNamed(name);
  return preset ? withPreset(base, preset, ids, offered) : null;
}

/** The kind the workers are, yours before Ruddy's: what Start from is named after when none was picked. */
export function kindMatching(team: Team, ids: string[], offered: Offered, kinds: Kinds): string | null {
  if (ids.length === 0) return null;
  for (const preset of PRESETS) {
    const own = kindTeam(preset.name, team, ids, offered, kinds);
    if (own && sameWorkers(team, own, ids)) return preset.name;
  }
  return kinds.own.find((k) => k.team && sameWorkers(team, withKept(team, k.team, ids), ids))?.name ?? null;
}

/** What the manager is told of each worker that can be asked: its place now and its models. */
export function offersOf(team: Team, agents: { id: string; name: string }[], offered: Offered): AssembleOffer[] {
  return agents.map((a) => {
    const member = memberOf(team, a.id);
    const options = offered[a.id];
    const fallback = options?.models.find((m) => m.value === null);
    return {
      id: a.id,
      name: a.name,
      on: member.on,
      tags: member.tags,
      model: member.model ?? null,
      effort: member.effort ?? null,
      models: modelsFor(options).map((m) => ({
        value: m.value as string,
        name: m.name,
        description: m.description || null,
        efforts: m.efforts,
        fast: Boolean(m.fast),
      })),
      defaultEfforts: fallback?.efforts ?? [],
      defaultFast: Boolean(fallback?.fast),
    };
  });
}

/**
 * The manager's picks put on a team. What a worker reads, its brief and Full control stay as the
 * user set them: Assemble only says who is asked, for what and on which model.
 */
export function withPicks(team: Team, picks: AssemblePick[]): Team {
  const members = { ...team.members };
  for (const pick of picks) {
    const was: TeamMember = memberOf(team, pick.agent);
    members[pick.agent] = pick.on
      ? { ...was, on: true, tags: pick.tags, model: pick.model, effort: pick.effort, speed: pick.fast ? "fast" : null }
      : { ...was, on: false };
  }
  return { ...team, members };
}

/** The places the manager is picking for now: the picker can close and open again meanwhile. */
const asking = new Map<string, Promise<unknown>>();

export function askingAt(key: string): Promise<unknown> | null {
  return asking.get(key) ?? null;
}

export function track<T>(key: string, promise: Promise<T>): Promise<T> {
  asking.set(key, promise);
  const done = () => {
    if (asking.get(key) === promise) asking.delete(key);
  };
  promise.then(done, done);
  return promise;
}

/** The manager's last pick at a place, while the window is open: its team and the reason for each worker. */
export interface LastPick {
  kind: string | null;
  team: Team;
  before: Team;
  why: Record<string, string>;
}

const picks = new Map<string, LastPick>();

export function lastPick(key: string, team: Team): LastPick | null {
  const last = picks.get(key);
  return last && sameTeam(last.team, team) ? last : null;
}

export function keepPick(key: string, pick: LastPick): void {
  picks.set(key, pick);
}

/** The workers that the pick changed: a tint on their rows. */
export function changedBy(pick: LastPick, id: string): boolean {
  const now = memberOf(pick.team, id);
  const was = memberOf(pick.before, id);
  if (now.on !== was.on) return true;
  if (!now.on) return false;
  const tags = now.tags.length !== was.tags.length || now.tags.some((t) => !was.tags.includes(t));
  return tags || (now.model ?? null) !== (was.model ?? null) || (now.effort ?? null) !== (was.effort ?? null) || (now.speed ?? null) !== (was.speed ?? null);
}
