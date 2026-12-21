// Under a step that is opened: what it read, changed, found or returned, or a helper's own work
// (details.rs, read from Claude Code's record when it opens).

import { createContext, useContext, useEffect, useState } from "react";
import type { ReactNode } from "react";
import { StepDetailContext, marksWords } from "../lib/details";
import type { Detail, HelperItem } from "../lib/details";
import type { Marks } from "../lib/types";
import type { ToolItem } from "../lib/turns";
import { CopyButton } from "./CopyButton";
import { Icon } from "./Icon";
import { Broom } from "./StorageSettings";
import "../details.css";
import "../storage.css";

/** The open thread's command output and step details were removed to save space (storage.rs). */
export const LogsCleanedContext = createContext(false);

/** Opened under a step whose output or detail was cleaned: a quiet dashed note in its place. */
export function LogsCleaned() {
  return (
    <div className="sto-gone" title="This thread’s command output and step details were removed to save space. The chat stays.">
      <span className="sto-tile" aria-hidden="true">
        <Broom small />
      </span>
      Logs cleaned to save space
    </div>
  );
}

/** A step's counts at the end of its line: "+1 −4", "9 lines", "4 steps". */
export function StepMarks({ marks }: { marks?: Marks }) {
  const words = marksWords(marks);
  if (!words) return null;
  return (
    <span className="step-marks">
      {words.added && <span className="add">{words.added}</span>}
      {words.removed && <span className="del">{words.removed}</span>}
      {words.plain}
    </span>
  );
}

/** Lines of a file, numbered from `from`; in a change, "+" and "-" lines are tinted. */
function Lines({ hunks }: { hunks: { start: number; lines: string[]; signed: boolean }[] }) {
  return (
    <pre className="detail-code">
      {hunks.map((hunk, h) => {
        let n = hunk.start - 1;
        return (
          <span key={h} className="hunk">
            {hunk.lines.map((line, i) => {
              const sign = hunk.signed ? line[0] ?? " " : " ";
              const text = hunk.signed ? line.slice(1) : line;
              if (sign !== "-") n++;
              const look = sign === "+" ? "add" : sign === "-" ? "del" : undefined;
              return (
                <span key={i} className={look}>
                  <i>{sign === "-" ? "" : n}</i>
                  <b>{sign === " " ? "" : sign === "-" ? "−" : sign}</b>
                  {text || " "}
                  {"\n"}
                </span>
              );
            })}
          </span>
        );
      })}
    </pre>
  );
}

function Card({ head, aside, copy, children }: { head?: ReactNode; aside?: ReactNode; copy?: string; children: ReactNode }) {
  return (
    <div className="detail-card">
      {(head || aside) && (
        <div className="detail-head">
          <span className="path">{head}</span>
          {aside && <span className="aside">{aside}</span>}
          {copy && <CopyButton text={copy} label="Copy" />}
        </div>
      )}
      {children}
    </div>
  );
}

/** What a helper agent was asked, the notes and steps of its own work, and its answer. */
function Helper({ detail, step }: { detail: Extract<Detail, { type: "helper" }>; step: (tool: ToolItem) => ReactNode }) {
  const [whole, setWhole] = useState(false);
  const steps = detail.items.filter((item): item is Extract<HelperItem, { kind: "step" }> => item.kind === "step").length;
  return (
    <div className="detail-helper">
      {detail.task && (
        <p className={whole ? "task whole" : "task"} title={whole ? undefined : detail.task} onClick={() => setWhole(!whole)}>
          {detail.task}
        </p>
      )}
      {detail.items.length > 0 && (
        <div className="helper-work">
          {detail.items.map((item, index) =>
            item.kind === "note" ? (
              <p key={index} className="helper-note">
                {item.text}
              </p>
            ) : item.kind === "thought" ? (
              <ThoughtLine key={index} text={item.text} />
            ) : (
              <div key={item.id}>{step({ ...item, kind: "tool", at: 0 })}</div>
            ),
          )}
        </div>
      )}
      {detail.said && (
        <div className="helper-said">
          <Icon name="helper" small />
          <span>{detail.said}</span>
        </div>
      )}
      <div className="helper-foot">
        {steps} {steps === 1 ? "step" : "steps"}
        {detail.running && <span className="shine"> · working</span>}
      </div>
    </div>
  );
}

/** Opened under a step: what it did, read when it opens. `step` draws a helper's own steps. */
export function DetailCard({ tool, step }: { tool: ToolItem; step: (tool: ToolItem) => ReactNode }) {
  const read = useContext(StepDetailContext);
  const cleaned = useContext(LogsCleanedContext);
  const [detail, setDetail] = useState<Detail | null | undefined>(undefined);
  // A helper that is still working is read again as it goes.
  const again = tool.state === "running" ? (tool.marks?.steps ?? 0) : -1;
  useEffect(() => {
    if (!read) return;
    let live = true;
    read(tool.id).then(
      (found) => live && setDetail(found),
      () => live && setDetail(null),
    );
    return () => {
      live = false;
    };
  }, [read, tool.id, again]);

  if (detail === undefined) return <div className="detail-card loading" aria-busy="true" />;
  if (detail === null || detail.type === "nothing") {
    if (cleaned) return <LogsCleaned />;
    return (
      <p className="detail-none" title="Nothing was kept of what this step did.">
        Nothing to show
      </p>
    );
  }
  switch (detail.type) {
    case "read":
      return (
        <Card head={detail.path} aside={`${detail.from}–${detail.from + detail.lines.length - 1}${detail.total ? ` of ${detail.total}` : ""}`}>
          <Lines hunks={[{ start: detail.from, lines: detail.lines, signed: false }]} />
          {detail.cut && <p className="detail-more">…</p>}
        </Card>
      );
    case "diff":
      return (
        <Card head={detail.path} aside={<StepMarks marks={{ added: detail.added, removed: detail.removed }} />}>
          <Lines hunks={detail.hunks.map((hunk) => ({ start: hunk.newStart || 1, lines: hunk.lines, signed: true }))} />
          {detail.cut && <p className="detail-more">…</p>}
        </Card>
      );
    case "text":
      return (
        <Card copy={detail.text}>
          <pre className="detail-text">{detail.text}</pre>
          {detail.cut && <p className="detail-more">…</p>}
        </Card>
      );
    case "helper":
      return <Helper detail={detail} step={step} />;
  }
}

/** What the agent thought before what came next: a quiet line that opens to its words. Without
 * words (thinking kept back, or none given) the line only says it thought, and does not open. */
export function ThoughtLine({ text, ms, redacted }: { text: string; ms?: number; redacted?: boolean }) {
  const [open, setOpen] = useState(false);
  // Timed from the item before it: past a few minutes, that was not all thinking.
  const secs = ms && ms < 300_000 ? Math.max(1, Math.round(ms / 1000)) : null;
  const words = secs ? `Thought for ${secs}s` : redacted ? "Thought · hidden" : "Thought";
  if (!text) {
    return (
      <div className="step thought quiet">
        <Icon name="thought" small />
        <span className="what">{words}</span>
      </div>
    );
  }
  return (
    <>
      <div className={open ? "step thought whole" : "step thought"}>
        <Icon name="thought" small />
        <span
          className="what opens"
          role="button"
          tabIndex={0}
          aria-expanded={open}
          onClick={() => setOpen(!open)}
          onKeyDown={(event) => {
            if (event.key !== "Enter" && event.key !== " ") return;
            event.preventDefault();
            setOpen(!open);
          }}
        >
          {words}
        </span>
      </div>
      {open && <div className="detail-thought">{text}</div>}
    </>
  );
}
