import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { KeyboardEvent, ReactNode } from "react";
import { createPortal } from "react-dom";
import {
  FULL_LABEL,
  PRESETS,
  SWITCHES,
  briefOf,
  canBeFast,
  changeCount,
  foldModels,
  fullTitle,
  isFast,
  isOwn,
  levelName,
  levelsFor,
  withDefault,
  presetWords,
  givenModel,
  memberOf,
  modelsFor,
  sameTeam,
  sameWorkers,
  startingTeam,
  withLevel,
  withMember,
  withModel,
  workerChoices,
  workerMode,
} from "../lib/team";
import type { AtWork, ForWorker, Preset, TeamSetup, UsualFor, WorkerChoice } from "../lib/team";
import type { Team, TeamMember } from "../lib/types";
import { api } from "../lib/api";
import { cliDefault, defaultEffortWords, modelName, pickTitle, resolvePick } from "../lib/options";
import { useEdges } from "../lib/scrollEdges";
import {
  askingAt,
  changedBy,
  copyKind,
  forgetKind,
  forgetMine,
  keepKind,
  keepPick,
  keepTeamIn,
  keptTeam,
  kindAt,
  kindMatching,
  kindOf,
  kindTeam,
  lastPick,
  nameTaken,
  nextName,
  offersOf,
  presetNamed,
  readKinds,
  renameKind,
  restoreKind,
  sameName,
  setKindAt,
  track,
  withPicks,
} from "../lib/assemble";
import type { Kinds, Lead, OwnKind } from "../lib/assemble";
import "../team.css";
import "../m2picker.css";
import { AgentLogo } from "./AgentLogo";
import { Icon, iconShape } from "./Icon";
import { Logo } from "./Logo";
import { FullMark } from "./TeamModel";
import { CapGroups, capSearch } from "./CapGroups";
import { CapIcon } from "./CapIcon";
import { Mark } from "./Mark";
import { BIN, COPY, Drawing, EVERY, FOLDER, MORE, RENAME, YOURS } from "./Drawing";
import { capIcon, capLook } from "../lib/teamNote";
import { useEditor, useTextFiles } from "../lib/textFiles";
import { TeamTexts } from "./TeamTexts";
import type { SheetText } from "./TeamTexts";
import { PickerFloat } from "./PickerFloat";

interface Props {
  setup: TeamSetup;
  /** The team as it was changed here. Null while it is the one in force: the thread's own, or the usual one. */
  draft: Team | null;
  onDraft(team: Team | null): void;
  /** The manager's model chip (and its pinned managers), put on the Manager row. */
  manager: ReactNode;
  /** The agent and model Ruddy leads with, which Assemble asks. Null until one is picked. */
  lead: Lead | null;
  /** The words in the box, which Assemble reads. */
  message: string;
  /** The place in the picker's head for Start from, Assemble, Reset and Save. */
  head: HTMLElement | null;
  /** A composer too narrow for the whole frame: names go, the marks stay. */
  narrow: boolean;
  /** The text open in the large editor, by its key, and the way to open or close it. */
  sheet: string | null;
  onSheet(key: string | null): void;
  /** Bumped by the picker when one of its own pull-downs opens: every pull-down here closes. */
  closeSignal?: number;
  /** One of the pull-downs here opened: the picker closes its own, so only one is ever open. */
  onFloatOpen?(): void;
  /** While Ruddy works: puts the draft in force now, with what becomes of each worker at work. */
  onApply?(workers: ForWorker[]): Promise<boolean>;
  /** The change was applied: the picker closes. */
  onDone?(): void;
}

/** What each choice for a worker at work is called. */
function choiceWords(choice: WorkerChoice, worker: AtWork, to: string): string {
  if (choice === "keep") return "Let it finish";
  if (choice === "stop") return "Stop it";
  return SWITCHES.has(worker.agent) ? `Switch to ${to}` : `Restart on ${to}`;
}

/** Ruddy's own texts, among the texts the large editor lists. */
const RUDDY = "ruddy";

/** A capability's tile, or the + in a tile's place, with the gap beside it (.m2-cap, .m2-caps). */
const TILE = 26;
const TILE_GAP = 4;
/** The most tiles on one line of a worker's capabilities, its + among them. */
const LINE = 4;
/** The padding at the right of the rows, where the scrollbar's strip goes (.m2-team > .m2-list). */
const LIST_PAD = 8;

/**
 * How many tiles go on each line, the top one first, for a worker's capabilities and the + after them
 * (`count` in all). They share one line while there is room for it beside a chip of `chip`, its model's
 * name whole. Else they make a block of as few lines as leave the name whole: even lines, the longer
 * ones on top, and the + never alone on the last. A very long name gives way itself before the block
 * gets narrower than two tiles (three for five of them, which make no even lines of two), or taller than
 * three lines.
 */
function capLines(count: number, room: number, chip: number): number[] {
  const fit = Math.floor((room - chip + TILE_GAP) / (TILE + TILE_GAP));
  const wide = Math.min(LINE, Math.max(count === 5 ? 3 : 2, Math.ceil(count / 3), fit));
  const lines = Math.ceil(count / wide);
  const each = Array.from({ length: lines }, (_, i) => Math.floor(count / lines) + (i < count % lines ? 1 : 0));
  if (lines > 1 && each[lines - 1] === 1) {
    each[0] -= 1;
    each[lines - 1] += 1;
  }
  return each;
}

/** How wide a worker's model chip is with its name whole, however much of it shows now; a pixel over, never under. */
function wholeChip(chip: HTMLElement): number {
  const text = chip.querySelector<HTMLElement>(".m2-chip-text");
  if (!text) return chip.offsetWidth;
  const most = parseFloat(getComputedStyle(chip).maxWidth) || Infinity;
  return Math.min(most, chip.offsetWidth - text.clientWidth + text.scrollWidth + 1);
}

/** The room a row has for the worker's chip and its capabilities: what the switch and the name leave. */
function rowRoom(row: HTMLElement): number | null {
  const who = row.querySelector(".m2-who");
  if (!who) return null;
  const style = getComputedStyle(row);
  const edge = row.getBoundingClientRect().right - parseFloat(style.paddingRight);
  return edge - who.getBoundingClientRect().right - 2 * parseFloat(style.columnGap);
}

/** A sticker icon at a size of its own; `filled` paints its paper in ink (Fast). */
function Glyph({ name, size = 14, filled }: { name: "bolt" | "star"; size?: number; filled?: boolean }) {
  return (
    <svg className={filled ? "glyph i solid" : "glyph i"} viewBox="0 0 24 24" style={{ width: size, height: size }} aria-hidden="true">
      {iconShape(name)}
    </svg>
  );
}

/**
 * A capability's name, with × to take it off, over the page so nothing cuts it: under the capability, or
 * over the whole block for one on an upper line, so it hides none of the others. It keeps inside the panel,
 * and is placed again after every draw, as the block under it may have changed its lines.
 */
