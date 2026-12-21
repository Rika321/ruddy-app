import { useCallback, useContext, useEffect, useLayoutEffect, useRef, useState } from "react";
import type { KeyboardEvent, ReactNode } from "react";
import { AGENT_NAMES } from "../lib/format";
import {
  EFFORT_NAMES,
  NOTHING_PICKED,
  SECTION_AT,
  fit,
  isOlder,
  modelKey,
  modesFor,
  pickedModel,
  starredModels,
  toggleStarred,
} from "../lib/options";
import { levelFor } from "../lib/keep";
import { openPiProviders } from "../lib/pi";
import { ANSWERS_TITLE, answersOf, memberOf, sameTeam, startingTeam } from "../lib/team";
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
import "../manager.css";
import "../pickerlook.css";
import { keys } from "../lib/platform";

/** Shown until Ruddy knows which agents are on this Mac. */
const FALLBACK_AGENTS: AgentStatus[] = [
  { id: "claude", name: "Claude Code", installed: true, signedIn: null, supported: true, hint: null },
];

interface Props {
  agents: AgentStatus[] | null;
  /** What each agent offers, by its id. An agent has no entry until it has listed its models. */
  offered: Record<string, AgentOptions | null | undefined>;
  /** What is picked for each agent. Every agent keeps its own model, reasoning, speed and access. */
  picks: Record<string, RunOptions>;
  /** The agent the next message goes to. Nothing is shown until it has listed what it offers. */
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

/** The menus in the panel's foot. Reasoning has one only in a panel too narrow for its column. */
type Menu = "access" | "reasoning";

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

  /** The fade shows only on a side where more is hidden. */
  const fade = useCallback(() => {
    const el = box.current;
    if (!el) return;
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
    fade();
  }, [activeKey, count, fade]);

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
    <div className="mp-mgr-pills" ref={box} role="group" aria-label="Pinned managers">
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
}

/** The panel with its reasoning column, about T3 Code's size. In a narrower composer the column goes. */
const WIDE = 556;
/** The least the panel is squeezed to in a short window: the foot and a few models. */
const SHORTEST = 240;
/** Room for the whole panel, with a notice at its top. With less above the composer, it may go below. */
const ROOMY = 410;

/**
 * The panel opens above the composer, where a thread has room for it. A
 * composer that sits high on the page, as on a project's home, has little
 * above it: there the panel goes below, or its top, with the agents, is cut off.
 */
export function placeFor(wrap: HTMLElement, roomy = ROOMY, wide = WIDE): Place {
  const box = wrap.closest<HTMLElement>(".composer") ?? wrap;
  const rect = box.getBoundingClientRect();
  // What cuts the panel off is the nearest pane around the composer that scrolls or clips.
  let pane = box.parentElement;
  while (pane && getComputedStyle(pane).overflowY === "visible") pane = pane.parentElement;
  const edge = pane?.getBoundingClientRect();
  const above = rect.top - Math.max(edge?.top ?? 0, 0) - 16;
  const below = Math.min(edge?.bottom ?? window.innerHeight, window.innerHeight) - rect.bottom - 16;
  const goBelow = above < roomy && below > above;
  return {
    below: goBelow,
    height: Math.round(Math.max(SHORTEST, goBelow ? below : above)),
    // The panel sits inside the composer's border, so the composer's inner width is all it has.
    narrow: box.clientWidth < wide,
  };
}

export function samePlace(was: Place | null, now: Place): boolean {
  return was !== null && was.below === now.below && was.height === now.height && was.narrow === now.narrow;
}

/**
 * Model, reasoning, speed and access for the next message: one chip that opens one panel. Its Ruddy
 * tab is Ruddy's whole setup (candidate A of the manager mocks): the manager, with its model, over
 * the workers it may ask. The manager's model list opens from its chip, in place of the setup.
 */
