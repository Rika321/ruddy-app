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
import { openPiProviders } from "../lib/pi";
import { ANSWERS_TITLE, answersOf, memberOf, sameTeam } from "../lib/team";
import { TeamBoxContext } from "../lib/teamBox";
import type { AgentOptions, AgentStatus, ModelOption, RunOptions } from "../lib/types";
import { AgentLogo } from "./AgentLogo";
import { Icon } from "./Icon";
import { Logo } from "./Logo";
import { TeamControl } from "./TeamPanel";
import "../manager.css";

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
  onPick(agent: string, next: RunOptions, chose: boolean): void;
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

type GlyphName = "star" | "bolt" | "shield" | "shieldOff" | "gauge";

function Glyph({ name, size = 16, filled }: { name: GlyphName; size?: number; filled?: boolean }) {
  const shield = <path d="M12 3 5 6v6c0 4.5 3 7.5 7 9 4-1.5 7-4.5 7-9V6z" />;
  const shapes: Record<GlyphName, ReactNode> = {
    star: <path d="m12 3 2.7 5.6 6.1.9-4.4 4.3 1 6.1L12 17l-5.4 2.9 1-6.1-4.4-4.3 6.1-.9z" />,
    bolt: <path d="M13 2 4 14h7l-1 8 9-12h-7z" />,
    shield,
    shieldOff: (
      <>
        {shield}
        <path d="m3 3 18 18" />
      </>
    ),
    gauge: (
      <>
        <path d="M4 17a8 8 0 1 1 16 0" />
        <path d="m12 17 3.5-4.5" />
      </>
    ),
  };
  return (
    <svg
      className="glyph"
      viewBox="0 0 24 24"
      width={size}
      height={size}
      fill={filled ? "currentColor" : "none"}
      stroke="currentColor"
      strokeWidth="2"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      {shapes[name]}
    </svg>
  );
}

function levelName(level: string): string {
  return EFFORT_NAMES[level] ?? level;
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

  useEffect(() => {
    if (!open) return;
    // The manager's chip where the setup shows, else the search field.
    panel.current?.querySelector<HTMLElement>(".mp-mgr, .mp-search input")?.focus();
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
  const team = teamBox ? (teamBox.draft ?? teamBox.setup.own ?? teamBox.setup.usual) : null;
  /** The workers Ruddy may ask, and whether they are not the usual ones: the chip shows both while Ruddy leads. */
  const workers = team && teamBox ? (teamBox.setup.agents ?? []).filter((a) => memberOf(team, a.id).on) : [];
  const teamChanged = Boolean(team && teamBox && !sameTeam(team, teamBox.setup.usual));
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
      if (!usable(a)) continue;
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
    if (rows.length) sections.push({ id: "starred", title: null, count: "", logo: null, rows, fold: null });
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

  /** Into the manager's model list, or back to the setup, with the keys on what leads there. */
  function showLeads(on: boolean) {
    setLeadView(on);
    setQuery("");
    setCursor(null);
    setMenu(null);
    requestAnimationFrame(() => panel.current?.querySelector<HTMLElement>(on ? ".mp-search input" : ".mp-mgr")?.focus());
  }

  function toggle() {
    if (open) {
      close(false);
    } else {
      // The panel opens on the agent in use, or on Ruddy when it leads.
      setTab(leading ? RUDDY : agent);
      setOpen(true);
    }
  }

  function showTab(id: string) {
    setTab(id);
    setLeadView(false);
    setQuery("");
    setCursor(null);
    setMenu(null);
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
      const pick = flat[Number(event.key) - 1];
      if (pick) {
        event.preventDefault();
        choose(pick, true);
      }
      return;
    }
    if (upDown && flat.length) {
      event.preventDefault();
      const step = event.key === "ArrowDown" ? 1 : -1;
      const from = active ?? (step > 0 ? -1 : flat.length);
      setCursor((from + step + flat.length) % flat.length);
      return;
    }
    // Enter picks the highlighted row while typing; on a button it presses that button as usual.
    if (event.key === "Enter" && target === search.current && active !== null && flat[active]) {
      event.preventDefault();
      choose(flat[active], true);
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
    if (!a.installed) return { title: `${a.name} is not installed`, body: "Settings shows how to install it.", action: "Open Settings" };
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
                aria-label="Starred models"
                title="Starred models"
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
                manager={managerChip}
                lead={leading ? { agent, model: model.value, name: modelLabel } : null}
                message={teamBox.message ?? ""}
                foot={footBox}
                narrow={narrow}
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
                  <h2>Manager</h2>
                  <span className="mp-fill" />
                  <label className="mp-answers" title={ANSWERS_TITLE}>
                    <button
                      type="button"
                      role="switch"
                      className="tp-switch"
                      aria-checked={answersOf(team)}
                      onClick={() => teamBox.onDraft({ ...team, answers: !answersOf(team) })}
                    />
                    Answers requests
                  </label>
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
                      const i = indexOf.get(r) ?? -1;
                      const keepsTeam = threadRuddy && leading && r.agentId === threadAgent;
                      const on = inUse(r.agentId, r.model) && (leads === leading || keepsTeam);
                      const isStarred = starred.includes(r.key);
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
                          {/* A star keeps a model, not a model as Ruddy's lead: Ruddy's list has none. */}
                          {!leads && (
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
                            {jump ? `⌘${jump}` : ""}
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
                {!blocked && !flat.length && (
                  <p className="mp-empty">
                    {q ? `No models match “${query.trim()}”.` : leads ? "No agent is ready to lead." : "Star a model to keep it here."}
                  </p>
                )}
              </div>
            </div>
            )}

            {!narrow && !setupShown && (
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
              </div>
            )}
          </div>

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
            {/* In the setup, beside its own switches, Fast is one button so the foot stays one line. */}
            {model.fast &&
              (narrow || setupShown ? (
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
                <Glyph name={risky ? "shieldOff" : "shield"} size={14} />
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
                className="mp-menu"
                role="menu"
                aria-label={`What ${nameOf(agent)} may do without asking`}
              >
                <div className="mp-menu-head">What {nameOf(agent)} may do without asking</div>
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
                    <span className="text">
                      <span className="name">{m.name}</span>
                      <span className="desc">{m.description}</span>
                    </span>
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
