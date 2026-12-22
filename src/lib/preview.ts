// Which files the Page tab draws in Ruddy's own interface (components/FilePreview.tsx), told by
// their names, and a file's text as coloured lines. What a file really holds is for the backend
// to say when it opens (src-tauri/src/preview.rs).

import { common, createLowlight } from "lowlight";
import { languageOf } from "./diff.ts";
import type { Token } from "./diff";
import type { PageTarget } from "./pages";
import { playableKind } from "./playable.ts";

export type PreviewKind = "markdown" | "text" | "image" | "video" | "audio" | "pdf";

const words = (text: string) => new Set(text.trim().split(/\s+/));

const MARKDOWN = words("md markdown mdx mdown");
const IMAGE = words("png apng jpg jpeg gif webp avif heic heif bmp tif tiff ico svg");
const TEXT = words(`
  txt text log csv tsv json jsonl ndjson json5 jsonc ipynb geojson yaml yml toml ini cfg conf config properties env lock plist
  xml xsd xsl rss tex bib rst adoc org srt vtt ass diff patch
  js jsx mjs cjs ts tsx mts cts vue svelte astro css scss sass less graphql gql proto sql prisma
  py pyi rb php pl pm lua r jl java kt kts scala groovy gradle clj ex exs erl hs ml lean dart swift m mm go rs zig nim
  c h cc cpp cxx hpp hxx cs fs vb asm s glsl wgsl hlsl vert frag metal shader
  sh bash zsh fish ps1 bat cmd awk cmake mk tf hcl nix
`);
/** Text files known by their whole name. */
const NAMES = words("makefile dockerfile license licence readme changelog notice authors gemfile rakefile procfile brewfile justfile codeowners");
const DOTFILE = /^\.(?:env(?:\..+)?|git(?:ignore|attributes|modules)|dockerignore|editorconfig|(?:np|nv|zsh|bash|vim|prettier|eslint|babel)[a-z]*rc)$/;

/** How the Page tab draws a file of this name, or null for one it leaves to an app. */
export function previewKind(path: string): PreviewKind | null {
  const name = (path.split(/[\\/]/).pop() ?? "").toLowerCase();
  const playable = playableKind(name);
  if (playable) return playable;
  const dot = name.lastIndexOf(".");
  const ending = dot > 0 ? name.slice(dot + 1) : "";
  if (ending === "pdf") return "pdf";
  if (MARKDOWN.has(ending)) return "markdown";
  if (IMAGE.has(ending)) return "image";
  return TEXT.has(ending) || NAMES.has(name) || DOTFILE.test(name) ? "text" : null;
}

/** A page the Page tab shows in a view of its own: an HTML file. */
export function isPagePath(path: string): boolean {
  return /\.html?$/i.test(path);
}

/** Where a click on a file goes in the Page tab: a page of the project, a preview, or null for neither. */
export function targetOfFile(path: string, inProject: boolean): PageTarget | null {
  if (isPagePath(path)) return inProject ? { kind: "file", path } : null;
  return previewKind(path) ? { kind: "preview", path } : null;
}

const lowlight = createLowlight(common);
/** Colouring a longer text would hold up the window; it is shown plain. */
const MAX_COLOURED = 300_000;

/** Endings the Review panel does not colour. */
const ALSO: Record<string, string> = {
  cfg: "ini",
  conf: "ini",
  config: "xml",
  cts: "typescript",
  cxx: "cpp",
  env: "ini",
  geojson: "json",
  gql: "graphql",
  gradle: "java",
  hxx: "cpp",
  ipynb: "json",
  json5: "json",
  jsonc: "json",
  jsonl: "json",
  kts: "kotlin",
  markdown: "markdown",
  mdx: "markdown",
  mk: "makefile",
  mm: "objectivec",
  mts: "typescript",
  ndjson: "json",
  patch: "diff",
  plist: "xml",
  pm: "perl",
  properties: "ini",
  pyi: "python",
  sass: "scss",
  svelte: "xml",
};

export function codeLanguage(name: string): string | null {
  return languageOf(name) ?? ALSO[name.split(".").pop()?.toLowerCase() ?? ""] ?? null;
}

/** A Markdown file's text to draw. Its front matter would read as a heading, so it becomes a block of its own. */
export function documentText(text: string): string {
  return text.replace(/^---[ \t]*\r?\n([\s\S]*?)\r?\n---[ \t]*(?=\r?\n|$)/, "```yaml\n$1\n```\n");
}

/** Just enough of a syntax-tree node to walk it. */
interface Node {
  type: string;
  value?: string;
  properties?: { className?: unknown };
  children?: Node[];
}

/** A text as lines of coloured pieces. It is coloured whole, so a comment over several lines stays one. */
export function codeLines(text: string, name: string): Token[][] {
  const whole = text.replace(/\r\n?/g, "\n").replace(/\n$/, "");
  const language = whole.length <= MAX_COLOURED ? codeLanguage(name) : null;
  let tree: Node = { type: "text", value: whole };
  if (language) {
    try {
      tree = lowlight.highlight(language, whole) as Node;
    } catch {
      // Shown plain.
    }
  }
  const lines: Token[][] = [[]];
  const walk = (node: Node, className: string) => {
    if (node.type === "text") {
      (node.value ?? "").split("\n").forEach((part, index) => {
        if (index > 0) lines.push([]);
        if (part) lines[lines.length - 1].push({ text: part, className });
      });
      return;
    }
    const own = Array.isArray(node.properties?.className) ? node.properties.className.join(" ") : "";
    for (const child of node.children ?? []) walk(child, own ? `${className} ${own}`.trim() : className);
  };
  walk(tree, "");
  return lines;
}
