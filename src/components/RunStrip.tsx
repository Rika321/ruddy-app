import { useEffect, useState } from "react";
import { everyWords } from "../lib/commands";
import { allSections, reportText, resetWords } from "../lib/report";
import type { Goal, Repeat, Report, ReportKind, ReportSection, Thread } from "../lib/types";
import { CommandIcon } from "./CommandMenu";
import { CopyButton } from "./CopyButton";
import { Icon } from "./Icon";

/** A length of time in a few words: 45 s, 6 min, 2 h 5 min. */
function span(secs: number): string {
  if (secs < 60) return `${Math.max(0, Math.round(secs))} s`;
  const minutes = Math.round(secs / 60);
  if (minutes < 60) return `${minutes} min`;
  const rest = minutes % 60;
  return rest ? `${Math.floor(minutes / 60)} h ${rest} min` : `${Math.floor(minutes / 60)} h`;
}

/** Tokens as people say them: 950, 25k, 1.2m. */
function tokens(count: number): string {
  if (count < 1000) return `${count} tokens`;
  if (count < 999_500) return `${Math.round(count / 1000)}k tokens`;
  return `${(count / 1_000_000).toFixed(1).replace(/\.0$/, "")}m tokens`;
}

/** What is left on a countdown: 4:12, 1:03:20. */
function left(ms: number): string {
  const secs = Math.max(0, Math.ceil(ms / 1000));
  const hours = Math.floor(secs / 3600);
  const minutes = Math.floor((secs % 3600) / 60);
  const two = (n: number) => String(n).padStart(2, "0");
  return hours ? `${hours}:${two(minutes)}:${two(secs % 60)}` : `${minutes}:${two(secs % 60)}`;
}

const HELD: Record<string, string> = {
  closed: "Ruddy was closed while it waited",
  stopped: "You pressed Stop",
  failed: "Its last run did not finish",
};

interface Act {
  label: string;
  action: string;
}

function Strip({ icon, good, label, text, meta, acts, onDo }: { icon: "goal" | "loop" | "met" | "pause"; good?: boolean; label: string; text: string; meta: string; acts: Act[]; onDo(action: string): void }) {
  return (
    <div className={good ? "run-strip good" : "run-strip"} role="status">
      <CommandIcon name={icon} />
      <strong>{label}</strong>
      <span className="run-text" title={text}>
        {text}
      </span>
      {meta && <span className="run-meta">{meta}</span>}
      {acts.map((act) => (
        <button key={act.action} type="button" className="run-act tap" onClick={() => onDo(act.action)}>
          {act.label}
        </button>
      ))}
    </div>
  );
}

function goalStrip(goal: Goal): { icon: "goal" | "met" | "pause"; good?: boolean; label: string; meta: string; acts: Act[] } {
  const spent = [goal.secs > 0 && span(goal.secs), goal.tokens > 0 && tokens(goal.tokens)].filter(Boolean).join(" · ");
  const clear: Act = { label: "Clear", action: "goal-clear" };
  const carryOn: Act = { label: "Carry on", action: "goal-resume" };
  if (goal.state === "active") return { icon: "goal", label: "Goal", meta: spent, acts: [clear] };
  if (goal.state === "met") return { icon: "met", good: true, label: "Goal met", meta: spent, acts: [{ label: "Dismiss", action: "goal-dismiss" }] };
  if (goal.state === "paused") return { icon: "pause", label: "Goal paused", meta: goal.note ?? "", acts: [carryOn, clear] };
  return { icon: "pause", label: "Goal stopped", meta: goal.note ?? "", acts: [carryOn, clear] };
}

function loopStrip(loop: Repeat, busy: boolean, now: number): { icon: "loop" | "pause"; label: string; meta: string; acts: Act[] } {
  const end: Act = { label: "End loop", action: "loop-stop" };
  if (loop.held) {
    return { icon: "pause", label: "Loop paused", meta: HELD[loop.held] ?? "It is not counting down", acts: [{ label: "Carry on", action: "loop-resume" }, end] };
  }
  const pace = everyWords(loop.every);
  if (busy) return { icon: "loop", label: "Loop", meta: loop.nextAt > now ? `${pace} · next in ${left(loop.nextAt - now)}` : `${pace} · sends when the agent is done`, acts: [end] };
  return {
    icon: "loop",
    label: "Loop",
    meta: loop.nextAt > now ? `${pace} · next in ${left(loop.nextAt - now)}` : `${pace} · sending`,
    acts: [{ label: "Send now", action: "loop-now" }, end],
  };
}

