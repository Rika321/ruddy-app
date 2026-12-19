// Turns a changed file from git.rs into rows for the Review panel: the unchanged
// lines between changes folded into gaps that can be opened, removed and added
// lines paired so the words that changed stand out, and every line coloured by
// its language with the same highlighter as the replies' code blocks.

import { common, createLowlight } from "lowlight";
import type { DiffLine, FileDiff, FileStatus } from "./types";

const lowlight = createLowlight(common);

/** How many of the project's own new files Review lists at first, and how many more each "Show more" adds. */
export const NEW_FILES_AT_ONCE = 500;

/** A piece of a line, with highlight.js classes and `mark` on changed words. */
export interface Token {
  text: string;
  className: string;
}

export interface LineRow {
  type: "line";
  kind: "ctx" | "add" | "del";
  /** Its number before the change, if it had one. */
  old: number | null;
  /** Its number now, if it still has one. */
  new: number | null;
  text: string;
  tokens: Token[];
}

/** Unchanged lines left out between two changes. */
export interface GapRow {
  type: "gap";
  /** The hidden lines, by their numbers now, inclusive. */
  from: number;
  to: number;
  /** Their numbers before the change are these minus `shift`. */
  shift: number;
  /** False for data from an older backend, which did not say which lines these are. */
  known: boolean;
}

/** The rest of a long new file, folded until asked for. */
export interface MoreRow {
  type: "more";
  count: number;
}

export type Row = LineRow | GapRow | MoreRow;

/** One row of the side-by-side layout: before on the left, after on the right. */
export type SplitRow = { type: "pair"; left: LineRow | null; right: LineRow | null } | GapRow | MoreRow;

/** A file as the panel uses it, whichever version of the backend sent it. */
export interface ChangedFile extends FileDiff {
  status: FileStatus;
  binary: boolean;
  /** Lines were numbered on both sides, so hidden lines can be fetched. */
  numbered: boolean;
}

/** Fills in what an older backend left out: one number per line, binaries described in `note`. */
export function normalize(file: FileDiff): ChangedFile {
  const numbered = file.lines.every((line) => line.kind === "gap" || "old" in line || "new" in line);
  const lines: DiffLine[] = numbered
    ? file.lines
    : file.lines.map((line) => ({
        kind: line.kind,
        old: line.kind === "del" ? (line.no ?? null) : null,
        new: line.kind === "del" ? null : (line.no ?? null),
        text: line.text,
      }));
  const note = file.note ?? "";
  const binary = file.binary ?? /binary/i.test(note);
  const status: FileStatus =
    file.status ?? (/^new/i.test(note) || (lines.length > 0 && lines.every((l) => l.kind === "add")) ? "added" : "modified");
  return {
    ...file,
    lines,
    status,
    binary,
    oldPath: file.oldPath ?? null,
    linesNow: file.linesNow ?? null,
    note: file.binary === undefined && binary ? null : file.note,
    numbered,
  };
}

const BY_EXTENSION: Record<string, string> = {
  bash: "bash",
  c: "c",
  cc: "cpp",
  cjs: "javascript",
  cpp: "cpp",
  cs: "csharp",
  css: "css",
  diff: "diff",
  go: "go",
  graphql: "graphql",
  h: "c",
  hpp: "cpp",
  htm: "xml",
  html: "xml",
  ini: "ini",
  java: "java",
  js: "javascript",
  json: "json",
  jsx: "javascript",
  kt: "kotlin",
  less: "less",
  lua: "lua",
  m: "objectivec",
  md: "markdown",
  mjs: "javascript",
  php: "php",
  pl: "perl",
  py: "python",
  r: "r",
  rb: "ruby",
  rs: "rust",
  scss: "scss",
  sh: "bash",
  sql: "sql",
  svg: "xml",
  swift: "swift",
  toml: "ini",
  ts: "typescript",
  tsx: "typescript",
  vue: "xml",
  xml: "xml",
  yaml: "yaml",
  yml: "yaml",
  zsh: "bash",
};

/** The highlight.js language for a path, or null to show it plain. */
export function languageOf(path: string): string | null {
  const name = (path.split("/").pop() ?? path).toLowerCase();
  if (name === "makefile") return "makefile";
  const dot = name.lastIndexOf(".");
  const language = dot > 0 ? BY_EXTENSION[name.slice(dot + 1)] : undefined;
  return language && lowlight.registered(language) ? language : null;
}

const IMAGES = /\.(png|jpe?g|gif|webp|svg|avif|bmp|ico)$/i;

/** Whether the panel can show this file as a picture. */
export function isPicture(path: string): boolean {
  return IMAGES.test(path);
}