function CapTip({ tag, tile, onEnter, onLeave, onRemove }: { tag: string; tile(): HTMLElement | null | undefined; onEnter(): void; onLeave(): void; onRemove(): void }) {
  const box = useRef<HTMLSpanElement>(null);
  useLayoutEffect(() => {
    const el = box.current;
    const at = tile();
    const caps = at?.parentElement?.getBoundingClientRect();
    const rows = at?.closest(".m2-list")?.getBoundingClientRect();
    const panel = at?.closest(".mp")?.getBoundingClientRect();
    if (!el || !at || !caps || !rows || !panel) return;
    const { right, bottom } = at.getBoundingClientRect();
    el.style.maxWidth = `${Math.floor(panel.width - 20)}px`;
    const up = bottom < caps.bottom - 1;
    const top = up ? Math.max(caps.top, rows.top) - 6 - el.offsetHeight : Math.min(bottom, rows.bottom) + 6;
    el.style.top = `${Math.round(top)}px`;
    el.style.left = `${Math.round(Math.max(panel.left + 10, Math.min(right, panel.right - 10) - el.offsetWidth))}px`;
  });
  return createPortal(
    // A press in it leaves the keys on the capability.
    <span ref={box} className="m2-tip" data-picker="" data-look={capLook(tag)} onMouseEnter={onEnter} onMouseLeave={onLeave} onMouseDown={(event) => event.preventDefault()}>
      <CapIcon name={capIcon(tag)} size={12} />
      <span className="m2-tip-name">{tag}</span>
      <button type="button" className="m2-tip-x" tabIndex={-1} aria-label={`Remove ${tag}`} title="Remove" onClick={onRemove}>
        <Mark name="close" size={10} />
      </button>
    </span>,
    document.body,
  );
}

/**
 * Ruddy's manager and workers, in the model picker's Team side (M2 · Aligned Pull-Down of the
 * agent-config mocks): the manager's row over a card for each worker (B3 of mockups/swarm-capabilities),
 * with its switch, the agent, its model chip and all its capabilities. Every chip opens a pull-down
 * beside it, never in place of the rows. What is changed here stays with the thread, as its model does,
 * unless it is for this message only; Save keeps it in a kind of work or as the usual team.
 */
