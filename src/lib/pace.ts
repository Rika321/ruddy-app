// What an agent says is paced out evenly as it arrives, as Claude's desktop app does it:
// about 22 characters a step, and a step sooner the more there is waiting to be shown.
// Each step's words then settle from yellow to ink (settle.ts).

/** Characters shown in one step, give or take the end of a word. */
export const STEP_CHARS = 22;

/** How long a step's words take to settle, in ms. */
export const SETTLE_MS = 650;

/** Words shown in one step: where they are in the text, and when they were shown (`performance.now()`). */
export interface Fresh {
  from: number;
  to: number;
  at: number;
}

/** How long until the next step, in ms, with this many characters still waiting. */
export function stepEvery(waiting: number): number {
  return Math.max(25, Math.min(150, (550 * STEP_CHARS) / Math.max(1, waiting)));
}

/** Where the line that holds `at` begins. */
function lineStart(text: string, at: number): number {
  return text.lastIndexOf("\n", at - 1) + 1;
}

/** Whether `at` is inside a fenced code block: there, marks are shown as they are written. */
function inFence(text: string, at: number): boolean {
  let open = false;
  for (const line of text.slice(0, at).split("\n")) if (/^\s{0,3}(```|~~~)/.test(line)) open = !open;
  return open;
}

/** How often `mark` stands in `line`, a fence's backticks not counted. */
function count(line: string, mark: string): number {
  return line.replace(/```+/g, "").split(mark).length - 1;
}

/**
 * Where the next step stops, from `shown`: about STEP_CHARS on, at the end of a word. A code
 * span or bold text is shown whole once its end has come, and held back until then, so half
 * of one is never drawn as plain marks. A list's mark is never shown alone.
 */
export function nextStop(text: string, shown: number): number {
  if (shown >= text.length) return text.length;
  let stop = Math.min(text.length, shown + STEP_CHARS);
  while (stop < text.length && !/\s/.test(text[stop])) stop++;
  const wordEnd = stop;

  if (!inFence(text, stop)) {
    for (const mark of ["`", "**"]) {
      const start = lineStart(text, stop);
      const line = text.slice(start, stop);
      if (count(line, mark) % 2 === 0) continue;
      const close = text.indexOf(mark, stop);
      const newline = text.indexOf("\n", stop);
      if (close !== -1 && (newline === -1 || close < newline)) {
        // Its end has come: show it whole, to the end of the word after it.
        stop = close + mark.length;
        while (stop < text.length && !/\s/.test(text[stop])) stop++;
      } else {
        // Not yet: stop before it opens.
        stop = start + line.lastIndexOf(mark);
      }
    }
  }

  // A list's or a heading's mark with nothing after it yet waits for its first word.
  const start = lineStart(text, stop);
  if (/^\s*([-*+]|\d+[.)]|#{1,6})\s*$/.test(text.slice(start, stop))) stop = start;

  // Held back to nothing, a step shows the word after all: what is shown never stalls.
  return stop > shown ? stop : wordEnd;
}