/**
 * What the thread keeps doing by itself, in a strip over the composer: the goal its agent works
 * towards and the loop that sends a message again. Each says where it stands, and holds the
 * only buttons that end it.
 */
export function RunStrip({ thread, onDo }: { thread: Thread; onDo(action: string): void }) {
  const goal = thread.goal ?? null;
  const loop = thread.repeat ?? null;
  const counting = Boolean(loop && !loop.held);
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (!counting) return;
    setNow(Date.now());
    const timer = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(timer);
  }, [counting]);

  if (!goal && !loop) return null;
  const busy = thread.status === "working" || thread.status === "waiting";
  return (
    <div className="run-strips">
      {goal && <Strip {...goalStrip(goal)} text={goal.text} onDo={onDo} />}
      {loop && <Strip {...loopStrip(loop, busy, now)} text={loop.text} onDo={onDo} />}
    </div>
  );
}

/** A Status, Usage, Context or MCP card that was asked for: what Ruddy knows at once, and the agent's part when it comes. */
export interface ReportAsked {
  id: number;
  kind: ReportKind;
  agentName: string;
  pending: boolean;
  /** What Ruddy itself knows, shown before the agent has answered. */
  own: ReportSection[];
  report?: Report;
  error?: string;
}

const CARD_NAMES: Record<ReportKind, string> = { status: "Status", usage: "Usage", context: "Context", mcp: "MCP" };

/**
 * What the agent says of itself and of the thread, over the composer: who is signed in, the
 * session, how full the context is, what has been used, how much of the plan is, and how its
 * MCP servers stand. It is
 * this view's own and no thread keeps it.
 */
export function ReportCard({ asked, onDismiss }: { asked: ReportAsked; onDismiss(): void }) {
  const sections = allSections(asked.own, asked.report);
  const name = CARD_NAMES[asked.kind];
  // The card inside a sentence, for its buttons.
  const said = asked.kind === "mcp" ? "MCP servers" : name.toLowerCase();
  // A reset that is hours away is said as a time left, which goes on changing.
  const counts = sections.some((section) => section.rows.some((row) => row.resetsAt));
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (!counts) return;
    const timer = setInterval(() => setNow(Date.now()), 30_000);
    return () => clearInterval(timer);
  }, [counts]);

  return (
    <div className="side-card report-card" role="status" aria-label={name}>
      <div className="side-head">
        <CommandIcon name={asked.kind} />
        <strong>{name}</strong>
        <span className="side-note">{asked.pending ? `asking ${asked.agentName}` : asked.error ? `${asked.agentName} did not answer` : "not added to the thread"}</span>
        {sections.length > 0 && <CopyButton text={reportText(sections, now)} label={`Copy the ${said}`} />}
        <button type="button" className="round plain side-close" aria-label={asked.pending ? `Stop waiting for the ${said}` : `Dismiss the ${said}`} onClick={onDismiss}>
          <Icon name="close" small />
        </button>
      </div>
      {sections.map((section) => (
        <section key={section.title} className="report-section" aria-label={section.title}>
          <h3>{section.title}</h3>
          {section.rows.map((row, index) =>
            row.label ? (
              <div key={`${row.label}-${index}`} className="report-row">
                {/* A server's name can be one long word: it breaks before it runs into its value. */}
                <span className="report-label" style={{ overflowWrap: "anywhere" }}>
                  {row.label}
                </span>
                <span className="report-value">
                  {row.percent !== undefined && (
                    <span className={row.percent >= 90 ? "report-bar full" : "report-bar"} aria-hidden="true">
                      <span style={{ width: `${Math.max(2, Math.min(100, row.percent))}%` }} />
                    </span>
                  )}
                  <span>{row.value}</span>
                  {row.resetsAt !== undefined && <span className="report-reset">{resetWords(row.resetsAt, now)}</span>}
                </span>
              </div>
            ) : (
              <p key={`said-${index}`} className="report-said">
                {row.value}
              </p>
            ),
          )}
        </section>
      ))}
      {asked.pending && (
        <div className="side-wait" aria-label={`Waiting for ${asked.agentName}`}>
          <span />
          <span />
          <span />
        </div>
      )}
      {asked.error && <p className="side-error">{asked.error}</p>}
    </div>
  );
}
