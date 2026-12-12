// Paths an agent writes outside a link: in code (`build/x.mp4`, as Claude Code writes
// them) or as plain text (/Users/…/brief.md). Each that names a file or folder acts as a
// link to it (FileLink); one that names nothing stays as it was written.

import { isMac } from "./platform";

/** A node of the HTML tree react-markdown draws, as far as this needs it. */
interface Node {
  type: string;
  tagName?: string;
  value?: string;
  properties?: Record<string, unknown>;
  children?: Node[];
}

/** How a path was written: in code, or as plain text. */
export type PathLook = "code" | "bare";

/**
 * Whether code reads as a path: a `/` in it (one name alone is not taken: too many files
 * share a name), no wildcard, quote or shell sign, and no space before the first `/`
 * (`python scripts/x.py` is a command; `out/closing take.mp4` a path).
 */
export function isPathLike(text: string): boolean {
  // On Windows a backslash parts the names too, and a path may start with its drive (`C:\`).
  const path = isMac ? text.trim() : text.trim().replace(/\\/g, "/");
  if (path.length < 3 || path.length > 400 || path.includes("\n")) return false;
  if (!path.includes("/") || path.startsWith("//")) return false;
  const drive = !isMac && /^[a-z]:\//i.test(path);
  if (!drive && /^[a-z][a-z0-9+.-]*:/i.test(path) && !/^file:/i.test(path)) return false;
  if (/[*?{}[\]<>|;&$`"'\\]/.test(path)) return false;
  if (/\s/.test(path.slice(0, path.indexOf("/")))) return false;
  return /[^/.~]/.test(path);
}

// A whole path in plain text: from a folder at the top of this computer, or `~/`, to the
// first space or closing mark; marks of the sentence on its end are not part of it.
const BARE_MAC = /(^|[\s(（[「『"'“‘:：，,、])((?:~|\/(?:Users|Volumes|private|tmp|opt|Applications|Library|System|usr|var|etc|home))\/[^\s<>"'`）)\]」』，。；、！？]*[^\s<>"'`）)\]」』，。；、！？.,;:!?*])/g;
// On Windows: from a drive (`C:\`) or `~\`, with either slash.
const BARE_WINDOWS = /(^|[\s(（[「『"'“‘：，,、])((?:~|[A-Za-z]:)[\\/][^\s<>"'`）)\]」』，。；、！？]*[^\s<>"'`）)\]」』，。；、！？.,;:!?*])/g;
const BARE = isMac ? BARE_MAC : BARE_WINDOWS;

/** Plain text, with each whole path in it made a link marked as written so. */
function splitBare(value: string): Node[] {
  const out: Node[] = [];
  let from = 0;
  for (const match of value.matchAll(BARE)) {
    const start = (match.index ?? 0) + match[1].length;
    const path = match[2];
    if (start > from) out.push({ type: "text", value: value.slice(from, start) });
    out.push({ type: "element", tagName: "a", properties: { href: path, dataPath: "bare" }, children: [{ type: "text", value: path }] });
    from = start + path.length;
  }
  if (from === 0) return [{ type: "text", value }];
  if (from < value.length) out.push({ type: "text", value: value.slice(from) });
  return out;
}

function textOf(node: Node): string {
  if (node.type === "text") return node.value ?? "";
  return (node.children ?? []).map(textOf).join("");
}

function walk(node: Node, inLink: boolean) {
  if (!node.children) return;
  const children: Node[] = [];
  for (const child of node.children) {
    if (child.type === "element") {
      // A code block is a command or a listing, not the reply pointing at a file.
      if (child.tagName === "pre") {
        children.push(child);
        continue;
      }
      if (child.tagName === "code") {
        if (!inLink && isPathLike(textOf(child))) child.properties = { ...child.properties, dataPath: "code" };
        children.push(child);
        continue;
      }
      walk(child, inLink || child.tagName === "a");
      children.push(child);
    } else if (child.type === "text" && !inLink) {
      children.push(...splitBare(child.value ?? ""));
    } else {
      children.push(child);
    }
  }
  node.children = children;
}

/** The rehype step that marks paths in code and makes whole paths in plain text links. */
export function rehypeFilePaths() {
  return (tree: Node) => walk(tree, false);
}

/** How a link or code was marked by `rehypeFilePaths`, if it was. */
export function pathLook(node: unknown): PathLook | null {
  const look = (node as Node | undefined)?.properties?.dataPath;
  return look === "code" || look === "bare" ? look : null;
}