/** Just enough of a syntax-tree node to walk it. */
interface Node {
  type: string;
  value?: string;
  properties?: { className?: unknown };
  children?: Node[];
}

function walk(node: Node, classes: string, out: Token[]) {
  if (node.type === "text") {
    if (node.value) out.push({ text: node.value, className: classes });
    return;
  }
  const own = Array.isArray(node.properties?.className) ? node.properties.className.join(" ") : "";
  const next = own ? (classes ? `${classes} ${own}` : own) : classes;
  for (const child of node.children ?? []) walk(child, next, out);
}

const cache = new Map<string, Token[]>();

/** One line, coloured on its own. Lines are cached, as the panel redraws often while an agent works. */
export function highlight(text: string, language: string | null): Token[] {
  if (!language || !text) return [{ text, className: "" }];
  const key = `${language}\u0000${text}`;
  const hit = cache.get(key);
  if (hit) return hit;
  const tokens: Token[] = [];
  try {
    walk(lowlight.highlight(language, text) as Node, "", tokens);
  } catch {
    tokens.push({ text, className: "" });
  }
  if (cache.size > 5000) cache.clear();
  cache.set(key, tokens);
  return tokens;
}

/** Adds `mark` to the part of a line between two offsets, splitting tokens where needed. */
function markRange(tokens: Token[], start: number, end: number): Token[] {
  if (start >= end) return tokens;
  const out: Token[] = [];
  let at = 0;
  for (const token of tokens) {
    const from = at;
    const to = at + token.text.length;
    at = to;
    if (to <= start || from >= end) {
      out.push(token);
      continue;
    }
    const a = Math.max(start, from) - from;
    const b = Math.min(end, to) - from;
    const marked = token.className ? `${token.className} mark` : "mark";
    if (a > 0) out.push({ text: token.text.slice(0, a), className: token.className });
    out.push({ text: token.text.slice(a, b), className: marked });
    if (b < token.text.length) out.push({ text: token.text.slice(b), className: token.className });
  }
  return out;
}

/**
 * Where a removed line and the line that replaced it differ, as [start, end)
 * on each. Null when they share too little for marking words to help.
 */
export function changedWords(before: string, after: string): { before: [number, number]; after: [number, number] } | null {
  let head = 0;
  while (head < before.length && head < after.length && before[head] === after[head]) head++;
  // Start the change at the beginning of a word.
  while (head > 0 && /\w/.test(before[head - 1])) head--;
  let tail = 0;
  while (
    tail < before.length - head &&
    tail < after.length - head &&
    before[before.length - 1 - tail] === after[after.length - 1 - tail]
  )
    tail++;
  while (tail > 0 && /\w/.test(before[before.length - tail])) tail--;
  if (head + tail < 0.4 * Math.min(before.length, after.length)) return null;
  if (head + tail >= before.length && head + tail >= after.length) return null;
  return { before: [head, before.length - tail], after: [head, after.length - tail] };
}

function lineRow(line: DiffLine, language: string | null, mark: [number, number] | null): LineRow {
  const tokens = highlight(line.text, language);
  return {
    type: "line",
    kind: line.kind === "gap" ? "ctx" : line.kind,
    old: line.old ?? null,
    new: line.new ?? null,
    text: line.text,
    tokens: mark ? markRange(tokens, mark[0], mark[1]) : tokens,
  };
}

/** Unchanged lines that were fetched to fill gaps, by their numbers now. */
export type Revealed = ReadonlyMap<number, string>;

/** A gap's rows: any lines already fetched, and smaller gaps for the rest. */
function fillGap(gap: GapRow, revealed: Revealed, language: string | null, out: Row[]) {
  let pending: number | null = null;
  for (let line = gap.from; line <= gap.to + 1; line++) {
    const text = line <= gap.to ? revealed.get(line) : undefined;
    if (text === undefined) {
      if (pending === null) pending = line;
      if (line <= gap.to) continue;
    }
    if (pending !== null && (text !== undefined || line > gap.to)) {
      const to = Math.min(line - 1, gap.to);
      if (pending <= to) out.push({ ...gap, from: pending, to });
      pending = null;
    }
    if (text !== undefined) {
      out.push({
        type: "line",
        kind: "ctx",
        old: line - gap.shift,
        new: line,
        text,
        tokens: highlight(text, language),
      });
    }
  }
}

