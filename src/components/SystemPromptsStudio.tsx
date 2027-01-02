import { Fragment, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { KeyboardEvent, ReactNode } from "react";
import { api } from "../lib/api";
import { keptTeam, kindTeam, presetNamed, readKinds, writeKindTexts } from "../lib/assemble";
import type { KindTexts, Kinds } from "../lib/assemble";
import {
  EFFORT_NAMES,
  NOTHING_PICKED,
  SECTION_AT,
  cliDefault,
  defaultEffortName,
  fit,
  isOlder,
  modelKey,
  pickedModel,
  resolvePick,
  starredModels,
  storedAgent,
  storedOptions,
  toggleStarred,
} from "../lib/options";
import { onFindSetting } from "../lib/settingsPages";
import { ANSWERS_LABEL, ANSWERS_TITLE, CAPABILITIES, PRESETS, answersOf, askable, isFast, memberOf, ownTeam, resolvedTeam, written } from "../lib/team";
import type { Offered, TeamTextKey } from "../lib/team";
import { useEditor, useTextFiles } from "../lib/textFiles";
import type { AgentStatus, ModelOption, Team, TeamMember, TeamWords } from "../lib/types";
import "../picker.css";
import "../m2picker.css";
import "../prompts.css";
import { AgentLogo } from "./AgentLogo";
import { copy } from "./CopyButton";
import { Drawing, EVERY, FOLDER, YOURS } from "./Drawing";
import { Icon, iconShape } from "./Icon";
import { PickerFloat } from "./PickerFloat";

interface Props {
  /** Every agent Ruddy knows, also one that cannot run now. */
  agents: AgentStatus[];
  /** Agents switched off: Ruddy does not ask them. */
  off: string[];
  words: TeamWords;
  /** The usual team for every project, and the way to keep a change to it at once. */
  team: Team;
  onTeam(team: Team): void;
  offered: Offered;
  loadingOptions?: Record<string, boolean>;
  onRetryOptions?(agent: string): void;
  /** The project open behind Settings, and what its own team has: a text it leaves out is every project's. */
  project: { id: string; name: string } | null;
  projectTeam: Team | null;
  onProjectTeam(team: Team | null): void;
}

/* ── The prompts ── */

/** The agents Ruddy leads, in its own order, whether or not they are here. */
const AGENTS = [
  { id: "claude", name: "Claude Code" },
  { id: "codex", name: "Codex" },
  { id: "agy", name: "Antigravity" },
  { id: "grok", name: "Grok Build" },
  { id: "dsh", name: "DeepSeek Harness" },
  { id: "pi", name: "Pi" },
] as const;

const nameOf = (id: string) => AGENTS.find((a) => a.id === id)?.name ?? id;

type View = "manager" | "fork" | "brief" | "auto";

interface Prompt {
  key: string;
  /** `manager`, or the agent it is for. */
  group: string;
  label: string;
  when: string;
  /** The most characters kept, as `team.rs` `clean` holds it to. */
  most: number;
  view: View;
  /** Words in braces Ruddy fills in. */
  place?: string;
  /** One line: what the manager reads of a worker. */
  line?: boolean;
}

const PROMPTS: Prompt[] = [
  { key: "instructions", group: "manager", label: "Manager instructions", when: "Sent with every message to the manager", most: 2000, view: "manager" },
  { key: "answering", group: "manager", label: "Permission rules", when: "Sent while Ruddy answers requests", most: 2000, view: "manager" },
  { key: "assembleSystem", group: "manager", label: "Worker picker prompt", when: "Runs when you press Assemble", most: 4000, view: "auto", place: "{LISTED}" },
  { key: "forkNote", group: "manager", label: "Fork handoff note", when: "Sent once, with a fork’s first message", most: 1000, view: "fork", place: "{agents}" },
  ...AGENTS.flatMap(({ id, name }): Prompt[] => [
    { key: `${id}-brief`, group: id, label: "Brief prefix", when: `Sent before every brief to ${name}`, most: 2000, view: "brief" },
    { key: `${id}-reads`, group: id, label: "Role description", when: `The manager reads this to pick ${name}`, most: 300, view: "manager", line: true },
  ]),
];
const BY_KEY = new Map(PROMPTS.map((p) => [p.key, p]));
/** The part of the message no one changes, which the rail lists too. */
const LOCKED = "protocol";

const fullName = (p: Prompt) => (p.group === "manager" ? p.label : `${nameOf(p.group)} · ${p.label}`);

/** What a team, or a kind's, has written for a prompt. */
function textIn(from: { members: Record<string, Partial<TeamMember>> } & Partial<Record<TeamTextKey, string | null>>, p: Prompt): string | null {
  if (p.group === "manager") return written(from[p.key as TeamTextKey]);
  return written(from.members[p.group]?.[p.line ? "reads" : "brief"]);
}

const chars = (text: string) => [...text].length;
/** About how many tokens: a quarter of a character each, and one for a Chinese character. */
function tokens(text: string): number {
  let n = 0;
  for (const c of text) n += c.charCodeAt(0) > 0x2e80 ? 1 : 0.25;
  return Math.ceil(n);
}
const count = (n: number) => n.toLocaleString("en");

/** Where a prompt is changed: `every`, `project`, or `kind:` and its name. */
type Scope = string;
const kindIn = (scope: Scope) => (scope.startsWith("kind:") ? scope.slice(5) : null);

/* ── The final prompt, in parts: yours, Ruddy's own, and this turn's ── */

interface Part {
  kind: "edit" | "lock" | "data";
  text: string;
  key?: string;
}

/** A template with its words in braces filled in, each with parts. One pass: braces inside a text are left alone. */
function fill(template: string, into: Record<string, Part[]>): Part[] {
  const names = Object.keys(into).join("|");
  return template.split(new RegExp(`\\{(${names})\\}`)).flatMap((text, i): Part[] => (i % 2 ? into[text] : text ? [{ kind: "lock", text }] : []));
}

const TASK = "Make a title screen with a duck on it.";
const FORKED = "The agents asked there (art, sfx) work for that thread: you cannot reach them, and their reports go there. ";
const CALL = "ruddy-cli swarm <pass>";
const LISTED = CAPABILITIES.flatMap((group) => group.caps).join(", ");
const VIEWS: [View, string][] = [
  ["manager", "Manager message"],
  ["fork", "Fork"],
  ["brief", "Worker brief"],
  ["auto", "Worker picker"],
];

/* ── Diffs ── */

type Row = ["" | "add" | "del", string];

function lineDiff(a: string[], b: string[]): Row[] {
  // Two very long texts are shown whole, one after the other.
  if (a.length * b.length > 400_000) return [...a.map((t): Row => ["del", t]), ...b.map((t): Row => ["add", t])];
  const most = Array.from({ length: a.length + 1 }, () => new Array<number>(b.length + 1).fill(0));
  for (let i = a.length - 1; i >= 0; i--) for (let j = b.length - 1; j >= 0; j--) most[i][j] = a[i] === b[j] ? most[i + 1][j + 1] + 1 : Math.max(most[i + 1][j], most[i][j + 1]);
  const rows: Row[] = [];
  let i = 0;
  let j = 0;
  while (i < a.length || j < b.length) {
    if (i < a.length && j < b.length && a[i] === b[j]) {
      rows.push(["", a[i]]);
      i++;
      j++;
    } else if (i < a.length && (j >= b.length || most[i + 1][j] >= most[i][j + 1])) rows.push(["del", a[i++]]);
    else rows.push(["add", b[j++]]);
  }
  return rows;
}

const SIGN = { "": "  ", add: "+ ", del: "− " };
const DiffRows = ({ rows }: { rows: Row[] }) => (
  <>
    {rows.map(([kind, text], i) => (
      <div key={i} className={kind || undefined}>
        {SIGN[kind] + text}
      </div>
    ))}
  </>
);

/* ── Draft with Agent ── */

interface Style {
  why: string;
  manager: string;
  brief: string;
  answering: string;
  assembleSystem: string;
  reads: string;
}
/** The styles to pick from, and what each asks of a kind of prompt. */
const STYLES: Record<string, Style> = {
  "Strict review": {
    why: "Second check on every change",
    manager: "Have a second agent review each change before you report it.",
    brief: "Check your own diff line by line, and mark what you are unsure of.",
    answering: "Deny any step that deletes files or pushes.",
    assembleSystem: "For code, always pick one worker that reviews code.",
    reads: "strict reviewer",
  },
  "Parallel coding": {
    why: "Workers never share a file",
    manager: "Split work by folder and run workers in parallel; no two may share a file.",
    brief: "Touch only your own files: another worker holds the rest.",
    answering: "Answer requests before you start a step of your own.",
    assembleSystem: "For large tasks, pick two or more workers that write code.",
    reads: "takes one folder at a time",
  },
  "Concise diffs": {
    why: "Smaller diffs to read",
    manager: "Ask for the smallest change that does the job.",
    brief: "Keep the diff small: no renames, no reformatting.",
    answering: "Deny steps that reformat files outside the brief.",
    assembleSystem: "Prefer one worker where a small change will do.",
    reads: "keeps diffs small",
  },
  "Chinese output": {
    why: "Replies in Chinese",
    manager: "Write to the user in Simplified Chinese; keep code and paths as they are.",
    brief: "Report in Simplified Chinese; keep code and paths as they are.",
    answering: "Give the reason for a denial in Simplified Chinese.",
    assembleSystem: "Write why in Simplified Chinese.",
    reads: "reports in Chinese",
  },
};

interface DraftOne {
  key: string;
  before: string;
  text: string;
  why: string;
}

interface Draft {
  id: number;
  /** Every prompt, or one. */
  target: "all" | string;
  scope: Scope;
  goal: string;
  styles: string[];
  phase: "ask" | "busy" | "done";
  /** Who drafts, and on what. */
  who: string;
  on: string;
  /** What is left to accept or discard. */
  results: DraftOne[];
  error: string | null;
}

/** A draft that was taken: its prompt says who wrote it while its words stand. Kept while Ruddy runs. */
const drafted = new Map<string, { text: string; who: string; on: string; why: string }>();

interface Undo {
  id: number;
  scope: Scope;
  who: string;
  was: { key: string; text: string | null }[];
}

/** What drafts are written on: an agent, and the picks of each. Apart from the composer's, which it starts from. */
interface Lead {
  agent: string;
  picks: Record<string, { model: string | null; effort: string | null; fast: boolean }>;
}
let lastLead: Lead | null = null;

function firstLead(ready: string[]): Lead {
  const agent = storedAgent();
  const picks = Object.fromEntries(
    AGENTS.map(({ id }) => {
      const { model, effort, speed } = storedOptions(id);
      return [id, { model, effort, fast: speed === "fast" }];
    }),
  );
  return { agent: ready.includes(agent) || !ready.length ? agent : ready[0], picks };
}

/** An agent's pick, held to what it lists now, and what it comes to in words. */
function leadNow(lead: Lead, offered: Offered) {
  const options = offered[lead.agent];
  const pick = lead.picks[lead.agent] ?? { model: null, effort: null, fast: false };
  const fitted = options ? fit({ ...NOTHING_PICKED, model: pick.model, effort: pick.effort, speed: pick.fast ? "fast" : null }, options) : NOTHING_PICKED;
  const option = options ? pickedModel(fitted, options) : undefined;
  const now = resolvePick(fitted, options);
  const fast = fitted.speed === "fast";
  const name = now?.name ?? "Default";
  return { model: fitted.model, effort: fitted.effort, fast, option, name, level: now?.effortName ?? null, words: (now?.words ?? "Default") + (fast ? " · Fast" : "") };
}

function Glyph({ name, size = 14, filled }: { name: "bolt" | "star"; size?: number; filled?: boolean }) {
  return (
    <svg className={filled ? "glyph i solid" : "glyph i"} viewBox="0 0 24 24" style={{ width: size, height: size }} aria-hidden="true">
      {iconShape(name)}
    </svg>
  );
}

interface PickerProps {
  lead: Lead;
  onLead(lead: Lead): void;
  /** Why an agent cannot be asked now, or null where it can. */
  blocked(id: string): string | null;
  offered: Offered;
  loadingOptions?: Record<string, boolean>;
  onRetryOptions?(agent: string): void;
}

/** The agent, model, reasoning and speed a draft is written on: the composer's picker, its Solo side, on picks of its own. */
function LeadPicker({ lead, onLead, blocked, offered, loadingOptions, onRetryOptions }: PickerProps) {
  const [open, setOpen] = useState(false);
  const [tab, setTab] = useState(lead.agent);
  const [query, setQuery] = useState("");
  const [older, setOlder] = useState(false);
  const [cursor, setCursor] = useState(-1);
  const [starred, setStarred] = useState(starredModels);
  const chip = useRef<HTMLButtonElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const now = leadNow(lead, offered);
  const q = query.trim().toLowerCase();

  function show() {
    setTab(lead.agent);
    setQuery("");
    setOlder(false);
    setCursor(-1);
    setStarred(starredModels());
    setOpen(true);
  }
  function close(refocus: boolean) {
    setOpen(false);
    if (refocus) chip.current?.focus({ preventScroll: true });
  }
  function choose(agent: string, model: ModelOption, done = false) {
    const was = lead.picks[agent];
    onLead({
      agent,
      picks: { ...lead.picks, [agent]: { model: model.value, effort: was?.effort && model.efforts.includes(was.effort) ? was.effort : null, fast: Boolean(was?.fast && model.fast) } },
    });
    if (done) close(true);
  }
  const change = (next: Partial<Lead["picks"][string]>) => onLead({ ...lead, picks: { ...lead.picks, [lead.agent]: { model: now.model, effort: now.effort, fast: now.fast, ...next } } });
  const inUse = (agent: string, model: ModelOption) => agent === lead.agent && model.value === (now.option?.value ?? null);

  interface Section {
    head?: string;
    logo?: string;
    rows: { agent: string; model: ModelOption; sub?: string }[];
    hidden?: number;
  }
  const modelsOf = (id: string) => (blocked(id) ? [] : (offered[id]?.models ?? []));
  const sections: Section[] = [];
  if (q) {
    for (const { id, name } of AGENTS) {
      const hits = modelsOf(id).filter((m) => `${m.name} ${m.value ?? "default"} ${name}`.toLowerCase().includes(q));
      if (hits.length) sections.push({ head: name, logo: id, rows: hits.map((model) => ({ agent: id, model })) });
    }
  } else if (tab === "starred") {
    const rows = AGENTS.flatMap(({ id, name }) => modelsOf(id).filter((m) => starred.includes(modelKey(id, m.value))).map((model) => ({ agent: id, model, sub: name })));
    if (rows.length) sections.push({ rows });
  } else {
    const all = modelsOf(tab);
    const groups = [...new Set(all.map((m) => m.group ?? ""))];
    if (groups.some(Boolean)) for (const group of groups) sections.push({ head: group || undefined, rows: all.filter((m) => (m.group ?? "") === group).map((model) => ({ agent: tab, model })) });
    else if (all.length) {
      const old = all.length > SECTION_AT ? all.filter((m) => isOlder(m, all)) : [];
      const rows = all.filter((m) => older || !old.includes(m) || inUse(tab, m));
      sections.push({ rows: rows.map((model) => ({ agent: tab, model })), hidden: old.length ? all.length - rows.length : undefined });
    }
  }
  const flat = sections.flatMap((s) => s.rows);
  useEffect(() => {
    if (cursor >= 0) list.current?.querySelector('[data-cursor="true"]')?.scrollIntoView({ block: "nearest" });
  }, [cursor]);

  function onSearchKey(event: KeyboardEvent<HTMLInputElement>) {
    if (event.nativeEvent.isComposing || !flat.length) return;
    const step = event.key === "ArrowDown" ? 1 : event.key === "ArrowUp" ? -1 : 0;
    if (step) {
      event.preventDefault();
      setCursor((at) => (Math.max(at, step > 0 ? -1 : 0) + step + flat.length) % flat.length);
    } else if (event.key === "Enter" && flat[cursor]) {
      event.preventDefault();
      choose(flat[cursor].agent, flat[cursor].model, true);
    }
  }

  const empty = () => {
    if (q) return `No models match “${query.trim()}”.`;
    if (tab === "starred") return "Star a model to keep it here.";
    return blocked(tab) ?? (loadingOptions?.[tab] ? "Loading models" : "No models listed");
  };
  const tabButton = (id: string, name: string, face: ReactNode) => (
    <button
      key={id}
      type="button"
      className={`m2-rail-btn${id !== "starred" && blocked(id) ? " off" : ""}`}
      title={name}
      aria-label={name}
      aria-pressed={!q && tab === id}
      onClick={() => {
        setTab(id);
        setQuery("");
        setOlder(false);
        setCursor(-1);
      }}
    >
      {face}
    </button>
  );
  const levels = now.option?.efforts ?? [];
  const base = defaultEffortName({ model: now.model }, offered[lead.agent]);
  let row = -1;

  return (
    <>
      <button
        ref={chip}
        type="button"
        className="sp-lead"
        aria-haspopup="dialog"
        aria-expanded={open}
        aria-label={`Agent and model: ${nameOf(lead.agent)}, ${now.words}`}
        title={`${nameOf(lead.agent)} · ${now.words}`}
        onClick={() => (open ? close(false) : show())}
      >
        <AgentLogo agent={lead.agent} size={17} />
        <span className="sp-lead-name">
          {now.name}
          {now.level && <span> · {now.level}</span>}
        </span>
        {now.fast && <Glyph name="bolt" size={13} filled />}
        <Icon name="down" small />
      </button>
      {open && (
        <PickerFloat id="sp-lead" anchor={() => chip.current} prefer="down" align="left" className="sp-picker" role="dialog" label="Agent, model and reasoning" onClose={close}>
          <div className="m2-solo">
            <nav className="m2-rail" aria-label="Agents">
              {tabButton("starred", "Starred", <Glyph name="star" size={15} filled />)}
              {AGENTS.map(({ id, name }) => tabButton(id, name, <AgentLogo agent={id} size={17} />))}
            </nav>
            <div className="m2-mid">
              <label className="m2-search">
                <Icon name="search" small />
                <input
                  type="text"
                  data-autofocus=""
                  value={query}
                  aria-label="Search models"
                  placeholder="Search all models"
                  autoComplete="off"
                  spellCheck={false}
                  onChange={(event) => {
                    setQuery(event.target.value);
                    setCursor(event.target.value.trim() ? 0 : -1);
                  }}
                  onKeyDown={onSearchKey}
                />
              </label>
              <div className="mp-list m2-models" ref={list}>
                {!flat.length && <p className="mp-empty">{empty()}</p>}
                {!flat.length && !q && tab !== "starred" && !blocked(tab) && !loadingOptions?.[tab] && onRetryOptions && (
                  <button type="button" className="set-btn small sp-retry" onClick={() => onRetryOptions(tab)}>
                    Retry
                  </button>
                )}
                {sections.map((section, i) => (
                  <div className="mp-sec" key={section.head ?? i}>
                    {section.head && (
                      <div className="mp-sec-head">
                        {section.logo && <AgentLogo agent={section.logo} size={12} />}
                        {section.head}
                        <span className="n">{section.rows.length}</span>
                      </div>
                    )}
                    {section.rows.map(({ agent, model, sub }) => {
                      row += 1;
                      const key = modelKey(agent, model.value);
                      const on = inUse(agent, model);
                      const star = starred.includes(key);
                      const old = !q && tab !== "starred" && isOlder(model, modelsOf(agent));
                      return (
                        <div className="mp-row" key={key} data-on={on} data-cursor={row === cursor}>
                          <button type="button" className="mp-pick" data-item="" aria-pressed={on} title={model.description || undefined} aria-label={`${model.name}, ${nameOf(agent)}`} onClick={() => choose(agent, model)}>
                            {sub && <AgentLogo agent={agent} size={14} />}
                            <span className="mp-name">{model.name}</span>
                            {model.value === null && <span className="mp-res">{cliDefault(offered[agent])?.name}</span>}
                            {sub && <span className="mp-sub">{sub}</span>}
                            {old && <span className="mp-older">older</span>}
                            <span className="mp-fill" />
                            {on && <Icon name="check" small />}
                          </button>
                          <button type="button" className="mp-starbtn" aria-pressed={star} aria-label={`${star ? "Unstar" : "Star"} ${model.name}, ${nameOf(agent)}`} title={star ? "Unstar" : "Star"} onClick={() => setStarred(toggleStarred(key))}>
                            <Glyph name="star" size={14} filled={star} />
                          </button>
                        </div>
                      );
                    })}
                    {section.hidden !== undefined && (section.hidden > 0 || older) && (
                      <button type="button" className="mp-fold" aria-expanded={older} onClick={() => setOlder(!older)}>
                        <Icon name={older ? "up" : "down"} small />
                        {older ? "Hide older models" : `${section.hidden} older model${section.hidden === 1 ? "" : "s"}`}
                      </button>
                    )}
                  </div>
                ))}
              </div>
            </div>
            <div className="m2-levels">
              <div className="m2-levels-head" title={now.name}>
                <Icon name="thought" small />
                <span>Reasoning</span>
              </div>
              <div className="m2-levels-list" role="radiogroup" aria-label={`Reasoning for ${now.name}`}>
                {levels.length ? (
                  [null, ...levels].map((level) => {
                    const on = now.effort === level;
                    return (
                      <button key={level ?? ""} type="button" role="radio" className="m2-lvl" aria-checked={on} tabIndex={on ? 0 : -1} onClick={() => change({ effort: level })}>
                        <span>{level ? (EFFORT_NAMES[level] ?? level) : "Default"}</span>
                        {!level && base && <span className="mp-sub">{base}</span>}
                        {on && <Icon name="check" small />}
                      </button>
                    );
                  })
                ) : (
                  <p className="mp-empty">None</p>
                )}
              </div>
            </div>
          </div>
          <footer className="m2-foot">
            {now.option?.fast && (
              <button type="button" className="m2-ibtn outlined m2-fast" aria-pressed={now.fast} title="Fast output" onClick={() => change({ fast: !now.fast })}>
                <Glyph name="bolt" size={13} filled={now.fast} />
                Fast
              </button>
            )}
            <span className="sp-grow" />
            <span className="sp-now">
              <AgentLogo agent={lead.agent} size={14} />
              <span>{now.words}</span>
            </span>
          </footer>
        </PickerFloat>
      )}
    </>
  );
}

/* ── The editor: lines numbered, each number as tall as its line once it wraps ── */

interface LinedProps {
  id: string;
  label: string;
  text: string;
  placeholder: string;
  readOnly: boolean;
  onText(text: string): void;
  onBlur(): void;
}

function Lined({ id, label, text, placeholder, readOnly, onText, onBlur }: LinedProps) {
  const area = useRef<HTMLTextAreaElement>(null);
  const mirror = useRef<HTMLDivElement>(null);
  const numbers = useRef<HTMLDivElement>(null);
  const [width, setWidth] = useState(0);
  const [heights, setHeights] = useState<number[]>([]);
  const lines = text.split("\n");
  useEffect(() => {
    const box = area.current;
    if (!box) return;
    const observer = new ResizeObserver(() => setWidth(box.clientWidth));
    observer.observe(box);
    return () => observer.disconnect();
  }, []);
  useLayoutEffect(() => {
    setHeights([...(mirror.current?.children ?? [])].map((line) => (line as HTMLElement).offsetHeight));
  }, [text, width]);
  const follow = () => {
    if (numbers.current && area.current) numbers.current.style.transform = `translateY(${-area.current.scrollTop}px)`;
  };
  useLayoutEffect(() => {
    if (area.current) area.current.scrollTop = 0;
    follow();
  }, [id]);
  return (
    <div className="sp-lined">
      <div className="sp-gut" aria-hidden="true">
        <div ref={numbers}>
          {lines.map((_, i) => (
            <span key={i} style={heights[i] ? { height: heights[i] } : undefined}>
              {i + 1}
            </span>
          ))}
        </div>
      </div>
      <textarea ref={area} value={text} placeholder={placeholder} readOnly={readOnly} spellCheck={false} aria-label={label} onChange={(event) => onText(event.target.value)} onBlur={onBlur} onScroll={follow} />
      <div className="sp-mirror" ref={mirror} aria-hidden="true" style={width ? { width } : undefined}>
        {lines.map((line, i) => (
          <div key={i}>{line || "\u200b"}</div>
        ))}
      </div>
    </div>
  );
}

/** A name for the file a prompt opens in: short, as `texts.rs` cuts a long one, and by letters. */
function fileName(p: Prompt, scope: string | null): string {
  let place = "";
  for (const c of scope ?? "") {
    if (new TextEncoder().encode(place + c).length > 30) break;
    place += c;
  }
  return `Prompt - ${p.group === "manager" ? "" : `${nameOf(p.group)} `}${p.label}${place ? ` - ${place.trim()}` : ""}`;
}

/**
 * Settings › Ruddy System Prompt (candidate C of mockups/settings-prompts): every text Ruddy gives
 * the manager and each worker. The prompts in a rail, the one picked with its lines numbered, and
 * at the right the message it ends up in, or how it differs from Ruddy's own. The head says what is
 * changed: every project's, the open project's own, or a kind of work's. Changes are kept at once.
 */
export function SystemPromptsStudio({ agents, off, words, team, onTeam, offered, loadingOptions, onRetryOptions, project, projectTeam, onProjectTeam }: Props) {
  const [picked, setPicked] = useState<Scope>("every");
  const [kinds, setKinds] = useState<Kinds>(readKinds);
  const [sel, setSel] = useState("instructions");
  const [view, setView] = useState<View>("manager");
  const [agent, setAgent] = useState("claude");
  const [right, setRight] = useState<"final" | "diff">("final");
  /** What a narrow card shows: the rail and the preview give way to the editor. */
  const [pane, setPane] = useState<"list" | "edit" | "preview">("edit");
  const [query, setQuery] = useState("");
  const [menu, setMenu] = useState(false);
  const [draft, setDraft] = useState<Draft | null>(null);
  const [undo, setUndo] = useState<Undo | null>(null);
  const [copied, setCopied] = useState<"yes" | "no" | null>(null);
  const ready = askable(agents, off)?.map((a) => a.id) ?? [];
  const [lead, setLeadNow] = useState<Lead>(() => lastLead ?? firstLead(ready));
  const setLead = (next: Lead) => setLeadNow((lastLead = next));
  const root = useRef<HTMLDivElement>(null);
  const out = useRef<HTMLPreElement>(null);
  const scopeChip = useRef<HTMLButtonElement>(null);

  // The project may have gone, or a kind been taken away.
  const scope: Scope = picked === "project" && !project ? "every" : picked;
  const kind = kindIn(scope);
  const scopeName = (at: Scope) => (at === "every" ? "Every project" : at === "project" ? (project?.name ?? "Project") : (kindIn(at) ?? ""));
  const placeOf = (at: Scope) => (at === "project" ? `project:${project?.id}` : at);

  /* ── What each place has, as it is now: a change made a moment ago is in it before it is drawn ── */
  const live = useRef({ team, projectTeam, kinds });
  live.current = { team, projectTeam, kinds };
  const ids = ready;

  function teamAt(at: Scope): Team {
    const now = live.current;
    if (at === "project") return resolvedTeam(now.projectTeam, now.team);
    const name = kindIn(at);
    return name ? (kindTeam(name, now.team, ids, offered, now.kinds) ?? now.team) : now.team;
  }
  /** The words typed and not yet kept, or kept a moment ago: what the box shows stays as it was typed. */
  const typed = useRef<{ scope: Scope; key: string; text: string; kept: boolean } | null>(null);
  const [, redraw] = useState(0);
  const timer = useRef(0);
  const typedAt = (at: Scope, key: string) => (typed.current?.scope === at && typed.current.key === key ? typed.current.text : null);

  const memberAt = (at: Scope, id: string) => memberOf(teamAt(at), id);
  const isOn = (at: Scope, id: string) => memberAt(at, id).on && ready.includes(id);
  /** Ruddy's own words for a prompt. */
  function ruddys(at: Scope, p: Prompt): string {
    if (p.group === "manager") return words[p.key as TeamTextKey];
    return p.line ? memberAt(at, p.group).tags.join(" · ") : (words.briefs[p.group] ?? "");
  }
  /** What a prompt is until something is written here: every project's words, or Ruddy's. */
  const everyText = (p: Prompt) => textIn(live.current.team, p);
  const under = (at: Scope, p: Prompt) => (at === "every" ? null : everyText(p)) ?? ruddys(at, p);
  function kept(at: Scope, p: Prompt): string | null {
    const now = live.current;
    const name = kindIn(at);
    const from = at === "every" ? now.team : at === "project" ? now.projectTeam : keptTeam(name ?? "", now.kinds);
    const text = from ? textIn(from, p) : null;
    return text !== null && text.trim() === under(at, p).trim() ? null : text;
  }
  /** The words written here, if any. */
  function own(at: Scope, p: Prompt): string | null {
    const now = typedAt(at, p.key);
    if (now === null) return kept(at, p);
    return written(now) && now.trim() !== under(at, p).trim() ? now : null;
  }
  const shown = (at: Scope, p: Prompt) => typedAt(at, p.key) ?? kept(at, p) ?? under(at, p);
  /** A prompt as it is sent: cut to what is kept of it. */
  function sent(at: Scope, p: Prompt): string {
    const from = own(at, p) ?? under(at, p);
    const cut = [...from.trim()].slice(0, p.most).join("").trim();
    return p.line ? cut.split(/\s+/).join(" ") || "nothing said" : cut;
  }

  /* ── Changes, each kept at once and all of one press together ── */

  /** Writes prompts in a place; null takes one's words away, and what is under them is in force again. */
  function write(at: Scope, changes: Record<string, string | null>) {
    const now = live.current;
    const say: [Prompt, string | null][] = Object.entries(changes).flatMap(([key, text]) => {
      const p = BY_KEY.get(key);
      return p ? [[p, written(text) && text?.trim() !== under(at, p).trim() ? text : null]] : [];
    });
    if (!say.length) return;
    const name = kindIn(at);
    if (name) {
      const texts: KindTexts = { team: {}, members: {} };
      for (const [p, text] of say) {
        if (p.group === "manager") texts.team![p.key as TeamTextKey] = text;
        else texts.members![p.group] = { ...texts.members![p.group], [p.line ? "reads" : "brief"]: text };
      }
      const next = writeKindTexts(name, texts, now.team, ids, offered);
      live.current = { ...now, kinds: next };
      setKinds(next);
      return;
    }
    const base = teamAt(at);
    const next: Team = { ...base, members: { ...base.members } };
    for (const [p, text] of say) {
      const to = text ?? (at === "project" ? everyText(p) : null);
      if (p.group === "manager") next[p.key as TeamTextKey] = to;
      else next.members[p.group] = { ...memberOf(next, p.group), [p.line ? "reads" : "brief"]: to };
    }
    keepTeam(at, next);
  }
  function keepTeam(at: Scope, next: Team) {
    const now = live.current;
    if (at === "project") {
      const mine = ownTeam(next, now.team);
      live.current = { ...now, projectTeam: mine };
      onProjectTeam(mine);
    } else {
      live.current = { ...now, team: next };
      onTeam(next);
    }
  }
  /** What was typed is kept: a moment after the last key, and before anything else is done. */
  function flush() {
    window.clearTimeout(timer.current);
    const now = typed.current;
    if (!now || now.kept) return;
    now.kept = true;
    write(now.scope, { [now.key]: now.text });
  }
  /** Lets go of what the box shows, for what is kept. */
  function settle() {
    flush();
    typed.current = null;
  }
  const last = useRef(flush);
  last.current = flush;
  useEffect(() => () => last.current(), []);

  /** A prompt changed by hand: Undo no longer covers it, and a draft of its old words is let go. */
  function byHand(at: Scope, key: string) {
    setUndo((u) => {
      if (u?.scope !== at) return u;
      const was = u.was.filter((w) => w.key !== key);
      return was.length ? { ...u, was } : null;
    });
    setDraft((d) => (d?.scope === at && d.phase === "done" ? without(d, [key]) : d));
  }
  function type(key: string, text: string) {
    typed.current = { scope, key, text, kept: false };
    byHand(scope, key);
    redraw((n) => n + 1);
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => last.current(), 350);
  }
  function put(key: string, text: string | null) {
    settle();
    byHand(scope, key);
    write(scope, { [key]: text });
    redraw((n) => n + 1);
  }

  /* ── What is on show ── */
  const locked = sel === LOCKED;
  const p = BY_KEY.get(sel) ?? PROMPTS[0];

  function select(key: string) {
    settle();
    const next = BY_KEY.get(key);
    setSel(key);
    setView(next?.view ?? "manager");
    if (next && next.group !== "manager") setAgent(next.group);
    setPane("edit");
  }
  function toScope(next: Scope) {
    settle();
    setMenu(false);
    setPicked(next);
    setDraft(null);
    scopeChip.current?.focus();
  }
  const picking = useRef(select);
  picking.current = select;
  useEffect(
    () =>
      onFindSetting((find) => {
        const key = find.startsWith("prompt:") ? find.slice(7) : null;
        if (key !== null && (key === LOCKED || BY_KEY.has(key))) {
          setQuery("");
          picking.current(key);
        }
      }),
    [],
  );

  const editor = useEditor();
  const files = useTextFiles(
    `prompts ${placeOf(scope)}`,
    PROMPTS.map((one) => ({ key: one.key, text: shown(scope, one), set: (text: string) => put(one.key, text) })),
  );

  const markOf = (at: Scope, one: Prompt) => {
    const mark = drafted.get(`${placeOf(at)} ${one.key}`);
    return mark && mark.text === own(at, one)?.trim() ? mark : null;
  };
  const inherits = scope !== "every" && everyText(p) !== null;
  const mark = markOf(scope, p);
  const origin = mark ? `Drafted by ${mark.who}` : own(scope, p) !== null ? (scope === "every" ? "Changed" : `Only ${scopeName(scope)}`) : inherits ? "From Every project" : "Ruddy’s default";
  const changes = (at: Scope) => PROMPTS.filter((one) => own(at, one) !== null).length;
  const answers = answersOf(teamAt(scope));
  const pending = draft?.phase === "done" && draft.scope === scope && draft.results.some((one) => one.key === sel);

  /** What keeps a prompt from being sent as it is written. */
  const snags: ReactNode[] = [];
  if (!locked) {
    const text = shown(scope, p);
    if ((p.group !== "manager" && !isOn(scope, p.group)) || (p.key === "answering" && !answers))
      snags.push(
        <span key="off" className="sp-pill warn">
          Off · not sent
        </span>,
      );
    if (p.place && own(scope, p) !== null && !text.includes(p.place))
      snags.push(
        <button key="place" type="button" className="sp-pill warn" onClick={() => put(p.key, `${text}${/\s$/.test(text) ? "" : " "}${p.place}`)}>
          {p.place} missing · Insert
        </button>,
      );
    if (!text.trim() && under(scope, p))
      snags.push(
        <span key="empty" className="sp-pill warn">
          Empty · {inherits ? "Every project’s" : "default"} is sent
        </span>,
      );
  }

  /* ── The final prompt ── */
  const edit = (one: Prompt): Part => ({ kind: "edit", text: sent(scope, one), key: one.key });
  const data = (text: string): Part => ({ kind: "data", text });
  const byKey = (key: string) => BY_KEY.get(key) as Prompt;
  /** A prompt with what Ruddy puts in its words in braces. */
  const withPlace = (one: Prompt, value: string): Part[] =>
    sent(scope, one)
      .split(one.place as string)
      .flatMap((text, i) => [...(i ? [data(value)] : []), { kind: "edit" as const, text, key: one.key }]);
  function message(): Part[] {
    const on = AGENTS.filter(({ id }) => isOn(scope, id));
    const swarm = on.flatMap(({ id, name }, i): Part[] => {
      const m = memberAt(scope, id);
      const runs = [m.model, m.effort, isFast(m) && "fast", m.full && "full control"].filter(Boolean).join(", ");
      return [data(`${i ? "\n" : ""}- ${id}: ${name}${runs ? ` (${runs})` : ""}: `), edit(byKey(`${id}-reads`))];
    });
    return fill(answers ? words.message : words.messageQuiet, {
      instructions: [edit(byKey("instructions"))],
      swarm: swarm.length ? swarm : [data("nobody: do the work yourself.")],
      answering: [edit(byKey("answering"))],
      call: [{ kind: "lock", text: CALL }],
    });
  }
  function compile(): Part[] {
    if (view === "manager") return [...message(), data(TASK)];
    if (view === "fork") return [...message(), ...withPlace(byKey("forkNote"), FORKED), data("\n\nTry a darker palette instead.")];
    if (view === "brief") return fill(words.handoff, { title: [data("Title screen")], start: [edit(byKey(`${agent}-brief`))], brief: [data("Draw the duck for src/title.tsx. Save it as assets/duck.png.")] });
    const workers = AGENTS.filter(({ id }) => ready.includes(id)).map(({ id, name }) => {
      const m = memberAt(scope, id);
      const now = m.on ? `asked for ${m.tags.join(", ") || "anything"}, on ${m.model ? `${m.model} ${m.effort ?? ""}`.trim() : "its default model"}` : "not asked";
      return `- ${id} (${name}). Now: ${now}.\n  Models:\n    …`;
    });
    return [
      ...withPlace(byKey("assembleSystem"), LISTED),
      data(`\n\n${kind ? `Kind of work the user wants a swarm for: ${kind}\n` : ""}Task: ${TASK}\n\nProject: ${project?.name ?? "…"}\nTop folder: …\n\nWorkers:\n${workers.join("\n")}`),
    ];
  }
  const parts = compile();
  const whole = parts.map((part) => part.text).join("");
  const diff = useMemo(() => (locked || right !== "diff" ? [] : lineDiff(ruddys(scope, p).split("\n"), shown(scope, p).split("\n"))), [locked, right, scope, sel, shown(scope, p), ruddys(scope, p)]); // eslint-disable-line react-hooks/exhaustive-deps
  const added = diff.filter(([sign]) => sign === "add").length;
  const taken = diff.filter(([sign]) => sign === "del").length;
  const offNow = view === "brief" ? (isOn(scope, agent) ? null : agent) : view === "manager" && !locked && p.line && !isOn(scope, p.group) ? p.group : null;

  // The prompt picked is brought into view in the message.
  useEffect(() => {
    const box = out.current;
    if (!box) return;
    const at = box.querySelector<HTMLElement>('[data-sel="true"]');
    box.scrollTop = at ? Math.max(0, at.offsetTop - 60) : 0;
  }, [sel, view, agent, right, scope, pane]);

  /* ── Draft with Agent ── */
  function blocked(id: string): string | null {
    const status = agents.find((a) => a.id === id);
    if (!status?.installed || !status.supported) return "Not installed";
    if (status.signedIn === false) return "Not signed in";
    return off.includes(id) ? "Off" : null;
  }
  /** The prompts an agent may write: for all of them, those that are sent. */
  const draftKeys = (d: Draft) =>
    d.target === "all" ? PROMPTS.filter((one) => (one.group === "manager" ? one.key !== "answering" || answers : isOn(d.scope, one.group))).map((one) => one.key) : [d.target];

  /** What an agent is told to write: `reply` where it is Ruddy that reads the answer. */
  function brief(d: Draft, reply: boolean): string {
    const keys = draftKeys(d);
    const single = d.target === "all" ? null : byKey(d.target);
    const field = !single ? "manager" : single.line ? "reads" : single.group !== "manager" ? "brief" : single.key === "answering" || single.key === "assembleSystem" ? single.key : "manager";
    const place = d.scope === "every" ? "Every project" : kindIn(d.scope) ? `${kindIn(d.scope)} (a kind of work)` : `${scopeName(d.scope)} (one project)`;
    const prompts = keys.map((key) => {
      const one = byKey(key);
      return `### ${reply ? key : fullName(one)}\n${fullName(one)}. ${one.when}. At most ${one.most} characters${one.line ? ", on one line" : ""}.\n<<<\n${sent(d.scope, one)}\n>>>`;
    });
    return [
      reply
        ? "Rewrite the prompts below. Keep what still fits, and change only what the goal and styles call for."
        : "You write system prompts for Ruddy, an app where a manager agent hands parts of a task to worker agents.\nRewrite the prompts below. Keep what still fits, and change only what the goal and styles call for.",
      `Scope: ${place}\nGoal: ${d.goal.trim().replace(/\s+/g, " ") || "none given"}\nStyles:\n${d.styles.map((name) => `- ${name}: ${STYLES[name][field]}`).join("\n") || "- none picked"}`,
      `Workers, and what each is asked for:\n${AGENTS.map(({ id, name }) => `- ${id}: ${name}: ${isOn(d.scope, id) ? memberAt(d.scope, id).tags.join(", ") || "anything" : "off"}`).join("\n")}`,
      "Rules:\n- Short, plain sentences. Stay within each prompt's limit.\n- Keep words in braces, such as {LISTED} and {agents}, exactly as they are.\n- Do not add the swarm list or the commands: Ruddy adds those itself.\n- Leave out any prompt you would not change.",
      `The prompts now:\n${prompts.join("\n\n")}`,
      ...(reply ? [] : ["Answer with each new prompt whole, in a code block of its own under its name, and why in at most 8 words."]),
    ].join("\n\n");
  }

  /** The draft without some of its prompts; put away once none is left. */
  function without(d: Draft, keys: string[]): Draft | null {
    const results = d.results.filter((one) => !keys.includes(one.key));
    return results.length || !d.results.length ? { ...d, results } : null;
  }
  function openDraft(target: string) {
    settle();
    setCopied(null);
    if (draft?.target === target) return setDraft(null);
    setDraft({ id: Date.now(), target, scope, goal: "", styles: [], phase: "ask", who: "", on: "", results: [], error: null });
    window.requestAnimationFrame(() => root.current?.querySelector<HTMLElement>(".sp-goal")?.focus({ preventScroll: true }));
  }
  const canGo = (d: Draft) => !blocked(lead.agent) && (d.target === "all" || Boolean(d.goal.trim()) || d.styles.length > 0);
  const running = useRef(0);
  async function generate(d: Draft) {
    settle();
    const now = leadNow(lead, offered);
    const id = ++running.current;
    const busy: Draft = { ...d, id: Date.now(), phase: "busy", who: nameOf(lead.agent), on: now.words, results: [], error: null };
    setDraft(busy);
    const mine = (was: Draft | null) => running.current === id && was?.id === busy.id && was.phase === "busy";
    try {
      const { drafts } = await api.draftPrompts({
        agent: lead.agent,
        model: now.model,
        effort: now.effort,
        fast: now.fast,
        projectId: d.scope === "project" ? (project?.id ?? null) : null,
        keys: draftKeys(d),
        text: brief(d, true),
      });
      // What was typed meanwhile is what a draft is held against.
      const results = drafts.flatMap((one) => {
        const prompt = BY_KEY.get(one.key);
        const before = prompt ? latest.current(d.scope, prompt) : "";
        return prompt && one.text.trim() !== before.trim() ? [{ key: one.key, before, text: one.text, why: one.why }] : [];
      });
      setDraft((was) => (mine(was) ? { ...busy, phase: "done", results } : was));
    } catch (err) {
      setDraft((was) => (mine(was) ? { ...busy, phase: "ask", error: String(err instanceof Error ? err.message : err) } : was));
    }
  }
  const latest = useRef(shown);
  latest.current = shown;

  function accept(d: Draft, ones: DraftOne[]) {
    settle();
    const was = ones.map((one) => ({ key: one.key, text: kept(d.scope, byKey(one.key)) }));
    write(d.scope, Object.fromEntries(ones.map((one) => [one.key, one.text])));
    for (const one of ones) drafted.set(`${placeOf(d.scope)} ${one.key}`, { text: one.text.trim(), who: d.who, on: d.on, why: one.why });
    setUndo((u) => ({ id: d.id, scope: d.scope, who: d.who, was: [...(u?.id === d.id ? u.was : []), ...was] }));
    setDraft(without(d, ones.map((one) => one.key)));
  }
  function undoDraft(u: Undo) {
    settle();
    write(u.scope, Object.fromEntries(u.was.map(({ key, text }) => [key, text])));
    setUndo(null);
  }

  const draftButton = (target: string) => {
    const on = draft?.target === target;
    return (
      <button type="button" className={target === "all" ? "sp-btn" : "sp-btn sm"} aria-pressed={on} title={target === "all" ? `Draft every prompt for ${scopeName(scope)}` : `Draft ${p.label}`} onClick={() => openDraft(target)}>
        <span className={on && draft.phase === "busy" ? "sp-spin" : "sp-wand"}>
          <Icon name="wand" small />
        </span>
        <span className={target === "all" ? "sp-word" : undefined}>{target === "all" ? "Draft with Agent" : "Draft"}</span>
      </button>
    );
  };

  function draftPanel(target: "all" | string) {
    const d = draft;
    if (!d || (target === "all" ? d.target !== "all" : d.target !== target)) return null;
    const all = d.target === "all";
    const title = all ? `Draft for ${scopeName(d.scope)}` : `Draft ${byKey(d.target).label}`;
    const leave = () => {
      running.current++;
      setDraft(null);
    };
    // Esc puts an unwritten draft away; written ones stay, and Settings with them.
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || event.defaultPrevented || event.nativeEvent.isComposing) return;
      event.preventDefault();
      if (d.phase === "ask") leave();
    };
    if (d.phase === "ask") {
      const why = blocked(lead.agent);
      return (
        <section className="sp-draft" aria-label={title} onKeyDown={onKeyDown}>
          <div className="sp-line">
            <strong>{title}</strong>
          </div>
          <input
            type="text"
            className="sp-goal"
            value={d.goal}
            placeholder={all ? "Goal, if any" : "What should change?"}
            aria-label="Goal"
            autoComplete="off"
            onChange={(event) => setDraft({ ...d, goal: event.target.value })}
            onKeyDown={(event) => {
              if (event.key !== "Enter" || event.nativeEvent.isComposing || !canGo(d)) return;
              event.preventDefault();
              void generate(d);
            }}
          />
          <div className="sp-line" role="group" aria-label="Style">
            {Object.keys(STYLES).map((name) => {
              const on = d.styles.includes(name);
              return (
                <button key={name} type="button" className="sp-btn sm" aria-pressed={on} title={STYLES[name].why} onClick={() => setDraft({ ...d, styles: on ? d.styles.filter((one) => one !== name) : [...d.styles, name] })}>
                  {name}
                </button>
              );
            })}
          </div>
          {d.error && (
            <p className="sp-error" role="alert">
              {d.error}
            </p>
          )}
          <div className="sp-line">
            <LeadPicker lead={lead} onLead={setLead} blocked={blocked} offered={offered} loadingOptions={loadingOptions} onRetryOptions={onRetryOptions} />
            {why && <span className="sp-pill warn">{why}</span>}
            <span className="sp-grow" />
            <button type="button" className="sp-btn sm" onClick={leave}>
              Cancel
            </button>
            <button type="button" className="sp-btn sm go" disabled={!canGo(d)} onClick={() => void generate(d)}>
              <Icon name="wand" small />
              Generate
            </button>
          </div>
          <div className="sp-own">
            <span>Or use your own agent</span>
            <button
              type="button"
              className="sp-btn sm"
              onClick={() => {
                settle();
                void copy(brief(d, false)).then((ok) => {
                  setCopied(ok ? "yes" : "no");
                  window.setTimeout(() => setCopied(null), 1800);
                });
              }}
            >
              <Icon name={copied === "yes" ? "check" : copied === "no" ? "close" : "copy"} small />
              <span aria-live="polite">{copied === "yes" ? "Copied" : copied === "no" ? "Copy failed" : "Copy prompt for your agent"}</span>
            </button>
          </div>
        </section>
      );
    }
    const busy = d.phase === "busy";
    const n = d.results.length;
    return (
      <section className="sp-draft" aria-label={title} onKeyDown={onKeyDown}>
        <div className="sp-line" role="status">
          {busy && (
            <span className="sp-spin">
              <Icon name="wand" small />
            </span>
          )}
          <strong>{busy ? `${d.who} is drafting` : n ? (all ? `${n} draft${n === 1 ? "" : "s"} by ${d.who}` : `Draft by ${d.who}`) : "Nothing to change"}</strong>
          <span className="sp-pill">{d.on}</span>
          <span className="sp-grow" />
          {busy && (
            <button type="button" className="sp-btn sm" onClick={leave}>
              Cancel
            </button>
          )}
        </div>
        {!busy && n > 0 && (
          <div className="sp-out" tabIndex={0} role="group" aria-label="Drafts">
            {d.results.map((one) => {
              const prompt = byKey(one.key);
              const rows = lineDiff(one.before.trim().split("\n"), one.text.trim().split("\n"));
              const over = chars(one.text.trim()) - prompt.most;
              return (
                <article key={one.key} className="sp-one">
                  <div className="sp-line">
                    {all && prompt.group !== "manager" && <AgentLogo agent={prompt.group} size={15} />}
                    <b>{fullName(prompt)}</b>
                    <span className="sp-why">{one.why && `Why: ${one.why}`}</span>
                    {over > 0 && <span className="sp-pill warn">last {over} cut</span>}
                    {prompt.place && !one.text.includes(prompt.place) && <span className="sp-pill warn">{prompt.place} missing</span>}
                    {all && (
                      <>
                        <button type="button" className="sp-btn sm" aria-label={`Discard ${fullName(prompt)}`} onClick={() => setDraft(without(d, [one.key]))}>
                          Discard
                        </button>
                        <button type="button" className="sp-btn sm" aria-label={`Accept ${fullName(prompt)}`} onClick={() => accept(d, [one])}>
                          Accept
                        </button>
                      </>
                    )}
                  </div>
                  <pre className="sp-diff">
                    <DiffRows rows={rows.filter((row, i) => row[0] || rows[i - 1]?.[0] || rows[i + 1]?.[0])} />
                  </pre>
                </article>
              );
            })}
          </div>
        )}
        {!busy && (
          <div className="sp-line">
            <button type="button" className="sp-btn sm" onClick={() => setDraft({ ...d, phase: "ask", results: [] })}>
              <Icon name="back" small />
              Change
            </button>
            <span className="sp-grow" />
            {n > 0 && (
              <button type="button" className="sp-btn sm" onClick={leave}>
                {all ? "Discard all" : "Discard"}
              </button>
            )}
            <button type="button" className="sp-btn sm go" onClick={() => (n ? accept(d, d.results) : leave())}>
              {n ? (all ? `Accept all ${n}` : "Accept") : "Done"}
            </button>
          </div>
        )}
      </section>
    );
  }

  /* ── The rail ── */
  const q = query.trim().toLowerCase();
  const groups = ["manager", ...AGENTS.map(({ id }) => id as string)].map((group) => {
    const name = group === "manager" ? "Manager" : nameOf(group);
    return {
      group,
      name,
      prompts: PROMPTS.filter((one) => one.group === group && (!q || `${name} ${one.label} ${shown(scope, one)}`.toLowerCase().includes(q))),
      lock: group === "manager" && (!q || "manager built-in commands locked".includes(q)),
    };
  });
  const listed = groups.filter((one) => one.prompts.length || one.lock);
  const item = (key: string, label: string, tail: ReactNode) => (
    <button key={key} type="button" className="sp-item" data-find={`prompt:${key}`} aria-current={sel === key ? "true" : undefined} onClick={() => select(key)}>
      <span>{label}</span>
      {tail}
    </button>
  );
  const dot = <span className="sp-dot" role="img" aria-label="Changed" title="Changed" />;

  /* ── Where it is changed ── */
  const kindNames = [...PRESETS.map((preset) => preset.name), ...kinds.own.filter((one) => one.team).map((one) => one.name)];
  const scopeRow = (at: Scope, drawing: string) => {
    const n = changes(at);
    return (
      <button key={at} type="button" role="menuitemradio" data-item="" aria-checked={scope === at} onClick={() => toScope(at)}>
        <Drawing d={drawing} size={15} />
        <span>{scopeName(at)}</span>
        {n > 0 && <small>{n} changed</small>}
      </button>
    );
  };
  const kindDrawing = (name: string) => presetNamed(name)?.icon ?? YOURS;

  const total = chars(shown(scope, p).trim());
  const over = total - p.most;
  const undoing = undo && !draft ? undo : null;

  return (
    <div className="sp" ref={root} data-pane={pane}>
      <header className="sp-top">
        <div className="sp-title">
          <h2>Ruddy System Prompt</h2>
          <p>What Ruddy tells the manager and each worker</p>
        </div>
        {!kind && (
          <span className="sp-switch" title={ANSWERS_TITLE}>
            <button
              type="button"
              className="set-switch"
              role="switch"
              aria-checked={answers}
              aria-label={ANSWERS_LABEL}
              onClick={() => {
                settle();
                keepTeam(scope, { ...teamAt(scope), answers: answers ? false : undefined });
              }}
            />
            <span className="sp-word" aria-hidden="true">
              {ANSWERS_LABEL}
            </span>
          </span>
        )}
        <button ref={scopeChip} type="button" className="sp-btn" aria-haspopup="menu" aria-expanded={menu} aria-label={`For ${scopeName(scope)}`} onClick={() => setMenu(!menu)}>
          <Drawing d={scope === "every" ? EVERY : kind ? kindDrawing(kind) : FOLDER} size={15} />
          <span className="sp-scope">{scopeName(scope)}</span>
          <Icon name="down" small />
        </button>
        {menu && (
          <PickerFloat
            id="sp-scope"
            anchor={() => scopeChip.current}
            align="right"
            className="sp-menu"
            label="What to change"
            onClose={(refocus) => {
              setMenu(false);
              if (refocus) scopeChip.current?.focus();
            }}
          >
            <p>Usual swarm</p>
            {scopeRow("every", EVERY)}
            {project && scopeRow("project", FOLDER)}
            <p>Kind of work</p>
            {kindNames.map((name) => scopeRow(`kind:${name}`, kindDrawing(name)))}
          </PickerFloat>
        )}
        {draftButton("all")}
      </header>
      {draftPanel("all")}
      <div className="sp-body">
        <nav className="sp-tree" aria-label="Prompts">
          <label className="set-find">
            <Icon name="search" small />
            <input
              type="search"
              value={query}
              placeholder="Search"
              aria-label="Search prompts"
              autoComplete="off"
              spellCheck={false}
              onChange={(event) => setQuery(event.target.value)}
              onKeyDown={(event) => {
                if (event.key !== "Escape" || !query) return;
                event.preventDefault();
                setQuery("");
              }}
            />
          </label>
          {listed.map(({ group, name, prompts, lock }, i) => (
            <Fragment key={group}>
              {group !== "manager" && (i === 0 || listed[i - 1].group === "manager") && <h3 className="sp-part">Workers</h3>}
              <div className="sp-group">
                {group === "manager" ? <Icon name="helper" small /> : <AgentLogo agent={group} size={15} />}
                <span>{name}</span>
                {group !== "manager" && !isOn(scope, group) && <em>Off</em>}
              </div>
              {prompts.map((one) => item(one.key, one.label, own(scope, one) !== null && dot))}
              {lock && item(LOCKED, "Built-in commands", <span className="sp-lock"><Icon name="lock" small /></span>)}
            </Fragment>
          ))}
          {!listed.length && <p className="sp-none">No match</p>}
        </nav>

        <section className="sp-ed" aria-label={locked ? "Built-in commands" : fullName(p)}>
          <div className="sp-bar">
            <button type="button" className="sp-btn sm sp-to-list" aria-label="Prompts" title="Prompts" onClick={() => setPane("list")}>
              <Icon name="list" small />
            </button>
            {locked ? <Icon name="lock" small /> : p.group === "manager" ? <Icon name="helper" small /> : <AgentLogo agent={p.group} size={15} />}
            <strong>{locked ? "Built-in commands" : p.label}</strong>
            {!locked && own(scope, p) !== null && dot}
            <span className="sp-grow" />
            {snags}
            {locked ? (
              <span className="sp-pill">Locked</span>
            ) : (
              <span className={own(scope, p) !== null ? "sp-pill own" : "sp-pill"} title={mark ? [mark.why, mark.on].filter(Boolean).join(" · ") : undefined}>
                {origin}
              </span>
            )}
            <button type="button" className="sp-btn sm sp-to-preview" onClick={() => setPane("preview")}>
              <Icon name="panel" small />
              Preview
            </button>
            <small className="sp-when">{locked ? "Added by Ruddy to every manager message" : p.when}</small>
          </div>
          {locked ? (
            <pre className="sp-locked" tabIndex={0}>
              {message()
                .map((part, i, all) => (part.kind === "lock" ? part.text : all[i - 1]?.kind === "lock" ? "…" : ""))
                .join("")
                .trim()}
            </pre>
          ) : (
            <Lined
              id={`${scope} ${p.key}`}
              label={fullName(p)}
              text={shown(scope, p)}
              placeholder={under(scope, p) || "nothing said"}
              readOnly={pending}
              onText={(text) => type(p.key, text)}
              onBlur={flush}
            />
          )}
          {!locked && draftPanel(p.key)}
          {!locked && (
            <div className="sp-foot">
              <span className="sp-count" data-state={over > 0 ? "over" : total > p.most * 0.85 ? "near" : undefined}>
                {count(total)} / {count(p.most)}
                {over > 0 ? ` · last ${count(over)} cut` : ` · ≈${count(tokens(shown(scope, p).trim()))} tokens`}
              </span>
              <span className="sp-grow" />
              {files.error && (
                <span className="sp-error" role="alert">
                  {files.error}
                </span>
              )}
              {(own(scope, p) !== null || !shown(scope, p).trim()) && !pending && (kept(scope, p) !== null || typedAt(scope, p.key) !== null) && (
                <button type="button" className="sp-btn sm" title={inherits ? "Back to Every project’s words" : "Back to Ruddy’s own words"} onClick={() => put(p.key, null)}>
                  {inherits ? "Use Every project’s" : "Reset"}
                </button>
              )}
              {draftButton(p.key)}
              <button
                type="button"
                className="sp-btn sm"
                aria-label={`Open in ${editor?.name ?? "your editor"}`}
                title={`Open in ${editor?.name ?? "your editor"}. Saving there changes it here.`}
                onClick={() => {
                  settle();
                  void files.open(p.key, fileName(p, scope === "every" ? null : scopeName(scope)), shown(scope, p));
                }}
              >
                {files.linked(p.key) ? <span className="sp-live" aria-hidden="true" /> : <Icon name="terminal" small />}
                {editor?.short ?? "Editor"}
                {files.linked(p.key) && " · live"}
              </button>
            </div>
          )}
        </section>

        <section className="sp-pv" aria-label="Final prompt">
          <div className="sp-pv-head">
            <button type="button" className="sp-btn sm sp-to-edit" onClick={() => setPane("edit")}>
              <Icon name="back" small />
              Editor
            </button>
            <div className="set-seg" role="radiogroup" aria-label="Show">
              {(
                [
                  ["final", "Final prompt"],
                  ["diff", "Diff vs default"],
                ] as const
              ).map(([id, name]) => (
                <button key={id} type="button" role="radio" aria-checked={right === id} onClick={() => setRight(id)}>
                  {name}
                </button>
              ))}
            </div>
          </div>
          {right === "final" ? (
            <>
              <div className="sp-tabs" role="group" aria-label="Message">
                {VIEWS.map(([id, name]) => (
                  <button key={id} type="button" aria-pressed={view === id} onClick={() => setView(id)}>
                    {name}
                  </button>
                ))}
              </div>
              {view === "brief" && (
                <div className="sp-tabs" role="group" aria-label="Worker">
                  {AGENTS.map(({ id, name }) => (
                    <button key={id} type="button" title={name} aria-label={name} aria-pressed={agent === id} onClick={() => setAgent(id)}>
                      <AgentLogo agent={id} size={15} />
                      {agent === id && name}
                    </button>
                  ))}
                </div>
              )}
              <div className="sp-legend">
                <span data-kind="edit">Editable</span>
                <span data-kind="lock">Locked</span>
                <span data-kind="data">This turn</span>
              </div>
              {offNow && <p className="sp-note">{nameOf(offNow)} is off: Ruddy does not ask it</p>}
              <pre className="sp-final" ref={out} tabIndex={0} aria-label="Final prompt">
                {parts.map((part, i) => (
                  <span
                    key={i}
                    data-kind={part.kind}
                    data-sel={part.key === sel || (locked && part.kind === "lock" && i > 1) || undefined}
                    title={part.key ? fullName(byKey(part.key)) : undefined}
                    onClick={part.key ? () => window.getSelection()?.isCollapsed !== false && select(part.key as string) : undefined}
                  >
                    {part.text}
                  </span>
                ))}
              </pre>
              <div className="sp-pv-foot">
                {count(chars(whole))} characters · ≈{count(tokens(whole))} tokens
              </div>
            </>
          ) : (
            <>
              <pre className="sp-final sp-diff" ref={out} tabIndex={0} aria-label="Diff vs default">
                {locked ? "Locked" : <DiffRows rows={diff} />}
              </pre>
              <div className="sp-pv-foot">{locked ? "" : added || taken ? `+${added} −${taken}` : "Same as Ruddy’s default"}</div>
            </>
          )}
        </section>
      </div>
      {undoing && (
        <div className="sp-undo" role="status">
          <span>
            {undoing.was.length} drafted by {undoing.who}
            {undoing.scope === scope ? "" : ` in ${scopeName(undoing.scope)}`}
          </span>
          <button type="button" onClick={() => undoDraft(undoing)}>
            Undo
          </button>
          <button type="button" aria-label="Dismiss" onClick={() => setUndo(null)}>
            <Icon name="close" small />
          </button>
        </div>
      )}
    </div>
  );
}