export function ModelPicker({ agents, offered, picks, agent, threadAgent, ruddy, threadRuddy, startsNewThread, onPick, onStay, onSettings }: Props) {
  const teamBox = useContext(TeamBoxContext);
  const [open, setOpen] = useState(false);
  /** In Ruddy's tab: the manager's model list is open, over the setup. */
  const [leadView, setLeadView] = useState(false);
  const [tab, setTab] = useState<string>(agent);
  const [query, setQuery] = useState("");
  const [olderOpen, setOlderOpen] = useState(false);
  const [menu, setMenu] = useState<Menu | null>(null);
  const [cursor, setCursor] = useState<number | null>(null);
  const [starred, setStarred] = useState<string[]>(starredModels);
  /** Starred Manager setups (B of the starred-manager mocks): a Manager with its Workers, kept as they were. */
  const [setups, setSetups] = useState<StarredSetup[]>(starredSetups);
  /** The setup just kept, said in a toast over the foot, and whether it is being renamed there. */
  const [kept, setKept] = useState<{ id: string; renaming: boolean } | null>(null);
  /** The setup being renamed in the Starred tab's list. */
  const [renaming, setRenaming] = useState<string | null>(null);
  /** Pinned managers (A of the manager-presets mocks): an agent, model and reasoning switched to in one click. */
  const [pins, setPins] = useState<PinnedManager[]>(pinnedManagers);
  /** The manager's list shows every ready agent's models, or one agent's. */
  const [leadFilter, setLeadFilter] = useState<string>("all");
  const [place, setPlace] = useState<Place | null>(null);
  const wrap = useRef<HTMLDivElement>(null);
  const chip = useRef<HTMLButtonElement>(null);
  const search = useRef<HTMLInputElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const panel = useRef<HTMLElement>(null);
  const foot = useRef<HTMLDivElement>(null);
  /** A place in the foot, once drawn, where the setup puts its own switches. */
  const [footBox, setFootBox] = useState<HTMLSpanElement | null>(null);
  const footSlot = useCallback((node: HTMLSpanElement | null) => setFootBox(node), []);

  function close(refocus: boolean) {
    setOpen(false);
    setKept(null);
    setRenaming(null);
    setLeadFilter("all");
    setMenu(null);
    setQuery("");
    setCursor(null);
    setLeadView(false);
    if (refocus) chip.current?.focus();
  }

  /** Back to the button in the foot that opens a menu, once the menu has done its job. */
  function backTo(which: Menu) {
    foot.current?.querySelector<HTMLElement>(`[data-menu="${which}"]`)?.focus();
  }

  /** The keys start on the manager in use where the setup shows (its pill, else its chip or All), else on the search field. */
  function focusStart() {
    const at = panel.current;
    (at?.querySelector<HTMLElement>('.mp-mgr-pill[aria-pressed="true"]') ?? at?.querySelector<HTMLElement>(".mp-mgr, .mp-mgr-all, .mp-search input"))?.focus();
  }

  useEffect(() => {
    if (!open) return;
    focusStart();
    // A menu of the panel's drawn over the page (data-picker), as a worker's model menu is, is still the panel.
    const onDown = (event: MouseEvent) => {
      const target = event.target as Element | null;
      if (wrap.current?.contains(target) || target?.closest?.("[data-picker]")) return;
      close(false);
    };
    document.addEventListener("mousedown", onDown);
    return () => document.removeEventListener("mousedown", onDown);
  }, [open]);

  // Placed before it is drawn, and again if the window or the composer changes size while it is open.
  useLayoutEffect(() => {
    const at = wrap.current;
    if (!open || !at) return;
    const measure = () => {
      const now = placeFor(at);
      setPlace((was) => (samePlace(was, now) ? was : now));
    };
    measure();
    window.addEventListener("resize", measure);
    // A pane opening beside the thread narrows the composer without resizing the window.
    const watch = new ResizeObserver(measure);
    const box = at.closest(".composer");
    if (box) watch.observe(box);
    return () => {
      window.removeEventListener("resize", measure);
      watch.disconnect();
    };
  }, [open]);

  // A menu opens on what is picked in it, so the arrow keys go on from there.
  useEffect(() => {
    if (menu) foot.current?.querySelector<HTMLElement>('[role="menu"] [aria-checked="true"]')?.focus();
  }, [menu]);

  // The toast goes after a moment, unless it is being renamed in.
  useEffect(() => {
    if (!kept || kept.renaming) return;
    const t = setTimeout(() => setKept(null), 4000);
    return () => clearTimeout(t);
  }, [kept]);

  const q = query.trim().toLowerCase();
  const active = cursor ?? (q ? 0 : null);

  useEffect(() => {
    if (active === null) return;
    list.current?.querySelector(`[data-row="${active}"]`)?.scrollIntoView({ block: "nearest" });
  }, [active]);

  // Everything beside and below the list (reasoning, speed, access) is the agent in use's own.
  const mine = offered[agent] ?? null;
  if (!mine) return null;
  const picked = picks[agent] ?? NOTHING_PICKED;
  const model = pickedModel(picked, mine);
  if (!model) return null;

  const agentList = agents?.length ? agents : FALLBACK_AGENTS;
  const nameOf = (id: string) => agentList.find((a) => a.id === id)?.name ?? AGENT_NAMES[id] ?? id;
  const modelsOf = (id: string): ModelOption[] => offered[id]?.models ?? [];
  const usable = (a: AgentStatus) => a.supported && a.installed && a.signedIn !== false && modelsOf(a.id).length > 0;
  const inUse = (agentId: string, m: ModelOption) => agentId === agent && m.value === model.value;
  const leading = Boolean(ruddy);
  /** Ruddy's list is showing, or being searched: a model picked now is one that leads. */
  const leads = tab === RUDDY;
  /** Ruddy's tab shows the manager over the workers, not the manager's model list. */
  const setupShown = Boolean(teamBox) && tab === RUDDY && !leadView && !q;
  const team = teamBox ? (teamBox.draft ?? startingTeam(teamBox.setup)) : null;
  /** The workers Ruddy may ask, and whether they are not the usual ones: the chip shows both while Ruddy leads. */
  const workers = team && teamBox ? (teamBox.setup.agents ?? []).filter((a) => memberOf(team, a.id).on) : [];
  const teamChanged = Boolean(team && teamBox && !sameTeam(team, teamBox.setup.usual));
  const askableIds = teamBox ? (teamBox.setup.agents ?? []).map((a) => a.id) : [];
  /** The Starred tab lists the Manager setups over the models, where a message can take a team. */
  const shownSetups = tab === "starred" && !q && teamBox ? setups : [];
  const setupCount = shownSetups.length;
  /** The agents whose models can lead, for the manager's list's filter; one no longer ready shows them all. */
  const leadAgents = agentList.filter(usable);
  const filterOn = leads && !q && leadAgents.some((a) => a.id === leadFilter) ? leadFilter : "all";
  const row = (agentId: string, m: ModelOption, opts: { older?: boolean; logo?: boolean; sub?: string } = {}): Row => ({
    key: modelKey(agentId, m.value),
    agentId,
    model: m,
    label: m.value === null ? "Default model" : m.name,
    sub: opts.sub ?? "",
    older: Boolean(opts.older),
    showLogo: Boolean(opts.logo),
  });

  // What the list shows: search results, starred models, or one agent's models.
  const sections: Section[] = [];
  let blocked: AgentStatus | null = null;
  if (q) {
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
  } else if (tab === RUDDY) {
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
  } else {
    const a = agentList.find((one) => one.id === tab) ?? agentList[0];
    const all = modelsOf(a.id);
    if (!usable(a) || !all.length) {
      blocked = a;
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
        rows: [
          ...all.filter((m) => !older.includes(m)).map((m) => row(a.id, m)),
          ...shown.map((m) => row(a.id, m, { older: true })),
        ],
        fold: older.length && (olderOpen || hidden > 0) ? { open: olderOpen, hidden } : null,
      });
    }
  }
  const flat = sections.flatMap((s) => s.rows);
  const indexOf = new Map(flat.map((r, i) => [r, i]));

  const levels = model.efforts;
  const effort = picked.effort && levels.includes(picked.effort) ? picked.effort : null;
  const fast = picked.speed === "fast" && model.fast;
  const modes = modesFor(model, mine);
  const mode = modes.find((m) => m.value === (picked.mode ?? mine.defaultMode)) ?? modes[0];
  const risky = Boolean(mode?.risky);
  const modelLabel = model.value === null ? "Default model" : model.name;
  const effortText = effort ? levelName(effort) : "Default";
  const chipText = effort ? `${modelLabel} · ${levelName(effort)}` : modelLabel;
  // The mode has a button of its own beside the box's +, so the chip is the model and its level alone.
  const chipLabel = [
    leading ? "Ruddy" : null,
    chipText,
    fast ? "fast" : null,
    leading && teamBox ? `workers: ${workers.length ? workers.map((a) => a.name).join(", ") : "none"}` : null,
    leading && teamChanged ? "not the usual ones" : null,
  ]
    .filter(Boolean)
    .join(", ");
  const narrow = place?.narrow ?? false;

  /** The Manager as it is now, as a starred setup keeps it. */
  const nowLead: SetupLead = { agent, model: model.value, effort, speed: fast ? "fast" : null, mode: mode?.value ?? null };
  const matching = leading && team ? (setups.find((one) => sameSetup(one, nowLead, team, askableIds)) ?? null) : null;
  /** In the Starred tab while Ruddy leads: the Manager's column and switches beside and under the list. */
  const starMgr = tab === "starred" && !q && leading && Boolean(teamBox && team);
  /** The manager in use, as a pin keeps it. */
  const nowPin: PinnedManager = { agent, model: model.value, effort };
  /** A pin can be used while its agent is ready, still offers its model, and still supports its level. */
  const pinReady = (p: PinnedManager) => {
    const a = agentList.find((x) => x.id === p.agent);
    const m = a && usable(a) ? modelsOf(p.agent).find((x) => x.value === p.model) : undefined;
    return Boolean(m && (!p.effort || m.efforts.includes(p.effort)));
  };
  const readyPins = pins.filter(pinReady);
  const pinOn = (p: PinnedManager) => leading && samePin(p, nowPin);
  const nowPinned = isPinned(pins, nowPin);
  /** The manager's list puts the pins over the models while it is not searched or filtered. */
  const shownPins = leads && !q && filterOn === "all" ? readyPins : [];
  const pinCount = shownPins.length;
  /** The manager in use is checked on its pin, and so not again on its model's row. */
  const pinShowsOn = shownPins.some(pinOn);
  /** Rows before the models: the Starred tab's setups or the manager's list's pins (never both). */
  const before = setupCount + pinCount;
  /** Rows as the arrows and ⌘1–9 count them: setups or pins first, then the models. */
  const total = before + flat.length;
  /** A setup can be used while its Manager's agent is ready and has listed its models. */
  const setupReady = (one: StarredSetup) => {
    const a = agentList.find((x) => x.id === one.lead.agent);
    return Boolean(a && usable(a) && offered[one.lead.agent]);
  };

  const change = (next: Partial<RunOptions>) => onPick(agent, fit({ ...picked, ...next }, mine), false);

  /** Picks a model. Its agent keeps the reasoning, speed and access it had, where they still fit. */
  function choose(target: Row, byKeyboard: boolean) {
    const theirs = offered[target.agentId];
    if (!theirs) return;
    const before = picks[target.agentId] ?? NOTHING_PICKED;
    const next = fit({ ...before, model: target.model.value }, theirs);
    onPick(target.agentId, leads ? { ...next, ruddy: true } : next, true);
    if (byKeyboard) close(true);
  }

  /** Stars the Manager and Workers as they are, or unstars the setup they already are. */
  function starSetup() {
    if (!leading || !team) return;
    if (matching) {
      setSetups(removeStarredSetup(matching.id));
      setKept(null);
      return;
    }
    const name = defaultSetupName(modelLabel, workers.length, starredSetups());
    // Kept as the Ruddy tab shows it: an agent switched off in Settings, or not ready, is not one of its Workers.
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

  /** A row by its number: a setup of the Starred tab or a pin of the manager's list, then the models. */
  function pickAt(i: number, byKeyboard: boolean) {
    if (i < setupCount) {
      if (applySetup(shownSetups[i]) && byKeyboard) close(true);
      return;
    }
    if (i < before) {
      if (applyPin(shownPins[i - setupCount]) && byKeyboard) close(true);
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
    if (r.agentId === agent && r.model.value === model?.value) return nowPin;
    const was = picks[r.agentId];
    const keptLevel = was?.model === r.model.value ? was.effort : levelFor(r.agentId, r.model.value);
    const level = keptLevel && r.model.efforts.includes(keptLevel) ? keptLevel : null;
    return { agent: r.agentId, model: r.model.value, effort: level };
  }

  /** The manager's model list, from the Starred tab's Manager column. */
  function openLeads() {
    setTab(RUDDY);
    showLeads(true);
  }

  /** Into the manager's model list, or back to the setup, with the keys on what leads there. */
  function showLeads(on: boolean) {
    setLeadView(on);
    setQuery("");
    setCursor(null);
    setMenu(null);
    setKept(null);
    setRenaming(null);
    setLeadFilter("all");
    requestAnimationFrame(() => (on ? panel.current?.querySelector<HTMLElement>(".mp-search input")?.focus() : focusStart()));
  }

  function toggle() {
    if (open) {
      close(false);
    } else {
      // The panel opens on the agent in use, or on Ruddy when it leads.
      setTab(leading ? RUDDY : agent);
      setStarred(starredModels());
      setSetups(starredSetups());
      setPins(pinnedManagers());
      setOpen(true);
    }
  }

  function showTab(id: string) {
    setTab(id);
    setLeadView(false);
    setLeadFilter("all");
    setQuery("");
    setCursor(null);
    setMenu(null);
    setKept(null);
    setRenaming(null);
  }

  function onKeyDown(event: KeyboardEvent<HTMLElement>) {
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      if (menu) {
        backTo(menu);
        setMenu(null);
      } else if (query) {
        setQuery("");
        setCursor(null);
      } else if (leadView && tab === RUDDY && teamBox) showLeads(false);
      else close(true);
      return;
    }
    const target = event.target as HTMLElement;
    const upDown = event.key === "ArrowDown" || event.key === "ArrowUp";
    // In a menu, the arrows go through its items.
    const inMenu = target.closest<HTMLElement>('[role="menu"]');
    if (inMenu && upDown) {
      event.preventDefault();
      const items = [...inMenu.querySelectorAll<HTMLElement>('[role="menuitemradio"]')];
      const at = items.indexOf(target);
      const step = event.key === "ArrowDown" ? 1 : -1;
      items[at < 0 ? (step > 0 ? 0 : items.length - 1) : (at + step + items.length) % items.length]?.focus();
      return;
    }
    // In the reasoning column, they pick the level above or below, as in any group of radio buttons.
    const inLevels = target.closest<HTMLElement>('[role="radiogroup"]');
    if (inLevels && (upDown || event.key === "ArrowLeft" || event.key === "ArrowRight")) {
      event.preventDefault();
      const radios = [...inLevels.querySelectorAll<HTMLElement>('[role="radio"]')];
      const step = event.key === "ArrowDown" || event.key === "ArrowRight" ? 1 : -1;
      const next = radios[(radios.indexOf(target) + step + radios.length) % radios.length];
      next?.focus();
      next?.click();
      return;
    }
    // The setup has no list of models to move through or pick by number: its own groups take the arrows.
    if (setupShown) return;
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
      setCursor((from + step + total) % total);
      return;
    }
    // Enter picks the highlighted row while typing; on a button it presses that button as usual.
    if (event.key === "Enter" && target === search.current && active !== null && active < total) {
      event.preventDefault();
      pickAt(active, true);
    }
  }

  /** Default and the model's levels: the reasoning column's radio buttons, or the narrow panel's menu. */
  const levelChoices = (inMenu: boolean) =>
    [null, ...levels].map((level) => {
      const on = level === effort;
      return (
        <button
          key={level ?? ""}
          type="button"
          role={inMenu ? "menuitemradio" : "radio"}
          aria-checked={on}
          // A group of radio buttons is one stop for Tab; the arrows move within it.
          tabIndex={inMenu || on ? undefined : -1}
          className="mp-level"
          title={level ? undefined : `Uses your own setting in ${nameOf(agent)}`}
          onClick={() => {
            change({ effort: level });
            if (inMenu) {
              setMenu(null);
              backTo("reasoning");
            }
          }}
        >
          <span className="name">{level ? levelName(level) : "Default"}</span>
          {on && <Icon name="check" small />}
        </button>
      );
    });

  /** Why an agent's models are not listed, and the button that leads to putting it right in Settings. */
  const blockedText = (a: AgentStatus): { title: string; body: string; action: string | null } => {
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
    // Signed in, and still nothing listed: it is being asked, or it did not answer.
    return {
      title: `${a.name} has not listed its models yet`,
      body: "Ruddy asks when it starts. Check again from Settings if they do not show up.",
      action: "Open Settings",
    };
  };
  /** The manager's model and its level: it opens the manager's model list. Until Ruddy leads, none is picked. */
  const managerChip = (
    <button
      type="button"
      className="mp-mgr"
      data-picked={leading}
      aria-haspopup="dialog"
      aria-label={`The manager’s model and reasoning: ${leading ? chipText : "none picked"}${leading && fast ? ", fast" : ""}`}
      title="The manager’s model and reasoning"
      onClick={() => showLeads(true)}
    >
      {leading && <AgentLogo agent={agent} size={14} />}
      <span className="mp-mgr-name">{leading ? modelLabel : "Choose a model"}</span>
      {leading && effort && <span className="level">{levelName(effort)}</span>}
      {leading && fast && <Glyph name="bolt" size={12} filled />}
      <Icon name="down" small />
    </button>
  );

  /** A pin's model name and level, as its pill and row show them. */
  const pinLabel = (p: PinnedManager) => {
    const name = p.model === null ? "Default model" : (modelsOf(p.agent).find((m) => m.value === p.model)?.name ?? p.model);
    return { name, level: p.effort ? levelName(p.effort) : null };
  };

  /**
   * The Manager row (A of the manager-presets mocks): the pinned managers as pills, one click each,
   * the manager in use first when it is not one of them; All opens the manager's model list. With
   * nothing pinned, the manager's chip as before.
   */
  const pillCombos = readyPins.length ? (leading && !isPinned(readyPins, nowPin) ? [nowPin, ...readyPins] : readyPins) : [];
  const managerRow = pillCombos.length ? (
    <>
      <PillStrip activeKey={leading ? `${agent}\n${model.value ?? ""}\n${effort ?? ""}` : null} count={pillCombos.length}>
        {pillCombos.map((p) => {
          const on = pinOn(p);
          const { name, level } = pinLabel(p);
          const pinned = isPinned(readyPins, p);
          return (
            <button
              key={`${p.agent}\n${p.model ?? ""}\n${p.effort ?? ""}`}
              type="button"
              className="mp-mgr-pill"
              aria-pressed={on}
              aria-label={`${name}${level ? ` ${level}` : ""}, ${nameOf(p.agent)}${pinned ? "" : ", not pinned"}`}
              title={`${nameOf(p.agent)} · ${name}${level ? ` · ${level}` : ""}`}
              onClick={() => {
                if (!on) applyPin(p);
              }}
            >
              <AgentLogo agent={p.agent} size={13} />
              <span className="mp-mgr-pill-name">{name}</span>
              {level && <span className="level">{level}</span>}
              {on && fast && <Glyph name="bolt" size={11} filled />}
            </button>
          );
        })}
      </PillStrip>
      <button
        type="button"
        className="mp-mgr-all"
        aria-haspopup="dialog"
        aria-label="All models for the manager"
        title="All models, and pinned managers"
        onClick={() => showLeads(true)}
      >
        All
        <Icon name="down" small />
      </button>
    </>
  ) : (
    managerChip
  );

  /** Pin or unpin the manager as it is now: at the foot of the reasoning column, or in a narrow panel's foot. */
  const pinButton = (inFoot: boolean) => (
    <button
      type="button"
      className={inFoot ? "mp-foot-btn mp-pin-foot" : "mp-pin-combo"}
      aria-pressed={nowPinned}
      aria-label={`${nowPinned ? "Unpin" : "Pin"} ${chipText}, ${nameOf(agent)}, as a manager`}
      title={`${nameOf(agent)} · ${chipText}`}
      onClick={() => togglePin(nowPin)}
    >
      <Glyph name="star" size={inFoot ? 13 : 14} filled={nowPinned} />
      {inFoot ? (nowPinned ? "Pinned" : "Pin") : nowPinned ? "Pinned manager" : "Pin this combo"}
    </button>
  );

  /** Over the manager's models: All, then the mark of each agent that can lead. */
  const filterTabs = leads && !q && leadAgents.length > 1 && (
    <div className="mp-agent-tabs" role="group" aria-label="Show models of">
      <button
        type="button"
        className="mp-atab"
        aria-pressed={filterOn === "all"}
        onClick={() => {
          setLeadFilter("all");
          setCursor(null);
        }}
      >
        All
      </button>
      {leadAgents.map((a) => (
        <button
          key={a.id}
          type="button"
          className="mp-atab"
          aria-pressed={filterOn === a.id}
          aria-label={a.name}
          title={a.name}
          onClick={() => {
            setLeadFilter(a.id);
            setOlderOpen(false);
            setCursor(null);
          }}
        >
          <AgentLogo agent={a.id} size={14} />
        </button>
      ))}
    </div>
  );

  /** The manager's list's pinned managers, over its models: one row each, numbered first. */
  const pinSection = pinCount > 0 && (
    <div className="mp-sec">
      <div className="mp-sec-head">
        <span>Pinned managers</span>
        <span className="n">{pinCount}</span>
      </div>
      {shownPins.map((p, k) => {
        const i = setupCount + k;
        const on = pinOn(p);
        const jump = i < 9 ? i + 1 : null;
        const { name, level } = pinLabel(p);
        return (
          <div className="mp-row mp-pin-row" key={`${p.agent}\n${p.model ?? ""}\n${p.effort ?? ""}`} data-row={i} data-on={on} data-cursor={i === active}>
            <button
              type="button"
              className="mp-pick"
              aria-pressed={on}
              aria-keyshortcuts={jump ? `Meta+${jump}` : undefined}
              aria-label={`${name}${level ? ` ${level}` : ""}, ${nameOf(p.agent)}`}
              onClick={() => pickAt(i, false)}
            >
              <AgentLogo agent={p.agent} size={14} />
              <span className="mp-name">{name}</span>
              {level && <span className="mp-lv-badge">{level}</span>}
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

  /** The star at the end of the Manager row: keeps the Manager and Workers as they are. */
  const setupStar = teamBox ? (
    <button
      type="button"
      className="mp-starbtn mp-setup-star"
      aria-pressed={Boolean(matching)}
      aria-disabled={!leading || !team || undefined}
      aria-label={matching ? `Unstar ${matching.name}` : "Star this Manager setup"}
      title={!leading ? "Pick the Manager’s model first" : matching ? `Unstar “${matching.name}”` : "Star this Manager setup"}
      onClick={starSetup}
    >
      <Glyph name="star" size={14} filled={Boolean(matching)} />
    </button>
  ) : null;

  /** Said for a moment over the foot once a setup is starred, with Rename in place. */
  const keptSetup = kept ? setups.find((one) => one.id === kept.id) : undefined;
  const toast = kept && keptSetup && (
    <div className="mp-toast" role="status">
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
          <span className="mp-toast-text">Kept as “{keptSetup.name}”</span>
          <button type="button" onClick={() => setKept({ id: keptSetup.id, renaming: true })}>
            Rename
          </button>
        </>
      )}
    </div>
  );

  /** The Starred tab's Manager setups: the duck, name, Manager, Workers and Answers requests of each. */
  const setupSection = setupCount > 0 && (
    <div className="mp-sec">
      <div className="mp-sec-head">
        <span>Manager setups</span>
        <span className="n">{setupCount}</span>
      </div>
      {shownSetups.map((one, i) => {
        const ready = setupReady(one);
        const on = matching?.id === one.id;
        const jump = i < 9 ? i + 1 : null;
        const theirs = offered[one.lead.agent];
        const leadName =
          one.lead.model === null ? "Default model" : (theirs?.models.find((m) => m.value === one.lead.model)?.name ?? one.lead.model);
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
          <div
            className="mp-row mp-setup-row"
            key={one.id}
            data-row={i}
            data-on={on}
            data-cursor={i === active}
            data-off={!ready || undefined}
          >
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
                title={ready ? undefined : `${nameOf(one.lead.agent)} is not available`}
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
              aria-label={`Open ${one.name} in Ruddy’s tab`}
              title="Open in Ruddy tab"
              disabled={!ready}
              onClick={() => {
                if (applySetup(one)) showTab(RUDDY);
              }}
            >
              <Icon name="sliders" small />
            </button>
            <button
              type="button"
              className="mp-iconbtn mp-hov"
              aria-label={`Rename ${one.name}`}
              title="Rename"
              onClick={() => setRenaming(one.id)}
            >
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

  return (
    <div className="mp-wrap" ref={wrap}>
      <button
        ref={chip}
        type="button"
        className="mp-chip"
        aria-haspopup="dialog"
        aria-expanded={open}
        aria-label={`Model and reasoning: ${chipLabel}`}
        title={chipLabel}
        onClick={toggle}
      >
        {/* The duck says Ruddy leads; the words are the model and its level, the level in grey. */}
        {leading ? <Logo cell={1} /> : <AgentLogo agent={agent} size={18} />}
        <span className="label">
          {modelLabel}
          {effort && <span className="level">{levelName(effort)}</span>}
        </span>
        {fast && <Glyph name="bolt" size={14} filled />}
        {leading && teamBox && workers.length > 0 && (
          <span className="mp-marks" aria-hidden="true">
            {workers.map((a) => (
              <AgentLogo key={a.id} agent={a.id} size={13} />
            ))}
            {workers.length > 1 && <span className="mp-count">+{workers.length - 1}</span>}
          </span>
        )}
        {leading && teamChanged && <span className="team-dot" />}
        <Icon name={open ? "down" : "up"} small />
      </button>

      {open && (
        <section
          ref={panel}
          className={["mp", place?.below ? "below" : "", narrow ? "narrow" : "", tab === RUDDY && teamBox ? "setup" : ""]
            .filter(Boolean)
            .join(" ")}
          style={place ? { maxHeight: place.height } : undefined}
          role="dialog"
          aria-label={tab === RUDDY && teamBox ? "Manager and workers" : "Model and reasoning"}
          onKeyDown={onKeyDown}
        >
          {startsNewThread && threadAgent && (
            <div className="mp-notice" role="status">
              <span>Sending will start a new thread with {leading ? "Ruddy" : nameOf(agent)}.</span>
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

          <div className="mp-body">
            <nav className="mp-rail" aria-label="Agents">
              <button
                type="button"
                className="mp-agent"
                aria-pressed={!q && tab === "starred"}
                aria-label={teamBox ? "Starred" : "Starred models"}
                title={teamBox ? "Starred" : "Starred models"}
                onClick={() => showTab("starred")}
              >
                <Glyph name="star" size={15} filled />
              </button>
              <button
                type="button"
                className="mp-agent"
                // Its list is searched in place, so it stays picked while it is.
                aria-pressed={leads}
                aria-label={teamBox ? "Ruddy: manager and workers" : "Ruddy"}
                title="Ruddy"
                onClick={() => showTab(RUDDY)}
              >
                <Logo cell={1} />
              </button>
              {agentList.map((a) => (
                <button
                  key={a.id}
                  type="button"
                  className={usable(a) ? "mp-agent" : "mp-agent off"}
                  aria-pressed={!q && tab === a.id}
                  aria-label={usable(a) ? a.name : `${a.name}, not available`}
                  title={a.name}
                  onClick={() => showTab(a.id)}
                >
                  <AgentLogo agent={a.id} size={18} />
                  {!usable(a) && <span className="mp-unavailable" aria-hidden="true" />}
                </button>
              ))}
            </nav>

            {setupShown && teamBox && (
              <TeamControl
                setup={teamBox.setup}
                draft={teamBox.draft}
                once={teamBox.once}
                onDraft={teamBox.onDraft}
                onOnce={teamBox.onOnce}
                manager={managerRow}
                managerExtra={setupStar}
                lead={leading ? { agent, model: model.value, name: modelLabel, mode: picked.mode } : null}
                message={teamBox.message ?? ""}
                foot={footBox}
                narrow={narrow}
                onApply={teamBox.onApply}
                onDone={() => close(true)}
              />
            )}

            {!setupShown && (
            <div className="mp-models">
              {leadView && tab === RUDDY && teamBox && team && (
                <div className="mp-lead-head">
                  <button type="button" className="mp-back" aria-label="Back to manager and workers" title="Back" onClick={() => showLeads(false)}>
                    <Icon name="back" small />
                  </button>
                  <Logo cell={1} />
                  <h2>Manager’s model</h2>
                </div>
              )}
              <label className={q ? "mp-search on" : "mp-search"}>
                <Icon name="search" small />
                <input
                  ref={search}
                  type="text"
                  value={query}
                  placeholder={
                    leads && teamBox
                      ? "Search models"
                      : leads
                      ? "Search lead models"
                      : !q && modelsOf(tab).length > 0
                        ? `Search ${modelsOf(tab).length} ${nameOf(tab)} models`
                        : "Search all models"
                  }
                  aria-label={leads ? (teamBox ? "Search models for the manager" : "Search lead models") : "Search models"}
                  onChange={(event) => {
                    setQuery(event.target.value);
                    setRenaming(null);
                    setCursor(null);
                  }}
                />
                {q && (
                  <button
                    type="button"
                    className="mp-clear"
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
              {filterTabs}

              <div className="mp-list" ref={list} role={leads ? "group" : undefined} aria-label={leads ? (teamBox ? "The manager’s model" : "The model that leads") : undefined}>
                {blocked && (
                  <div className="mp-blocked">
                    <h3>{blockedText(blocked).title}</h3>
                    <p>{blockedText(blocked).body}</p>
                    {blockedText(blocked).action && onSettings && (
                      <button
                        type="button"
                        className="set-btn primary tap"
                        onClick={() => {
                          close(false);
                          // An agent that runs on providers is put right on their page.
                          if (blocked?.providers && blocked.installed) openPiProviders();
                          onSettings();
                        }}
                      >
                        {blockedText(blocked).action}
                      </button>
                    )}
                  </div>
                )}
                {setupSection}
                {pinSection}
                {sections.map((section) => (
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
                      const jump = i >= 0 && i < 9 ? i + 1 : null;
                      return (
                        <div className="mp-row" key={`${section.id}-${r.key}`} data-row={i} data-on={on} data-cursor={i === active}>
                          <button
                            type="button"
                            className="mp-pick"
                            aria-pressed={on}
                            aria-keyshortcuts={jump ? `Meta+${jump}` : undefined}
                            // What the model is for shows on hover; the row keeps to one line.
                            title={r.model.description || undefined}
                            // The mark stands for the agent; said aloud, it is named.
                            aria-label={leads ? `${r.label}, ${nameOf(r.agentId)}` : undefined}
                            onClick={() => choose(r, false)}
                          >
                            {r.showLogo && <AgentLogo agent={r.agentId} size={14} />}
                            <span className="mp-name">{r.label}</span>
                            {r.sub && <span className="mp-sub">{r.sub}</span>}
                            {r.older && <span className="mp-older">older</span>}
                            <span className="mp-fill" />
                            {on && <Icon name="check" small />}
                          </button>
                          {/* A star keeps a model; in the manager's list it pins the model, with its level, as a manager. */}
                          {rowPin ? (
                            <button
                              type="button"
                              className="mp-starbtn"
                              aria-pressed={isStarred}
                              aria-label={`${isStarred ? "Unpin" : "Pin"} ${r.label}${rowPin.effort ? ` ${levelName(rowPin.effort)}` : ""} as a manager`}
                              title={`${isStarred ? "Unpin" : "Pin"} with ${rowPin.effort ? levelName(rowPin.effort) : "Default"} reasoning`}
                              onClick={() => togglePin(rowPin)}
                            >
                              <Glyph name="star" size={14} filled={isStarred} />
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
                          <kbd className="mp-kbd" aria-hidden="true">
                            {jump ? keys(`⌘${jump}`) : ""}
                          </kbd>
                        </div>
                      );
                    })}
                    {section.fold && (
                      <button
                        type="button"
                        className="mp-fold"
                        aria-expanded={section.fold.open}
                        onClick={() => setOlderOpen(!section.fold?.open)}
                      >
                        <Icon name={section.fold.open ? "up" : "down"} small />
                        {section.fold.open
                          ? "Hide older models"
                          : `Show ${section.fold.hidden} older model${section.fold.hidden === 1 ? "" : "s"}`}
                      </button>
                    )}
                  </div>
                ))}
                {!q && !blocked && onSettings && agentList.find((one) => one.id === tab)?.providers && (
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
                {!blocked && !flat.length && !setupCount && (
                  <p className="mp-empty">
                    {q
                      ? `No models match “${query.trim()}”.`
                      : leads
                        ? "No agent is ready to lead."
                        : teamBox
                          ? "Star a model, or a Manager setup in Ruddy’s tab."
                          : "Star a model to keep it here."}
                  </p>
                )}
              </div>
            </div>
            )}

            {!narrow && !setupShown && starMgr && (
              <div className="mp-levels mp-mgr-side">
                <div className="mp-levels-head">
                  <h3>Manager</h3>
                  <button
                    type="button"
                    className="mp-iconbtn"
                    aria-label="Manager and workers in Ruddy’s tab"
                    title="Open in Ruddy tab"
                    onClick={() => showTab(RUDDY)}
                  >
                    <Icon name="sliders" small />
                  </button>
                </div>
                <button
                  type="button"
                  className="mp-side-mgr"
                  aria-haspopup="dialog"
                  aria-label={`The manager’s model: ${modelLabel}`}
                  title="The manager’s model"
                  onClick={openLeads}
                >
                  <Logo cell={1} />
                  <AgentLogo agent={agent} size={13} />
                  <span className="mp-side-mgr-name">{modelLabel}</span>
                  <Icon name="down" small />
                </button>
                <div className="mp-side-sub">Reasoning</div>
                {levels.length > 0 ? (
                  <div className="mp-level-list" role="radiogroup" aria-label={`Reasoning for ${modelLabel}`}>
                    {levelChoices(false)}
                  </div>
                ) : (
                  <p className="mp-none">{modelLabel} has no reasoning levels.</p>
                )}
              </div>
            )}

            {!narrow && !setupShown && !starMgr && (
              <div className="mp-levels">
                <div className="mp-levels-head">
                  <h3>Reasoning</h3>
                  <span className="of">{modelLabel}</span>
                </div>
                {levels.length > 0 ? (
                  <div className="mp-level-list" role="radiogroup" aria-label={`Reasoning for ${modelLabel}`}>
                    {levelChoices(false)}
                  </div>
                ) : (
                  <p className="mp-none">{modelLabel} has no reasoning levels.</p>
                )}
                {leads && <div className="mp-pin-box">{pinButton(false)}</div>}
              </div>
            )}
          </div>

          {toast}

          <div className="mp-foot" ref={foot}>
            {narrow && !setupShown && levels.length > 0 && (
              <button
                type="button"
                className="mp-foot-btn"
                data-menu="reasoning"
                aria-haspopup="menu"
                aria-expanded={menu === "reasoning"}
                aria-label={`Reasoning: ${effortText}`}
                title="Reasoning"
                onClick={() => setMenu(menu === "reasoning" ? null : "reasoning")}
              >
                <Glyph name="gauge" size={15} />
                {effortText}
                <Icon name={menu === "reasoning" ? "down" : "up"} small />
              </button>
            )}
            {/* A narrow manager's list has no reasoning column: pinning the manager is in the foot. */}
            {narrow && leads && !setupShown && pinButton(true)}
            {/* In the setup, beside its own switches, Fast is one button so the foot stays one line. */}
            {model.fast &&
              (narrow || setupShown || starMgr ? (
                <button
                  type="button"
                  className="mp-foot-btn mp-fast"
                  aria-pressed={fast}
                  onClick={() => change({ speed: fast ? null : "fast" })}
                >
                  <Glyph name="bolt" size={13} filled />
                  Fast
                </button>
              ) : (
                <div className="mp-speed" role="group" aria-label="Speed">
                  <button type="button" aria-pressed={!fast} onClick={() => change({ speed: null })}>
                    Standard
                  </button>
                  <button type="button" aria-pressed={fast} onClick={() => change({ speed: "fast" })}>
                    <Glyph name="bolt" size={12} filled />
                    Fast
                  </button>
                </div>
              ))}
            {/* In the Starred tab while Ruddy leads: whether it answers requests, as in Ruddy's tab. */}
            {starMgr && team && teamBox && (
              <button
                type="button"
                className="mp-foot-btn mp-answers"
                role="switch"
                aria-checked={answersOf(team)}
                aria-label="Answers requests"
                title={ANSWERS_TITLE}
                onClick={() => {
                  const next = { ...team, answers: !answersOf(team) };
                  teamBox.onDraft(sameTeam(next, startingTeam(teamBox.setup)) ? null : next);
                }}
              >
                <span className="mp-mini-switch" aria-hidden="true" />
                {narrow ? "Answers" : "Answers requests"}
              </button>
            )}
            {/* The setup's Only this message and Advanced, between the manager's speed and its access. */}
            {setupShown && <span className="mp-slot" ref={footSlot} />}
            {mode && (
              <button
                type="button"
                className={risky ? "mp-foot-btn mp-access risky" : "mp-foot-btn mp-access"}
                data-menu="access"
                aria-haspopup="menu"
                aria-expanded={menu === "access"}
                onClick={() => setMenu(menu === "access" ? null : "access")}
              >
                <ModeIcon mode={mode} small />
                {mode.name}
                <Icon name={menu === "access" ? "down" : "up"} small />
              </button>
            )}
            {narrow && menu === "reasoning" && levels.length > 0 && (
              <div
                className="mp-menu reasoning"
                role="menu"
                aria-label={`Reasoning for ${modelLabel}`}
              >
                <div className="mp-menu-head">
                  <span>Reasoning</span>
                  <span className="of">{modelLabel}</span>
                </div>
                {levelChoices(true)}
              </div>
            )}
            {menu === "access" && (
              <div
                className="mp-menu access"
                role="menu"
                aria-label={`What ${nameOf(agent)} may do without asking`}
              >
                {modes.map((m) => (
                  <button
                    key={m.value}
                    type="button"
                    role="menuitemradio"
                    aria-checked={m.value === mode?.value}
                    className={m.risky ? "mp-mode risky" : "mp-mode"}
                    onClick={() => {
                      change({ mode: m.value });
                      setMenu(null);
                      backTo("access");
                    }}
                  >
                    <ModeIcon mode={m} />
                    <span className="name">{m.name}</span>
                    {m.value === mode?.value && <Icon name="check" small />}
                  </button>
                ))}
              </div>
            )}
          </div>
        </section>
      )}
    </div>
  );
}
