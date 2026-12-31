import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { api } from "../lib/api";
import { keys } from "../lib/platform";
import type { AgentStatus, UsageView, UsageWindow } from "../lib/types";
import {
  ageWords,
  changedAccounts,
  creditsRow,
  goneOf,
  isOver,
  NO_USAGE,
  resetDate,
  resetLong,
  resetShort,
  shown,
  staleOf,
  STATE_WORDS,
  storedUsageMode,
  storeUsageMode,
  tickAt,
  tightest,
  toAsk,
  toneOf,
  updatedWords,
  usageRows,
  usageSummary,
} from "../lib/usage";
import type { UsageMode, UsageRow } from "../lib/usage";
import { AgentLogo } from "./AgentLogo";
import { copy } from "./CopyButton";
import { Icon } from "./Icon";
import "../context.css";
import "../usage.css";

/** How far down the Mac's own window buttons reach: they are drawn over whatever is there. */
const WINDOW_BUTTONS = 56;

/** The first look waits until the window is up and the agents have said who is signed in. */
const FIRST_LOOK = 1500;

export interface Usage {
  rows: UsageRow[];
  mode: UsageMode;
  setMode(mode: UsageMode): void;
  /** Asks the agents that are on and signed in, or only these. `force` is the user's own doing. */
  refresh(force: boolean, only?: string[]): void;
  /** An agent's turn ended: it used some of its plan. */
  turnEnded(agent: string): void;
  /** An agent was signed in or out, or given another command: what it said is let go of. */
  startOver(agent: string): void;
}

/** The time, kept current while something counts by it. */
function useNow(every: number): number {
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    const timer = window.setInterval(() => setNow(Date.now()), every);
    return () => window.clearInterval(timer);
  }, [every]);
  return now;
}

/**
 * How much of each plan is used, kept current: what was said last at once, then each agent as it
 * answers. The agents are asked a moment after the first check of them (`checkedAt`), when a turn of
 * theirs ends, and when the window is looked at again after a while; the app itself sees to it that
 * none is asked twice at once, or again too soon.
 */
export function useUsage(agents: AgentStatus[] | null, off: string[], checkedAt: number | null): Usage {
  const [view, setView] = useState<UsageView>(NO_USAGE);
  const [mode, pickMode] = useState<UsageMode>(storedUsageMode);
  const rows = useMemo(() => usageRows(agents, off, view), [agents, off, view]);

  const now = useRef({ agents, off, view });
  now.current = { agents, off, view };
  /** Whose plan each agent's is, to see it change. Never kept. */
  const accounts = useRef(new Map<string, string>());
  /** Agents that were signed in or out here: asked once the next check has said how they are. */
  const anew = useRef(new Set<string>());

  // Agents answer side by side, so an older view can come after a newer one.
  const take = useCallback((next: UsageView) => setView((was) => (next.seq >= was.seq ? next : was)), []);
  const ask = useCallback(
    (ids: string[], force: boolean, forget: string[] = []) => {
      if (!ids.length && !forget.length) return;
      api.usageRefresh(ids, force, forget).then(take, (err) => console.error("ruddy: could not ask for usage", err));
    },
    [take],
  );

  useEffect(() => {
    const stop = api.onUsage(take);
    api.usageCached().then(take, (err) => console.error("ruddy: could not read usage", err));
    return stop;
  }, [take]);

  // Signed out, or in with another account: the numbers were not this one's.
  useEffect(() => {
    const changed = changedAccounts(agents, accounts.current);
    if (!changed.length) return;
    const wanted = toAsk(agents, now.current.off);
    ask(changed.filter((id) => wanted.includes(id)), true, changed);
  }, [agents, ask]);

  useEffect(() => {
    if (checkedAt === null || !anew.current.size) return;
    const wanted = toAsk(now.current.agents, now.current.off).filter((id) => anew.current.has(id));
    anew.current.clear();
    ask(wanted, true);
  }, [checkedAt, ask]);

  // The first look, and one at an agent that is switched on or signed in later.
  const askable = checkedAt === null ? "" : toAsk(agents, off).join(" ");
  useEffect(() => {
    if (!askable) return;
    const timer = window.setTimeout(() => ask(askable.split(" "), false), FIRST_LOOK);
    return () => window.clearTimeout(timer);
  }, [askable, ask]);

  useEffect(() => {
    const onFocus = () => {
      const { agents, off, view } = now.current;
      ask(staleOf(toAsk(agents, off), view, Date.now()), false);
    };
    window.addEventListener("focus", onFocus);
    return () => window.removeEventListener("focus", onFocus);
  }, [ask]);

  const refresh = useCallback(
    (force: boolean, only?: string[]) => {
      const wanted = toAsk(now.current.agents, now.current.off);
      ask(only ? wanted.filter((id) => only.includes(id)) : wanted, force);
    },
    [ask],
  );
  const turnEnded = useCallback((agent: string) => refresh(false, [agent]), [refresh]);
  const startOver = useCallback(
    (agent: string) => {
      anew.current.add(agent);
      ask([], false, [agent]);
    },
    [ask],
  );
  const setMode = useCallback((next: UsageMode) => {
    storeUsageMode(next);
    pickMode(next);
  }, []);
  return useMemo(() => ({ rows, mode, setMode, refresh, turnEnded, startOver }), [rows, mode, setMode, refresh, turnEnded, startOver]);
}

