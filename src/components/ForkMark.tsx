import { useCallback, useRef, useState } from "react";
import { useDismiss } from "../lib/dismiss";
import { ago, isBusy } from "../lib/format";
import type { ThreadSummary } from "../lib/types";
import { Icon } from "./Icon";

/**
 * Under a message that forks were cut before: how many, and a list to open one.
 * (Candidate A of the New thread and Fork mocks, after Claude Code's "2 forks from here".)
 */
export function ForkMark({ forks, onOpen }: { forks: ThreadSummary[]; onOpen(threadId: string): void }) {
  const [open, setOpen] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  const close = useCallback(() => setOpen(false), []);
  useDismiss(box, open, close);
  const label = forks.length === 1 ? "1 fork from here" : `${forks.length} forks from here`;

  return (
    <div className="fork-mark" ref={box}>
      <button
        type="button"
        className="fork-chip"
        aria-haspopup="menu"
        aria-expanded={open}
        onClick={() => setOpen((was) => !was)}
      >
        <Icon name="fork" small />
        {label}
      </button>
      {open && (
        <div className="fork-list" role="menu" aria-label={label}>
          {forks.map((fork) => (
            <button
              key={fork.id}
              type="button"
              role="menuitem"
              title={fork.title}
              onClick={() => {
                setOpen(false);
                onOpen(fork.id);
              }}
            >
              <Icon name="fork" small />
              <span className="title">{fork.title}</span>
              {isBusy(fork) ? (
                <>
                  <span className={fork.status === "waiting" ? "dot bad live" : "dot good live"} aria-hidden="true" />
                  <span className="sr-only">{fork.status === "waiting" ? "waiting on you" : "working"}</span>
                </>
              ) : (
                <span className="when">{ago(fork.lastActiveAt)}</span>
              )}
            </button>
          ))}
        </div>
      )}
    </div>
  );
}

interface LineProps {
  /** The thread the fork was cut from, when it is still there. */
  parent: { id: string; title: string } | null;
  /** The fork is not sent yet: what it sends starts below this line. */
  draft?: boolean;
  onOpen?(threadId: string): void;
}

/**
 * The line in a fork where its own messages begin. What is above it came over
 * from the thread it was cut from, which this names and opens.
 */
export function ForkLine({ parent, draft, onOpen }: LineProps) {
  const from = parent && (
    <button type="button" className="fork-link" title={parent.title} onClick={() => onOpen?.(parent.id)}>
      {parent.title}
    </button>
  );
  return (
    <div className="fork-line">
      <span className="rule" aria-hidden="true" />
      <span className="words">
        <Icon name="fork" small />
        {draft && from ? (
          <span>Forked here. {from} stays as it is.</span>
        ) : from ? (
          <span>Forked here from {from}</span>
        ) : (
          <span>Forked here</span>
        )}
      </span>
      <span className="rule" aria-hidden="true" />
    </div>
  );
}
