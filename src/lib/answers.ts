/**
 * Whether a reply ends by asking the user something: its last line is a question, or it ends on a
 * list of options and the line right above the list is one. Nothing in fenced code counts. The
 * backend (answers.rs, `asks`) asks the same before it has a small model suggest answers; this
 * spares asking it about the rest. The two are kept alike, step by step.
 */
export function asksUser(text: string): boolean {
  const lines = outsideCode(text);
  const question = (at: number) => isQuestion(lines[at] ?? "");
  if (question(lines.length - 1)) return true;
  // Up the list the reply ends on, to its first option.
  let first = 0;
  for (let at = lines.length - 1; at >= 0; at--) {
    const line = lines[at];
    if (line === null) break;
    if (isOption(line)) first = at;
    // More words of the option above, under it.
    else if (!line.startsWith("  ") && !line.startsWith("\t")) break;
  }
  return first > 0 && question(first - 1);
}

/** A line that ends with a question mark, once emphasis, code marks, closing quotes and brackets are off it. */
function isQuestion(line: string): boolean {
  const bare = line.trim().replace(/[*_`"')\]”’」』 ]+$/u, "");
  return bare.endsWith("?") || bare.endsWith("？");
}

/** The lines of a reply that are not blank, with null for each one of a fenced code block. */
function outsideCode(text: string): (string | null)[] {
  const lines: (string | null)[] = [];
  // The marks the block under way was opened with.
  let open: string | null = null;
  for (const line of text.split("\n")) {
    const bare = line.trim();
    if (bare === "") continue;
    if (open !== null) {
      // It closes on a line of nothing but the same mark, as many or more.
      if (bare.startsWith(open) && bare === open[0].repeat(bare.length)) open = null;
      lines.push(null);
      continue;
    }
    // A block may begin right after the marker of a list.
    open = fence(bare) ?? fence(afterMarker(bare) ?? "");
    lines.push(open === null ? line : null);
  }
  return lines;
}

/** The marks a line opens a code block with. Three backticks with more later in the line are code within the line. */
function fence(line: string): string | null {
  return /^(?:`{3,}(?=[^`]*$)|~{3,})/u.exec(line)?.[0] ?? null;
}

/** An option of a list. `- - -` and `* * *` are lines across the page. */
function isOption(line: string): boolean {
  const said = afterMarker(line.trim());
  return said !== null && /[^-*_`\s]/u.test(said);
}

/**
 * The marker of an option in a list: a bullet, or a number of up to two digits or a letter, as in
 * `1.`, `1)`, `[1]`, `(1)`, `A.`, `**A)**`, `1、`, `（1）`, `【1】`. Chinese marks take no space after
 * them. `A:` is none: that is how an answer to `Q:` begins.
 */
const MARKER =
  /^(?:[-*+•]\s+|[*_`]*(?:\[(?:\d{1,2}|[A-Za-z])\]|\((?:\d{1,2}|[A-Za-z])\)|(?:\d{1,2}|[A-Za-z])[.)])[*_`]*\s+|[*_`]*(?:（(?:\d{1,2}|[A-Za-z])）|【(?:\d{1,2}|[A-Za-z])】|(?:\d{1,2}|[A-Za-z])[、．）])[*_`]*\s*)/u;

/** What a line says after the marker it has as an option of a list. Null for a line without one. */
function afterMarker(line: string): string | null {
  const marker = MARKER.exec(line);
  return marker && line.slice(marker[0].length);
}
