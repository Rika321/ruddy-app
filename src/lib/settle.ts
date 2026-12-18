// Marks the words of each paced step (pace.ts) in an agent's Markdown, so they can settle from
// yellow to ink. A rehype plugin: each piece of text that a step showed is put in a
// `<span class="settle" data-at>`, `data-at` being when the step showed it. Said.tsx animates them.

import type { Fresh } from "./pace.ts";

interface Point {
  offset?: number;
}

interface Node {
  type: string;
  tagName?: string;
  value?: string;
  properties?: Record<string, unknown>;
  children?: Node[];
  position?: { start: Point; end: Point };
}

function span(at: number, children: Node[]): Node {
  return { type: "element", tagName: "span", properties: { className: ["settle"], dataAt: String(Math.round(at)) }, children };
}

/** Where a node was in the text, when the parser said. */
function placeOf(node: Node): [number, number] | null {
  const from = node.position?.start.offset;
  const to = node.position?.end.offset;
  return from === undefined || to === undefined ? null : [from, to];
}

/** The steps that showed some of `from`–`to`, oldest first. */
function within(fresh: readonly Fresh[], from: number, to: number): Fresh[] {
  return fresh.filter((step) => step.to > from && step.from < to);
}

/** A piece of text, cut where each step's words begin and end. */
function cut(node: Node, fresh: readonly Fresh[]): Node[] {
  const place = placeOf(node);
  const value = node.value ?? "";
  if (!place) return [node];
  const [from, to] = place;
  const steps = within(fresh, from, to);
  if (steps.length === 0) return [node];
  // Text the parser changed (an entity, an escape, trimmed space) cannot be cut by place:
  // it settles whole, with the newest step in it.
  if (to - from !== value.length) return [span(steps[steps.length - 1].at, [node])];
  const out: Node[] = [];
  let at = from;
  const text = (start: number, end: number): Node => ({ type: "text", value: value.slice(start - from, end - from) });
  for (const step of steps) {
    const start = Math.max(step.from, from);
    const end = Math.min(step.to, to);
    if (start > at) out.push(text(at, start));
    if (end > start) out.push(span(step.at, [text(start, end)]));
    at = Math.max(at, end);
  }
  if (at < to) out.push(text(at, to));
  return out;
}

function walk(parent: Node, fresh: readonly Fresh[]) {
  if (!parent.children) return;
  const out: Node[] = [];
  for (const child of parent.children) {
    if (child.type === "text") {
      out.push(...cut(child, fresh));
    } else if (child.type === "element" && child.tagName === "pre") {
      // A code block is shown as it comes, without settling.
      out.push(child);
    } else if (child.type === "element" && child.tagName === "code") {
      // A code span settles whole: what is in it stays plain text, which the path links read.
      const place = placeOf(child);
      const steps = place ? within(fresh, place[0], place[1]) : [];
      out.push(steps.length ? span(steps[steps.length - 1].at, [child]) : child);
    } else {
      walk(child, fresh);
      out.push(child);
    }
  }
  parent.children = out;
}

/** The plugin, given the steps whose words are still settling. */
export function rehypeSettle(options: { fresh: readonly Fresh[] }) {
  return (tree: Node) => {
    if (options.fresh.length) walk(tree, options.fresh);
  };
}
