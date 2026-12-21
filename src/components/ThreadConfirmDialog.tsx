import { useEffect, useRef } from "react";
import { createPortal } from "react-dom";
import type { ThreadSummary } from "../lib/types";
import { isBusy } from "../lib/format";
import { AgentLogo } from "./AgentLogo";
import "../threadconfirm.css";

/**
 * As threads.rs has it: the threads named, then every Worker one of them leads (its `asked.by`),
 * each once, in order. A fork is never followed: it is a thread of its own.
 */
export function expandWithAsked(all: Pick<ThreadSummary, "id" | "asked">[], ids: string[]): string[] {
  const named = new Set(ids);
  const out = [...new Set(ids)];
  for (const t of all) if (t.asked && named.has(t.asked.by) && !out.includes(t.id)) out.push(t.id);
  return out;
}

export interface ThreadConfirm {
  kind: "delete" | "archive";
  /** The threads the user picked. */
  named: ThreadSummary[];
  /** Those, and the Workers they lead, as the backend will act on them. */
  targets: ThreadSummary[];
  /** Forks of any of them: they stay. */
  forks: ThreadSummary[];
}

interface Props extends ThreadConfirm {
  /** An agent's name, from its id. */
  agentName(agent: string): string;
  onConfirm(): void;
  onCancel(): void;
}

const STATUS: Record<string, string> = { idle: "idle", working: "stops", waiting: "stops", failed: "failed" };

const quoted = (title: string) => `“${title}”`;
/** A Worker goes by the name Ruddy gave it; any other thread by its title. */
const labelOf = (t: ThreadSummary) => t.asked?.name || t.title;
const plural = (n: number, one: string, many = `${one}s`) => `${n} ${n === 1 ? one : many}`;

/** What the title of the dialog says, and its button. */
function words({ kind, named, targets }: ThreadConfirm): { title: string; ok: string } {
  const workers = targets.filter((t) => !named.some((n) => n.id === t.id));
  const busy = targets.some(isBusy);
  const what =
    named.length === 1
      ? workers.length
        ? `${quoted(labelOf(named[0]))} and its ${plural(workers.length, "Worker")}`
        : quoted(labelOf(named[0]))
      : workers.length
        ? `${plural(named.length, "thread")} and ${plural(workers.length, "Worker")}`
        : plural(named.length, "thread");
  if (kind === "archive") return { title: `Stop and archive ${what}?`, ok: "Stop and Archive" };
  return {
    title: `Delete ${what}?`,
    ok: `${busy ? "Stop and Delete" : "Delete"}${targets.length > 1 ? ` ${targets.length} threads` : ""}`,
  };
}

/**
 * Candidate B of the delete-workers mocks: Ruddy's own dialog before threads are deleted, or
 * archived while some are at work. Each Worker taken along is a chip with its agent and state;
 * for Delete, two boxes say what Ruddy deletes and what stays. Esc or a click outside cancels.
 */
export function ThreadConfirmDialog(props: Props) {
  const { kind, named, targets, forks, agentName, onConfirm, onCancel } = props;
  const card = useRef<HTMLDivElement>(null);
  const cancel = useRef<HTMLButtonElement>(null);
  const ok = useRef<HTMLButtonElement>(null);
  const latest = useRef({ onCancel });
  latest.current = { onCancel };

  const workers = targets.filter((t) => t.asked);
  const running = targets.filter(isBusy);
  const extra = targets.filter((t) => !named.some((n) => n.id === t.id));
  const agents = [...new Set(targets.map((t) => agentName(t.agent)))];
  const { title, ok: okLabel } = words(props);

  useEffect(() => {
    const opener = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    // Deleting is not undone: the safe button takes the keys. Archiving is.
    (kind === "delete" ? cancel.current : ok.current)?.focus();
    function onKey(event: KeyboardEvent) {
      if (event.key === "Escape") latest.current.onCancel();
      else if (event.key === "Tab") {
        const stops = [...(card.current?.querySelectorAll<HTMLElement>("button:not(:disabled)") ?? [])];
        if (stops.length === 0) return;
        const here = stops.indexOf(document.activeElement as HTMLElement);
        const next = event.shiftKey ? (here <= 0 ? stops.length - 1 : here - 1) : (here + 1) % stops.length;
        stops[next].focus();
      } else return;
      event.preventDefault();
      event.stopPropagation();
    }
    window.addEventListener("keydown", onKey, true);
    return () => {
      window.removeEventListener("keydown", onKey, true);
      if (opener?.isConnected) opener.focus();
    };
  }, [kind]);

  const shownForks = forks.slice(0, 3);
  return createPortal(
    <div className="tcd" role="dialog" aria-modal="true" aria-labelledby="tcd-title">
      <button type="button" className="tcd-scrim" aria-label="Cancel" tabIndex={-1} onClick={onCancel} />
      <div className="tcd-card" ref={card}>
        <h2 id="tcd-title">{title}</h2>
        {workers.length > 0 && (
          <ul className="tcd-chips" aria-label="Workers">
            {workers.map((w) => (
              <li key={w.id} className="tcd-chip" title={agentName(w.agent)}>
                <AgentLogo agent={w.agent} size={16} />
                <span className="tcd-chip-name">{labelOf(w)}</span>
                <span className="tcd-dot" data-s={w.status} aria-hidden="true" />
                {isBusy(w) ? <span className="tcd-stops">stops</span> : <span className="tcd-state">{STATUS[w.status] ?? w.status}</span>}
              </li>
            ))}
          </ul>
        )}
        {kind === "delete" ? (
          <div className="tcd-split">
            <section className="tcd-gone">
              <h3>Deleted in Ruddy</h3>
              <ul>
                {named.slice(0, 3).map((t) => (
                  <li key={t.id}>
                    <AgentLogo agent={t.agent} size={14} />
                    <span className="tcd-cut">{labelOf(t)}</span>
                  </li>
                ))}
                {named.length > 3 && <li>{plural(named.length - 3, "more thread")}</li>}
                {extra.length > 0 && <li>{plural(extra.length, "Worker thread")}</li>}
                {running.length > 0 && (
                  <li>
                    <span className="tcd-dot" data-s="working" aria-hidden="true" />
                    {running.length} stopped first
                  </li>
                )}
                <li>Outputs, pictures, drafts, side chats</li>
              </ul>
            </section>
            <section className="tcd-stay">
              <h3>Stays</h3>
              <ul>
                {shownForks.map((f) => (
                  <li key={f.id}>
                    <span className="tcd-fork" aria-hidden="true">⑂</span>
                    <span className="tcd-cut">{f.title}</span>
                  </li>
                ))}
                {forks.length > shownForks.length && <li>{plural(forks.length - shownForks.length, "more fork")}</li>}
                <li>
                  <span className="tcd-cut">Sessions in {agents.join(", ")}</span>
                </li>
              </ul>
            </section>
          </div>
        ) : (
          running.length > 0 && (
            <p className="tcd-note">
              {running.length === 1 ? `${quoted(labelOf(running[0]))} is` : `${running.length} are`} at work and will be stopped.
            </p>
          )
        )}
        <div className="tcd-end">
          <button type="button" className="tcd-b" ref={cancel} onClick={onCancel}>
            Cancel
          </button>
          <button type="button" className={kind === "delete" ? "tcd-b danger" : "tcd-b go"} ref={ok} onClick={onConfirm}>
            {okLabel}
          </button>
        </div>
      </div>
    </div>,
    document.body,
  );
}
