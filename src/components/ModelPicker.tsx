import { useCallback, useContext, useEffect, useLayoutEffect, useRef, useState } from "react";
import type { CSSProperties, KeyboardEvent, ReactNode, RefObject } from "react";
import { AGENT_NAMES } from "../lib/format";
import {
  EFFORT_NAMES,
  NOTHING_PICKED,
  SECTION_AT,
  cliDefault,
  defaultEffortName,
  defaultEffortWords,
  fit,
  pickTitle,
  resolvePick,
  isOlder,
  lists,
  modelKey,
  modesFor,
  pickedModel,
  starredModels,
  toggleStarred,
} from "../lib/options";
import { levelFor } from "../lib/keep";
import { useEdges } from "../lib/scrollEdges";
import { openPiProviders } from "../lib/pi";
import { ANSWERS_TITLE, answersOf, askable, memberOf, sameTeam, startingTeam } from "../lib/team";
import {
  addStarredSetup,
  defaultSetupName,
  removeStarredSetup,
  renameStarredSetup,
  sameSetup,
  starredSetups,
} from "../lib/starredSetups";
import type { SetupLead, StarredSetup } from "../lib/starredSetups";
import { isPinned, pinnedManagers, removePinnedManager, samePin, togglePinnedManager } from "../lib/pinnedManagers";
import type { PinnedManager } from "../lib/pinnedManagers";
import { TeamBoxContext } from "../lib/teamBox";
import type { AgentOptions, AgentStatus, ModelOption, RunOptions } from "../lib/types";
import { AgentLogo } from "./AgentLogo";
import { Icon, iconShape } from "./Icon";
import { ModeIcon } from "./ModeIcon";
import { Logo } from "./Logo";
import { TeamControl } from "./TeamPanel";
import { PickerFloat } from "./PickerFloat";
import "../manager.css";
import "../pickerlook.css";
import "../m2picker.css";
import { keys } from "../lib/platform";

/** Shown until Ruddy knows which agents are on this Mac. */
const FALLBACK_AGENTS: AgentStatus[] = [
  { id: "claude", name: "Claude Code", installed: true, signedIn: null, supported: true, hint: null },
];

interface Props {
  agents: AgentStatus[] | null;
  /** What each agent offers, by its id. An agent has no entry until it has listed its models. */
  offered: Record<string, AgentOptions | null | undefined>;
  /** The agents that are being asked for their models. One that has none, and is not among them, did not list them. */
  loadingOptions?: Record<string, boolean>;
  /** Asks an agent for its models once more. */
  onRetryOptions?(agent: string): void;
  /** What is picked for each agent. Every agent keeps its own model, reasoning, speed and access. */
  picks: Record<string, RunOptions>;
  /** The agent the next message goes to. Until it has listed its models, the chip says what is picked. */
  agent: string;
  /** In a thread, the agent it runs on: a model of another agent starts a thread of its own. */
  threadAgent?: string | null;
  /** Ruddy leads the next message: the model picked is the one that leads, and it may ask other agents. */
  ruddy?: boolean;
  /** In a thread, whether Ruddy already leads it. */
  threadRuddy?: boolean;
  /** Sending with the current pick will start a separate thread. */
  startsNewThread?: boolean;
  /**
   * `chose` says a model was picked, which also makes its agent the one the next message goes to.
   * A model picked from Ruddy's list comes with `ruddy` set.
   */
  onPick(agent: string, next: RunOptions, chose: boolean, exact?: boolean): void;
  /** Goes back to the thread's own agent. */
  onStay?(): void;
  /** Opens Settings, where an agent is signed in or its install command is. */
  onSettings?(): void;
}

interface Row {
  key: string;
  agentId: string;
  model: ModelOption;
  label: string;
  /** Written after the name: the agent's, among starred models of several agents. */
  sub: string;
  /** Beside Default, in grey: the model it runs on, as the agent says. */
  res: string;
  older: boolean;
  showLogo: boolean;
}

interface Section {
  id: string;
  title: string | null;
  count: string;
  logo: string | null;
  rows: Row[];
  fold: { open: boolean; hidden: number } | null;
}

/** The pull-downs drawn over the panel: the manager's, More's, Access's, and a narrow Solo side's reasoning. */
type Pop = "lead" | "more" | "access" | "reasoning";

type GlyphName = "star" | "bolt" | "gauge";

/** The picker's sticker icons at a size of their own; `filled` paints the sticker's paper in ink (a starred model, Fast). */
function Glyph({ name, size = 16, filled }: { name: GlyphName; size?: number; filled?: boolean }) {
  return (
    <svg className={filled ? "glyph i solid" : "glyph i"} viewBox="0 0 24 24" style={{ width: size, height: size }} aria-hidden="true">
      {iconShape(name)}
    </svg>
  );
}

function levelName(level: string): string {
  return EFFORT_NAMES[level] ?? level;
}

/** A setup's name being changed in place: Enter or leaving keeps it, Esc leaves it as it was. */
function RenameField({ name, onDone }: { name: string; onDone(name: string | null): void }) {
  const settled = useRef(false);
  const finish = (value: string | null) => {
    if (settled.current) return;
    settled.current = true;
    onDone(value);
  };
  return (
    <input
      className="mp-rename"
      type="text"
      defaultValue={name}
      maxLength={60}
      autoFocus
      aria-label={`Name for ${name}`}
      onFocus={(event) => event.currentTarget.select()}
      onClick={(event) => event.stopPropagation()}
      onKeyDown={(event) => {
        // The panel's keys (arrows, Esc that closes it) are not for the field.
        event.stopPropagation();
        // Enter or Esc while an input method is composing (Chinese, Japanese) is for the composition.
        if (event.nativeEvent.isComposing) return;
        if (event.key === "Enter") {
          event.preventDefault();
          finish(event.currentTarget.value);
        } else if (event.key === "Escape") {
          event.preventDefault();
          finish(null);
        }
      }}
      onBlur={(event) => finish(event.currentTarget.value)}
    />
  );
}

/**
 * The Manager row's pills (1 of the manager-presets overflow mocks): one row that never wraps. Past
 * its edges the pills slide under a soft fade; the wheel scrolls it sideways, and the pill in use is
 * brought into sight whenever it changes.
 */
function PillStrip({ activeKey, count, children }: { activeKey: string | null; count: number; children: ReactNode }) {
  const box = useRef<HTMLDivElement>(null);

  /**
   * The fade shows only on a side where more is hidden. And in a narrow panel the strip stands aside
   * (data-cramped, m2picker.css) where not even its first pill fits whole: the manager's own list has the
   * pins at its top. Standing aside gives the strip's gap back to the chip, by a margin that is not room.
   */
  const fade = useCallback(() => {
    const el = box.current;
    if (!el) return;
    const first = el.firstElementChild as HTMLElement | null;
    const room = el.clientWidth + Math.min(0, parseFloat(getComputedStyle(el).marginLeft) || 0);
    el.toggleAttribute("data-cramped", Boolean(first) && room < (first?.offsetWidth ?? 0));
    el.style.setProperty("--fl", el.scrollLeft > 2 ? "22px" : "0px");
    el.style.setProperty("--fr", el.scrollLeft + el.clientWidth < el.scrollWidth - 2 ? "22px" : "0px");
  }, []);

  useLayoutEffect(() => {
    const el = box.current;
    const on = el?.querySelector<HTMLElement>('[aria-pressed="true"]');
    if (el && on) {
      // Only scroll when the active pill is clipped or under the fade; an already-visible pill stays put.
      const pad = 24;
      if (on.offsetLeft < el.scrollLeft + pad || on.offsetLeft + on.offsetWidth > el.scrollLeft + el.clientWidth - pad) {
        const left = on.offsetLeft - el.clientWidth / 2 + on.offsetWidth / 2;
        el.scrollLeft = Math.max(0, Math.min(left, el.scrollWidth - el.clientWidth));
      }
    }
  }, [activeKey, count]);

  // After every draw: another first pill may need more room, or less.
  useLayoutEffect(fade);

  useEffect(() => {
    const el = box.current;
    if (!el) return;
    // Not React's onWheel, which is passive: the page must not scroll while the strip does.
    const onWheel = (event: WheelEvent) => {
      if (el.scrollWidth <= el.clientWidth || Math.abs(event.deltaY) <= Math.abs(event.deltaX)) return;
      el.scrollLeft += event.deltaY;
      event.preventDefault();
    };
    el.addEventListener("wheel", onWheel, { passive: false });
    el.addEventListener("scroll", fade, { passive: true });
    const watch = new ResizeObserver(fade);
    watch.observe(el);
    return () => {
      el.removeEventListener("wheel", onWheel);
      el.removeEventListener("scroll", fade);
      watch.disconnect();
    };
  }, [fade]);

  return (
    <div className="m2-pills" ref={box} role="group" aria-label="Pinned managers">
      {children}
    </div>
  );
}

/** The rail's entry for Ruddy, among the agents' ids. */
const RUDDY = "ruddy";

/** Where the open panel sits, how tall it may be, and whether it has room for its reasoning column. */
export interface Place {
  below: boolean;
  height: number;
  narrow: boolean;
  /** Set where it lies over the draft, for want of room on either side of the composer: how far its foot is from the composer's. */
  over?: number;
}