/** An agent's mark in a ring of its tightest limit. Dashes where it has none to show. */
function Face({ row, mode, now }: { row: UsageRow; mode: UsageMode; now: number }) {
  const top = tightest([row], now)?.window;
  const round = 2 * Math.PI * 9.8;
  const part = top ? Math.max(shown(top.usedPercent, mode), 2) / 100 : 0;
  return (
    <span className={`us-face ${top ? toneOf(top.usedPercent) : "none"} ${row.usage?.error ? "stale" : ""}`}>
      <svg viewBox="0 0 22 22" aria-hidden="true">
        <circle className="t" cx="11" cy="11" r="9.8" />
        {top && <circle className="a" cx="11" cy="11" r="9.8" strokeDasharray={`${(round * part).toFixed(2)} ${round.toFixed(2)}`} transform="rotate(-90 11 11)" />}
      </svg>
      <AgentLogo agent={row.id} size={row.id === "pi" || row.id === "agy" ? 9 : 11} />
      {row.usage?.error && <i className="er" />}
    </span>
  );
}

/**
 * The line over the projects' foot: the agents that have a plan, each in a ring of what is used, and
 * the limit that is nearest to its end. It opens the popover, which App draws.
 */
export function UsageLine({ usage, open, onToggle }: { usage: Usage; open: boolean; onToggle(): void }) {
  const now = useNow(60_000);
  const { rows, mode } = usage;
  if (!rows.length) return null;
  const at = Math.max(now, Date.now());
  const top = tightest(rows, at);
  const faces = rows.filter((row) => row.state === "plan");
  const failed = !top && rows.some((row) => row.usage?.error);
  const said = top ? `${top.row.name} ${top.window.label}: ${shown(top.window.usedPercent, mode)}% ${mode}` : null;
  return (
    <button
      type="button"
      className="us-line"
      aria-haspopup="dialog"
      aria-expanded={open}
      aria-keyshortcuts="Meta+L"
      aria-label={said ? `Usage. Tightest: ${said}` : "Usage"}
      title={`${said ?? "Usage"}  ${keys("⌘L")}`}
      onClick={onToggle}
    >
      <Icon name="gauge" small />
      <span className="words">Usage</span>
      <span className="faces" aria-hidden="true">
        {faces.map((row) => (
          <Face key={row.id} row={row} mode={mode} now={at} />
        ))}
      </span>
      {top && <span className={`us-pc ${toneOf(top.window.usedPercent)}`}>{shown(top.window.usedPercent, mode)}%</span>}
      {failed && (
        <span className="us-pc full">
          <Icon name="alert" small />
        </span>
      )}
    </button>
  );
}

