// What a message's team note says, read back from the few words it keeps
// (`dsh:+ makes pictures`, `codex:off`, `dsh:V4.1 Pro · High`, `ruddy:@thread`): who changed and how.

import { AGENT_NAMES } from "./format";
import { ANSWERS_NOTE, CAPABILITIES, FULL_NOTE, SCOPE_NOTE } from "./team";
import type { TeamShown } from "./types";

/** The colour a change is drawn in: its capability's group, or one of the plain looks. */
export type Look = "code" | "check" | "make" | "lookup" | "computer" | "words" | "manner" | "yours" | "plain" | "gone" | "off";

export type ChangeKind = "off" | "on" | "add" | "drop" | "words" | "model";

export interface Change {
  kind: ChangeKind;
  /** What the chip says: the capability, the model, or the text that was edited. */
  text: string;
  /** The icon: a capability's own, or the one for its kind. */
  icon: string;
  look: Look;
  /** In full, for a tooltip or a screen reader: "+ makes video", "not asked". */
  said: string;
}

export interface NoteGroup {
  /** The agent, or `ruddy` for Ruddy's own instructions. */
  id: string;
  name: string;
  changes: Change[];
}

export type NoteScope = "turn" | "thread" | "always";

export interface ReadNote {
  scope: NoteScope;
  groups: NoteGroup[];
  /** How many changes in all. */
  count: number;
}

const LOOK_OF_GROUP: Record<string, Look> = {
  Code: "code",
  Check: "check",
  Make: "make",
  "Look up": "lookup",
  Computer: "computer",
  Words: "words",
  Manner: "manner",
};

const LOOK_OF: Record<string, Look> = Object.fromEntries(
  CAPABILITIES.flatMap((group) => group.caps.map((cap) => [cap, LOOK_OF_GROUP[group.name] ?? "yours"])),
);

/** A tag's colour: its capability's group, or "yours" for words of the user's own. */
export function capLook(tag: string): Look {
  return LOOK_OF[tag] ?? "yours";
}

/** A tag's icon: its capability's own, or the one for words of the user's own. */
export function capIcon(tag: string): string {
  return tag in LOOK_OF ? tag : "yours";
}

/** The texts of the Team panel's Advanced view, as its fields name them. */
const EDITED: Record<string, string> = { instructions: "Instructions", reads: "Ruddy reads", brief: "Brief" };

/** Within one agent: whether it was asked, then what it gained, lost, was told, and its model. */
const ORDER: ChangeKind[] = ["off", "on", "add", "drop", "words", "model"];

export function nameOf(id: string): string {
  return id === "ruddy" ? "Ruddy" : (AGENT_NAMES[id] ?? id);
}

function change(id: string, words: string): Change | null {
  if (id === "ruddy") {
    // Whether Ruddy answers its agents' requests: gained or given up, as a capability is.
    if (words === ANSWERS_NOTE) return { kind: "add", text: "answers requests", icon: "on", look: "plain", said: "answers requests" };
    if (words === `${ANSWERS_NOTE} off`) return { kind: "drop", text: "answers requests", icon: "off", look: "gone", said: "does not answer requests" };
    const sign = words.match(/^([+−-])\s*(.+)$/);
    if (sign) {
      const tag = sign[2];
      if (sign[1] === "+") return { kind: "add", text: tag, icon: capIcon(tag), look: capLook(tag), said: `+ ${tag}` };
      return { kind: "drop", text: tag, icon: capIcon(tag), look: "gone", said: `− ${tag}` };
    }
    const edited = EDITED[words];
    return { kind: "words", text: edited ?? words, icon: "edited", look: "plain", said: `${edited ?? words} edited` };
  }
  if (words === "off") return { kind: "off", text: "Off", icon: "off", look: "off", said: "not asked" };
  if (words === "on") return { kind: "on", text: "On", icon: "on", look: "lookup", said: "asked, usually off" };
  // Full control: gained or given up, drawn as the computer is.
  if (words === FULL_NOTE) return { kind: "add", text: "full control", icon: "uses the computer", look: "computer", said: "full control" };
  if (words === `${FULL_NOTE} off`) return { kind: "drop", text: "full control", icon: "uses the computer", look: "gone", said: "no full control" };
  const sign = words.match(/^([+−-])\s*(.+)$/);
  if (sign) {
    const tag = sign[2];
    if (sign[1] === "+") return { kind: "add", text: tag, icon: capIcon(tag), look: capLook(tag), said: `+ ${tag}` };
    return { kind: "drop", text: tag, icon: capIcon(tag), look: "gone", said: `− ${tag}` };
  }
  const edited = EDITED[words];
  if (edited) return { kind: "words", text: edited, icon: "edited", look: "plain", said: `${edited} edited` };
  return { kind: "model", text: words, icon: "model", look: "plain", said: words };
}