/** The M2 frame's width, Solo and Team alike. In a narrower composer it fills the composer and Solo's reasoning column goes. */
const WIDE = 572;
/** The least room the panel makes do with beside the composer: the foot and a few models. With less, it lies over the draft. */
const SHORTEST = 240;
/** Room for the whole panel, with a notice at its top. With less above the composer, it may go below. */
const ROOMY = 410;
/** Kept free on a side something opens to: its gap to what it opens from (8 to 10), and air at the pane's edge. */
const CLEAR = 16;

/** The room over and under something in the composer. */
function roomAround(at: HTMLElement): { above: number; below: number } {
  const rect = at.getBoundingClientRect();
  // What cuts a panel off is the nearest pane around the composer that scrolls or clips.
  let pane = (at.closest(".composer") ?? at).parentElement;
  while (pane && getComputedStyle(pane).overflowY === "visible") pane = pane.parentElement;
  const edge = pane?.getBoundingClientRect();
  return {
    above: Math.max(0, Math.floor(rect.top - Math.max(edge?.top ?? 0, 0) - CLEAR)),
    below: Math.max(0, Math.floor(Math.min(edge?.bottom ?? window.innerHeight, window.innerHeight) - rect.bottom - CLEAR)),
  };
}

/** Above `at` where there is `roomy` room, else on the roomier side, and never taller than the room there. */
export function sideFor(at: HTMLElement, roomy: number): { below: boolean; height: number } {
  const { above, below } = roomAround(at);
  const goBelow = above < roomy && below > above;
  return { below: goBelow, height: goBelow ? below : above };
}

/**
 * The panel opens above the composer, where a thread has room for it. A
 * composer that sits high on the page, as on a project's home, has little
 * above it: there the panel goes below, or its top, with the agents, is cut off.
 * A tall draft in a short window can leave neither side the `least` it needs:
 * then it stands on the row of controls, over the draft.
 */
export function placeFor(wrap: HTMLElement, roomy = ROOMY, wide = WIDE, least = SHORTEST): Place {
  const box = wrap.closest<HTMLElement>(".composer") ?? wrap;
  // The panel sits inside the composer's border, so the composer's inner width is all it has.
  const narrow = box.clientWidth < wide;
  const side = sideFor(box, roomy);
  const row = side.height < least ? box.querySelector<HTMLElement>(".controls") : null;
  const over = row ? roomAround(row).above : 0;
  if (!row || over <= side.height) return { ...side, narrow };
  const foot = box.getBoundingClientRect().bottom - box.clientTop;
  return { below: false, height: over, narrow, over: Math.round(foot - row.getBoundingClientRect().top + 8) };
}

function samePlace(was: Place | null, now: Place): boolean {
  return was !== null && was.below === now.below && was.height === now.height && was.narrow === now.narrow && was.over === now.over;
}

/** What a place asks of the style; its side is the class "below". */
export function placeStyle(place: Place | null): CSSProperties | undefined {
  return place ? { maxHeight: place.height, bottom: place.over } : undefined;
}

/** How tall a menu is with nothing cut, whatever it is cut to now. */
export function wholeHeight(menu: HTMLElement): number {
  return menu.scrollHeight + menu.offsetHeight - menu.clientHeight;
}

/**
 * The place of something open over the composer: found before it is drawn, and again if the
 * window or the composer changes size while it is open (a pane opening beside the thread narrows
 * the composer without resizing the window). Null while it is closed, or not placed yet.
 */
export function usePlace(open: boolean, at: RefObject<HTMLElement | null>, find: (at: HTMLElement) => Place): Place | null {
  const [place, setPlace] = useState<Place | null>(null);
  const finds = useRef(find);
  finds.current = find;
  useLayoutEffect(() => {
    const el = at.current;
    if (!open || !el) {
      setPlace(null);
      return;
    }
    const measure = () => {
      const now = finds.current(el);
      setPlace((was) => (samePlace(was, now) ? was : now));
    };
    measure();
    window.addEventListener("resize", measure);
    const watch = new ResizeObserver(measure);
    const box = el.closest(".composer");
    if (box) watch.observe(box);
    return () => {
      window.removeEventListener("resize", measure);
      watch.disconnect();
    };
  }, [open, at]);
  return place;
}

/**
 * Model, reasoning, speed and access for the next message: one chip that opens one panel, M2 ·
 * Aligned Pull-Down of the agent-config mocks (mockups/agent-config/menus.html). The panel is one
 * fixed frame, the same size on both sides: Solo, one agent's models beside the reasoning levels;
 * Team, Ruddy's manager over the workers it may ask. Every chip in it opens a pull-down beside it,
 * never in place of what is shown, so nothing in the frame moves.
 */
