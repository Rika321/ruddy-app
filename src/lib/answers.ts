/**
 * Whether a reply's last line asks the user something: it ends with a question mark, once
 * emphasis, code marks, closing quotes and brackets are off it. The backend (answers.rs) asks
 * the same before it has a small model suggest answers; this spares asking it about the rest.
 */
export function asksUser(text: string): boolean {
  const last = text
    .split("\n")
    .map((line) => line.trim())
    .reverse()
    .find((line) => line !== "");
  if (!last) return false;
  const bare = last.replace(/[*_`"')\]”’」』 ]+$/u, "");
  return bare.endsWith("?") || bare.endsWith("？");
}