/** A message's note, in the order its agents first come up, each agent's changes in `ORDER`. */
export function readNote(notes: string[]): ReadNote {
  let scope: NoteScope = "turn";
  const groups = new Map<string, NoteGroup>();
  for (const note of notes) {
    if (note.startsWith(SCOPE_NOTE)) {
      const said = note.slice(SCOPE_NOTE.length);
      if (said === "thread" || said === "always") scope = said;
      continue;
    }
    const cut = note.indexOf(":");
    if (cut <= 0) continue;
    const id = note.slice(0, cut);
    const words = note.slice(cut + 1).trim();
    const one = words && change(id, words);
    if (!one) continue;
    const group = groups.get(id) ?? { id, name: nameOf(id), changes: [] };
    group.changes.push(one);
    groups.set(id, group);
  }
  const list = [...groups.values()];
  for (const group of list) group.changes.sort((a, b) => ORDER.indexOf(a.kind) - ORDER.indexOf(b.kind));
  return { scope, groups: list, count: list.reduce((sum, group) => sum + group.changes.length, 0) };
}

export const SCOPE_LABEL: Record<NoteScope, string> = { turn: "This turn", thread: "This thread", always: "Always" };

/** A chip of the whole team: what an agent was asked for, and whether the message changed it. */
export interface WholeChip extends Change {
  changed: boolean;
}

export interface WholeGroup {
  id: string;
  name: string;
  /** Asked for this turn. One that is not shows faded, its mark alone. */
  asked: boolean;
  /** The message asked it where it usually is not, or left it out where it usually is asked. */
  turned: boolean;
  chips: WholeChip[];
}

export interface WholeNote {
  scope: NoteScope;
  groups: WholeGroup[];
  /** How many changes in all, as `readNote` counts them. */
  count: number;
}

/**
 * The whole team a message went out with, each change marked: who was asked and for what, the
 * capabilities given up struck out after, and an agent that was not asked as "Not asked". Null
 * when nothing changed, as then the message shows no note.
 */
export function readWhole(shown: TeamShown[], notes: string[]): WholeNote | null {
  const note = readNote(notes);
  if (note.count === 0) return null;
  const changesOf = new Map(note.groups.map((group) => [group.id, group.changes]));
  const groups: WholeGroup[] = [];
  // Ruddy's own changes first, as the note lists them: who answers requests, its instructions.
  const own = changesOf.get("ruddy");
  if (own?.length) groups.push({ id: "ruddy", name: nameOf("ruddy"), asked: true, turned: false, chips: own.map((one) => ({ ...one, changed: true })) });
  const seen = new Set<string>(["ruddy"]);
  for (const member of shown) {
    if (seen.has(member.agent)) continue;
    seen.add(member.agent);
    const changes = changesOf.get(member.agent) ?? [];
    const turned = changes.some((one) => one.kind === "on" || one.kind === "off");
    const name = nameOf(member.agent);
    if (!member.on) {
      const said = turned ? "not asked, usually asked" : "not asked";
      groups.push({ id: member.agent, name, asked: false, turned, chips: [{ kind: "off", text: "Not asked", icon: "off", look: "gone", said, changed: turned }] });
      continue;
    }
    const added = (text: string) => changes.some((one) => one.kind === "add" && one.text === text);
    const chips: WholeChip[] = [];
    for (const tag of member.tags ?? []) {
      chips.push({ kind: "add", text: tag, icon: capIcon(tag), look: capLook(tag), said: tag, changed: added(tag) });
    }
    const model = changes.find((one) => one.kind === "model");
    if (member.model || model) {
      const text = member.model ?? model?.text ?? "Default";
      chips.push({ kind: "model", text, icon: "model", look: "plain", said: text, changed: Boolean(model) });
    }
    if (member.full) {
      chips.push({ kind: "add", text: "full control", icon: "uses the computer", look: "computer", said: "full control", changed: added(FULL_NOTE) });
    }
    // What it gave up, and the texts that were edited for it, after what it does.
    for (const one of changes) {
      if (one.kind === "drop" || one.kind === "words") chips.push({ ...one, changed: true });
    }
    groups.push({ id: member.agent, name, asked: true, turned, chips });
  }
  // A change for an agent the message did not list (it could not be asked by then): as it was noted.
  for (const group of note.groups) {
    if (seen.has(group.id)) continue;
    const turned = group.changes.some((one) => one.kind === "on" || one.kind === "off");
    groups.push({ id: group.id, name: group.name, asked: !group.changes.some((one) => one.kind === "off"), turned, chips: group.changes.map((one) => ({ ...one, changed: true })) });
  }
  return { scope: note.scope, groups, count: note.count };
}

/** What a whole-team chip says in full, for a tooltip or a screen reader. */
export function chipSaid(chip: WholeChip): string {
  if (chip.kind === "off") return chip.said;
  if (chip.kind === "drop") return chip.said;
  if (chip.kind === "words") return chip.said;
  if (chip.kind === "model") return chip.changed ? `${chip.text}, changed` : chip.text;
  return chip.changed ? `+ ${chip.text}` : chip.text;
}
