// Passages picked in a thread to be quoted in the next message: how they are written in it,
// how they are read back from a sent one, and the ones that wait over each box.

/** Picked words as a quote holds them: no blank lines or spaces round them. Null if nothing is left. */
export function normalizeQuote(text: string): string | null {
  const words = text
    .replace(/\r\n?/g, "\n")
    .replace(/\u00a0/g, " ")
    // Lines that only look empty are empty; the thread's own layout leaves runs of them.
    .replace(/[^\S\n]+$/gm, "")
    .replace(/\n{3,}/g, "\n\n")
    .trim();
  return words || null;
}

/** A message with its quotes before its words, each a Markdown blockquote of its own. */
export function formatQuotedMessage(quotes: string[], body: string): string {
  const parts = quotes.map((quote) =>
    quote
      .split("\n")
      .map((line) => (line ? `> ${line}` : ">"))
      .join("\n"),
  );
  if (body) parts.push(body);
  return parts.join("\n\n");
}

/** The agent's commands that carry no passage: some agents read them only when nothing else is with them. */
const BARE_COMMANDS = new Set(["/compact", "/autocompact", "/goal", "/context", "/clear", "/usage", "/cost"]);

/** Whether a message that begins with this command leaves the quotes waiting over the box. */
export const leavesQuotes = (typed: string) => BARE_COMMANDS.has(typed.toLowerCase());

/** A line of a blockquote. The space is asked for, so a message such as ">_<" is not one. */
const QUOTED = /^>(?: (.*))?$/;

/** The quotes a message begins with, and the words after them. */
export function splitLeadingQuotes(text: string): { quotes: string[]; rest: string } {
  const lines = text.replace(/\r\n?/g, "\n").split("\n");
  const quotes: string[] = [];
  let at = 0;
  let restAt = 0;
  while (at < lines.length) {
    while (at < lines.length && !lines[at].trim()) at += 1;
    const block: string[] = [];
    for (; at < lines.length; at++) {
      const line = QUOTED.exec(lines[at]);
      if (!line) break;
      block.push(line[1] ?? "");
    }
    if (block.length === 0) break;
    const quote = normalizeQuote(block.join("\n"));
    if (quote) quotes.push(quote);
    restAt = at;
  }
  if (quotes.length === 0) return { quotes, rest: text };
  while (restAt < lines.length && !lines[restAt].trim()) restAt += 1;
  return { quotes, rest: lines.slice(restAt).join("\n") };
}

/* ---------- The quotes that wait over each box ---------- */

const NONE: readonly string[] = [];
const waiting = new Map<string, readonly string[]>();
const watchers = new Set<() => void>();

function put(key: string, quotes: readonly string[]) {
  if (quotes.length > 0) waiting.set(key, quotes);
  else if (!waiting.delete(key)) return;
  for (const watcher of [...watchers]) watcher();
}

/** The quotes of one box (its draft key). The same list until it changes. */
export function quotesOf(key: string): readonly string[] {
  return waiting.get(key) ?? NONE;
}

/** Adds picked words to a box's quotes. The same words twice in a row are one quote. */
export function addQuote(key: string, text: string) {
  const quote = normalizeQuote(text);
  const now = quotesOf(key);
  if (quote && now[now.length - 1] !== quote) put(key, [...now, quote]);
}

export function removeQuote(key: string, at: number) {
  put(key, quotesOf(key).filter((_, index) => index !== at));
}

/** Lets a box's quotes go. With `sent`, only those: one added while they were on their way stays. */
export function clearQuotes(key: string, sent?: readonly string[]) {
  put(key, sent ? quotesOf(key).filter((quote) => !sent.includes(quote)) : NONE);
}

export function watchQuotes(watcher: () => void): () => void {
  watchers.add(watcher);
  return () => watchers.delete(watcher);
}
