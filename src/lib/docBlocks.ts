// Writing in Review is read as blocks (a paragraph, a heading, a list, a code fence), so a comment
// can sit on any of them, or on words picked inside one.

const FENCE = /^\s*(```|~~~)/;
const blank = (text: string) => text.trim() === "";

/**
 * Splits a run of lines into blocks at blank lines, keeping a fenced code block whole.
 * A blank line ends the block before it; blank lines before any words join the next block.
 */
export function splitBlocks<T extends { text: string }>(rows: T[]): T[][] {
  const out: T[][] = [];
  let current: T[] = [];
  let fenced = false;
  for (const row of rows) {
    if (FENCE.test(row.text)) fenced = !fenced;
    current.push(row);
    if (!fenced && blank(row.text) && current.some((r) => !blank(r.text))) {
      out.push(current);
      current = [];
    }
  }
  if (current.length > 0) {
    if (current.some((r) => !blank(r.text)) || out.length === 0) out.push(current);
    else out[out.length - 1].push(...current);
  }
  return out;
}

/** Text without its spacing, so picked words match the page however its lines and blocks broke. */
export const squeeze = (text: string) => text.replace(/\s+/g, "");

/** Where the nth time `needle` comes in `hay` starts, or -1. */
export function nthIndex(hay: string, needle: string, nth: number): number {
  if (!needle) return -1;
  let at = hay.indexOf(needle);
  for (let i = 0; i < nth && at >= 0; i++) at = hay.indexOf(needle, at + 1);
  return at;
}

/** How many times `needle` comes in `hay` before `before`: which of its repeats a pick is. */
export function countBefore(hay: string, needle: string, before: number): number {
  if (!needle) return 0;
  let count = 0;
  for (let at = hay.indexOf(needle); at >= 0 && at < before; at = hay.indexOf(needle, at + 1)) count++;
  return count;
}

/** Letters and digits only, lower case; a Markdown link's address is left out, as the page does. */
const letters = (text: string) =>
  text
    .replace(/\]\([^)]*\)/g, "]")
    .replace(/[^\p{L}\p{N}]+/gu, "")
    .toLowerCase();

/**
 * The line picked words start on. The page shows Markdown without its marks, so lines and words
 * are matched on their letters and digits alone; the block's first line when nothing matches.
 */
export function rowOfQuote<T extends { text: string }>(rows: T[], quote: string): T {
  const head = letters(quote).slice(0, 24);
  if (head) {
    const found = rows.find((row) => letters(row.text).includes(head));
    if (found) return found;
    // Words picked across two lines: the line holding the most of their start.
    for (let n = head.length - 1; n >= 6; n--) {
      const part = head.slice(0, n);
      const hit = rows.find((row) => letters(row.text).endsWith(part));
      if (hit) return hit;
    }
  }
  return rows.find((row) => !blank(row.text)) ?? rows[0];
}
