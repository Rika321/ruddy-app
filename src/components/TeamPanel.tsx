import { useEffect, useRef, useState } from "react";
import type { KeyboardEvent, MouseEvent, ReactNode } from "react";
import { createPortal } from "react-dom";
import {
  ANSWERS_TITLE,
  PRESETS,
  SWITCHES,
  answersOf,
  briefOf,
  changeCount,
  isOwn,
  presetWords,
  givenModel,
  memberOf,
  modelWords,
  readsOf,
  sameTeam,
  sameWorkers,
  startingTeam,
  withMember,
  workerChoices,
} from "../lib/team";
import type { AtWork, ForWorker, Preset, TeamSetup, UsualFor, WorkerChoice } from "../lib/team";
import type { Team, TeamMember } from "../lib/types";
import { api } from "../lib/api";
import { modelName } from "../lib/options";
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
import "../teamlook.css";
import { AgentLogo } from "./AgentLogo";
import { Icon } from "./Icon";
import { Logo } from "./Logo";
import { FullMark, ModelMenuBody } from "./TeamModel";
import { CapGroups, capSearch } from "./CapGroups";
import { CapIcon } from "./CapIcon";
import { Mark } from "./Mark";
import { BIN, COPY, Drawing, EVERY, FOLDER, MORE, RENAME, YOURS } from "./Drawing";
import { capIcon, capLook } from "../lib/teamNote";
import { floatStyle, useFloatPlace } from "../lib/floatMenu";
import { useEditor, useTextFiles } from "../lib/textFiles";
import { TeamTexts } from "./TeamTexts";
import type { SheetText } from "./TeamTexts";