/** The rows to draw for a text file, gaps included. */
export function buildRows(file: ChangedFile, revealed: Revealed): Row[] {
  const language = languageOf(file.path);
  const rows: Row[] = [];
  const lines = file.lines;
  let lastOld = 0;
  let lastNew = 0;
  let started = false;
  let gapPending = false;

  const gapBefore = (line: DiffLine) => {
    if (!file.numbered) {
      if (gapPending) rows.push({ type: "gap", from: 0, to: -1, shift: 0, known: false });
      return;
    }
    let oldStart: number;
    let newStart: number;
    if (line.old != null && line.new != null) {
      oldStart = line.old;
      newStart = line.new;
    } else if (line.old != null) {
      oldStart = line.old;
      newStart = lastNew + (oldStart - lastOld);
    } else {
      newStart = line.new ?? lastNew + 1;
    }
    const shift = lastNew - lastOld;
    if (newStart - 1 >= lastNew + 1) {
      fillGap({ type: "gap", from: lastNew + 1, to: newStart - 1, shift, known: true }, revealed, language, rows);
    }
  };
  const advance = (line: DiffLine) => {
    if (line.old != null) lastOld = line.old;
    if (line.new != null) lastNew = line.new;
  };

  let i = 0;
  while (i < lines.length) {
    const line = lines[i];
    if (line.kind === "gap") {
      gapPending = true;
      i++;
      continue;
    }
    if (!started || gapPending) gapBefore(line);
    started = true;
    gapPending = false;
    if (line.kind === "ctx") {
      rows.push(lineRow(line, language, null));
      advance(line);
      i++;
      continue;
    }
    // A run of removed lines and the added lines after it: pair them up to mark changed words.
    const removed: DiffLine[] = [];
    const added: DiffLine[] = [];
    while (i < lines.length && lines[i].kind === "del") removed.push(lines[i++]);
    while (i < lines.length && lines[i].kind === "add") added.push(lines[i++]);
    const marks = removed.map((line, j) => (j < added.length ? changedWords(line.text, added[j].text) : null));
    removed.forEach((line, j) => {
      rows.push(lineRow(line, language, marks[j]?.before ?? null));
      advance(line);
    });
    added.forEach((line, j) => {
      rows.push(lineRow(line, language, marks[j]?.after ?? null));
      advance(line);
    });
  }
  // The unchanged lines after the last change. A new file's lines are all there, but for a piece of
  // writing in a folder without git (it says when it changed), which comes with only its first lines.
  const head = file.status === "added" && file.modified != null;
  if (file.numbered && !file.truncated && (file.status !== "added" || head) && file.linesNow != null && file.linesNow > lastNew) {
    fillGap({ type: "gap", from: lastNew + 1, to: file.linesNow, shift: lastNew - lastOld, known: true }, revealed, language, rows);
  }
  return rows;
}

/** Folds a long new file after its first lines. */
export function foldNewFile(rows: Row[], file: ChangedFile, showAll: boolean): Row[] {
  if (showAll || file.status !== "added" || rows.length <= 16) return rows;
  return [...rows.slice(0, 12), { type: "more", count: rows.length - 12 }];
}

/** Pairs each run of removed lines with the added lines after it, for side by side. */
export function toSplit(rows: Row[]): SplitRow[] {
  const out: SplitRow[] = [];
  let i = 0;
  while (i < rows.length) {
    const row = rows[i];
    if (row.type !== "line") {
      out.push(row);
      i++;
      continue;
    }
    if (row.kind === "ctx") {
      out.push({ type: "pair", left: row, right: row });
      i++;
      continue;
    }
    const removed: LineRow[] = [];
    const added: LineRow[] = [];
    while (i < rows.length && rows[i].type === "line" && (rows[i] as LineRow).kind === "del") removed.push(rows[i++] as LineRow);
    while (i < rows.length && rows[i].type === "line" && (rows[i] as LineRow).kind === "add") added.push(rows[i++] as LineRow);
    for (let j = 0; j < Math.max(removed.length, added.length); j++) {
      out.push({ type: "pair", left: removed[j] ?? null, right: added[j] ?? null });
    }
  }
  return out;
}

/** Where a comment on a line is kept: by its number now, or by its old one for a removed line. */
export function lineKey(row: LineRow): string {
  return row.new != null ? `n${row.new}` : `o${row.old}`;
}

/** Changes the file's rows when its diff changes, so fetched lines from an older version are dropped. */
export function signature(file: ChangedFile): string {
  const first = file.lines[0];
  // A picture, song or video has no lines, so only the file's time and size tell a new copy
  // from the last one: without them its address stays the same and the old copy is shown.
  const when = file.stamp ?? file.modified ?? "";
  return [file.path, file.added, file.removed, file.lines.length, file.linesNow ?? "", first?.old ?? "", first?.new ?? "", when].join(":");
}