export function TeamControl({ setup, draft, onDraft, manager, lead, message, head, narrow, sheet, onSheet, closeSignal, onFloatOpen, onApply, onDone }: Props) {
  /** Whether Save's menu is open, and where the team was last saved, to say so. */
  const [saveMenu, setSaveMenu] = useState(false);
  /** Start from's menu of kinds of work is open. */
  const [startMenu, setStartMenu] = useState(false);
  const [saved, setSaved] = useState<UsualFor | null>(null);
  /** The agent whose model pull-down is open. */
  const [menu, setMenu] = useState<string | null>(null);
  /** The agent whose capabilities are open, and the words in their search. */
  const [capFor, setCapFor] = useState<string | null>(null);
  const [query, setQuery] = useState("");
  /** A worker's model pull-down shows its older models. */
  const [older, setOlder] = useState(false);
  /** While Ruddy works: what becomes of each worker at work, by its thread, where the user picked; and an Apply under way. */
  const [chose, setChose] = useState<Record<string, WorkerChoice>>({});
  const [applying, setApplying] = useState(false);
  const [applyError, setApplyError] = useState<string | null>(null);
  const panel = useRef<HTMLElement>(null);
  /** The capability under the pointer or the keys, whose name and × are in a tip by it; a click pins the tip there. */
  const [tip, setTip] = useState<{ agent: string; tag: string; pinned: boolean } | null>(null);
  const tipTimer = useRef<number | undefined>(undefined);
  const search = useRef<HTMLInputElement>(null);
  /** The rows, the room each has for its chip and capabilities, and how wide each chip is whole: what does not fit on one line takes more. */
  const list = useRef<HTMLDivElement>(null);
  const [room, setRoom] = useState(Infinity);
  const [chips, setChips] = useState<Record<string, number>>({});
  /** Marks a pull-down's lists where more lies past an edge, to fade them there. */
  const edges = useEdges<HTMLDivElement>();
  const startChip = useRef<HTMLButtonElement>(null);
  const saveChip = useRef<HTMLButtonElement>(null);
  /** The kinds you kept (~/.ruddy/kinds.json), and the words being written in Start from's field. */
  const [kinds, setKinds] = useState<Kinds>(readKinds);
  /** The kind whose ⋯ is open in Start from, the one being renamed, and the one just deleted, for Undo. */
  const [kindMore, setKindMore] = useState<string | null>(null);
  const [renaming, setRenaming] = useState<{ from: string; to: string } | null>(null);
  const [gone, setGone] = useState<{ kind: OwnKind; at: number } | null>(null);
  /** Save's field for a new kind's name, while it is open; and the kind the team was last kept in. */
  const [newName, setNewName] = useState<string | null>(null);
  const [keptIn, setKeptIn] = useState<{ name: string; team: Team } | null>(null);
  const [kindWords, setKindWords] = useState("");
  /** The kind of work picked here, which Start from is named after. */
  const [kind, setKind] = useState<string | null>(() => kindAt(setup.key));
  /** The place Assemble is asking for, while the manager picks, and what went wrong last time. */
  const [asking, setAsking] = useState<string | null>(() => (askingAt(setup.key) ? setup.key : null));
  const [askError, setAskError] = useState<string | null>(null);
  const place = useRef(setup.key);
  place.current = setup.key;

  const usual = setup.usual;
  const base = startingTeam(setup);
  const team = draft ?? base;
  const agents = setup.agents ?? [];
  const asked = agents.filter((a) => memberOf(team, a.id).on);
  /** Not the usual team: Reset goes back to it, and Save can keep it. */
  const changed = !sameTeam(team, usual);
  const ids = agents.map((a) => a.id);
  /** The manager's pick, while the workers are still what it gave them: Assemble shows pressed. */
  const pick = lastPick(setup.key, team);
  /** While Ruddy works, a change can be put in force now: how many there are, and the workers each reaches. */
  const working = Boolean(setup.onApply && onApply);
  const changes = working && draft ? changeCount(draft, base, ids) : 0;
  const choicesOf = (worker: AtWork) =>
    changes ? workerChoices(worker, memberOf(base, worker.agent), memberOf(team, worker.agent), lead && { agent: lead.agent, mode: lead.mode ?? null }) : [];
  const reached = (setup.atWork ?? []).flatMap((worker) => {
    const choices = choicesOf(worker);
    return choices.length ? [{ worker, choices, to: chose[worker.thread] && choices.includes(chose[worker.thread]) ? chose[worker.thread] : choices[0] }] : [];
  });

  async function applyNow() {
    if (!onApply || applying) return;
    setApplying(true);
    setApplyError(null);
    try {
      // Not applied, where Ruddy's turn ended first: the picker stays, with the change for the next message.
      if (await onApply(reached.map(({ worker, to }) => ({ thread: worker.thread, to })))) {
        setChose({});
        onDone?.();
      }
    } catch (err) {
      setApplyError(String(err));
    }
    setApplying(false);
  }

  /** The kind the workers are now, if they are one: yours before Ruddy's. */
  const matched = kindMatching(team, ids, setup.offered, kinds);
  /**
   * The kind of work picked here, while its team is in force (changed here, or the thread's own):
   * with only the usual team left, the kind was left behind too. One with no team yet stays, for Assemble.
   */
  const kindHasTeam = (name: string) => Boolean(presetNamed(name)) || Boolean(keptTeam(name, kinds));
  const kindNow = kind && (draft !== null || setup.own !== null || !kindHasTeam(kind)) ? kind : null;
  /** That kind, or else the ready-made team the workers are: Start from is named after it. */
  const kindName = kindNow ?? matched;
  const kindPreset = presetNamed(kindName);
  /** Over your usual workers: a ready-made kind's own team is the same whatever was picked before it. */
  const kindBase: Team = { ...team, members: { ...team.members, ...usual.members } };
  const ownTeam = kindName ? kindTeam(kindName, kindBase, ids, setup.offered, kinds) : null;
  const busy = asking === setup.key;
  /** The workers are no longer the kind's own: a dot on Start from, and Save can keep them in it. */
  const kindEdited = Boolean(ownTeam) && !sameWorkers(team, ownTeam as Team, ids);
  /** A kind you wrote that was never given a team: Assemble is the way to one. */
  const needsAsk = Boolean(kindName) && !ownTeam && !busy && !pick;

  // "Saved" is said until the team is changed again.
  useEffect(() => {
    if (changed) setSaved(null);
    else setSaveMenu(false);
  }, [changed]);

  async function saveAs(where: UsualFor) {
    setSaveMenu(false);
    try {
      await setup.onUsual(team, where);
      setSaved(where);
    } catch {
      // The window says what went wrong; the team is as it was.
    }
  }

  /** What a ready-made team asks of each agent that can be asked, for its tooltip. */
  const presetTitle = (preset: Preset) =>
    agents
      .filter((a) => preset.members[a.id])
      .map((a) => `${a.name}: ${presetWords(preset.members[a.id], setup.offered[a.id])}`)
      .join("\n");

  // Another thread, or the project's home: the view is that place's own.
  useEffect(() => {
    setMenu(null);
    setCapFor(null);
    setSaveMenu(false);
    setStartMenu(false);
    setSaved(null);
    setQuery("");
    setKind(kindAt(setup.key));
    setKindWords("");
    setKindMore(null);
    setRenaming(null);
    setGone(null);
    setKeptIn(null);
    setAskError(null);
    // A pick still on its way to this place shows as it comes.
    const pending = askingAt(setup.key);
    setAsking(pending ? setup.key : null);
    if (!pending) return;
    let gone = false;
    const done = () => {
      if (!gone) setAsking(null);
    };
    pending.then(done, done);
    return () => {
      gone = true;
    };
  }, [setup.key]);

  const change = (id: string, next: Partial<TeamMember>) => onDraft(withMember(team, id, next));

  /** Only one pull-down at a time. */
  function closeAll() {
    setMenu(null);
    setCapFor(null);
    setSaveMenu(false);
    setStartMenu(false);
    setTip(null);
  }

  // The picker opened a pull-down of its own: these close.
  useEffect(() => {
    if (closeSignal) closeAll();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [closeSignal]);

  // One of these opened: the picker's own close.
  const floatOpen = Boolean(menu || capFor || startMenu || saveMenu);
  const floatOpenRef = useRef(onFloatOpen);
  floatOpenRef.current = onFloatOpen;
  useEffect(() => {
    if (floatOpen) floatOpenRef.current?.();
  }, [floatOpen, menu, capFor]);

  const chipOf = (id: string) => panel.current?.querySelector<HTMLElement>(`[data-model="${id}"]`);
  const addOf = (id: string) => panel.current?.querySelector<HTMLElement>(`[data-more="${id}"]`);

  function onKeyDown(event: KeyboardEvent<HTMLElement>) {
    const target = event.target as HTMLElement;
    // Esc lets go of a pinned tip first; the next one is the picker's.
    if (event.key === "Escape" && tipped?.pinned) {
      event.preventDefault();
      event.stopPropagation();
      setTip(null);
      return;
    }
    // The arrows move within a group of radio buttons (what becomes of a worker at work), and pick as they go.
    const group = target.closest<HTMLElement>('[role="radiogroup"]');
    const arrow = ["ArrowDown", "ArrowRight", "ArrowUp", "ArrowLeft"].indexOf(event.key);
    if (!group || arrow < 0 || !target.matches('[role="radio"]')) return;
    event.preventDefault();
    event.stopPropagation();
    const items = [...group.querySelectorAll<HTMLElement>('[role="radio"]')];
    const next = items[(items.indexOf(target) + (arrow < 2 ? 1 : -1) + items.length) % items.length];
    next?.focus();
    next?.click();
  }

  const tippedCap = () => list.current?.querySelector<HTMLElement>("[data-tipped]");

  /** A pinned tip stays while the pointer crosses the worker's other capabilities on its way to the ×. */
  function showTip(agent: string, tag: string, hover: boolean) {
    window.clearTimeout(tipTimer.current);
    if (tipped?.pinned && tipped.agent === agent && (hover || tipped.tag === tag)) return;
    setTip({ agent, tag, pinned: false });
  }

  function hideTip() {
    window.clearTimeout(tipTimer.current);
    tipTimer.current = window.setTimeout(() => setTip((was) => (was?.pinned ? was : null)), 160);
  }

  /** A click pins the tip, and another lets go. The keys go on the capability too, which WebKit leaves out. */
  function pinTip(agent: string, tag: string, tile: HTMLElement) {
    tile.focus({ preventScroll: true });
    window.clearTimeout(tipTimer.current);
    setTip({ agent, tag, pinned: !(tipped?.pinned && tipped.agent === agent && tipped.tag === tag) });
  }

  /** Takes a capability off. The keys, if they were on it, go to the next one, else the one before, else the +. */
  function takeOff(agent: string, tag: string, tile: HTMLElement | null | undefined) {
    setTip(null);
    const next = tile?.nextElementSibling;
    const to = next?.matches(".m2-cap") ? next : (tile?.previousElementSibling ?? next);
    if (tile && tile === document.activeElement) (to as HTMLElement | null)?.focus();
    change(agent, { tags: memberOf(team, agent).tags.filter((t) => t !== tag) });
  }

  // A press anywhere but on it or its capability lets go of a pinned tip.
  useEffect(() => {
    if (!tip?.pinned) return;
    const onDown = (event: MouseEvent) => {
      const target = event.target as Element | null;
      if (!target?.closest?.(".m2-tip, [data-tipped]")) setTip(null);
    };
    document.addEventListener("mousedown", onDown);
    return () => document.removeEventListener("mousedown", onDown);
  }, [tip]);

  useEffect(() => () => window.clearTimeout(tipTimer.current), []);

  // The room changes with the composer, and where the names beside the marks go.
  const rowIds = ids.join();
  useLayoutEffect(() => {
    const el = list.current;
    const who = el?.querySelector(".m2-who");
    if (!el || !who) return;
    // The scrollbar's strip, always kept, is most of the padding there; where there is none, the padding is whole.
    el.style.paddingRight = `${Math.max(0, LIST_PAD - (el.offsetWidth - el.clientWidth))}px`;
    const measure = () => {
      const row = el.querySelector<HTMLElement>(".m2-row");
      const now = row && rowRoom(row);
      if (now !== null) setRoom(Math.floor(now));
    };
    measure();
    const watch = new ResizeObserver(measure);
    watch.observe(el);
    watch.observe(who);
    return () => watch.disconnect();
  }, [rowIds]);

  // After every draw: another model, or a mark beside it, makes a chip another width. Rounding alone, a pixel
  // either way as the chip is cut or not, is no change, or a row could go back and forth between the two.
  useLayoutEffect(() => {
    const now = Object.fromEntries([...(list.current?.querySelectorAll<HTMLElement>("[data-model]") ?? [])].map((chip) => [chip.dataset.model, wholeChip(chip)]));
    if (Object.keys(now).some((id) => Math.abs(now[id] - (chips[id] ?? 0)) > 1)) setChips({ ...chips, ...now });
  });

  // A pick in a worker's capabilities can give its row a line more, or less. Its + then keeps its place, where the
  // list can scroll for it: the pull-down by it would jump from under the pointer, or close, as its chip had moved.
  const addAt = useRef<{ agent: string; top: number } | null>(null);
  const [, placeAgain] = useState(0);
  useLayoutEffect(() => {
    const add = capFor ? addOf(capFor) : null;
    if (!capFor || !add || !list.current) {
      addAt.current = null;
      return;
    }
    const moved = addAt.current?.agent === capFor ? add.getBoundingClientRect().top - addAt.current.top : 0;
    if (Math.abs(moved) >= 1) {
      list.current.scrollTop += moved;
      placeAgain((n) => n + 1);
    }
    addAt.current = { agent: capFor, top: add.getBoundingClientRect().top };
  });

  // The capability a tip is by has moved.
  useEffect(() => setTip(null), [room]);

  const tipped = tip && memberOf(team, tip.agent).on && memberOf(team, tip.agent).tags.includes(tip.tag) ? tip : null;
  const tipBox = tipped && (
    <CapTip
      tag={tipped.tag}
      tile={tippedCap}
      onEnter={() => window.clearTimeout(tipTimer.current)}
      onLeave={hideTip}
      onRemove={() => {
        takeOff(tipped.agent, tipped.tag, tippedCap());
        // The next one has the keys, but the pointer is not on it.
        setTip(null);
      }}
    />
  );

  /**
   * A worker's chip: the model and level it runs on, the level in grey, named also while they are its agent's
   * own (then the chip is quiet). Default only until the agent has said what that is.
   */
  function chipWords(member: TeamMember, id: string) {
    const now = resolvePick(member, setup.offered[id]);
    if (now?.name) return { name: now.name, level: now.effortName, follows: now.follows };
    const name = member.model ? (setup.offered[id]?.models.find((m) => m.value === member.model)?.name ?? member.model) : "Default";
    return { name, level: member.effort ? levelName(member.effort) : null, follows: !member.model && !member.effort };
  }

  /** One agent: whether it is asked, on which model, and for what. */
  const rows = agents.map((a) => {
    const member = memberOf(team, a.id);
    const { name, level, follows } = chipWords(member, a.id);
    const fast = isFast(member) && canBeFast(member, setup.offered[a.id]);
    const lines = capLines(member.tags.length + 1, room, chips[a.id] ?? 0);
    const wide = Math.max(...lines);
    /** The column the first tile of each line starts in, by the tile's place: the lines end at the right. */
    const starts: Record<number, number> = {};
    lines.reduce((at, count) => {
      starts[at] = wide - count + 1;
      return at + count;
    }, 0);
    const open = menu === a.id || capFor === a.id;
    return (
      <div className="m2-worker" key={a.id} data-on={member.on} data-open={open || undefined}>
        <div className="m2-row" data-picked={pick ? changedBy(pick, a.id) : undefined}>
          <button
            type="button"
            role="switch"
            className="m2-sw"
            aria-checked={member.on}
            aria-label={`Ask ${a.name}`}
            title={member.on ? `${a.name} is asked` : `Ask ${a.name}`}
            onClick={() => {
              closeAll();
              change(a.id, { on: !member.on });
            }}
          />
          <span className="m2-who" title={pick?.why[a.id] || a.name}>
            <span className="m2-tile">
              <AgentLogo agent={a.id} size={15} />
            </span>
            <span className="m2-name">{a.name}</span>
          </span>
          {member.on ? (
            <>
              <button
                type="button"
                className={follows ? "m2-chip rd follow" : "m2-chip rd own"}
                data-model={a.id}
                data-picked={Boolean(member.model || member.effort)}
                aria-haspopup="dialog"
                aria-expanded={menu === a.id}
                aria-label={`Model and reasoning for ${a.name}: ${follows ? "Default, " : ""}${name}${level ? ` ${level}` : ""}${fast ? ", fast" : ""}${member.full ? ", full control" : ""}`}
                title={pickTitle(a.name, member, setup.offered[a.id]) ?? "Model and reasoning"}
                onClick={() => {
                  const was = menu === a.id;
                  closeAll();
                  setOlder(false);
                  if (!was) setMenu(a.id);
                }}
              >
                {member.full && <FullMark />}
                <span className="m2-chip-text">
                  {name}
                  {level && <span className="m2-eff"> · {level}</span>}
                </span>
                {fast && <Glyph name="bolt" size={12} filled />}
                <Icon name="down" small />
              </button>
              <div className="m2-caps" style={{ gridTemplateColumns: `repeat(${wide}, ${TILE}px)` }}>
                {member.tags.map((tag, i) => (
                  <button
                    type="button"
                    className="m2-cap"
                    key={tag}
                    style={{ gridColumnStart: starts[i] }}
                    aria-label={`${tag}. Delete takes it off.`}
                    data-look={capLook(tag)}
                    data-new={!memberOf(usual, a.id).tags.includes(tag) || undefined}
                    data-tipped={tipped?.agent === a.id && tipped.tag === tag ? (tipped.pinned ? "pinned" : true) : undefined}
                    onMouseEnter={() => showTip(a.id, tag, true)}
                    onMouseLeave={hideTip}
                    onFocus={() => showTip(a.id, tag, false)}
                    onBlur={hideTip}
                    onClick={(event) => pinTip(a.id, tag, event.currentTarget)}
                    onKeyDown={(event) => {
                      if (event.key !== "Delete" && event.key !== "Backspace") return;
                      event.preventDefault();
                      // One press, one capability: a key held down would take them all.
                      if (!event.repeat) takeOff(a.id, tag, event.currentTarget);
                    }}
                  >
                    <CapIcon name={capIcon(tag)} size={14} />
                  </button>
                ))}
                <button
                  type="button"
                  className="m2-cap-add"
                  data-more={a.id}
                  aria-haspopup="dialog"
                  aria-expanded={capFor === a.id}
                  aria-label={`Capabilities of ${a.name}`}
                  title="Capabilities"
                  onClick={() => {
                    const was = capFor === a.id;
                    closeAll();
                    setQuery("");
                    if (!was) setCapFor(a.id);
                  }}
                >
                  <Mark name="plus" size={12} />
                </button>
              </div>
            </>
          ) : (
            <span className="m2-off">Off</span>
          )}
        </div>
        {reached
          .filter(({ worker }) => worker.agent === a.id)
          .map(({ worker, choices, to }) => (
            <div className="m2-at-work" key={worker.thread}>
              <span className="m2-at-work-words">
                <b>{worker.name}</b> is at work on{" "}
                {worker.model ? (modelName(worker.model, setup.offered[worker.agent] ?? null) ?? worker.model) : "its own model"}
              </span>
              <span className="m2-scope" role="radiogroup" aria-label={`What becomes of ${worker.name}`}>
                {choices.map((choice) => (
                  <button
                    key={choice}
                    type="button"
                    role="radio"
                    aria-checked={to === choice}
                    tabIndex={to === choice ? undefined : -1}
                    onClick={() => setChose((was) => ({ ...was, [worker.thread]: choice }))}
                  >
                    {choiceWords(choice, worker, givenModel(member, setup.offered[a.id]))}
                  </button>
                ))}
              </span>
            </div>
          ))}
      </div>
    );
  });

  /** A worker's pull-down: Default and its models beside the reasoning levels; Fast, Full control and its brief under them. */
  const menuAgent = menu ? agents.find((a) => a.id === menu) : undefined;
  const modelMenu = (() => {
    if (!menuAgent) return null;
    const member = memberOf(team, menuAgent.id);
    if (!member.on) return null;
    const offered = setup.offered[menuAgent.id];
    const models = modelsFor(offered);
    const levels = levelsFor(member, offered);
    const fold = foldModels(models);
    // The model in use stays in sight when its line is folded, and so does its check mark.
    const olderShown = older ? fold.older : fold.older.filter((model) => model.value === member.model);
    const hiddenOlder = fold.older.length - olderShown.length;
    // What Default comes to, beside it: the agent's own model and level, and on the picked model its own level.
    const usual = cliDefault(offered);
    const usualLevel = defaultEffortWords(menuAgent, member, offered);
    const now = resolvePick(member, offered);
    const ownLevel = Boolean(now?.ownEffort);
    // Without Full control, the agent works at the manager's level (team.rs mode_of): its tooltip names that mode.
    const autoOk = offered?.models.find((m) => m.value === (member.model ?? null))?.autoMode ?? true;
    const off = lead ? workerMode(lead.agent, lead.mode ?? null, menuAgent.id, false, autoOk) : null;
    const offName = off ? (offered?.modes.find((m) => m.value === off)?.name ?? null) : null;
    const set = (next: Partial<TeamMember>) => change(menuAgent.id, next);
    const check = <Icon name="check" small />;
    return (
      <PickerFloat
        id={`model:${menuAgent.id}`}
        anchor={() => chipOf(menuAgent.id)}
        className="m2-mm"
        role="dialog"
        label={`Model and reasoning for ${menuAgent.name}`}
        onClose={(refocus) => {
          setMenu(null);
          if (refocus) chipOf(menuAgent.id)?.focus();
        }}
      >
        <div className="m2-mm-cols">
          <div className="m2-mm-box">
            <div className="m2-mm-head">
              <AgentLogo agent={menuAgent.id} size={13} />
              <span>{menuAgent.name}</span>
            </div>
            <div className="m2-mm-col" role="radiogroup" aria-label="Model" ref={edges}>
              <button
                type="button"
                role="radio"
                className="m2-mm-item"
                aria-checked={!member.model}
                tabIndex={!member.model ? undefined : -1}
                title={`Its own setting in ${menuAgent.name}${offered?.defaultSource ? `\n${offered.defaultSource}` : ""}`}
                onClick={() => set(withModel(member, null, offered))}
              >
                <span className="m2-mm-stack">
                  <span className="m2-mm-name">Default</span>
                  {usual?.words && <span className="m2-mm-res">{usual.words}</span>}
                </span>
                {!member.model && check}
              </button>
              {[...fold.newer, ...olderShown].map((model) => {
                const on = member.model === model.value;
                return (
                  <button
                    key={model.value}
                    type="button"
                    role="radio"
                    className="m2-mm-item"
                    aria-checked={on}
                    tabIndex={on ? undefined : -1}
                    title={model.description || undefined}
                    onClick={() => set(withModel(member, model, offered))}
                  >
                    <span className="m2-mm-name">{model.name}</span>
                    {on && check}
                  </button>
                );
              })}
              {(older || hiddenOlder > 0) && (
                <button type="button" className="m2-mm-fold" aria-expanded={older} onClick={() => setOlder(!older)}>
                  <Icon name={older ? "up" : "down"} small />
                  {older ? "Hide older models" : `${hiddenOlder} older model${hiddenOlder === 1 ? "" : "s"}`}
                </button>
              )}
            </div>
          </div>
          <div className="m2-mm-box side">
            <div className="m2-mm-head">
              <Icon name="thought" small />
              <span>Reasoning</span>
            </div>
            <div className="m2-mm-col" role="radiogroup" aria-label="Reasoning" ref={edges}>
              {levels.length > 0 && (
                <button
                  type="button"
                  role="radio"
                  className="m2-mm-item"
                  aria-checked={!ownLevel}
                  tabIndex={ownLevel ? -1 : undefined}
                  title={usualLevel?.title}
                  onClick={() => set(withLevel(null))}
                >
                  <span className="m2-mm-stack">
                    <span className="m2-mm-name">Default</span>
                    {usualLevel && <span className="m2-mm-res">{usualLevel.words}</span>}
                  </span>
                  {!ownLevel && check}
                </button>
              )}
              {levels.map((level) => {
                const on = ownLevel && member.effort === level;
                return (
                  <button
                    key={level}
                    type="button"
                    role="radio"
                    className="m2-mm-item"
                    aria-checked={on}
                    tabIndex={on ? undefined : -1}
                    onClick={() => set(withLevel(level))}
                  >
                    <span className="m2-mm-name">{levelName(level)}</span>
                    {on && check}
                  </button>
                );
              })}
              {levels.length === 0 && <p className="m2-mm-none">None</p>}
            </div>
          </div>
        </div>
        <div className="m2-mm-end">
          {/* Always in its place, quiet while there is nothing to go back from, so the menu keeps its height. */}
          {now && usual?.words && (
            <button
              type="button"
              className="m2-reset"
              title={usual.words}
              aria-disabled={now.follows}
              onClick={() => !now.follows && set(withDefault(member, offered))}
            >
              <Icon name="reset" small />
              Use CLI default
            </button>
          )}
          <div className="m2-mm-foot">
            {canBeFast(member, offered) && (
              <button type="button" role="switch" className="m2-toggle" aria-checked={isFast(member)} onClick={() => set({ speed: isFast(member) ? null : "fast" })}>
                <span className="m2-sw" aria-hidden="true" />
                <Glyph name="bolt" size={12} filled />
                Fast
              </button>
            )}
            <button
              type="button"
              role="switch"
              className="m2-toggle danger"
              aria-checked={Boolean(member.full)}
              title={offName ? `${fullTitle(menuAgent.id)}\nOff: ${offName}` : fullTitle(menuAgent.id)}
              onClick={() => set({ full: !member.full })}
            >
              <span className="m2-sw" aria-hidden="true" />
              {FULL_LABEL}
            </button>
            <span className="m2-fill" />
            <button
              type="button"
              className="m2-ibtn sq"
              aria-label={`Brief for ${menuAgent.name}`}
              title="Brief"
              onClick={() => {
                setMenu(null);
                onSheet(`${menuAgent.id}-brief`);
              }}
            >
              <Icon name="pencil" small />
            </button>
          </div>
        </div>
      </PickerFloat>
    );
  })();

  /** A worker's capabilities, over the page by its "+": the search, then every capability in its groups. */
  const capAgent = capFor ? agents.find((a) => a.id === capFor) : undefined;
  const capMenu = (() => {
    if (!capAgent) return null;
    const member = memberOf(team, capAgent.id);
    if (!member.on) return null;
    // The words in the field narrow the list, and are a tag of your own once ↩ adds them.
    const { word, addable } = capSearch(member.tags, query);
    const flip = (cap: string) =>
      change(capAgent.id, { tags: member.tags.includes(cap) ? member.tags.filter((t) => t !== cap) : [...member.tags, cap] });
    const addWord = () => {
      // A listed one that was typed out is pressed like any other.
      if (word && !member.tags.includes(word)) change(capAgent.id, { tags: [...member.tags, word] });
      setQuery("");
      search.current?.focus();
    };
    return (
      <PickerFloat
        id={`caps:${capAgent.id}`}
        anchor={() => addOf(capAgent.id)}
        align="right"
        className="m2-capmenu"
        role="dialog"
        label={`Capabilities of ${capAgent.name}`}
        onClose={(refocus) => {
          if (refocus && query) {
            setQuery("");
            return;
          }
          setCapFor(null);
          if (refocus) addOf(capAgent.id)?.focus();
        }}
      >
        <div className="m2-cap-head">
          <AgentLogo agent={capAgent.id} size={14} />
          <label className="m2-cap-search">
            <Icon name="search" small />
            <input
              ref={search}
              type="text"
              value={query}
              data-autofocus=""
              placeholder="Search, or write your own"
              aria-label="Search, or write your own"
              autoComplete="off"
              spellCheck={false}
              onChange={(event) => setQuery(event.target.value)}
              onKeyDown={(event) => {
                if (event.key !== "Enter" || event.nativeEvent.isComposing || !word) return;
                event.preventDefault();
                addWord();
              }}
            />
            {addable && (
              <kbd className="m2-key" aria-hidden="true">
                ↩
              </kbd>
            )}
          </label>
          <span className="m2-count" title={`${member.tags.length} picked`}>
            {member.tags.length}
          </span>
        </div>
        <div className="m2-cap-body">
          <CapGroups tags={member.tags} query={query} onFlip={flip} onAdd={addWord} />
        </div>
      </PickerFloat>
    );
  })();

  /** Every text, whose it is and how it is set: the large editor lists them all. */
  interface Text extends SheetText {
    part: string;
  }
  const parts = [{ id: RUDDY, name: "Ruddy" }, ...asked.map((a) => ({ id: a.id, name: a.name }))];
  const texts: Text[] = parts.flatMap((p): Text[] => {
    if (p.id === RUDDY) {
      const usualText = setup.words.instructions;
      return [
        {
          key: "ruddy-instructions",
          part: RUDDY,
          group: "Ruddy",
          icon: <Logo cell={1} />,
          label: "Instructions",
          text: team.instructions ?? usualText,
          own: isOwn(team.instructions, usualText),
          set: (value) => onDraft({ ...team, instructions: value === usualText ? null : value }),
        },
      ];
    }
    const member = memberOf(team, p.id);
    const tags = member.tags.join(" · ");
    const brief = setup.words.briefs[p.id] ?? "";
    const icon = <AgentLogo agent={p.id} size={15} />;
    return [
      {
        key: `${p.id}-brief`,
        part: p.id,
        group: p.name,
        icon,
        label: "Start of every brief",
        text: briefOf(member, p.id, setup.words),
        own: isOwn(member.brief, brief),
        set: (value) => change(p.id, { brief: value === brief ? null : value }),
      },
      {
        key: `${p.id}-reads`,
        part: p.id,
        group: p.name,
        icon,
        label: "Ruddy reads",
        text: member.reads ?? tags,
        own: isOwn(member.reads, tags),
        set: (value) => change(p.id, { reads: value === tags ? null : value }),
      },
    ];
  });
  const editor = useEditor();
  const textFiles = useTextFiles(setup.key, texts);
  const fileName = (t: Text) => (t.part === RUDDY ? "Ruddy instructions" : `${t.group} - ${t.label.toLowerCase()}`);
  const openFile = (key: string) => {
    const t = texts.find((x) => x.key === key);
    if (t) void textFiles.open(t.key, fileName(t), t.text);
  };

  const sheetView = sheet && texts.some((t) => t.key === sheet) && (
    <TeamTexts texts={texts} at={sheet} onPick={onSheet} onClose={() => onSheet(null)} editor={editor} linked={textFiles.linked} onOpenFile={openFile} />
  );

  /** Keeps the team in a kind: yours over a ready-made one, a kind you wrote, or a new one by its name. */
  function keepIn(name: string) {
    setSaveMenu(false);
    setNewName(null);
    setKinds(keepTeamIn(name, team));
    pickKindHere(name);
    setKeptIn({ name, team });
  }

  // "Kept in" is said for a moment, then Save is back.
  useEffect(() => {
    if (!keptIn) return;
    const timer = setTimeout(() => setKeptIn(null), 2600);
    return () => clearTimeout(timer);
  }, [keptIn]);

  useEffect(() => {
    if (!saveMenu) setNewName(null);
  }, [saveMenu]);

  /** The kind Save can keep the team in: the one picked, where the team is no longer its own, or it has none. */
  const keepName = kindName && (kindEdited || !ownTeam) ? kindName : null;
  const keepPreset = presetNamed(keepName);
  const newKind = newName === null ? "" : kindOf(newName);
  const newTaken = Boolean(newKind) && nameTaken(newKind, kinds);
  const keptLine = keptIn && (
    <span className="m2-saved" role="status" title={`Kept in ${keptIn.name}`}>
      <Mark name="check" size={12} />
      <span className="m2-saved-word">Kept</span>
    </span>
  );

  /** Where the team was saved, until it is changed again. */
  const savedWords = saved === "project" && setup.project ? `Usual for ${setup.project.name}` : "Usual for every project";
  const savedLine = !changed && saved && (
    <span className="m2-saved" role="status" title={savedWords}>
      <Mark name="check" size={12} />
      <span className="m2-saved-word">Saved</span>
    </span>
  );

  /** Save, once the team is not the usual one or not its kind's own. It keeps the team in a kind of work, or as the usual team. */
  const saveButton =
    keptLine ||
    ((changed || kindEdited) && (
      <button
        ref={saveChip}
        type="button"
        className="m2-ibtn primary m2-save"
        aria-haspopup="menu"
        aria-expanded={saveMenu}
        title="Keep this swarm"
        onClick={() => {
          const was = saveMenu;
          closeAll();
          setSaveMenu(!was);
        }}
      >
        Save
        <Icon name="down" small />
      </button>
    ));

  const saveMenuBox = saveMenu && !keptLine && (changed || kindEdited) && (
    <PickerFloat
      id="save"
      anchor={() => saveChip.current}
      align="right"
      className="m2-list tp-save-menu"
      label="Save"
      onClose={(refocus) => {
        setSaveMenu(false);
        if (refocus) saveChip.current?.focus();
      }}
    >
      <div className="m2-list-label">Kind of work</div>
      {keepName && (
        <button
          type="button"
          role="menuitem"
          data-item=""
          data-autofocus=""
          data-preset={keepPreset?.id}
          data-kind={keepPreset ? undefined : "yours"}
          title={`Picking ${keepName} puts in this swarm from now on`}
          onClick={() => keepIn(keepName)}
        >
          <Drawing d={keepPreset ? keepPreset.icon : YOURS} size={15} className="tp-preset-icon" />
          <span className="tp-save-what">Keep in {keepName}</span>
          <span className="tp-save-sub">{keepPreset && !kinds.mine[keepPreset.id] ? "yours from now" : "update it"}</span>
        </button>
      )}
      {newName === null ? (
        <button type="button" role="menuitem" data-item="" onClick={() => setNewName(nextName(kindName ?? "My swarm", kinds))}>
          <Mark name="plus" size={15} />
          <span>New kind…</span>
        </button>
      ) : (
        <label className="tp-kind-field tp-new-kind" data-taken={newTaken || undefined} title={newTaken ? "A kind has this name already" : undefined}>
          <Drawing d={YOURS} size={15} className="tp-preset-icon" />
          <input
            type="text"
            value={newName}
            aria-label="Name of the new kind"
            aria-invalid={newTaken}
            autoComplete="off"
            spellCheck={false}
            autoFocus
            onFocus={(event) => event.currentTarget.select()}
            onChange={(event) => setNewName(event.target.value)}
            onKeyDown={(event) => {
              if (event.key !== "Enter" || event.nativeEvent.isComposing) return;
              event.preventDefault();
              if (newKind && !newTaken) keepIn(newKind);
            }}
          />
          {newKind && !newTaken && (
            <kbd className="m2-key" aria-hidden="true">
              ↩
            </kbd>
          )}
        </label>
      )}
      <div className="m2-sep" role="separator" />
      <div className="m2-list-label">Usual swarm</div>
      {setup.project && (
        <button type="button" role="menuitem" data-item="" onClick={() => void saveAs("project")}>
          <Drawing d={FOLDER} size={15} />
          <span>This project</span>
          <span className="tp-save-sub">{setup.project.name}</span>
        </button>
      )}
      <button type="button" role="menuitem" data-item="" onClick={() => void saveAs("every")}>
        <Drawing d={EVERY} size={15} />
        <span>Every project</span>
      </button>
    </PickerFloat>
  );

  /** Remembers the kind picked here, or forgets it. */
  function pickKindHere(name: string | null) {
    setKind(name);
    setKindAt(setup.key, name);
    setAskError(null);
  }

  /** A kind of work picked in Start from: its own team goes in, where it has one. */
  function pickKind(name: string) {
    setStartMenu(false);
    setKindWords("");
    pickKindHere(name);
    const now = presetNamed(name) ? kinds : keepKind(name, null);
    setKinds(now);
    const own = kindTeam(name, kindBase, ids, setup.offered, now);
    if (own) onDraft(own);
    // A kind with no team yet waits for Assemble.
    requestAnimationFrame(() => (own ? startChip.current : head?.querySelector<HTMLElement>(".m2-assemble"))?.focus());
  }

  /** Has the manager pick the workers again, for the kind and the words in the box. */
  async function assemble() {
    const key = setup.key;
    const projectId = setup.project?.id;
    if (busy || !projectId) return;
    closeAll();
    setAskError(null);
    setAsking(key);
    const before = team;
    const forKind = kindName;
    try {
      const answer = await track(
        key,
        api.teamAssemble({
          leadAgent: lead?.agent ?? null,
          leadModel: lead?.model ?? null,
          projectId,
          threadId: key.startsWith("new:") ? null : key,
          kind: forKind,
          message: message.trim(),
          system: (forKind ? keptTeam(forKind, readKinds())?.assembleSystem : null) ?? before.assembleSystem ?? null,
          workers: offersOf(before, agents, setup.offered),
        }),
      );
      // Another thread or home by now: the pick was for the place that is gone.
      if (place.current !== key) return;
      const next = withPicks(before, answer.workers);
      keepPick(key, { kind: forKind, team: next, before, why: Object.fromEntries(answer.workers.map((w) => [w.agent, w.why])) });
      // A kind you wrote that has no team yet keeps the manager's pick as its own. One that has a
      // team keeps it until you keep another (Save).
      if (forKind && !presetNamed(forKind) && !keptTeam(forKind, readKinds())) setKinds(keepKind(forKind, next));
      onDraft(next);
    } catch (err) {
      if (place.current === key) setAskError(typeof err === "string" ? err : err instanceof Error ? err.message : "The manager could not pick.");
    } finally {
      if (place.current === key) setAsking(null);
    }
  }

  /** The words in Start from's field narrow its list, and are a kind of your own once ↩ adds them. */
  const typed = kindOf(kindWords);
  const fits = (name: string) => !typed || name.toLowerCase().includes(typed.toLowerCase());
  const exact = typed ? ([...PRESETS.map((p) => p.name), ...kinds.own.map((k) => k.name)].find((name) => sameName(name, typed)) ?? null) : null;
  const shownPresets = PRESETS.filter((preset) => fits(preset.name));
  const shownKinds = kinds.own.filter((k) => fits(k.name));

  /** Kinds of work: a chip in the picker's head, and a pull-down of the ready-made ones and yours. */
  const startFrom = agents.length > 0 && (
    <button
      ref={startChip}
      type="button"
      className="m2-ibtn outlined m2-start"
      data-preset={kindPreset?.id}
      data-kind={kindName && !kindPreset ? "yours" : undefined}
      aria-haspopup="menu"
      aria-expanded={startMenu}
      aria-label={kindName ? `Kind of work: ${kindName}${kindEdited ? ", changed" : ""}` : "Start from"}
      title={kindEdited ? `Changed from ${kindName}: Save can keep it` : kindName ? `Kind of work: ${kindName}` : "Kind of work"}
      onClick={() => {
        const was = startMenu;
        closeAll();
        setKindWords("");
        setKindMore(null);
        setRenaming(null);
        setGone(null);
        setStartMenu(!was);
      }}
    >
      <Drawing d={kindPreset ? kindPreset.icon : YOURS} size={14} className="tp-preset-icon" />
      <span className="m2-start-name">{kindName ?? "Start from"}</span>
      {kindEdited && <span className="m2-dot" aria-hidden="true" />}
      <Icon name="down" small />
    </button>
  );

  const startMenuBox = startMenu && (
    <PickerFloat
      id="start"
      anchor={() => startChip.current}
      align="right"
      className="m2-list tp-start-menu"
      label="Kind of work"
      onClose={(refocus) => {
        setStartMenu(false);
        if (refocus) startChip.current?.focus();
      }}
    >
      <label className="tp-kind-field">
        <Mark name="plus" size={13} />
        <input
          type="text"
          value={kindWords}
          placeholder="Your own kind of work"
          aria-label="Your own kind of work"
          autoComplete="off"
          spellCheck={false}
          data-autofocus=""
          onChange={(event) => setKindWords(event.target.value)}
          onKeyDown={(event) => {
            if (event.key !== "Enter" || event.nativeEvent.isComposing || !typed) return;
            event.preventDefault();
            pickKind(exact ?? typed);
          }}
        />
        {typed && !exact && (
          <kbd className="m2-key" aria-hidden="true">
            ↩
          </kbd>
        )}
      </label>
      {shownPresets.map((preset) => kindRow(preset.name, preset))}
      {shownPresets.length > 0 && shownKinds.length > 0 && <div className="m2-sep" role="separator" />}
      {shownKinds.map((own) => kindRow(own.name, null))}
      {gone && (
        <div className="tp-kind-gone" role="status">
          <span>{gone.kind.name} is deleted</span>
          <button type="button" onClick={undoDelete}>
            <Icon name="reset" small />
            Undo
          </button>
        </div>
      )}
    </PickerFloat>
  );

  /** Your own team for a ready-made kind goes: picking it puts in Ruddy's again, as it does now if it is picked. */
  function backToRuddys(preset: Preset) {
    const next = forgetMine(preset);
    setKinds(next);
    setKindMore(null);
    if (kindPreset?.id !== preset.id) return;
    const own = kindTeam(preset.name, kindBase, ids, setup.offered, next);
    if (own) onDraft(own);
  }

  function startRename(name: string) {
    setKindMore(null);
    setRenaming({ from: name, to: name });
  }

  /** The new name, where no other kind has it; else the field stays, and says so. */
  function commitRename() {
    if (!renaming) return;
    const next = renameKind(renaming.from, renaming.to);
    if (!next) return;
    setKinds(next);
    if (kind && sameName(kind, renaming.from)) pickKindHere(kindOf(renaming.to));
    setRenaming(null);
  }

  /** A copy of a kind, under the next free name, named at once. */
  function copyOf(name: string) {
    const own = kindTeam(name, kindBase, ids, setup.offered, kinds);
    if (!own) return;
    const made = copyKind(name, own);
    setKinds(made.kinds);
    setKindMore(null);
    setRenaming({ from: made.name, to: made.name });
  }

  function deleteKind(own: OwnKind) {
    const at = kinds.own.findIndex((k) => sameName(k.name, own.name));
    setKinds(forgetKind(own.name));
    setGone({ kind: own, at });
    setKindMore(null);
    if (kind && sameName(kind, own.name)) pickKindHere(null);
  }

  function undoDelete() {
    if (!gone) return;
    setKinds(restoreKind(gone.kind, gone.at));
    setGone(null);
  }

  /** One kind in Start from: Ruddy's or yours, with its ⋯ for what can be done with it. */
  function kindRow(name: string, preset: Preset | null) {
    const own = preset ? null : (kinds.own.find((k) => sameName(k.name, name)) ?? null);
    const kept = keptTeam(name, kinds);
    const yours = Boolean(preset && kept);
    const on = preset ? kindPreset?.id === preset.id : Boolean(kindName) && !kindPreset && sameName(name, kindName as string);
    const open = kindMore !== null && sameName(kindMore, name);
    const naming = renaming && sameName(renaming.from, name) ? renaming : null;
    const taken = Boolean(naming) && nameTaken(kindOf(naming?.to ?? ""), kinds, name);
    const title = kept ? `${yours ? "Yours\n" : ""}${teamTitle(kept)}` : preset ? presetTitle(preset) : "No swarm yet";
    return (
      <div key={preset ? preset.id : `own:${name}`} className="tp-kind-row" data-open={open || undefined}>
        {naming ? (
          <label className="tp-kind-field tp-rename" data-taken={taken || undefined} title={taken ? "A kind has this name already" : undefined}>
            <Drawing d={YOURS} size={15} className="tp-preset-icon" />
            <input
              type="text"
              value={naming.to}
              aria-label={`New name for ${name}`}
              aria-invalid={taken}
              autoComplete="off"
              spellCheck={false}
              autoFocus
              onFocus={(event) => event.currentTarget.select()}
              onChange={(event) => setRenaming({ from: naming.from, to: event.target.value })}
              onBlur={commitRename}
              onKeyDown={(event) => {
                if (event.nativeEvent.isComposing) return;
                if (event.key === "Enter") {
                  event.preventDefault();
                  commitRename();
                } else if (event.key === "Escape") {
                  // Esc leaves the name as it was; the menu stays open.
                  event.preventDefault();
                  event.stopPropagation();
                  setRenaming(null);
                }
              }}
            />
          </label>
        ) : (
          <button
            type="button"
            role="menuitemradio"
            data-item=""
            aria-checked={on}
            data-preset={preset?.id}
            data-kind={preset ? undefined : "yours"}
            data-empty={!preset && !kept ? true : undefined}
            title={title}
            onClick={() => pickKind(name)}
          >
            <Drawing d={preset ? preset.icon : YOURS} size={15} className="tp-preset-icon" />
            <span>{name}</span>
            {yours && <em className="tp-mine">yours</em>}
            {on && <Mark name="check" size={13} />}
          </button>
        )}
        {!naming && (
          <button
            type="button"
            className="tp-kind-more"
            aria-label={`More for ${name}`}
            aria-expanded={open}
            title="More"
            onClick={() => setKindMore(open ? null : name)}
          >
            <Drawing d={MORE} size={15} />
          </button>
        )}
        {open && (
          <div className="tp-kind-acts" role="group" aria-label={`What to do with ${name}`}>
            {preset && yours && (
              <button type="button" role="menuitem" title={`Ruddy’s ${preset.name}:\n${presetTitle(preset)}`} onClick={() => backToRuddys(preset)}>
                <Icon name="reset" small />
                Back to Ruddy’s
              </button>
            )}
            {own && (
              <button type="button" role="menuitem" onClick={() => startRename(name)}>
                <Drawing d={RENAME} size={13} />
                Rename
              </button>
            )}
            {(preset || kept) && (
              <button type="button" role="menuitem" title={`As ${nextName(name, kinds)}`} onClick={() => copyOf(name)}>
                <Drawing d={COPY} size={13} />
                Make a copy
              </button>
            )}
            {own && (
              <button type="button" role="menuitem" data-bad onClick={() => deleteKind(own)}>
                <Drawing d={BIN} size={13} />
                Delete
              </button>
            )}
          </div>
        )}
      </div>
    );
  }

  /** What a kind was given, for its tooltip. */
  function teamTitle(kept: Team): string {
    return agents
      .filter((a) => memberOf(kept, a.id).on)
      .map((a) => `${a.name}: ${memberOf(kept, a.id).tags.join(", ")}`)
      .join("\n");
  }

  /** Assemble: the manager picks the workers again. Pressed while its pick is in. */
  const assembleButton = agents.length > 0 && setup.project && (
    <button
      type="button"
      className="m2-ibtn sq outlined m2-assemble"
      aria-label="Assemble"
      aria-pressed={Boolean(pick) && !busy}
      aria-busy={busy}
      data-wants={needsAsk || undefined}
      data-failed={askError ? true : undefined}
      title={
        askError ??
        (busy
          ? "The manager is picking"
          : `Assemble: ${lead ? `${lead.name} picks` : "the manager picks"} the workers${kindName ? ` for ${kindName}` : ""}${message.trim() ? (kindName ? " and this message" : " for this message") : ""}`)
      }
      onClick={() => void assemble()}
    >
      {busy ? <span className="tp-spin" aria-hidden="true" /> : <Icon name="wand" small />}
    </button>
  );

  /** Reset, once the team is not the usual one. */
  const resetButton = changed && (
    <button
      type="button"
      className="m2-ibtn sq outlined"
      aria-label="Reset"
      title="Back to your usual swarm"
      onClick={() => {
        closeAll();
        pickKindHere(null);
        onDraft(sameTeam(usual, base) ? null : usual);
      }}
    >
      <Icon name="reset" small />
    </button>
  );

  // The manager over the workers, with no frame of its own: the picker is its frame.
  return (
    <section ref={panel} className={narrow ? "m2-team narrow" : "m2-team"} aria-label="Manager and workers" onKeyDown={onKeyDown}>
      <div className="m2-mgr">
        <span className="m2-duck" title="Ruddy">
          <Logo cell={1.15} />
        </span>
        <span className="m2-mgr-name">Ruddy</span>
        {manager}
        <span className="m2-count" title={`${asked.length} of ${agents.length} workers asked`}>
          {asked.length}/{agents.length}
        </span>
      </div>
      {askError && (
        <p className="m2-error" role="alert">
          {askError}
        </p>
      )}
      <div
        ref={list}
        className="m2-list"
        data-asking={busy || undefined}
        onScroll={(event) => {
          if (!tip) return;
          // The keys bring their capability in sight: its tip goes with it. Any other is left behind.
          const at = tippedCap();
          const seen = event.currentTarget.getBoundingClientRect();
          const r = at === document.activeElement ? at?.getBoundingClientRect() : undefined;
          setTip(r && r.top >= seen.top && r.bottom <= seen.bottom ? { ...tip } : null);
        }}
      >
        {rows}
        {setup.agents === null && <p className="m2-empty">Asking the agents who is signed in</p>}
        {setup.agents?.length === 0 && <p className="m2-empty">No agent is signed in and switched on.</p>}
      </div>
      {changes > 0 && (
        <div className="m2-apply" role="group" aria-label="Changes while Ruddy works">
          <span className="m2-apply-words" role={applyError ? "alert" : undefined}>
            {applyError ?? (
              <>
                <b>{changes === 1 ? "1 change" : `${changes} changes`}</b> for the next hand-offs
              </>
            )}
          </span>
          <button type="button" className="m2-ibtn" onClick={() => onDraft(null)}>
            Discard
          </button>
          <button type="button" className="m2-ibtn primary" disabled={applying} onClick={() => void applyNow()}>
            Apply now
          </button>
        </div>
      )}
      {modelMenu}
      {capMenu}
      {startMenuBox}
      {saveMenuBox}
      {tipBox}
      {sheetView}
      {head &&
        createPortal(
          <>
            {startFrom}
            {assembleButton}
            {resetButton}
            {saveButton}
            {savedLine}
          </>,
          head,
        )}
    </section>
  );
}
