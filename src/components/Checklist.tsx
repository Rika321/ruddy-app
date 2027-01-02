import { useState } from "react";
import { sameTarget, showPage, targetOfPage, useShowing } from "../lib/pages";
import type { ApprovalItem, ToolItem } from "../lib/turns";
import type { Answer, Item, Todo } from "../lib/types";
import { Icon } from "./Icon";
import "../checklist.css";

// What an agent sets out and writes for the user besides its reply: its checklist, the
// plan that waits for an answer over the box, and the documents that open in the Page tab.
// Antigravity's and Grok Build's, so far.

function Mark({ step }: { step: Todo }) {
  if (step.status === "done") {
    return (
      <span className="todo-mark done" aria-label="Done">
        <Icon name="check" small />
      </span>
    );
  }
  if (step.status === "in_progress") return <span className="todo-mark on" aria-label="Working on it" />;
  return <span className="todo-mark" aria-label="Not started" />;
}

function count(steps: Todo[]): string {
  return `${steps.filter((step) => step.status === "done").length}/${steps.length}`;
}

function TodoList({ steps, live }: { steps: Todo[]; live: boolean }) {
  return (
    <ol className="todo-list">
      {steps.map((step, index) => (
        <li key={index} className={`todo ${step.status}`}>
          <Mark step={step} />
          <span className={live && step.status === "in_progress" ? "shine" : undefined}>{step.title}</span>
        </li>
      ))}
    </ol>
  );
}

/** A finished turn's checklist: one step row that opens into the list. */
export function ChecklistRow({ steps }: { steps: Todo[] }) {
  const [open, setOpen] = useState(false);
  return (
    <div className="steps">
      <div className="step group">
        <button type="button" className="toggle" aria-expanded={open} onClick={() => setOpen(!open)}>
          <Icon name="list" small />
          <span className="what">Steps</span>
        </button>
        <span className="count">{count(steps)}</span>
        <Icon name={open ? "down" : "right"} small />
      </div>
      {open && (
        <div className="todo-under">
          <TodoList steps={steps} live={false} />
        </div>
      )}
    </div>
  );
}

/** The checklist of the turn under way, over the box, where it stays in sight. */
export function ChecklistOverBox({ steps }: { steps: Todo[] }) {
  const [open, setOpen] = useState(true);
  const now = steps.find((step) => step.status === "in_progress");
  return (
    <section className="over-box" aria-label="Steps">
      <button type="button" className="over-head" aria-expanded={open} onClick={() => setOpen(!open)}>
        <Icon name="list" small />
        <span className="over-title">Steps</span>
        <span className="over-count">{count(steps)}</span>
        {!open && now && <span className="over-now shine">{now.title}</span>}
        <span className="grow" />
        <Icon name={open ? "down" : "up"} small />
      </button>
      {open && <TodoList steps={steps} live />}
    </section>
  );
}

/** A plan that waits for the user's answer, over the box. The plan itself is in the turn. */
export function PlanOverBox({ item, onAnswer }: { item: ApprovalItem; onAnswer(id: string, answer: Answer): void }) {
  return (
    <section className="over-box plan-ask" aria-label="Plan to approve">
      <div className="over-head">
        <span className="dot bad live" aria-hidden="true" />
        <span className="tag">Plan</span>
        <span className="over-title">{item.title}</span>
        <span className="grow" />
        <button type="button" className="link" onClick={() => onAnswer(item.id, "deny")}>
          Not yet
        </button>
        <button type="button" className="pill primary tap" title={item.note} onClick={() => onAnswer(item.id, "once")}>
          Approve plan
        </button>
      </div>
    </section>
  );
}

/** The newest plan of a thread that waits for an answer, if one does. */
export function planWaiting(items: Item[]): ApprovalItem | null {
  for (let at = items.length - 1; at >= 0; at -= 1) {
    const item = items[at];
    if (item.kind === "approval" && item.plan) return item.state === "pending" ? item : null;
  }
  return null;
}

/**
 * The documents a turn's steps wrote for the user to read, each as a row that opens in the
 * Page tab. A plan with a card of its own in the turn is not listed again.
 */
export function DocCards({ work }: { work: Item[] }) {
  const showing = useShowing();
  const plans = new Set(work.flatMap((item) => (item.kind === "approval" && item.plan ? [item.detail] : [])));
  const docs = new Map<string, ToolItem & { page: { kind: "doc" } }>();
  for (const item of work) {
    if (item.kind !== "tool" || item.state !== "ok" || item.page?.kind !== "doc" || plans.has(item.page.text)) continue;
    // Written again, a document is listed once, as it was last written.
    docs.delete(item.page.path);
    docs.set(item.page.path, item as ToolItem & { page: { kind: "doc" } });
  }
  if (docs.size === 0) return null;
  return (
    <div className="page-cards">
      {[...docs.values()].map((item) => {
        const target = targetOfPage(item.page);
        const on = sameTarget(showing, target);
        const file = item.page.path.slice(item.page.path.lastIndexOf("/") + 1);
        return (
          <div key={item.page.path} className={on ? "page-card on" : "page-card"}>
            <span className="page-tile" aria-hidden="true">
              <Icon name={item.page.title === "Plan" ? "plan" : "file"} />
            </span>
            <span className="page-words">
              <span className="page-title">{item.page.title}</span>
              <span className="page-meta doc-file">{file}</span>
            </span>
            <button type="button" className="open-page" aria-pressed={on} title="Show it in the Page tab" onClick={() => showPage(target)}>
              {on ? "Showing" : "Open"}
            </button>
          </div>
        );
      })}
    </div>
  );
}
