// Kinds of work and Assemble, in the Team panel's Workers head. A kind is picked in Start from: a
// ready-made one, one you wrote before, or one you write there. Picking it puts in its own team.
// Assemble has the manager pick the workers again, for the kind, the message in the box and the
// project; a kind you wrote keeps the manager's last pick as its own team.

import { PRESETS, memberOf, modelsFor, sameTeam, withPreset } from "./team";
import type { Offered, Preset } from "./team";
import type { Team, TeamMember } from "./types";

/** What the manager is asked, as `team_assemble` takes it. */
export interface AssembleAsk {
  leadAgent: string | null;
  leadModel: string | null;
  projectId: string;
  threadId: string | null;
  kind: string | null;
  message: string;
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

/** A kind of work you wrote, and the team the manager last gave it. */
export interface OwnKind {
  name: string;
  team: Team | null;
}

const KINDS = "ruddy:kinds";
const PLACES = "ruddy:kind-at";
/** How many kinds you wrote are kept, the latest first. */
const KEPT = 12;

function read<T>(key: string, fallback: T): T {
  try {
    const text = localStorage.getItem(key);
    return text ? (JSON.parse(text) as T) : fallback;
  } catch {
    return fallback;
  }
}

function write(key: string, value: unknown): void {
  try {
    localStorage.setItem(key, JSON.stringify(value));
  } catch {
    // A full or closed store: the kind is kept for this window only.
  }
}

/** The kinds you wrote, the latest first. */
export function ownKinds(): OwnKind[] {
  const kept = read<OwnKind[]>(KINDS, []);
  return Array.isArray(kept) ? kept.filter((k) => k && typeof k.name === "string" && k.name.trim()) : [];
}

/** Keeps a kind you wrote, first in the list, with the team it was given (or none yet). */
export function keepKind(name: string, team: Team | null): OwnKind[] {
  const others = ownKinds().filter((k) => !sameName(k.name, name));
  const was = ownKinds().find((k) => sameName(k.name, name));
  const next = [{ name, team: team ?? was?.team ?? null }, ...others].slice(0, KEPT);
  write(KINDS, next);
  return next;
}

export function forgetKind(name: string): OwnKind[] {
  const next = ownKinds().filter((k) => !sameName(k.name, name));
  write(KINDS, next);
  return next;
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

/**
 * A kind's own team: a ready-made one over the team as it is (each worker keeps its model unless
 * the kind names one), or what a kind you wrote was given last. Null for one never given a team.
 */
export function kindTeam(name: string, team: Team, ids: string[], offered: Offered, kinds: OwnKind[]): Team | null {
  const preset = presetNamed(name);
  if (preset) return withPreset(team, preset, ids, offered);
  const own = kinds.find((k) => sameName(k.name, name))?.team;
  // A team kept for a kind keeps today's texts and who answers requests.
  return own ? { ...team, members: { ...team.members, ...own.members } } : null;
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
