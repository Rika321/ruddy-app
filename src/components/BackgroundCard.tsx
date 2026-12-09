// What the agent left running when its turn ended (`runner.rs`): a card under the turn for each
// command or helper, with how long it has run and Stop, then how it ended. The turn itself is
// over: the thread is idle, and the next message goes to the agent at once.

import { useEffect, useState } from "react";
import { brief } from "../lib/turns";
import type { BackgroundItem } from "../lib/turns";
import { Icon } from "./Icon";
import "../background.css";

const ENDED = { done: "Finished", failed: "Failed", stopped: "Stopped" } as const;

/** The time now, once a second while `ticking`. */
function useTick(ticking: boolean): number {
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    if (!ticking) return;
    setNow(Date.now());
    const tick = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(tick);
  }, [ticking]);
  return now;
}

export function BackgroundCard({ item, onStop }: { item: BackgroundItem; onStop?(task: string): Promise<void> }) {
  const running = item.state === "running";
  const now = useTick(running);
  const [stopping, setStopping] = useState(false);
  const label = item.state !== "running" ? ENDED[item.state] : stopping ? "Stopping" : "In the background";
  const ran = Math.max(0, (item.endedAt ?? now) - item.since);
  const icon = item.state === "done" ? "check" : item.state === "failed" ? "alert" : "stop";

  async function stop() {
    if (!onStop) return;
    setStopping(true);
    try {
      await onStop(item.task);
    } catch {
      // Claude Code did not take the request: it can be asked again.
      setStopping(false);
    }
  }

  return (
    // Its time ticks each second: what it is and how it ended are read from the card, not announced.
    <article className="bg-card" data-state={item.state} aria-label={`${label}: ${item.what}`} aria-live="off">
      <div className="bg-card-head">
        {running ? <span className="bg-spin" aria-hidden="true" /> : <Icon name={icon} small />}
        <strong>{label}</strong>
        <span className="bg-what" title={item.what}>
          {item.what}
        </span>
        <span className="bg-time" title={running ? "Running for" : "Ran for"}>
          {brief(ran)}
        </span>
        {running && onStop && (
          <button type="button" className="bg-stop" disabled={stopping} title={item.command ? "Stop this command" : "Stop it"} onClick={stop}>
            <Icon name="stop" small />
            Stop
          </button>
        )}
      </div>
      {item.command && (
        <code className="bg-command" title={item.command}>
          {item.command}
        </code>
      )}
    </article>
  );
}

export function BackgroundCards({ items, onStop }: { items: BackgroundItem[]; onStop?(task: string): Promise<void> }) {
  return (
    <div className="bg-cards">
      {items.map((item) => (
        <BackgroundCard key={item.id} item={item} onStop={onStop} />
      ))}
    </div>
  );
}