export function ModelPicker({ agents, offered, loadingOptions, onRetryOptions, picks, agent, threadAgent, ruddy, threadRuddy, startsNewThread, onPick, onStay, onSettings }: Props) {
  const teamBox = useContext(TeamBoxContext);
  const [open, setOpen] = useState(false);
  const [tab, setTab] = useState<string>(agent);
  const [query, setQuery] = useState("");
  const [olderOpen, setOlderOpen] = useState(false);
  /** The pull-down open over the panel, if any. */
  const [pop, setPop] = useState<Pop | null>(null);
  /** The row the arrows are on, by its key: it stays on it when an agent lists its models while the panel is open. */
  const [cursor, setCursor] = useState<string | null>(null);
  const [starred, setStarred] = useState<string[]>(starredModels);
  /** Starred Manager setups (B of the starred-manager mocks): a Manager with its Workers, kept as they were. */
  const [setups, setSetups] = useState<StarredSetup[]>(starredSetups);
  /** The setup just kept, said in a toast over the foot, and whether it is being renamed there. */
  const [kept, setKept] = useState<{ id: string; renaming: boolean } | null>(null);
  /** The setup being renamed in the Starred list. */
  const [renaming, setRenaming] = useState<string | null>(null);
  /** Pinned managers (A of the manager-presets mocks): an agent, model and reasoning switched to in one click. */
  const [pins, setPins] = useState<PinnedManager[]>(pinnedManagers);
  /** The manager's list shows every ready agent's models, or one agent's. */
  const [leadFilter, setLeadFilter] = useState<string>("all");
  /** The team's text open in the large editor, by its key. */
  const [sheet, setSheet] = useState<string | null>(null);
  /** Bumped whenever a pull-down of the picker's own opens, so the team's close: only one is ever open. */
  const [teamClose, setTeamClose] = useState(0);
  const wrap = useRef<HTMLDivElement>(null);
  const place = usePlace(open, wrap, placeFor);
  const chip = useRef<HTMLButtonElement>(null);
  const search = useRef<HTMLInputElement>(null);
  const list = useRef<HTMLDivElement>(null);
  /** Marks a pull-down's lists where more lies past an edge, to fade them there. */
  const edges = useEdges<HTMLDivElement>();
  const panel = useRef<HTMLElement>(null);
  const mgrChip = useRef<HTMLButtonElement>(null);
  const moreBtn = useRef<HTMLButtonElement>(null);
  const accessBtn = useRef<HTMLButtonElement>(null);
  const levelBtn = useRef<HTMLButtonElement>(null);
  /** A place in the head, once drawn, where the team puts Start from, Assemble and Save. */
  const [headBox, setHeadBox] = useState<HTMLSpanElement | null>(null);
  const headSlot = useCallback((node: HTMLSpanElement | null) => setHeadBox(node), []);

  function close(refocus: boolean) {
    setOpen(false);
    setKept(null);
    setRenaming(null);
    setLeadFilter("all");
    setPop(null);
    setSheet(null);
    setQuery("");
    setCursor(null);
    if (refocus) chip.current?.focus();
  }

  /** The keys start on the manager's chip on the Team side, else on the search field. */
  function focusStart() {
    panel.current?.querySelector<HTMLElement>(".m2-mgr-chip, .m2-search input")?.focus();
  }

  // Once placed: focused where it is cut off, it would scroll the page under it.
  const placed = place !== null;
  useEffect(() => {
    if (open && placed) focusStart();
  }, [open, placed]);

  useEffect(() => {
    if (!open) return;
    // A menu of the panel's drawn over the page (data-picker), as every pull-down is, is still the panel.
    const onDown = (event: MouseEvent) => {
      const target = event.target as Element | null;
      if (wrap.current?.contains(target) || target?.closest?.("[data-picker]")) return;
      close(false);
    };
    document.addEventListener("mousedown", onDown);
    return () => document.removeEventListener("mousedown", onDown);
  }, [open]);

  useEffect(() => {
    if (pop) setTeamClose((n) => n + 1);
  }, [pop]);

  // The toast goes after a moment, unless it is being renamed in.
  useEffect(() => {
    if (!kept || kept.renaming) return;
    const t = setTimeout(() => setKept(null), 4000);
    return () => clearTimeout(t);
  }, [kept]);

  const q = query.trim().toLowerCase();

  // Everything beside and below the list (reasoning, speed, access) is the agent in use's own. It is
  // not known until the agent has listed the model picked: until then the chip says what is picked,
  // and nothing here changes it.
  const picked = picks[agent] ?? NOTHING_PICKED;
  const theirList = offered[agent] ?? null;
  const model = theirList && (picked.model === null || lists(theirList, picked.model)) ? pickedModel(picked, theirList) : undefined;
  const mine = model ? theirList : null;
  const waiting = !mine && Boolean(loadingOptions?.[agent]);
  const modelValue = model ? model.value : picked.model;

  const agentList = agents?.length ? agents : FALLBACK_AGENTS;
  const nameOf = (id: string) => agentList.find((a) => a.id === id)?.name ?? AGENT_NAMES[id] ?? id;
  const modelsOf = (id: string): ModelOption[] => offered[id]?.models ?? [];
  const mayRun = (a: AgentStatus) => a.supported && a.installed && a.signedIn !== false;
  const usable = (a: AgentStatus) => mayRun(a) && modelsOf(a.id).length > 0;
  /** It has listed nothing yet, and is being asked. */
  const coming = (a: AgentStatus) => mayRun(a) && !usable(a) && Boolean(loadingOptions?.[a.id]);
  const inUse = (agentId: string, m: ModelOption) => agentId === agent && m.value === modelValue;
  const leading = Boolean(ruddy);
  /** The Team side is showing: a model picked from the manager's list is one that leads. */
  const leads = tab === RUDDY;
  const team = teamBox ? (teamBox.draft ?? startingTeam(teamBox.setup)) : null;
  /** The workers Ruddy may ask, and whether they are not the usual ones: the chip shows both while Ruddy leads. */
  const workers = team && teamBox ? (teamBox.setup.agents ?? []).filter((a) => memberOf(team, a.id).on) : [];
  /** On the chip, one that may turn out not to be on this Mac waits until it is known. */
  const chipWorkers = workers.filter((a) => a.signedIn !== null || !coming(a));
  const teamChanged = Boolean(team && teamBox && !sameTeam(team, teamBox.setup.usual));
  const askableIds = teamBox ? (teamBox.setup.agents ?? []).map((a) => a.id) : [];
  /** The Starred list shows the Manager setups over the models, where a message can take a team. */
  const shownSetups = tab === "starred" && !q && teamBox ? setups : [];
  const setupCount = shownSetups.length;
  /** The agents whose models can lead. */
  const leadAgents = agentList.filter(usable);
  /**
   * The agents in the manager's list's filter: every one that could be a worker, so that one which
   * has listed no models yet says so there. With one that is no longer among them, all are shown.
   */
  const leadTabs = askable(agentList, []) ?? [];
  const filterOn = leads && leadTabs.some((a) => a.id === leadFilter) ? leadFilter : "all";
  const row = (agentId: string, m: ModelOption, opts: { older?: boolean; logo?: boolean; sub?: string } = {}): Row => ({
    key: modelKey(agentId, m.value),
    agentId,
    model: m,
    label: m.value === null ? "Default" : m.name,
    sub: opts.sub ?? "",
    res: m.value === null ? (cliDefault(offered[agentId])?.name ?? "") : "",
    older: Boolean(opts.older),
    showLogo: Boolean(opts.logo),
  });

  // What the list shows: search results, starred models, one agent's models, or (Team) the models that can lead.
  const sections: Section[] = [];
  /** The one agent the list is of, where it has no models to list; and, in a list of several, those still to come. */
  let empty: AgentStatus | null = null;
  let toCome: AgentStatus[] = [];
  /** Those that could lead, and listed nothing when asked. */
  let silent: AgentStatus[] = [];
  if (q && !leads) {
    toCome = agentList.filter(coming);
    for (const a of agentList) {
      if (!usable(a)) continue;
      const all = modelsOf(a.id);
      // Descriptions show only on hover now, so a match in one would look like no match at all.
      const hits = all.filter((m) => `${m.name} ${m.value ?? "default"} ${a.name}`.toLowerCase().includes(q));
      if (hits.length) {
        sections.push({
          id: a.id,
          title: a.name,
          count: String(hits.length),
          logo: a.id,
          rows: hits.map((m) => row(a.id, m, { older: isOlder(m, all) })),
          fold: null,
        });
      }
    }
  } else if (leads) {
    // An agent picked in the filter that has listed nothing says why, as it does on Solo.
    empty = leadTabs.find((a) => a.id === filterOn && !usable(a)) ?? null;
    if (filterOn === "all") {
      toCome = leadTabs.filter(coming);
      silent = leadTabs.filter((a) => !usable(a) && !coming(a));
    }
    // The models that can lead: those of every agent that is ready, each with its agent's mark.
    // Older versions fold away as they do in an agent's own list.
    const rows: Row[] = [];
    let folded = 0;
    let foldable = 0;
    for (const a of agentList) {
      if (!usable(a) || (filterOn !== "all" && a.id !== filterOn)) continue;
      const all = modelsOf(a.id);
      const older = all.length > SECTION_AT ? all.filter((m) => isOlder(m, all)) : [];
      const shown = olderOpen ? older : older.filter((m) => leading && inUse(a.id, m));
      foldable += older.length;
      folded += older.length - shown.length;
      rows.push(
        ...all.filter((m) => !older.includes(m)).map((m) => row(a.id, m, { logo: true })),
        ...shown.map((m) => row(a.id, m, { logo: true, older: true })),
      );
    }
    if (rows.length) {
      sections.push({
        id: RUDDY,
        title: null,
        count: "",
        logo: null,
        rows,
        fold: foldable && (olderOpen || folded > 0) ? { open: olderOpen, hidden: folded } : null,
      });
    }
  } else if (tab === "starred") {
    const rows: Row[] = [];
    for (const a of agentList) {
      if (!usable(a)) continue;
      for (const m of modelsOf(a.id)) {
        if (starred.includes(modelKey(a.id, m.value))) rows.push(row(a.id, m, { logo: true, sub: a.name }));
      }
    }
    if (rows.length) {
      sections.push({ id: "starred", title: setupCount ? "Models" : null, count: String(rows.length), logo: null, rows, fold: null });
    }
    toCome = agentList.filter((a) => coming(a) && starred.some((key) => key.startsWith(modelKey(a.id, null))));
  } else {
    const a = agentList.find((one) => one.id === tab) ?? agentList[0];
    const all = modelsOf(a.id);
    if (!usable(a) || !all.length) {
      empty = a;
    } else if (all.some((m) => m.group)) {
      // An agent whose models come from several places lists them under each: Pi's providers.
      const groups = new Map<string, ModelOption[]>();
      for (const m of all) groups.set(m.group ?? "", [...(groups.get(m.group ?? "") ?? []), m]);
      for (const [group, models] of groups) {
        sections.push({
          id: `group-${group}`,
          title: group || null,
          count: String(models.length),
          logo: null,
          rows: models.map((m) => row(a.id, m)),
          fold: null,
        });
      }
    } else {
      // A long list folds its older versions away. The model in use stays in sight, so its check mark does.
      const older = all.length > SECTION_AT ? all.filter((m) => isOlder(m, all)) : [];
      const shown = olderOpen ? older : older.filter((m) => inUse(a.id, m));
      const hidden = older.length - shown.length;
      sections.push({
        id: "all",
        title: null,
        count: "",
        logo: null,
        rows: [...all.filter((m) => !older.includes(m)).map((m) => row(a.id, m)), ...shown.map((m) => row(a.id, m, { older: true }))],
        fold: older.length && (olderOpen || hidden > 0) ? { open: olderOpen, hidden } : null,
      });
    }
  }
  /** That agent did not list its models, or cannot be used: a card says which, and what to do. */
  const blocked = empty && !coming(empty) ? empty : null;
  const flat = sections.flatMap((s) => s.rows);
  const indexOf = new Map(flat.map((r, i) => [r, i]));

  const levels = model?.efforts ?? [];
  const effort = picked.effort && (!mine || levels.includes(picked.effort)) ? picked.effort : null;
  const fast = picked.speed === "fast" && (!model || model.fast);
  const modes = mine ? modesFor(model, mine) : [];
  const mode = modes.find((m) => m.value === (picked.mode ?? mine?.defaultMode)) ?? modes[0];
  const risky = Boolean(mode?.risky);
  // The model and level it runs on, named also on Default (the chip is quiet then, crisp when picked).
  const resolved = resolvePick(picked, mine);
  const follows = resolved?.follows ?? (picked.model === null && !effort);
  const modelLabel =
    resolved?.name ?? (model ? (model.value === null ? "Default model" : model.name) : (picked.model ?? (waiting ? "Loading…" : nameOf(agent))));
  const shownLevel = resolved ? resolved.effortName : effort && picked.model ? levelName(effort) : null;
  const usualLevel = defaultEffortName(picked, mine);
  const usualLevelWords = defaultEffortWords({ id: agent, name: nameOf(agent) }, picked, mine);
  const effortText = effort ? levelName(effort) : usualLevel ? `Default (${usualLevel})` : "Default";
  const chipText = shownLevel ? `${modelLabel} · ${shownLevel}` : modelLabel;
  const pickTip = waiting ? `Loading ${nameOf(agent)} models…` : pickTitle(nameOf(agent), picked, mine);
  /** In the place of the levels: the model takes none, or they are not known. */
  const noLevels = mine ? "None" : waiting ? "Loading…" : "Not listed";
  /** Back to the agent's own model and level, where it has a Default to go back to. */
  const usualWords = cliDefault(mine)?.words ?? null;
  const hasDefault = Boolean(usualWords) && lists(mine, null);
  // Always in its place, quiet while there is nothing to go back from, so nothing moves.
  const resetButton = (where: "column" | "lead") =>
    hasDefault && (
      <button
        type="button"
        className={where === "column" ? "m2-reset mark" : "m2-reset"}
        aria-label="Use CLI default"
        title={where === "column" ? `Use CLI default\n${usualWords}` : (usualWords ?? undefined)}
        aria-disabled={follows}
        onClick={() => !follows && change({ model: null, effort: null })}
      >
        <Icon name="reset" small />
        {where === "lead" && "Use CLI default"}
      </button>
    );
  // The mode has a button of its own beside the box's +, so the chip is the model and its level alone.
  const chipLabel = [
    leading ? "Ruddy" : null,
    chipText,
    fast ? "fast" : null,
    waiting && picked.model ? "loading" : null,
    leading && teamBox ? `workers: ${chipWorkers.length ? chipWorkers.map((a) => a.name).join(", ") : "none"}` : null,
    leading && teamChanged ? "not the usual ones" : null,
  ]
    .filter(Boolean)
    .join(", ");
  const narrow = place?.narrow ?? false;
  /** Team mode: the manager's row over the workers. Solo: one agent's models. */
  const teamMode = leads;
  /** While Ruddy works, changes are for the rest of the turn, not the next message. */
  const working = Boolean(teamBox?.setup.onApply && teamBox.onApply);

  /** The Manager as it is now, as a starred setup keeps it. */
  const nowLead: SetupLead = { agent, model: modelValue, effort, speed: fast ? "fast" : null, mode: mode?.value ?? picked.mode };
  const matching = leading && team ? (setups.find((one) => sameSetup(one, nowLead, team, askableIds)) ?? null) : null;
  /** The manager in use, as a pin keeps it. */
  const nowPin: PinnedManager = { agent, model: modelValue, effort };
  /** A pin can be used while its agent is ready, still offers its model, and still supports its level. */
  const pinReady = (p: PinnedManager) => {
    const a = agentList.find((x) => x.id === p.agent);
    const m = a && usable(a) ? modelsOf(p.agent).find((x) => x.value === p.model) : undefined;
    return Boolean(m && (!p.effort || m.efforts.includes(p.effort)));
  };
  const readyPins = pins.filter(pinReady);
  const pinOn = (p: PinnedManager) => leading && samePin(p, nowPin);
  /** The manager's list puts the pins over the models while it is not filtered. */
  const shownPins = leads && filterOn === "all" ? readyPins : [];
  const pinCount = shownPins.length;
  /** The manager in use is checked on its pin, and so not again on its model's row. */
  const pinShowsOn = shownPins.some(pinOn);
  /** Rows before the models: the Starred list's setups or the manager's list's pins (never both). */
  const before = setupCount + pinCount;
  /** Rows as the arrows and ⌘1–9 count them: setups first, then the models. */
  const rowKeys = [...shownSetups.map((one) => one.id), ...shownPins.map((p) => modelKey(p.agent, p.model)), ...flat.map((r) => r.key)];
  const total = rowKeys.length;
  const cursorAt = cursor === null ? -1 : rowKeys.indexOf(cursor);
  const active = cursorAt >= 0 ? cursorAt : q && total ? 0 : null;

  useEffect(() => {
    if (active === null) return;
    list.current?.querySelector(`[data-row="${active}"]`)?.scrollIntoView({ block: "nearest" });
  }, [active]);

  // The first match is what Enter picks, and stays so when another agent's matches come in above it.
  const firstMatch = q && cursorAt < 0 ? (rowKeys[0] ?? null) : null;
  useEffect(() => {
    if (firstMatch) setCursor(firstMatch);
  }, [firstMatch]);
  /** A setup can be used while its Manager's agent is ready and has listed its models. */
  const setupReady = (one: StarredSetup) => {
    const a = agentList.find((x) => x.id === one.lead.agent);
    return Boolean(a && usable(a) && offered[one.lead.agent]);
  };

  const change = (next: Partial<RunOptions>) => mine && onPick(agent, fit({ ...picked, ...next }, mine), false);

  /** Picks a model. Its agent keeps the reasoning, speed and access it had, where they still fit. */
  function choose(target: Row, byKeyboard: boolean) {
    const theirs = offered[target.agentId];
    if (!theirs) return;
    const was = picks[target.agentId] ?? NOTHING_PICKED;
    const next = fit({ ...was, model: target.model.value }, theirs);
    onPick(target.agentId, leads ? { ...next, ruddy: true } : next, true);
    if (byKeyboard) close(true);
  }

  /** Stars the Manager and Workers as they are, or unstars the setup they already are. */
  function starSetup() {
    if (!leading || !team || !mine) return;
    if (matching) {
      setSetups(removeStarredSetup(matching.id));
      setKept(null);
      return;
    }
    const name = defaultSetupName(modelLabel, workers.length, starredSetups());
    // Kept as the Team side shows it: an agent switched off in Settings, or not ready, is not one of its Workers.
    const members = Object.fromEntries(
      Object.entries(team.members).map(([id, member]) => [id, member.on && !askableIds.includes(id) ? { ...member, on: false } : member]),
    );
    const { setups: next, added } = addStarredSetup({ name, lead: nowLead, team: { ...team, members } });
    setSetups(next);
    if (added.id) setKept({ id: added.id, renaming: false });
  }

  /** Leads with a setup's Manager, its reasoning, speed and access as kept, and gives it the setup's Workers. */
  function applySetup(one: StarredSetup): boolean {
    const theirs = offered[one.lead.agent];
    if (!teamBox || !theirs || !setupReady(one)) return false;
    const { agent: leadAgent, ...lead } = one.lead;
    onPick(leadAgent, { ...fit(lead, theirs), ruddy: true }, true, true);
    teamBox.onDraft(sameTeam(one.team, startingTeam(teamBox.setup)) ? null : one.team);
    return true;
  }

  function rename(id: string, name: string | null) {
    if (name !== null) setSetups(renameStarredSetup(id, name));
  }

  /** A row by its number: a setup of the Starred list or a pin of the manager's list, then the models. */
  function pickAt(i: number, byKeyboard: boolean) {
    if (i < setupCount) {
      if (applySetup(shownSetups[i]) && byKeyboard) close(true);
      return;
    }
    if (i < before) {
      applyPin(shownPins[i - setupCount]);
      return;
    }
    const r = flat[i - before];
    if (r) choose(r, byKeyboard);
  }

  /**
   * Leads with a pinned manager: its agent, model and reasoning in one pick. The agent keeps the
   * speed and access it had, where they fit; `exact` keeps the pin's level over the one last used.
   */
  function applyPin(p: PinnedManager): boolean {
    const theirs = offered[p.agent];
    if (!theirs || !pinReady(p)) return false;
    const was = picks[p.agent] ?? NOTHING_PICKED;
    onPick(p.agent, { ...fit({ ...was, model: p.model, effort: p.effort }, theirs), ruddy: true }, true, true);
    return true;
  }

  function togglePin(p: PinnedManager) {
    setPins(togglePinnedManager(p));
    setCursor(null);
  }

  /** The level a model row's star pins with: the one in use on the model in use, else the level last kept for it, else Default. */
  function pinFor(r: Row): PinnedManager {
    if (inUse(r.agentId, r.model)) return nowPin;
    const was = picks[r.agentId];
    const keptLevel = was?.model === r.model.value ? was.effort : levelFor(r.agentId, r.model.value);
    const level = keptLevel && r.model.efforts.includes(keptLevel) ? keptLevel : null;
    return { agent: r.agentId, model: r.model.value, effort: level };
  }

  function toggle() {
    if (open) {
      close(false);
    } else {
      // The panel opens on the agent in use, or on the Team side when Ruddy leads.
      setTab(leading ? RUDDY : agent);
      setStarred(starredModels());
      setSetups(starredSetups());
      setPins(pinnedManagers());
      setOpen(true);
    }
  }

  function showTab(id: string) {
    setTab(id);
    setLeadFilter("all");
    setQuery("");
    setCursor(null);
    setPop(null);
    setKept(null);
    setRenaming(null);
  }

  /** Solo or Team, in the head. Focus follows to what that side starts on. */
  function showMode(toTeam: boolean) {
    if (toTeam === teamMode) return;
    showTab(toTeam ? RUDDY : agent);
    requestAnimationFrame(focusStart);
  }

  function onKeyDown(event: KeyboardEvent<HTMLElement>) {
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      if (pop) setPop(null);
      else if (query) {
        setQuery("");
        setCursor(null);
      } else close(true);
      return;
    }
    const target = event.target as HTMLElement;
    const upDown = event.key === "ArrowDown" || event.key === "ArrowUp";
    // In the reasoning column, and in Solo | Team, the arrows pick the one beside, as in any group of radio buttons.
    const inLevels = target.closest<HTMLElement>('[role="radiogroup"], [role="tablist"]');
    if (inLevels && target.matches('[role="radio"], [role="tab"]') && (upDown || event.key === "ArrowLeft" || event.key === "ArrowRight")) {
      event.preventDefault();
      const radios = [...inLevels.querySelectorAll<HTMLElement>('[role="radio"], [role="tab"]')];
      const step = event.key === "ArrowDown" || event.key === "ArrowRight" ? 1 : -1;
      const next = radios[(radios.indexOf(target) + step + radios.length) % radios.length];
      next?.focus();
      next?.click();
      return;
    }
    // The Team side has no list of models to move through or pick by number: its own chips take the keys.
    if (teamMode) return;
    if ((event.metaKey || event.ctrlKey) && /^[1-9]$/.test(event.key)) {
      const at = Number(event.key) - 1;
      if (at < total) {
        event.preventDefault();
        pickAt(at, true);
      }
      return;
    }
    if (upDown && total) {
      event.preventDefault();
      const step = event.key === "ArrowDown" ? 1 : -1;
      const from = active ?? (step > 0 ? -1 : total);
      setCursor(rowKeys[(from + step + total) % total]);
      return;
    }
    // Enter picks the highlighted row while typing; on a button it presses that button as usual.
    if (event.key === "Enter" && target === search.current && active !== null && active < total) {
      event.preventDefault();
      pickAt(active, true);
    }
  }

  /** Default and the model's levels, in full words: Solo's reasoning column, a narrow panel's menu, or the manager's pull-down. */
  const levelChoices = (where: "column" | "menu" | "lead") =>
    [null, ...levels].map((level) => {
      const on = level === effort;
      return (
        <button
          key={level ?? ""}
          type="button"
          role={where === "menu" ? "menuitemradio" : "radio"}
          data-item={where === "menu" ? "" : undefined}
          aria-checked={on}
          // A group of radio buttons is one stop for Tab; the arrows move within it.
          tabIndex={where === "menu" || on ? undefined : -1}
          className={where === "column" ? "m2-lvl" : "m2-mm-item"}
          title={level ? undefined : `${usualLevelWords?.title ?? `Uses your own setting in ${nameOf(agent)}`}${mine?.defaultSource ? `\n${mine.defaultSource}` : ""}`}
          onClick={() => {
            change({ effort: level });
            if (where === "menu") {
              setPop(null);
              levelBtn.current?.focus();
            }
          }}
        >
          {level ? (
            <span className="m2-mm-name">{levelName(level)}</span>
          ) : (
            <span className="m2-mm-stack">
              <span className="m2-mm-name">Default</span>
              {usualLevelWords && <span className="m2-mm-res">{usualLevelWords.words}</span>}
            </span>
          )}
          {on && <Icon name="check" small />}
        </button>
      );
    });

  /** Why an agent's models are not listed, and the buttons: one that asks it again, one that leads to putting it right in Settings. */
  const blockedText = (a: AgentStatus): { title: string; body: string; action: string | null; retry?: boolean } => {
    if (!a.installed) return { title: `Ruddy can’t find ${a.name}`, body: "Install it, or choose its command in Settings.", action: "Open Settings" };
    if (!a.supported) {
      return {
        title: `Ruddy can't run ${a.name} yet`,
        body: "Its models will show up here once Ruddy can drive it.",
        action: null,
      };
    }
    if (a.signedIn === false && a.providers) {
      return { title: `${a.name} has no provider yet`, body: "Connect one and its models show up here.", action: "Add a provider" };
    }
    if (a.signedIn === false) {
      return { title: `${a.name} is not signed in`, body: "Sign in once and its models show up here.", action: "Sign in" };
    }
    // It may be used, and has listed nothing: it did not answer.
    return { title: `${a.name} did not list its models`, body: "Try again, or check it in Settings.", action: "Open Settings", retry: true };
  };

  /** Asks an agent again. What said that it listed nothing goes meanwhile, so the keys move on to the panel, or to its pull-down. */
  const retryButton = (a: AgentStatus, className: string) =>
    onRetryOptions && (
      <button
        type="button"
        className={className}
        aria-label={`Retry ${a.name}`}
        onClick={(event) => {
          (event.currentTarget.closest<HTMLElement>(".m2-float") ?? search.current)?.focus();
          onRetryOptions(a.id);
        }}
      >
        Retry
      </button>
    );

  /** What stands in the place of the models an agent has not listed: on Solo, and in the manager's list. */
  const blockedCard = (a: AgentStatus) => {
    const { title, body, action, retry } = blockedText(a);
    return (
      <div className="mp-blocked">
        <h3>{title}</h3>
        <p>{body}</p>
        <div className="m2-blocked-acts">
          {retry && retryButton(a, "set-btn primary tap")}
          {action && onSettings && (
            <button
              type="button"
              className={retry ? "set-btn tap" : "set-btn primary tap"}
              onClick={() => {
                close(false);
                // An agent that runs on providers is put right on their page.
                if (a.providers && a.installed) openPiProviders();
                onSettings();
              }}
            >
              {action}
            </button>
          )}
        </div>
      </div>
    );
  };

  /** Says that an agent's models are on their way: over the rows they will take, or a line among the models of others. */
  const comingLine = (a: AgentStatus) => (
    <p className="m2-coming" role="status" key={a.id}>
      <AgentLogo agent={a.id} size={13} />
      Loading {a.name} models…
    </p>
  );
  /** In the manager's list of all, where that line was: an agent that did not answer would else just be missing. */
  const silentLine = (a: AgentStatus) => (
    <p className="m2-silent" key={a.id}>
      <AgentLogo agent={a.id} size={13} />
      <span title={`No ${a.name} models`}>No {a.name} models</span>
      {retryButton(a, "m2-again")}
    </p>
  );
  const comingRows = (a: AgentStatus) => (
    <div className="mp-sec">
      {comingLine(a)}
      {["58%", "42%", "66%", "50%"].map((width) => (
        <div className="m2-bone" key={width} aria-hidden="true">
          <span style={{ width }} />
        </div>
      ))}
    </div>
  );
  /** In the place of the one agent's models, where it has none to list. */
  const emptyList = empty && (blocked ? blockedCard(empty) : comingRows(empty));

  /** A pin's model name and level, as its pill and row show them. */
  const pinLabel = (p: PinnedManager) => {
    const name = p.model === null ? (cliDefault(offered[p.agent])?.name ?? "Default model") : (modelsOf(p.agent).find((m) => m.value === p.model)?.name ?? p.model);
    return { name, level: p.effort ? levelName(p.effort) : null };
  };

  /** The manager's model and its level: it opens the manager's pull-down. Until Ruddy leads, none is picked. */
  const managerChip = (
    <button
      ref={mgrChip}
      type="button"
      className={leading ? `m2-chip m2-mgr-chip rd ${follows ? "follow" : "own"}` : "m2-chip m2-mgr-chip"}
      data-picked={leading}
      aria-haspopup="dialog"
      aria-expanded={pop === "lead"}
      aria-label={`The manager’s model and reasoning: ${leading ? `${follows && !waiting ? "Default, " : ""}${chipText}` : "none picked"}${leading && fast ? ", fast" : ""}`}
      title={leading && pickTip ? pickTip : "The manager’s model and reasoning"}
      onClick={() => setPop(pop === "lead" ? null : "lead")}
    >
      {leading && <AgentLogo agent={agent} size={13} />}
      <span className="m2-chip-text">
        {leading ? modelLabel : "Choose a model"}
        {leading && shownLevel && <span className="m2-eff"> · {shownLevel}</span>}
      </span>
      {leading && waiting && <span className="mp-coming" aria-hidden="true" />}
      {leading && fast && <Glyph name="bolt" size={12} filled />}
      <Icon name="down" small />
    </button>
  );

  /** The other pinned managers, one click each, on the Manager row after its chip (which already shows the one in use). */
  const otherPins = readyPins.filter((p) => !pinOn(p));
  const pillStrip = otherPins.length > 0 && (
    <PillStrip activeKey={null} count={otherPins.length}>
      {otherPins.map((p) => {
        const on = pinOn(p);
        const { name, level } = pinLabel(p);
        return (
          <button
            key={`${p.agent}\n${p.model ?? ""}\n${p.effort ?? ""}`}
            type="button"
            className="m2-pill"
            aria-pressed={on}
            aria-label={`${name}${level ? ` ${level}` : ""}, ${nameOf(p.agent)}`}
            title={`${nameOf(p.agent)} · ${name}${level ? ` · ${level}` : ""}`}
            onClick={() => {
              if (!on) applyPin(p);
            }}
          >
            <AgentLogo agent={p.agent} size={12} />
            <span className="m2-pill-name">{name}</span>
            {level && <span className="m2-eff">{level}</span>}
          </button>
        );
      })}
    </PillStrip>
  );

  /** How an agent's mark stands on Solo's rail and over the manager's models: as it is, waiting for its models, or without any. */
  const standing = (a: AgentStatus) => (usable(a) ? "" : coming(a) ? "coming" : "off");
  const standingWords = (a: AgentStatus) => (usable(a) ? a.name : `${a.name}, ${coming(a) ? "loading" : "not available"}`);

  /** Over the manager's models: All, then the mark of each agent, dimmed as on Solo's rail while it has none to lead with. */
  const filterTabs = (leadTabs.length > 1 || leadTabs.length > leadAgents.length) && (
    <div className="m2-filter" role="group" aria-label="Show models of">
      <button
        type="button"
        className="m2-ftab"
        aria-pressed={filterOn === "all"}
        onClick={() => {
          setLeadFilter("all");
          setCursor(null);
        }}
      >
        All
      </button>
      {leadTabs.map((a) => (
        <button
          key={a.id}
          type="button"
          className={`m2-ftab ${standing(a)}`}
          aria-pressed={filterOn === a.id}
          aria-label={standingWords(a)}
          title={a.name}
          onClick={() => {
            setLeadFilter(a.id);
            setOlderOpen(false);
            setCursor(null);
          }}
        >
          <AgentLogo agent={a.id} size={13} />
          {standing(a) === "off" && <span className="m2-unavailable" aria-hidden="true" />}
        </button>
      ))}
    </div>
  );

  /** The manager's list's pinned managers, over its models: one row each, with its star to unpin. */
  const pinSection = pinCount > 0 && (
    <div className="mp-sec">
      <div className="m2-mm-head">
        <Glyph name="star" size={12} filled />
        <span>Pinned</span>
      </div>
      {shownPins.map((p) => {
        const on = pinOn(p);
        const { name, level } = pinLabel(p);
        return (
          <div className="mp-row" key={`${p.agent}\n${p.model ?? ""}\n${p.effort ?? ""}`} data-on={on}>
            <button
              type="button"
              className="mp-pick"
              data-item=""
              aria-pressed={on}
              aria-label={`${name}${level ? ` ${level}` : ""}, ${nameOf(p.agent)}`}
              onClick={() => applyPin(p)}
            >
              <AgentLogo agent={p.agent} size={13} />
              <span className="mp-name">{name}</span>
              {level && <span className="m2-eff">{level}</span>}
              <span className="mp-fill" />
              {on && <Icon name="check" small />}
            </button>
            <button
              type="button"
              className="mp-starbtn"
              aria-pressed="true"
              aria-label={`Unpin ${name}${level ? ` ${level}` : ""}`}
              title="Unpin"
              onClick={() => {
                setPins(removePinnedManager(p));
                setCursor(null);
              }}
            >
              <Glyph name="star" size={13} filled />
            </button>
          </div>
        );
      })}
    </div>
  );

  /** Said for a moment over the foot once a setup is starred, with Rename in place. */
  const keptSetup = kept ? setups.find((one) => one.id === kept.id) : undefined;
  const toast = kept && keptSetup && (
    <div className="m2-toast" role="status">
      <Glyph name="star" size={13} filled />
      {kept.renaming ? (
        <RenameField
          name={keptSetup.name}
          onDone={(name) => {
            rename(keptSetup.id, name);
            setKept(null);
          }}
        />
      ) : (
        <>
          <span className="m2-toast-text">Kept as “{keptSetup.name}”</span>
          <button type="button" onClick={() => setKept({ id: keptSetup.id, renaming: true })}>
            Rename
          </button>
        </>
      )}
    </div>
  );

  /** The Starred list's Manager setups: the duck, name, Manager, Workers and Answers requests of each. */
  const setupSection = setupCount > 0 && (
    <div className="mp-sec">
      <div className="mp-sec-head">
        <span>Swarm setups</span>
        <span className="n">{setupCount}</span>
      </div>
      {shownSetups.map((one, i) => {
        const ready = setupReady(one);
        const on = matching?.id === one.id;
        const jump = i < 9 ? i + 1 : null;
        const theirs = offered[one.lead.agent];
        const leadName = one.lead.model === null ? (cliDefault(theirs)?.name ?? "Default model") : (theirs?.models.find((m) => m.value === one.lead.model)?.name ?? one.lead.model);
        const asked = Object.entries(one.team.members)
          .filter(([, member]) => member.on)
          .map(([id]) => id);
        const answers = answersOf(one.team);
        const face = (
          <span className="mp-setup-face" aria-hidden="true">
            <Logo cell={1} />
          </span>
        );
        return (
          <div className="mp-row mp-setup-row" key={one.id} data-row={i} data-on={on} data-cursor={i === active} data-off={!ready || undefined}>
            {renaming === one.id ? (
              <div className="mp-pick mp-setup">
                {face}
                <RenameField
                  name={one.name}
                  onDone={(name) => {
                    rename(one.id, name);
                    setRenaming(null);
                  }}
                />
              </div>
            ) : (
              <button
                type="button"
                className="mp-pick mp-setup"
                aria-pressed={on}
                aria-disabled={!ready || undefined}
                aria-keyshortcuts={jump ? `Meta+${jump}` : undefined}
                aria-label={`${one.name}: Ruddy with ${leadName}${one.lead.effort ? ` ${levelName(one.lead.effort)}` : ""}${
                  one.lead.speed === "fast" ? ", fast" : ""
                }; workers: ${asked.length ? asked.map(nameOf).join(", ") : "none"}; answers requests ${answers ? "on" : "off"}`}
                title={ready ? undefined : loadingOptions?.[one.lead.agent] ? `Loading ${nameOf(one.lead.agent)} models…` : `${nameOf(one.lead.agent)} is not available`}
                onClick={() => pickAt(i, false)}
                onDoubleClick={() => setRenaming(one.id)}
              >
                {face}
                <span className="mp-two">
                  <span className="mp-name">{one.name}</span>
                  <span className="mp-two-sub">
                    <AgentLogo agent={one.lead.agent} size={11} />
                    <span className="mp-two-model">{leadName}</span>
                    {one.lead.effort && <span className="level">{levelName(one.lead.effort)}</span>}
                    {one.lead.speed === "fast" && <Glyph name="bolt" size={11} filled />}
                  </span>
                </span>
                {asked.length > 0 && (
                  <span className="mp-setup-marks" title={`Workers: ${asked.map(nameOf).join(", ")}`}>
                    {asked.map((id) => (
                      <span key={id} className="m">
                        <AgentLogo agent={id} size={12} />
                      </span>
                    ))}
                  </span>
                )}
                <span className={answers ? "mp-ans-badge" : "mp-ans-badge off"} title={`Answers requests: ${answers ? "on" : "off"}`}>
                  <Icon name="comment" small />
                </span>
              </button>
            )}
            {renaming !== one.id && (
              <>
                <button
                  type="button"
                  className="mp-iconbtn mp-hov"
                  aria-label={`Open ${one.name} in Swarm`}
                  title="Open in Swarm"
                  disabled={!ready}
                  onClick={() => {
                    if (applySetup(one)) showTab(RUDDY);
                  }}
                >
                  <Icon name="sliders" small />
                </button>
                <button type="button" className="mp-iconbtn mp-hov" aria-label={`Rename ${one.name}`} title="Rename" onClick={() => setRenaming(one.id)}>
                  <Icon name="pencil" small />
                </button>
              </>
            )}
            <button
              type="button"
              className="mp-starbtn"
              aria-pressed="true"
              aria-label={`Unstar ${one.name}`}
              title="Unstar"
              onClick={() => {
                setSetups(removeStarredSetup(one.id));
                setCursor(null);
                if (kept?.id === one.id) setKept(null);
              }}
            >
              <Glyph name="star" size={14} filled />
            </button>
            <kbd className="mp-kbd" aria-hidden="true">
              {jump ? keys(`⌘${jump}`) : ""}
            </kbd>
          </div>
        );
      })}
    </div>
  );

  /** The rows of the sections: Solo's list, or the manager's models in its pull-down (with a star that pins). */
  const sectionRows = (inMenu: boolean) =>
    sections.map((section) => (
      <div className="mp-sec" key={section.id}>
        {section.title && (
          <div className="mp-sec-head">
            {section.logo && <AgentLogo agent={section.logo} size={12} />}
            <span>{section.title}</span>
            <span className="n">{section.count}</span>
          </div>
        )}
        {section.rows.map((r) => {
          const at = indexOf.get(r);
          const i = at === undefined ? -1 : at + before;
          // In Starred, Ruddy leading is shown on its setup's row, not on a single model's.
          const keepsTeam = threadRuddy && leading && r.agentId === threadAgent && tab !== "starred";
          // Checked once: on its pin, when the manager in use is pinned and shown above.
          const on = inUse(r.agentId, r.model) && (leads === leading || keepsTeam) && !(leads && pinShowsOn);
          // In the manager's list the star pins the model, with its level, as a manager.
          const rowPin = leads ? pinFor(r) : null;
          const isStarred = rowPin ? isPinned(pins, rowPin) : starred.includes(r.key);
          // In the manager's list Default is two lines, as Reasoning's is beside it.
          const two = inMenu && r.res ? cliDefault(offered[r.agentId])?.words : null;
          const jump = !inMenu && i >= 0 && i < 9 ? i + 1 : null;
          return (
            <div className={two ? "mp-row two" : "mp-row"} key={`${section.id}-${r.key}`} data-row={inMenu ? undefined : i} data-on={on} data-cursor={!inMenu && i === active}>
              <button
                type="button"
                className="mp-pick"
                data-item={inMenu ? "" : undefined}
                aria-pressed={on}
                aria-keyshortcuts={jump ? `Meta+${jump}` : undefined}
                // What the model is for shows on hover; the row keeps to one line. Default's says where it comes from.
                title={(r.model.value === null ? pickTitle(nameOf(r.agentId), {}, offered[r.agentId]) : r.model.description) || undefined}
                // The mark stands for the agent; said aloud, it is named.
                aria-label={leads ? `${r.label}, ${nameOf(r.agentId)}` : undefined}
                onClick={() => choose(r, false)}
              >
                {r.showLogo && <AgentLogo agent={r.agentId} size={inMenu ? 13 : 14} />}
                {two ? (
                  <span className="m2-mm-stack">
                    <span className="mp-name">{r.label}</span>
                    <span className="m2-mm-res">{two}</span>
                  </span>
                ) : (
                  <>
                    <span className="mp-name">{r.label}</span>
                    {r.res && <span className="mp-res">{r.res}</span>}
                  </>
                )}
                {r.sub && <span className="mp-sub">{r.sub}</span>}
                {r.older && <span className="mp-older">older</span>}
                <span className="mp-fill" />
                {on && <Icon name="check" small />}
              </button>
              {rowPin ? (
                <button
                  type="button"
                  className="mp-starbtn"
                  aria-pressed={isStarred}
                  aria-label={`${isStarred ? "Unpin" : "Pin"} ${r.label}${rowPin.effort ? ` ${levelName(rowPin.effort)}` : ""} as a manager`}
                  title={`${isStarred ? "Unpin" : "Pin"} with ${rowPin.effort ? levelName(rowPin.effort) : "Default"} reasoning`}
                  onClick={() => togglePin(rowPin)}
                >
                  <Glyph name="star" size={13} filled={isStarred} />
                </button>
              ) : (
                <button
                  type="button"
                  className="mp-starbtn"
                  aria-pressed={isStarred}
                  aria-label={`${isStarred ? "Unstar" : "Star"} ${r.label}`}
                  title={isStarred ? "Unstar" : "Star"}
                  onClick={() => setStarred(toggleStarred(r.key))}
                >
                  <Glyph name="star" size={14} filled={isStarred} />
                </button>
              )}
              {/* Past the ninth row there is no shortcut; the empty label keeps the stars in line. */}
              {!inMenu && (
                <kbd className="mp-kbd" aria-hidden="true">
                  {jump ? keys(`⌘${jump}`) : ""}
                </kbd>
              )}
            </div>
          );
        })}
        {section.fold && (
          <button type="button" className="mp-fold" aria-expanded={section.fold.open} onClick={() => setOlderOpen(!section.fold?.open)}>
            <Icon name={section.fold.open ? "up" : "down"} small />
            {section.fold.open ? "Hide older models" : `${section.fold.hidden} older model${section.fold.hidden === 1 ? "" : "s"}`}
          </button>
        )}
      </div>
    ));

  /** The manager's pull-down, by its chip: pins, the agents' marks and every model that can lead, beside the reasoning. */
  const leadMenu = pop === "lead" && teamMode && (
    <PickerFloat
      id="lead"
      anchor={() => mgrChip.current}
      className="m2-mm m2-lead"
      role="dialog"
      label="The manager’s model and reasoning"
      onClose={(refocus) => {
        setPop(null);
        if (refocus) mgrChip.current?.focus();
      }}
    >
      <div className="m2-mm-cols wide">
        <div className="m2-mm-box">
          <div className="m2-mm-col" role="group" aria-label="The manager’s model" ref={edges}>
            {pinSection}
            {filterTabs}
            {/* Over the others' models: under so many they would not be seen, and their agent looked for in vain. */}
            {silent.map(silentLine)}
            {toCome.map(comingLine)}
            {sectionRows(true)}
            {emptyList}
            {!empty && !toCome.length && !silent.length && !flat.length && <p className="m2-mm-none">No agent is ready to lead.</p>}
          </div>
        </div>
        <div className="m2-mm-box side">
          <div className="m2-mm-head">
            <Icon name="thought" small />
            <span>Reasoning</span>
          </div>
          <div className="m2-mm-col" role="radiogroup" aria-label={`Reasoning for ${modelLabel}`} ref={edges}>
            {!leading ? (
              <p className="m2-mm-none">Choose a model</p>
            ) : levels.length > 0 ? (
              levelChoices("lead")
            ) : (
              <p className="m2-mm-none">{noLevels}</p>
            )}
          </div>
        </div>
      </div>
      <div className="m2-mm-end">
        {leading && resetButton("lead")}
        {(Boolean(leading && model?.fast) || teamBox) && (
          <div className="m2-mm-foot">
            {leading && model?.fast && (
              <button type="button" role="switch" className="m2-toggle" aria-checked={fast} onClick={() => change({ speed: fast ? null : "fast" })}>
                <span className="m2-sw" aria-hidden="true" />
                <Glyph name="bolt" size={12} filled />
                Fast
              </button>
            )}
            <span className="m2-fill" />
            {teamBox && (
              <button
                type="button"
                className="m2-ibtn"
                onClick={() => {
                  setPop(null);
                  setSheet("ruddy-instructions");
                }}
              >
                <Icon name="pencil" small />
                Instructions
              </button>
            )}
          </div>
        )}
      </div>
    </PickerFloat>
  );

  /** More, in the Team head: the team's switches, the setup's star, and the texts. */
  const moreMenu = pop === "more" && teamMode && teamBox && team && (
    <PickerFloat
      id="more"
      anchor={() => moreBtn.current}
      align="right"
      className="m2-list"
      label="More"
      onClose={(refocus) => {
        setPop(null);
        if (refocus) moreBtn.current?.focus();
      }}
    >
      <button
        type="button"
        role="menuitemcheckbox"
        data-item=""
        className="m2-li"
        aria-checked={answersOf(team)}
        title={ANSWERS_TITLE}
        onClick={() => {
          const next = { ...team, answers: !answersOf(team) };
          teamBox.onDraft(sameTeam(next, startingTeam(teamBox.setup)) ? null : next);
        }}
      >
        <Icon name="comment" small />
        <span className="m2-li-name">Answers requests</span>
        <span className="m2-sw" aria-hidden="true" />
      </button>
      <button
        type="button"
        role="menuitemcheckbox"
        data-item=""
        className="m2-li"
        aria-checked={teamBox.once}
        title={working ? "After this turn, back to the thread’s swarm" : "After this message, back to the thread’s swarm"}
        onClick={() => teamBox.onOnce(!teamBox.once)}
      >
        <Icon name="clock" small />
        <span className="m2-li-name">{working ? "Only this turn" : "Only this message"}</span>
        <span className="m2-sw" aria-hidden="true" />
      </button>
      <div className="m2-sep" role="separator" />
      <button
        type="button"
        role="menuitem"
        data-item=""
        className="m2-li"
        disabled={!leading || !mine}
        title={!leading ? "Choose the manager’s model first" : !mine ? pickTip : matching ? `Unstar “${matching.name}”` : "Keep this manager and its workers in Starred"}
        onClick={() => {
          starSetup();
          setPop(null);
        }}
      >
        <Glyph name="star" size={14} filled={Boolean(matching)} />
        <span className="m2-li-name">{matching ? "Unstar this setup" : "Star this setup"}</span>
      </button>
      <button
        type="button"
        role="menuitem"
        data-item=""
        className="m2-li"
        onClick={() => {
          setPop(null);
          setSheet("ruddy-instructions");
        }}
      >
        <Icon name="pencil" small />
        <span className="m2-li-name">Instructions…</span>
      </button>
    </PickerFloat>
  );

  /** Access, by its button in the foot: what the agent may do without asking. */
  const accessMenu = pop === "access" && mode && (
    <PickerFloat
      id="access"
      anchor={() => accessBtn.current}
      prefer="up"
      align="right"
      className="m2-list"
      label={`What ${nameOf(agent)} may do without asking`}
      onClose={(refocus) => {
        setPop(null);
        if (refocus) accessBtn.current?.focus();
      }}
    >
      {modes.map((m) => (
        <button
          key={m.value}
          type="button"
          role="menuitemradio"
          data-item=""
          aria-checked={m.value === mode?.value}
          className={m.risky ? "m2-li bad" : "m2-li"}
          onClick={() => {
            change({ mode: m.value });
            setPop(null);
            accessBtn.current?.focus();
          }}
        >
          <ModeIcon mode={m} small />
          <span className="m2-li-name">{m.name}</span>
          {m.value === mode?.value && <Icon name="check" small />}
        </button>
      ))}
    </PickerFloat>
  );

  /** A narrow Solo side has no reasoning column: its levels are a menu from the foot. */
  const levelMenu = pop === "reasoning" && levels.length > 0 && (
    <PickerFloat
      id="reasoning"
      anchor={() => levelBtn.current}
      prefer="up"
      className="m2-list"
      label={`Reasoning for ${modelLabel}`}
      onClose={(refocus) => {
        setPop(null);
        if (refocus) levelBtn.current?.focus();
      }}
    >
      <div className="m2-list-label">Reasoning</div>
      {levelChoices("menu")}
    </PickerFloat>
  );

  /** Solo: the rail of agents, the search and the models, and the reasoning column. */
  const soloBody = (
    <div className="m2-solo">
      <nav className="m2-rail" aria-label="Agents">
        <button
          type="button"
          className="m2-rail-btn"
          aria-pressed={!q && tab === "starred"}
          aria-label={teamBox ? "Starred" : "Starred models"}
          title={teamBox ? "Starred" : "Starred models"}
          onClick={() => showTab("starred")}
        >
          <Glyph name="star" size={15} filled />
        </button>
        {agentList.map((a) => (
          <button
            key={a.id}
            type="button"
            className={`m2-rail-btn ${standing(a)}`}
            aria-pressed={!q && tab === a.id}
            aria-label={standingWords(a)}
            title={a.name}
            onClick={() => showTab(a.id)}
          >
            <AgentLogo agent={a.id} size={17} />
            {standing(a) === "off" && <span className="m2-unavailable" aria-hidden="true" />}
          </button>
        ))}
      </nav>
      <div className="m2-mid">
        <label className="m2-search">
          <Icon name="search" small />
          <input
            ref={search}
            type="text"
            value={query}
            placeholder={!q && modelsOf(tab).length > 0 ? `Search ${modelsOf(tab).length} ${nameOf(tab)} models` : "Search all models"}
            aria-label="Search models"
            onChange={(event) => {
              setQuery(event.target.value);
              setRenaming(null);
              setCursor(null);
            }}
          />
          {q && (
            <button
              type="button"
              className="m2-clear"
              aria-label="Clear search"
              onClick={() => {
                setQuery("");
                setCursor(null);
                search.current?.focus();
              }}
            >
              <Icon name="close" small />
            </button>
          )}
        </label>
        <div className="mp-list m2-models" ref={list}>
          {emptyList}
          {setupSection}
          {sectionRows(false)}
          {toCome.map(comingLine)}
          {!q && !empty && onSettings && agentList.find((one) => one.id === tab)?.providers && (
            <button
              type="button"
              className="mp-fold"
              onClick={() => {
                close(false);
                openPiProviders();
                onSettings();
              }}
            >
              <Icon name="plus" small />
              Add a provider
            </button>
          )}
          {!empty && !toCome.length && !flat.length && !setupCount && (
            <p className="mp-empty">
              {q ? `No models match “${query.trim()}”.` : teamBox ? "Star a model, or a setup from Swarm’s ⋯." : "Star a model to keep it here."}
            </p>
          )}
        </div>
      </div>
      {!narrow && (
        <div className="m2-levels">
          <div className="m2-levels-head" title={modelLabel}>
            <Icon name="thought" small />
            <span>Reasoning</span>
            {!leading && resetButton("column")}
          </div>
          <div className="m2-levels-list" role="radiogroup" aria-label={`Reasoning for ${modelLabel}`} ref={edges}>
            {levels.length > 0 ? levelChoices("column") : <p className="m2-mm-none">{noLevels}</p>}
          </div>
        </div>
      )}
    </div>
  );

  /** Team without a team to give (a fork being written): the manager alone. */
  const leadOnly = (
    <section className="m2-team" aria-label="Manager">
      <div className="m2-mgr">
        <span className="m2-duck" title="Ruddy">
          <Logo cell={1.15} />
        </span>
        <span className="m2-mgr-name">Ruddy</span>
        {managerChip}
        {pillStrip}
      </div>
    </section>
  );

  const soloAgent = agentList.find((a) => a.id === agent) ? agent : (leadAgents[0]?.id ?? agent);

  return (
    <div className="mp-wrap" ref={wrap}>
      <button
        ref={chip}
        type="button"
        className={`mp-chip rd ${follows ? "follow" : "own"}`}
        aria-haspopup="dialog"
        aria-expanded={open}
        aria-busy={waiting || undefined}
        aria-label={`Model and reasoning: ${follows && !waiting ? "Default, " : ""}${chipLabel}`}
        title={pickTip ? `${chipLabel}\n${pickTip}` : chipLabel}
        onClick={toggle}
      >
        {/* The duck says Ruddy leads; the words are the model and its level, the level in grey. */}
        {leading ? <Logo cell={1} /> : <AgentLogo agent={agent} size={18} />}
        <span className="label">
          {modelLabel}
          {shownLevel && <span className="level">{shownLevel}</span>}
        </span>
        {waiting && <span className="mp-coming" aria-hidden="true" />}
        {fast && <Glyph name="bolt" size={14} filled />}
        {leading && teamBox && chipWorkers.length > 0 && (
          <span className="mp-marks" aria-hidden="true">
            {chipWorkers.map((a) => (
              <AgentLogo key={a.id} agent={a.id} size={13} />
            ))}
            {chipWorkers.length > 1 && <span className="mp-count">+{chipWorkers.length - 1}</span>}
          </span>
        )}
        {leading && teamChanged && <span className="team-dot" />}
        <Icon name={open ? "down" : "up"} small />
      </button>

      {open && (
        <section
          ref={panel}
          className={[
            "mp m2",
            teamMode ? "team" : "solo",
            place?.below ? "below" : "",
            narrow ? "narrow" : "",
            startsNewThread && threadAgent ? "noticed" : "",
          ]
            .filter(Boolean)
            .join(" ")}
          style={placeStyle(place)}
          role="dialog"
          aria-label={teamMode ? "Manager and workers" : "Model and reasoning"}
          onKeyDown={onKeyDown}
        >
          {startsNewThread && threadAgent && (
            <div className="m2-notice" role="status">
              <span>Sending starts a new thread with {leading ? "Ruddy" : nameOf(agent)}.</span>
              {onStay && (
                <button
                  type="button"
                  onClick={() => {
                    setTab(threadRuddy ? RUDDY : threadAgent);
                    onStay();
                  }}
                >
                  Stay in this thread
                </button>
              )}
            </div>
          )}

          <header className="m2-head">
            <div className="m2-seg" role="tablist" aria-label="Solo or swarm">
              <button type="button" role="tab" aria-label="Solo" aria-selected={!teamMode} tabIndex={teamMode ? -1 : undefined} title="One agent" onClick={() => showMode(false)}>
                <AgentLogo agent={soloAgent} size={14} />
                <span>Solo</span>
              </button>
              <button type="button" role="tab" aria-label="Swarm" aria-selected={teamMode} tabIndex={teamMode ? undefined : -1} title="Ruddy leads a swarm" onClick={() => showMode(true)}>
                <Logo cell={0.85} />
                <span>Swarm</span>
              </button>
            </div>
            {teamMode && teamBox && (
              <>
                <span className="m2-head-tools" ref={headSlot} />
                <button
                  ref={moreBtn}
                  type="button"
                  className="m2-ibtn sq outlined"
                  aria-haspopup="menu"
                  aria-expanded={pop === "more"}
                  aria-label="More"
                  title="More"
                  onClick={() => setPop(pop === "more" ? null : "more")}
                >
                  <Icon name="more" small />
                </button>
              </>
            )}
          </header>

          <div className="m2-body">
            {teamMode && teamBox ? (
              <TeamControl
                setup={teamBox.setup}
                draft={teamBox.draft}
                onDraft={teamBox.onDraft}
                manager={
                  <>
                    {managerChip}
                    {pillStrip}
                  </>
                }
                lead={leading ? { agent, model: modelValue, name: modelLabel, mode: picked.mode } : null}
                message={teamBox.message ?? ""}
                head={headBox}
                narrow={narrow}
                sheet={sheet}
                onSheet={setSheet}
                closeSignal={teamClose}
                onFloatOpen={() => setPop(null)}
                onApply={teamBox.onApply}
                onDone={() => close(true)}
              />
            ) : teamMode ? (
              leadOnly
            ) : (
              soloBody
            )}
          </div>

          {toast}

          <footer className="m2-foot">
            {/* Fast is the manager's on the Team side, the agent's on Solo; shown where the model has a fast output. */}
            {model?.fast && (!teamMode || leading) && (
              <button type="button" className="m2-ibtn outlined m2-fast" aria-label="Fast" aria-pressed={fast} title={fast ? "Fast output: on" : "Fast output"} onClick={() => change({ speed: fast ? null : "fast" })}>
                <Glyph name="bolt" size={13} filled={fast} />
                <span className="m2-fast-word">Fast</span>
              </button>
            )}
            {!teamMode && narrow && levels.length > 0 && (
              <button
                ref={levelBtn}
                type="button"
                className="m2-ibtn outlined m2-reason"
                aria-haspopup="menu"
                aria-expanded={pop === "reasoning"}
                aria-label={`Reasoning: ${effortText}`}
                title={`Reasoning: ${effortText}`}
                onClick={() => setPop(pop === "reasoning" ? null : "reasoning")}
              >
                <Icon name="thought" small />
                <span className="m2-foot-word">{effortText}</span>
                <Icon name={pop === "reasoning" ? "down" : "up"} small />
              </button>
            )}
            {teamMode && teamBox?.once && (
              <button
                type="button"
                className="m2-ibtn m2-once"
                aria-pressed="true"
                title={`${working ? "Only this turn" : "Only this message"}: click to keep the change for the thread`}
                onClick={() => teamBox.onOnce(false)}
              >
                <Icon name="clock" small />
                <span className="m2-foot-word">{working ? "Only this turn" : "Only this message"}</span>
                <Icon name="close" small />
              </button>
            )}
            {mode && (
              <button
                ref={accessBtn}
                type="button"
                className={risky ? "m2-ibtn outlined m2-access risky" : "m2-ibtn outlined m2-access"}
                aria-haspopup="menu"
                aria-expanded={pop === "access"}
                title={`${mode.name}: what it may do without asking`}
                onClick={() => setPop(pop === "access" ? null : "access")}
              >
                <ModeIcon mode={mode} small />
                <span className="m2-foot-word">{mode.name}</span>
                <Icon name={pop === "access" ? "down" : "up"} small />
              </button>
            )}
          </footer>

          {leadMenu}
          {moreMenu}
          {accessMenu}
          {levelMenu}
        </section>
      )}
    </div>
  );
}