/** One limit: its name, how much of it, and when it starts again. The tick is the time gone. */
function Limit({ window: limit, mode, now }: { window: UsageWindow; mode: UsageMode; now: number }) {
  const over = isOver(limit, now);
  const tone = over ? "calm" : toneOf(limit.usedPercent);
  const value = shown(limit.usedPercent, mode);
  const tick = tickAt(limit, mode, now);
  const gone = goneOf(limit, now);
  const reset = resetLong(limit, now);
  const tip = [gone !== null && `${gone}% of the time gone`, limit.resetsAt !== null && !over && resetDate(limit.resetsAt)].filter(Boolean).join(" · ") || undefined;
  return (
    <div className={over ? "us-limit over" : "us-limit"} title={tip}>
      <span className="n">{limit.label}</span>
      <span
        className={`us-meter ${tone}`}
        role="meter"
        aria-label={limit.name}
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={value}
        aria-valuetext={[`${value}% ${mode}`, reset].filter(Boolean).join(", ")}
      >
        <i style={{ width: `${value ? Math.max(value, 2) : 0}%` }} />
        {tick !== null && <b style={{ left: `${tick}%` }} />}
      </span>
      <span className={`us-pc ${tone}`}>{value}%</span>
      <span className="rs">{resetShort(limit, now)}</span>
    </div>
  );
}

function AgentBlock({ row, mode, now, onRetry, onSettings }: { row: UsageRow; mode: UsageMode; now: number; onRetry(): void; onSettings(): void }) {
  const { usage, state, asking } = row;
  const lacks = state === "signed_out" || state === "missing" || state === "unknown";
  const credits = usage?.credits ? creditsRow(usage.credits, mode) : null;
  const error = asking ? null : usage?.error;
  return (
    <section className={`us-agent ${asking && usage ? "busy" : ""} ${error ? "stale" : ""}`} aria-label={row.name}>
      <div className="us-agent-head">
        <AgentLogo agent={row.id} size={row.id === "pi" || row.id === "agy" ? 15 : 17} />
        <b>{row.name}</b>
        {row.badge && <span className="us-badge">{row.badge}</span>}
        {lacks && <span className={state === "signed_out" ? "us-badge bad" : "us-badge"}>{STATE_WORDS[state]}</span>}
        <span className="grow" />
        {(state === "no_plan" || state === "waiting") && <span className="us-age">{STATE_WORDS[state]}</span>}
        {asking && (
          <span className="us-age" role="status">
            Asking…
          </span>
        )}
        {!asking && usage?.fetchedAt && <span className={error ? "us-age bad" : "us-age"}>{ageWords(usage.fetchedAt, now)}</span>}
        {lacks && (
          <button type="button" className="us-btn" aria-label={`Open Settings for ${row.name}`} onClick={onSettings}>
            Settings
          </button>
        )}
      </div>
      {error && (
        <div className="us-error" role="alert">
          <Icon name="alert" small />
          <span>{error}</span>
          <button type="button" className="us-btn" aria-label={`Retry ${row.name}`} onClick={onRetry}>
            Retry
          </button>
        </div>
      )}
      {usage?.windows.map((window, at) => <Limit key={at} window={window} mode={mode} now={now} />)}
      {credits && (
        <div className="us-limit">
          <span className="n">{credits.label}</span>
          <span className="wide">{credits.value}</span>
        </div>
      )}
      {usage?.status === "ok" && !usage.windows.length && !credits && <div className="us-none">No limits reported</div>}
    </section>
  );
}

interface PopoverProps {
  usage: Usage;
  /** Whether the projects' column shows, and the line with it. */
  beside: boolean;
  onClose(): void;
  /** Opens Settings at the agents. */
  onSettings(): void;
}