interface Props {
  setup: TeamSetup;
  /** The team as it was changed here. Null while it is the one in force: the thread's own, or the usual one. */
  draft: Team | null;
  /** What was changed is for the next message only; after it the thread's team is back. */
  once: boolean;
  onDraft(team: Team | null): void;
  onOnce(once: boolean): void;
  /** The manager's models, put over the workers: its pinned managers and All, or its model chip. */
  manager: ReactNode;
  /** Put at the end of the Manager heading, after Answers requests: the picker's star for the setup. */
  managerExtra?: ReactNode;
  /** The agent and model Ruddy leads with, which Assemble asks. Null until one is picked. */
  lead: Lead | null;
  /** The words in the box, which Assemble reads. */
  message: string;
  /** The place in the picker's foot for Only this message and Advanced. */
  foot: HTMLElement | null;
  /** A composer too narrow for two columns: the texts are listed over their fields. */
  narrow: boolean;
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

/** What the panel shows: the agents, every capability for one of them, or the texts. */
type View = "rows" | "add" | "words";

/** Ruddy's own texts, in the list of the Advanced view. */
const RUDDY = "ruddy";

/** Assemble's wand. */
/** Open large, and open in the code editor. */
const EXPAND = "M14 4h6v6M10 20H4v-6M20 4l-7 7M4 20l7-7";
const OUT = "M14 4h6v6M20 4l-9 9M18 14v4a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h4";

/**
 * Ruddy's manager and workers, in the model picker's Ruddy tab (candidate A of the manager mocks;
 * the workers' part is candidate A of the "set once" mocks, with ready-made teams): the manager's
 * model and whether it answers requests, over a switch, a model and the tags of each agent that can
 * be asked. What is changed here stays with the thread, as its model does, unless it is for this
 * message only; Save as usual makes it the project's usual team, or every project's.
 */
export function TeamControl({ setup, draft, once, onDraft, onOnce, manager, managerExtra, lead, message, foot, narrow, onApply, onDone }: Props) {
  /** Whether Save as usual's menu is open, and where the team was last saved, to say so. */
  const [saveMenu, setSaveMenu] = useState(false);
  /** Start from's menu of ready-made teams is open, and whether it opens upwards for want of room. */
  const [startMenu, setStartMenu] = useState(false);
  const [startUp, setStartUp] = useState(false);
  const [saved, setSaved] = useState<UsualFor | null>(null);
  const [view, setView] = useState<View>("rows");
  /** The agent whose model menu is open. */
  const [menu, setMenu] = useState<string | null>(null);
  /** The agent whose capabilities are listed. */
  const [drill, setDrill] = useState<string | null>(null);
  const [query, setQuery] = useState("");
  /** Whose texts the Advanced view shows. */
  const [part, setPart] = useState(RUDDY);
  /** The text shown large over the window, by its key. */
  const [sheet, setSheet] = useState<string | null>(null);
  /** While Ruddy works: what becomes of each worker at work, by its thread, where the user picked; and an Apply under way. */
  const [chose, setChose] = useState<Record<string, WorkerChoice>>({});
  const [applying, setApplying] = useState(false);
  const [applyError, setApplyError] = useState<string | null>(null);
  const panel = useRef<HTMLElement>(null);
  /** The capability under the pointer or the keys: its name, and × to take it off, in a tip under it. */
  const [tip, setTip] = useState<{ agent: string; tag: string; top: number; right: number } | null>(null);
  const tipTimer = useRef<number | undefined>(undefined);
  const menuBox = useRef<HTMLDivElement>(null);
  const search = useRef<HTMLInputElement>(null);
  /** How tall Start from's menu may be, in the room on the side it opens to. */
  const [startRoom, setStartRoom] = useState<number | null>(null);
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
  /** Not the usual team: the button says so, and Reset goes back to it. */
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
  const drilled = view === "add" ? (agents.find((a) => a.id === drill) ?? null) : null;
  const shown: View = view === "add" && !drilled ? "rows" : view;

  // Another thread, or the project's home: the view is that place's own.
  useEffect(() => {
    setMenu(null);
    setSaveMenu(false);
    setStartMenu(false);
    setSaved(null);
    setView("rows");
    setQuery("");
    setPart(RUDDY);
    setSheet(null);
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

  // The keys go to the search field of the capabilities.
  useEffect(() => {
    if (shown === "add") search.current?.focus();
  }, [shown === "add"]);

  // An agent's model menu is drawn over the page, not inside the picker, which would cut it to the
  // room left under its chip: over the chip, onto the thread, where the whole menu fits, else under it.
  // The chip sits under the agent's name, so the menu lines up with its left edge.
  const menuPlace = useFloatPlace(
    menu && shown === "rows" ? menu : null,
    () => panel.current?.querySelector<HTMLElement>(`[data-model="${menu}"]`),
    menuBox,
    "up",
    "left",
  );

  // The menu stays by its chip: the rows scrolling under it, or a new window size, closes it. A
  // thread scrolling as a reply comes in does not.
  useEffect(() => {
    if (!menu) return;
    const chip = () => panel.current?.querySelector<HTMLElement>(`[data-model="${menu}"]`)?.getBoundingClientRect();
    const at = chip();
    const onScroll = (event: Event) => {
      if (menuBox.current?.contains(event.target as Node)) return;
      const now = chip();
      if (!at || !now || Math.abs(now.top - at.top) > 1 || Math.abs(now.left - at.left) > 1) setMenu(null);
    };
    const onResize = () => setMenu(null);
    document.addEventListener("scroll", onScroll, true);
    window.addEventListener("resize", onResize);
    return () => {
      document.removeEventListener("scroll", onScroll, true);
      window.removeEventListener("resize", onResize);
    };
  }, [menu]);

  // The menu opens on what is picked in it.
  useEffect(() => {
    if (menu && menuPlace) menuBox.current?.querySelector<HTMLElement>('[aria-checked="true"]')?.focus();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [menu, menuPlace === null]);

  const change = (id: string, next: Partial<TeamMember>) => onDraft(withMember(team, id, next));

  function closeMenu() {
    const from = menu;
    setMenu(null);
    if (from) panel.current?.querySelector<HTMLElement>(`[data-model="${from}"]`)?.focus();
  }

  function back() {
    const from = drill;
    setView("rows");
    setQuery("");
    setSaveMenu(false);
    // Back to the button that led here, once it is drawn again.
    requestAnimationFrame(() => panel.current?.querySelector<HTMLElement>(`[data-more="${from}"]`)?.focus());
  }

  function onKeyDown(event: KeyboardEvent<HTMLElement>) {
    if (event.key === "Escape") {
      // With nothing here to step back from, Esc is the picker's: it closes.
      if (!menu && !saveMenu && !startMenu && shown !== "add") return;
      event.preventDefault();
      event.stopPropagation();
      if (menu) closeMenu();
      else if (saveMenu) {
        setSaveMenu(false);
        panel.current?.querySelector<HTMLElement>(".tp-save")?.focus();
      } else if (startMenu) {
        setStartMenu(false);
        panel.current?.querySelector<HTMLElement>(".tp-start")?.focus();
      }
      else if (shown === "add" && query) setQuery("");
      else back();
      return;
    }
    const target = event.target as HTMLElement;
    // In a menu, the arrows go through its items.
    const inMenu = target.closest<HTMLElement>('[role="menu"]');
    if (inMenu && (event.key === "ArrowDown" || event.key === "ArrowUp")) {
      event.preventDefault();
      event.stopPropagation();
      const items = [...inMenu.querySelectorAll<HTMLElement>('[role^="menuitem"]')];
      const at = items.indexOf(target);
      const step = event.key === "ArrowDown" ? 1 : -1;
      items[at < 0 ? 0 : (at + step + items.length) % items.length]?.focus();
      return;
    }
    // The arrows move within a group of radio buttons or tabs, and pick as they go.
    const group = target.closest<HTMLElement>('[role="radiogroup"], [role="tablist"]');
    const arrow = ["ArrowDown", "ArrowRight", "ArrowUp", "ArrowLeft"].indexOf(event.key);
    if (!group || arrow < 0 || !target.matches('[role="radio"], [role="tab"]')) return;
    event.preventDefault();
    // The picker around it moves through radio buttons too: one step is enough.
    event.stopPropagation();
    const items = [...group.querySelectorAll<HTMLElement>('[role="radio"], [role="tab"]')];
    const next = items[(items.indexOf(target) + (arrow < 2 ? 1 : -1) + items.length) % items.length];
    next?.focus();
    next?.click();
  }

  /** Tab past either end of a model menu closes it, back on its chip. */
  function onMenuKey(event: KeyboardEvent<HTMLElement>) {
    if (event.key !== "Tab") return;
    const stops = [...(menuBox.current?.querySelectorAll<HTMLElement>("button:not([tabindex='-1'])") ?? [])];
    const at = stops.indexOf(event.target as HTMLElement);
    if ((event.shiftKey && at === 0) || (!event.shiftKey && at === stops.length - 1)) {
      event.preventDefault();
      event.stopPropagation();
      closeMenu();
    }
  }

  /** A press in the panel, outside an open menu and the button it came from, closes the menu. */
  function onMouseDown(event: MouseEvent<HTMLElement>) {
    const target = event.target as HTMLElement;
    if (saveMenu && !target.closest(".tp-save-wrap")) setSaveMenu(false);
    if (startMenu && !target.closest(".tp-start-wrap")) setStartMenu(false);
    if (!menu) return;
    if (menuBox.current?.contains(target) || target.closest(`[data-model="${menu}"]`)) return;
    setMenu(null);
  }

  const tabStop = (on: boolean) => (on ? undefined : -1);

  /** The tip goes under the capability, its right edge on the capability's, so it never runs off the panel. */
  function showTip(agent: string, tag: string, at: HTMLElement) {
    window.clearTimeout(tipTimer.current);
    const box = panel.current?.getBoundingClientRect();
    if (!box) return;
    const r = at.getBoundingClientRect();
    setTip({ agent, tag, top: r.bottom - box.top + 7, right: box.right - r.right });
  }

  function hideTip() {
    window.clearTimeout(tipTimer.current);
    tipTimer.current = window.setTimeout(() => setTip(null), 140);
  }

  useEffect(() => () => window.clearTimeout(tipTimer.current), []);

  const tipped = tip && memberOf(team, tip.agent).on && memberOf(team, tip.agent).tags.includes(tip.tag) ? tip : null;
  const tipBox = tipped && (
    <span
      className="tp-tip"
      data-look={capLook(tipped.tag)}
      style={{ top: tipped.top, right: tipped.right }}
      onMouseEnter={() => window.clearTimeout(tipTimer.current)}
      onMouseLeave={hideTip}
    >
      <CapIcon name={capIcon(tipped.tag)} size={11} />
      {tipped.tag}
      <button
        type="button"
        className="tp-x"
        tabIndex={-1}
        aria-label={`Remove ${tipped.tag}`}
        onClick={() => {
          const m = memberOf(team, tipped.agent);
          setTip(null);
          change(tipped.agent, { tags: m.tags.filter((t) => t !== tipped.tag) });
        }}
      >
        <Mark name="close" size={9} />
      </button>
    </span>
  );

  /** One agent: whether it is asked, on which model, and for what. */
  const rows = agents.map((a) => {
    const member = memberOf(team, a.id);
    const usualTags = memberOf(usual, a.id).tags;
    const words = modelWords(member, setup.offered[a.id]);
    // One of its usual tags that was taken off, to put back.
    const dropped = usualTags.filter((tag) => !member.tags.includes(tag)).slice(0, 1);
    return (
      <div className="tp-row" key={a.id} data-on={member.on} data-picked={pick ? changedBy(pick, a.id) : undefined}>
        <div className="tp-line">
          <button
            type="button"
            role="switch"
            className="tp-switch"
            aria-checked={member.on}
            aria-label={`Ask ${a.name}`}
            onClick={() => {
              setMenu(null);
              setTip(null);
              change(a.id, { on: !member.on });
            }}
          />
          <span className="tp-face">
            <AgentLogo agent={a.id} size={18} />
          </span>
          <span className="tp-who">
            {/* The manager's reason for this worker, while its pick is in. */}
            <span className="tp-name" title={pick?.why[a.id] || undefined}>
              {a.name}
            </span>
            {member.on ? (
              <button
                type="button"
                className="tp-model"
                data-model={a.id}
                data-picked={words !== null}
                aria-haspopup="dialog"
                aria-expanded={menu === a.id}
                aria-label={`Model and reasoning for ${a.name}: ${words ?? "Default"}${member.full ? ", full control" : ""}`}
                title="Model and reasoning"
                onClick={() => setMenu(menu === a.id ? null : a.id)}
              >
                {member.full && <FullMark />}
                <span>{words ?? "Default"}</span>
                <Icon name="down" small />
              </button>
            ) : (
              <span className="tp-off">Off</span>
            )}
          </span>
          {member.on && (
            <div className="tp-tags">
              {member.tags.map((tag) => (
                <span
                  className="tp-tag"
                  key={tag}
                  role="img"
                  tabIndex={0}
                  aria-label={`${tag}. Delete takes it off.`}
                  data-new={!usualTags.includes(tag)}
                  data-look={capLook(tag)}
                  data-tipped={tip?.agent === a.id && tip.tag === tag ? true : undefined}
                  onMouseEnter={(event) => showTip(a.id, tag, event.currentTarget)}
                  onMouseLeave={hideTip}
                  onFocus={(event) => showTip(a.id, tag, event.currentTarget)}
                  onBlur={hideTip}
                  onKeyDown={(event) => {
                    if (event.key !== "Delete" && event.key !== "Backspace") return;
                    event.preventDefault();
                    setTip(null);
                    change(a.id, { tags: member.tags.filter((t) => t !== tag) });
                  }}
                >
                  <CapIcon name={capIcon(tag)} size={14} />
                </span>
              ))}
              {dropped.map((tag) => (
                <button
                  type="button"
                  className="tp-sugg"
                  key={tag}
                  data-look={capLook(tag)}
                  aria-label={`Add back ${tag}`}
                  title={`Add back: ${tag}`}
                  onClick={() => change(a.id, { tags: [...member.tags, tag] })}
                >
                  <CapIcon name={capIcon(tag)} size={14} />
                </button>
              ))}
              <button
                type="button"
                className="tp-more"
                data-more={a.id}
                aria-label={`More for ${a.name}`}
                title="More"
                onClick={() => {
                  setMenu(null);
                  setTip(null);
                  setSaveMenu(false);
                  setDrill(a.id);
                  setQuery("");
                  setView("add");
                }}
              >
                <Mark name="plus" size={13} />
              </button>
            </div>
          )}
        </div>
        {reached
          .filter(({ worker }) => worker.agent === a.id)
          .map(({ worker, choices, to }) => (
            <div className="tp-at-work" key={worker.thread}>
              <span className="tp-at-work-words">
                <b>{worker.name}</b> is at work on{" "}
                {worker.model ? (modelName(worker.model, setup.offered[worker.agent] ?? null) ?? worker.model) : "its own model"}
              </span>
              <span className="tp-scope" role="radiogroup" aria-label={`What becomes of ${worker.name}`}>
                {choices.map((choice) => (
                  <button
                    key={choice}
                    type="button"
                    role="radio"
                    aria-checked={to === choice}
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

  /** The open model menu: Default and the agent's models, beside the reasoning levels. */
  const menuAgent = menu ? agents.find((a) => a.id === menu) : undefined;
  const modelMenu = (() => {
    if (!menuAgent || shown !== "rows") return null;
    const member = memberOf(team, menuAgent.id);
    if (!member.on) return null;
    const label = `Model and reasoning for ${menuAgent.name}`;
    // Drawn over the page; the picker counts a press in it as its own (data-picker).
    return createPortal(
      <div
        ref={menuBox}
        className="tp-menu tp-float"
        role="dialog"
        aria-label={label}
        data-picker=""
        style={floatStyle(menuPlace)}
        onKeyDown={onMenuKey}
      >
        <ModelMenuBody
          agent={menuAgent.id}
          name={menuAgent.name}
          member={member}
          offered={setup.offered[menuAgent.id]}
          lead={lead}
          onChange={(next) => change(menuAgent.id, next)}
        />
      </div>,
      document.body,
    );
  })();

  /** The texts (Advanced): Ruddy's instructions, and for each agent the line Ruddy reads and the start of its briefs. */
  const parts = [{ id: RUDDY, name: "Ruddy" }, ...asked.map((a) => ({ id: a.id, name: a.name }))];
  const partNow = parts.some((p) => p.id === part) ? part : RUDDY;
  const ownTexts = (id: string): boolean => {
    if (id === RUDDY) return isOwn(team.instructions, setup.words.instructions);
    const member = memberOf(team, id);
    return isOwn(member.reads, member.tags.join(" · ")) || isOwn(member.brief, setup.words.briefs[id] ?? "");
  };

  /** Every text, whose it is and how it is set: the fields show one part's, the large view all of them. */
  interface Text extends SheetText {
    part: string;
    /** A longer text, which takes the room left and can be opened large or in the editor. */
    grow: boolean;
  }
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
          grow: true,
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
        key: `${p.id}-reads`,
        part: p.id,
        group: p.name,
        icon,
        label: "Ruddy reads",
        text: member.reads ?? tags,
        own: isOwn(member.reads, tags),
        grow: false,
        set: (value) => change(p.id, { reads: value === tags ? null : value }),
      },
      {
        key: `${p.id}-brief`,
        part: p.id,
        group: p.name,
        icon,
        label: "Start of every brief",
        text: briefOf(member, p.id, setup.words),
        own: isOwn(member.brief, brief),
        grow: true,
        set: (value) => change(p.id, { brief: value === brief ? null : value }),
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
  const editorWords = editor ? `Open in ${editor.name}` : "Open in your editor";

  function field(t: Text) {
    const id = `tp-${t.key}`;
    const linked = textFiles.linked(t.key);
    return (
      <div className={t.grow ? "tp-field grow" : "tp-field"} key={t.key}>
        <div className="tp-field-head">
          <label htmlFor={id}>{t.label}</label>
          {t.own && (
            <button type="button" className="tp-reset small" title="Back to Ruddy’s own words" onClick={() => t.set(null)}>
              Reset
            </button>
          )}
          {t.grow && (
            <button type="button" className="tp-text-btn" aria-label="Open large" title="Open large" onClick={() => setSheet(t.key)}>
              <svg className="tp-mark" viewBox="0 0 24 24" width={15} height={15} aria-hidden="true">
                <path d={EXPAND} />
              </svg>
            </button>
          )}
          {t.grow &&
            (linked ? (
              <button type="button" className="tp-text-live" title={`${editorWords}. Saving there changes it here.`} onClick={() => openFile(t.key)}>
                <span className="tp-text-dot" aria-hidden="true" />
                {editor?.short ?? "Editor"}
              </button>
            ) : (
              <button type="button" className="tp-text-btn" aria-label={editorWords} title={editorWords} onClick={() => openFile(t.key)}>
                <svg className="tp-mark" viewBox="0 0 24 24" width={15} height={15} aria-hidden="true">
                  <path d={OUT} />
                </svg>
              </button>
            ))}
        </div>
        {/* A line is one row tall; a longer text takes the room that is left. */}
        <textarea id={id} rows={t.grow ? 3 : 1} value={t.text} spellCheck={false} onChange={(event) => t.set(event.target.value)} />
      </div>
    );
  }

  const fields = texts.filter((t) => t.part === partNow).map(field);

  const sheetView = sheet && texts.some((t) => t.key === sheet) && (
    <TeamTexts
      texts={texts}
      at={sheet}
      onPick={setSheet}
      onClose={() => setSheet(null)}
      editor={editor}
      linked={textFiles.linked}
      onOpenFile={openFile}
    />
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
    <span className="tp-saved" role="status" title={`Kept in ${keptIn.name}`}>
      <Mark name="check" size={13} />
      <span className="tp-saved-long">Kept in {keptIn.name}</span>
      <span className="tp-saved-short">Kept</span>
    </span>
  );

  /**
   * Save and its menu, once the team is not the usual one or not its kind's own: in the Workers
   * head, and in an agent's list of capabilities, where tags are picked. It keeps the team in a
   * kind of work, or as the usual team.
   */
  const saveButton = keptLine || ((changed || kindEdited) && (
    <div className="tp-save-wrap">
      <button
        type="button"
        className="tp-save"
        aria-haspopup="menu"
        aria-expanded={saveMenu}
        title="Keep this team"
        onClick={() => {
          setMenu(null);
          setSaveMenu(!saveMenu);
        }}
      >
        Save
        <Icon name="down" small />
      </button>
      {saveMenu && (
        <div className="tp-save-menu" role="menu" aria-label="Save">
          <div className="tp-save-label">Kind of work</div>
          {keepName && (
            <button
              type="button"
              role="menuitem"
              autoFocus
              data-preset={keepPreset?.id}
              data-kind={keepPreset ? undefined : "yours"}
              title={`Picking ${keepName} puts in this team from now on`}
              onClick={() => keepIn(keepName)}
            >
              <Drawing d={keepPreset ? keepPreset.icon : YOURS} size={15} className="tp-preset-icon" />
              <span className="tp-save-what">Keep in {keepName}</span>
              <span className="tp-save-sub">{keepPreset && !kinds.mine[keepPreset.id] ? "yours from now" : "update it"}</span>
            </button>
          )}
          {newName === null ? (
            <button type="button" role="menuitem" autoFocus={!keepName} onClick={() => setNewName(nextName(kindName ?? "My team", kinds))}>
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
                <kbd className="tp-key" aria-hidden="true">
                  ↩
                </kbd>
              )}
            </label>
          )}
          <div className="tp-start-sep" role="separator" />
          <div className="tp-save-label">Usual team</div>
          {setup.project && (
            <button type="button" role="menuitem" onClick={() => void saveAs("project")}>
              <Drawing d={FOLDER} size={15} />
              <span>This project</span>
              <span className="tp-save-sub">{setup.project.name}</span>
            </button>
          )}
          <button type="button" role="menuitem" onClick={() => void saveAs("every")}>
            <Drawing d={EVERY} size={15} />
            <span>Every project</span>
          </button>
        </div>
      )}
    </div>
  ));

  /** Where the team was saved, until it is changed again. A narrow list's head says only that it was. */
  const savedWords = saved === "project" && setup.project ? `Usual for ${setup.project.name}` : "Usual for every project";
  const savedLine = !changed && saved && (
    <span className="tp-saved" role="status" title={savedWords}>
      <Mark name="check" size={13} />
      <span className="tp-saved-long">{savedWords}</span>
      <span className="tp-saved-short">Saved</span>
    </span>
  );

  /** Every capability, in groups, for one agent: pressed ones are its tags. */
  const addView = (() => {
    if (!drilled) return null;
    const member = memberOf(team, drilled.id);
    // The words in the field narrow the list, and are a tag of your own once ↩ adds them.
    const { word, addable } = capSearch(member.tags, query);
    const flip = (cap: string) =>
      change(drilled.id, { tags: member.tags.includes(cap) ? member.tags.filter((t) => t !== cap) : [...member.tags, cap] });
    const addWord = () => {
      // A listed one that was typed out is pressed like any other.
      if (word && !member.tags.includes(word)) change(drilled.id, { tags: [...member.tags, word] });
      setQuery("");
      search.current?.focus();
    };
    return (
      <>
        <div className="tp-head add">
          <button type="button" className="tp-back" aria-label="Back to the team" title="Back" onClick={back}>
            <Mark name="back" size={15} />
          </button>
          <AgentLogo agent={drilled.id} size={16} />
          <strong>{drilled.name}</strong>
          <span className="tp-count">{member.tags.length}</span>
          <label className="tp-search">
            <Icon name="search" small />
            <input
              ref={search}
              type="text"
              value={query}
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
              <kbd className="tp-key" aria-hidden="true">
                ↩
              </kbd>
            )}
          </label>
          {saveButton}
          {savedLine}
        </div>
        <CapGroups tags={member.tags} query={query} onFlip={flip} onAdd={addWord} />
      </>
    );
  })();

  /** Reset and Save as usual, once the team is not the usual one, or the line that says it was saved. */
  const headControls = (
    <>
      {changed && (
        <button
          type="button"
          className="tp-reset tp-reset-icon"
          aria-label="Reset"
          title="Back to your usual team"
          onClick={() => {
            setMenu(null);
            setSaveMenu(false);
            pickKindHere(null);
            onDraft(sameTeam(usual, base) ? null : usual);
          }}
        >
          <Icon name="reset" small />
        </button>
      )}
      {saveButton}
      {savedLine}
    </>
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
    requestAnimationFrame(() => panel.current?.querySelector<HTMLElement>(own ? ".tp-start" : ".tp-assemble")?.focus());
  }

  /** Has the manager pick the workers again, for the kind and the words in the box. */
  async function assemble() {
    const key = setup.key;
    const projectId = setup.project?.id;
    if (busy || !projectId) return;
    setMenu(null);
    setStartMenu(false);
    setSaveMenu(false);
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

  /** Opens Start from's menu under its button, or over it where the view has no room below. */
  function toggleStart(button: HTMLElement) {
    setMenu(null);
    setSaveMenu(false);
    setKindWords("");
    setKindMore(null);
    setRenaming(null);
    setGone(null);
    if (!startMenu) {
      const box = panel.current?.getBoundingClientRect();
      const at = button.getBoundingClientRect();
      if (box) {
        // The field, the five and the kinds you wrote, as far as they fit.
        const wants = 222 + (kinds.own.length ? 10 + Math.min(kinds.own.length, 5) * 34 : 0);
        const below = box.bottom - at.bottom - 10;
        const above = at.top - box.top - 10;
        const up = below < wants && above > below;
        setStartUp(up);
        setStartRoom(Math.max(150, up ? above : below));
      }
    }
    setStartMenu(!startMenu);
  }

  /** The words in Start from's field narrow its list, and are a kind of your own once ↩ adds them. */
  const typed = kindOf(kindWords);
  const fits = (name: string) => !typed || name.toLowerCase().includes(typed.toLowerCase());
  const exact = typed ? ([...PRESETS.map((p) => p.name), ...kinds.own.map((k) => k.name)].find((name) => sameName(name, typed)) ?? null) : null;
  const shownPresets = PRESETS.filter((preset) => fits(preset.name));
  const shownKinds = kinds.own.filter((k) => fits(k.name));

  /** Kinds of work: one button in the Workers head, and a menu of the ready-made ones and yours. */
  const startFrom = shown === "rows" && agents.length > 0 && (
    <div className="tp-start-wrap">
      <button
        type="button"
        className="tp-start"
        data-preset={kindPreset?.id}
        data-kind={kindName && !kindPreset ? "yours" : undefined}
        aria-haspopup="menu"
        aria-expanded={startMenu}
        aria-label={kindName ? `Kind of work: ${kindName}${kindEdited ? ", changed" : ""}` : "Start from"}
        title={kindEdited ? `Changed from ${kindName}: Save can keep it` : "Kind of work"}
        onClick={(event) => toggleStart(event.currentTarget)}
      >
        {kindName && <Drawing d={kindPreset ? kindPreset.icon : YOURS} size={14} className="tp-preset-icon" />}
        <span className="tp-start-name">{kindName ?? "Start from"}</span>
        {kindEdited && <span className="tp-start-dot" aria-hidden="true" />}
        <Icon name="down" small />
      </button>
      {startMenu && (
        <div
          className={startUp ? "tp-start-menu up" : "tp-start-menu"}
          role="menu"
          aria-label="Kind of work"
          style={startRoom ? { maxHeight: startRoom } : undefined}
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
              autoFocus
              onChange={(event) => setKindWords(event.target.value)}
              onKeyDown={(event) => {
                if (event.key !== "Enter" || event.nativeEvent.isComposing || !typed) return;
                event.preventDefault();
                pickKind(exact ?? typed);
              }}
            />
            {typed && !exact && (
              <kbd className="tp-key" aria-hidden="true">
                ↩
              </kbd>
            )}
          </label>
          {shownPresets.map((preset) => kindRow(preset.name, preset))}
          {shownPresets.length > 0 && shownKinds.length > 0 && <div className="tp-start-sep" role="separator" />}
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
        </div>
      )}
    </div>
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
    const title = kept ? `${yours ? "Yours\n" : ""}${teamTitle(kept)}` : preset ? presetTitle(preset) : "No team yet";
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
  const assembleButton = shown === "rows" && agents.length > 0 && setup.project && (
    <button
      type="button"
      className="tp-assemble"
      aria-label="Assemble"
      aria-pressed={Boolean(pick) && !busy}
      aria-busy={busy}
      data-wants={needsAsk || undefined}
      data-failed={askError ? true : undefined}
      title={
        askError ??
        (busy
          ? "The manager is picking"
          : `${lead ? `${lead.name} picks` : "The manager picks"} the workers${kindName ? ` for ${kindName}` : ""}${message.trim() ? (kindName ? " and this message" : " for this message") : ""}`)
      }
      onClick={() => void assemble()}
    >
      {busy ? <span className="tp-spin" aria-hidden="true" /> : <Icon name="wand" small />}
      <span className="tp-assemble-label">Assemble</span>
    </button>
  );

  const rowsBlock = shown === "rows" && (
    <div className="tp-rows" data-asking={busy || undefined} onScroll={() => {
        if (menu) setMenu(null);
        if (tip) setTip(null);
      }}>
      {rows}
      {setup.agents === null && <p className="tp-empty">Asking the agents who is signed in</p>}
      {setup.agents?.length === 0 && <p className="tp-empty">No agent is signed in and switched on.</p>}
    </div>
  );

  const wordsBlock = shown === "words" && (
    <div className="tp-words">
      <div className="tp-parts" role="tablist" aria-label="Texts" aria-orientation="vertical">
        {parts.map((p) => (
          <button
            key={p.id}
            type="button"
            role="tab"
            id={`tp-tab-${p.id}`}
            aria-selected={p.id === partNow}
            aria-controls="tp-texts"
            tabIndex={tabStop(p.id === partNow)}
            onClick={() => setPart(p.id)}
          >
            {p.id === RUDDY ? <Logo cell={1} /> : <AgentLogo agent={p.id} size={15} />}
            <span>{p.name}</span>
            {ownTexts(p.id) && <span className="team-dot" title="Changed" />}
          </button>
        ))}
      </div>
      <div className="tp-fields" role="tabpanel" id="tp-texts" aria-labelledby={`tp-tab-${partNow}`}>
        {fields}
        {textFiles.error && (
          <p className="tp-ask-error" role="alert">
            {textFiles.error}
          </p>
        )}
        {partNow === RUDDY && (
          <div className="tp-field">
            <div className="tp-field-head">
              <h3>Team list</h3>
            </div>
            <div className="tp-list">
              {asked.map((a) => {
                const member = memberOf(team, a.id);
                const words = modelWords(member, setup.offered[a.id]);
                return (
                  <div key={a.id}>
                    <span>{words ? `${a.name} · ${words}` : a.name}</span>
                    <span>{readsOf(member) || "—"}</span>
                  </div>
                );
              })}
              {asked.length === 0 && (
                <div>
                  <span>—</span>
                </div>
              )}
            </div>
          </div>
        )}
      </div>
    </div>
  );

  const onceSwitch = (
    <label className="tp-adv" title={working ? "After this turn, back to the thread’s team" : "After this message, back to the thread’s team"}>
      <button type="button" role="switch" className="tp-switch" aria-checked={once} onClick={() => onOnce(!once)} />
      {working ? "Only this turn" : "Only this message"}
    </label>
  );

  const advancedSwitch = (
    <label className="tp-adv" title="The words Ruddy and its agents are given">
      <button
        type="button"
        role="switch"
        className="tp-switch"
        aria-checked={shown === "words"}
        onClick={() => {
          setMenu(null);
          setView(shown === "words" ? "rows" : "words");
        }}
      />
      Advanced
    </label>
  );

  /** Whether Ruddy answers what the agents it asked want to do; on unless switched off. */
  const answersSwitch = (
    <label className="tp-adv tp-answers" title={ANSWERS_TITLE}>
      <button
        type="button"
        role="switch"
        className="tp-switch"
        aria-checked={answersOf(team)}
        onClick={() => {
          setMenu(null);
          onDraft({ ...team, answers: !answersOf(team) });
        }}
      />
      Answers requests
    </label>
  );

  // The manager over the workers, with no frame of its own: the picker is its frame.
  return (
    <section
      ref={panel}
      className={narrow ? "tp narrow" : "tp"}
      aria-label={drilled ? `More for ${drilled.name}` : "Manager and workers"}
      onKeyDown={onKeyDown}
      onMouseDown={onMouseDown}
    >
      {drilled ? (
        addView
      ) : (
        <>
          {/* The heading carries Answers requests and the setup's star, as Workers' carries its own;
              the row under it is the duck and the manager's models (pinned managers, then All). */}
          <div className="tp-manager">
            <div className="tp-manager-head">
              <h3>Manager</h3>
              <span className="tp-fill" />
              {answersSwitch}
              {managerExtra}
            </div>
            <div className="tp-line">
              <span className="tp-manager-face" title="Ruddy">
                <Logo cell={1.4} />
              </span>
              {manager}
            </div>
          </div>
          <div className="tp-head tp-workers">
            <h2>Workers</h2>
            <span className="tp-count">
              {asked.length}/{agents.length}
            </span>
            {startFrom}
            {assembleButton}
            <span className="tp-fill" />
            {headControls}
          </div>
          {askError && shown === "rows" && (
            <p className="tp-ask-error" role="alert">
              {askError}
            </p>
          )}
          {rowsBlock}
          {wordsBlock}
          {changes > 0 && (
            <div className="tp-apply" role="group" aria-label="Changes while Ruddy works">
              <span className="tp-apply-words" role={applyError ? "alert" : undefined}>
                {applyError ?? (
                  <>
                    <b>{changes === 1 ? "1 change" : `${changes} changes`}</b> for the next hand-offs
                  </>
                )}
              </span>
              <button type="button" className="tp-reset" onClick={() => onDraft(null)}>
                Discard
              </button>
              <button type="button" className="pill primary tp-apply-go" disabled={applying} onClick={() => void applyNow()}>
                Apply now
              </button>
            </div>
          )}
          {modelMenu}
          {tipBox}
          {sheetView}
        </>
      )}
      {foot &&
        createPortal(
          <>
            {onceSwitch}
            {advancedSwitch}
          </>,
          foot,
        )}
    </section>
  );
}
