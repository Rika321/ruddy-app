import { useSyncExternalStore } from "react";
import { api } from "./api";
import type { Attachment } from "./types";

/**
 * What is typed in a box and not sent yet (candidate B of the drafts mocks). Each
 * thread's box and each project's new thread keeps its own words and cards here, so
 * they are still there after opening another thread, and on disk (`drafts.rs`) a
 * moment after typing stops, so they are still there after a restart.
 */
export interface Draft {
  text: string;
  attachments: Attachment[];
  at: number;
}

/** A thread's box. */
export const threadDraft = (threadId: string) => `thread:${threadId}`;
/** A project's new thread. */
export const newDraft = (projectId: string) => `new:${projectId}`;

/** Every draft, replaced whole at each change, so it can be handed out as it is. */
let drafts: ReadonlyMap<string, Draft> = new Map();
/** Who is told of a change, and who made it (a box is not told of its own). */
const listeners = new Set<(key: string, by: unknown) => void>();
const watchers = new Set<() => void>();
/** Writes waiting for a pause in typing, and whether they carry the cards. */
const pending = new Map<string, { timer: number; cards: boolean }>();
/** The last disk operation for each draft, including any still waiting their turn. */
const writes = new Map<string, Promise<void>>();
/** Places changed in this run: what the last run kept does not overwrite them. */
const touched = new Set<string>();
/** How long typing pauses before the words are written. */
const PAUSE = 400;

const isEmpty = (text: string, attachments: Attachment[]) => text.trim() === "" && attachments.length === 0;
const sameCards = (a: Attachment[], b: Attachment[]) => a.length === b.length && a.every((card, i) => card === b[i]);

function publish(next: ReadonlyMap<string, Draft>, key: string, by: unknown) {
  drafts = next;
  for (const listener of listeners) listener(key, by);
  for (const watcher of watchers) watcher();
}

// Cancelling the timer cannot stop a save already in flight. Keep saves and clears in
// order for this key, starting immediately when idle so pagehide can flush pending work.
function persist(key: string, change: () => Promise<void>) {
  const previous = writes.get(key);
  const next = (previous ? previous.then(change) : change())
    .catch((err) => console.warn("ruddy: a draft change was not saved", err))
    .finally(() => {
      if (writes.get(key) === next) writes.delete(key);
    });
  writes.set(key, next);
}

function write(key: string) {
  const waiting = pending.get(key);
  pending.delete(key);
  const draft = drafts.get(key);
  if (!draft) return;
  persist(key, () => api.draftSave(key, draft.text, waiting?.cards ? draft.attachments : null));
}

function later(key: string, cards: boolean) {
  const waiting = pending.get(key);
  if (waiting) window.clearTimeout(waiting.timer);
  pending.set(key, { timer: window.setTimeout(() => write(key), PAUSE), cards: cards || (waiting?.cards ?? false) });
}

export function getDraft(key: string | undefined): Draft | undefined {
  return key ? drafts.get(key) : undefined;
}

/** Keeps what a box holds now. An empty box lets its draft go. `by` is the box, so it is not told of its own change. */
export function keepDraft(key: string, text: string, attachments: Attachment[], by?: unknown) {
  const was = drafts.get(key);
  if (isEmpty(text, attachments)) {
    if (was) clearDraft(key, by);
    return;
  }
  if (was && was.text === text && sameCards(was.attachments, attachments)) return;
  touched.add(key);
  const next = new Map(drafts);
  next.set(key, { text, attachments, at: Date.now() });
  publish(next, key, by);
  // The first write of a place carries its cards, even none, so the disk holds what the box does.
  later(key, !was || !sameCards(was.attachments, attachments));
}

/** Lets a place's draft go: sent, or discarded. */
export function clearDraft(key: string, by?: unknown) {
  const waiting = pending.get(key);
  if (waiting) window.clearTimeout(waiting.timer);
  pending.delete(key);
  touched.add(key);
  if (drafts.has(key)) {
    const next = new Map(drafts);
    next.delete(key);
    publish(next, key, by);
  }
  persist(key, () => api.draftClear(key));
}

/** Discards a draft from outside its box (the × on its row); what it held comes back for Undo. */
export function discardDraft(key: string): Draft | undefined {
  const was = drafts.get(key);
  clearDraft(key);
  return was;
}

/** Puts a discarded draft back, into its box too if the box is open. */
export function restoreDraft(key: string, draft: Draft) {
  touched.add(key);
  const next = new Map(drafts);
  next.set(key, draft);
  publish(next, key, undefined);
  later(key, true);
}

/** Calls `listener` with the place whenever a draft changes, except for changes `by` itself made. */
export function onDraftChange(listener: (key: string, by: unknown) => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

function watch(watcher: () => void) {
  watchers.add(watcher);
  return () => watchers.delete(watcher);
}

/** Every draft, for the column's marks; redraws when one changes. */
export function useDrafts(): ReadonlyMap<string, Draft> {
  return useSyncExternalStore(watch, () => drafts);
}

/** Writes every draft still waiting for a pause, as the window goes. */
export function flushDrafts() {
  for (const [key, waiting] of [...pending]) {
    window.clearTimeout(waiting.timer);
    write(key);
  }
}

let loaded = false;

/** Reads the drafts the last run kept. A place already changed in this run keeps what it has now. */
export async function loadDrafts() {
  if (loaded) return;
  loaded = true;
  const kept = await api.draftsLoad();
  const next = new Map(drafts);
  const added: string[] = [];
  for (const draft of kept) {
    if (touched.has(draft.key) || next.has(draft.key)) continue;
    next.set(draft.key, { text: draft.text, attachments: draft.attachments ?? [], at: draft.at });
    added.push(draft.key);
  }
  if (added.length === 0) return;
  drafts = next;
  for (const key of added) for (const listener of listeners) listener(key, undefined);
  for (const watcher of watchers) watcher();
}

/** What a draft's row in the column says: its first words, or what its cards are. */
export function draftWords(draft: Draft): string {
  const line = draft.text
    .split("\n")
    .map((part) => part.trim())
    .find(Boolean);
  if (line) return line;
  const names = draft.attachments.map((card) => card.name);
  return names.length === 1 ? names[0] : `${names.length} attachments`;
}