/** What each plan has used, over the line; with the projects hidden, in the window's corner. */
export function UsagePopover({ usage, beside, onClose, onSettings }: PopoverProps) {
  const { rows, mode, setMode, refresh } = usage;
  const box = useRef<HTMLDivElement>(null);
  const [place, setPlace] = useState<{ left: number; bottom: number; maxHeight: number } | null>(null);
  const [copied, setCopied] = useState<string | null>(null);
  const copiedFor = useRef<number | undefined>(undefined);
  // It counts on while it shows, and an answer that came since the last tick is not from the future.
  const now = Math.max(useNow(15_000), ...rows.map((row) => row.usage?.fetchedAt ?? 0));
  const line = () => document.querySelector<HTMLElement>(".us-line");

  useLayoutEffect(() => {
    const put = () => {
      const at = line()?.getBoundingClientRect();
      const wide = box.current?.offsetWidth ?? 0;
      const most = Math.max(8, window.innerWidth - wide - 8);
      const lined = at && at.width > 0;
      const bottom = lined ? Math.round(window.innerHeight - at.top + 6) : 12;
      setPlace({
        left: Math.min(most, lined ? Math.max(8, Math.round(at.left)) : 12),
        bottom,
        maxHeight: Math.max(180, window.innerHeight - bottom - WINDOW_BUTTONS),
      });
    };
    put();
    window.addEventListener("resize", put);
    return () => window.removeEventListener("resize", put);
  }, [beside]);

  // The keys come here, and go back to where they were unless they were taken elsewhere meanwhile.
  useLayoutEffect(() => {
    const back = document.activeElement;
    const own = box.current;
    own?.focus({ preventScroll: true });
    return () => {
      if (back instanceof HTMLElement && back.isConnected && (own?.contains(document.activeElement) || document.activeElement === document.body)) back.focus({ preventScroll: true });
    };
  }, []);

  // What is shown is from before: the agents are asked as it opens, those that were not just now.
  useEffect(() => refresh(false), [refresh]);
  useEffect(() => () => window.clearTimeout(copiedFor.current), []);

  useEffect(() => {
    const away = (event: PointerEvent) => {
      const to = event.target as Node;
      // The line closes it itself, on its click.
      if (!box.current?.contains(to) && !line()?.contains(to)) onClose();
    };
    const key = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      // Escape closes this, not Settings behind it, and stops no agent.
      event.preventDefault();
      event.stopPropagation();
      onClose();
    };
    window.addEventListener("pointerdown", away, true);
    window.addEventListener("keydown", key, true);
    return () => {
      window.removeEventListener("pointerdown", away, true);
      window.removeEventListener("keydown", key, true);
    };
  }, [onClose]);

  const plans = rows.filter((row) => row.state === "plan");
  const asking = plans.some((row) => row.asking);
  const ticks = plans.some((row) => row.usage?.windows.some((window) => tickAt(window, mode, now) !== null));

  async function copyAll() {
    setCopied((await copy(usageSummary(rows, mode, now))) ? "Copied" : "Copy failed");
    window.clearTimeout(copiedFor.current);
    copiedFor.current = window.setTimeout(() => setCopied(null), 1600);
  }

  return createPortal(
    <div ref={box} className="us-pop" role="dialog" aria-label="Usage" tabIndex={-1} style={place ?? { opacity: 0 }}>
      <div className="us-head">
        <strong>Usage</strong>
        <span className="us-age">{updatedWords(rows, now)}</span>
        <span className="grow" />
        <div className="us-mode" role="radiogroup" aria-label="Show">
          {(["used", "left"] as const).map((one) => (
            <button key={one} type="button" role="radio" aria-checked={mode === one} onClick={() => setMode(one)}>
              {one === "used" ? "Used" : "Left"}
            </button>
          ))}
        </div>
        <button type="button" className="us-refresh" aria-label="Refresh" title="Refresh" disabled={!plans.length || plans.every((row) => row.asking)} onClick={() => refresh(true)}>
          <span className={asking ? "spin" : undefined}>
            <Icon name="refresh" small />
          </span>
        </button>
      </div>
      <div className="us-list">
        {rows.map((row) => (
          <AgentBlock key={row.id} row={row} mode={mode} now={now} onRetry={() => refresh(true, [row.id])} onSettings={onSettings} />
        ))}
        {!rows.length && <div className="us-none alone">No agent is on</div>}
      </div>
      <div className="us-foot">
        {ticks && <span className="us-key">{mode === "used" ? "Time gone" : "Time left"}</span>}
        <span className="grow" />
        <button type="button" className="us-btn quiet" onClick={() => void copyAll()}>
          <Icon name={copied === "Copied" ? "check" : "copy"} small />
          <span role="status">{copied ?? "Copy summary"}</span>
        </button>
        <button type="button" className="us-btn quiet" onClick={onSettings}>
          <Icon name="sliders" small />
          Settings
        </button>
        <kbd>{keys("⌘L")}</kbd>
      </div>
    </div>,
    document.body,
  );
}
