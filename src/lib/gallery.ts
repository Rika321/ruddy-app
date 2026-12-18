// Review for creators: which changed files are pictures, sound, video or writing, how they are
// grouped, and how a comment on a spot or a moment is put to the agent.
import { isPicture } from "./diff.ts";
import { clockOf, playableKind } from "./playable.ts";

export type ShelfKind = "picture" | "sound" | "video" | "writing";

/** The gallery's shelves, in order. */
export const SHELVES: { kind: ShelfKind; name: string }[] = [
  { kind: "picture", name: "Pictures" },
  { kind: "sound", name: "Sound" },
  { kind: "video", name: "Video" },
  { kind: "writing", name: "Writing" },
];

/** Words people read rather than run: stories, scripts, notes, subtitles. */
const WRITING = /\.(md|mdx|markdown|txt|fountain|srt|vtt)$/i;

/** The shelf a file goes on, or null for code and everything else. */
export function shelfOf(file: { path: string; binary?: boolean }): ShelfKind | null {
  if (isPicture(file.path)) return "picture";
  const play = playableKind(file.path);
  if (play === "audio") return "sound";
  if (play === "video") return "video";
  if (!file.binary && WRITING.test(file.path)) return "writing";
  return null;
}

/**
 * Splits a turn's files into media, in shelf order, and code. Writing joins the media only when
 * the turn also changed a picture, a sound or a video: a turn of code and a README stays as it was.
 */
export function splitMedia<T extends { path: string; binary: boolean }>(files: T[]): { media: T[]; code: T[] } {
  const shelved = files.map((file) => ({ file, shelf: shelfOf(file) }));
  const hasMedia = shelved.some((s) => s.shelf && s.shelf !== "writing");
  if (!hasMedia) return { media: [], code: files };
  const order = (kind: ShelfKind | null) => SHELVES.findIndex((s) => s.kind === kind);
  const media = shelved
    .map((s, index) => ({ ...s, index }))
    .filter((s) => s.shelf)
    .sort((a, b) => order(a.shelf) - order(b.shelf) || a.index - b.index)
    .map((s) => s.file);
  return { media, code: shelved.filter((s) => !s.shelf).map((s) => s.file) };
}

/** Which side Review opens on when a turn changed both: the one with more files, media on a tie. */
export function sideFor(media: number, code: number): "media" | "code" {
  if (media === 0) return "code";
  if (code === 0) return "media";
  return media >= code ? "media" : "code";
}

/**
 * The loudest sample in each of `bars` equal stretches of a sound, 0 to 1, across its channels.
 * Long sounds are sampled sparsely within a stretch, which is plenty for a picture of them.
 */
export function peaks(channels: ArrayLike<number>[], bars: number): number[] {
  const length = channels[0]?.length ?? 0;
  if (length === 0 || bars <= 0) return [];
  const out: number[] = [];
  const each = length / bars;
  for (let bar = 0; bar < bars; bar++) {
    const from = Math.floor(bar * each);
    const to = Math.min(length, Math.max(from + 1, Math.floor((bar + 1) * each)));
    const stride = Math.max(1, Math.floor((to - from) / 600));
    let loudest = 0;
    for (const channel of channels) {
      for (let i = from; i < to; i += stride) {
        const value = Math.abs(channel[i]);
        if (value > loudest) loudest = value;
      }
    }
    out.push(Math.min(1, loudest));
  }
  return out;
}

/** The same shape in `bars` bars, each the loudest of the stretch it covers. */
export function resample(values: number[], bars: number): number[] {
  if (values.length === 0 || bars <= 0) return [];
  const out: number[] = [];
  const each = values.length / bars;
  for (let bar = 0; bar < bars; bar++) {
    const from = Math.floor(bar * each);
    const to = Math.max(from + 1, Math.floor((bar + 1) * each));
    let loudest = 0;
    for (let i = from; i < to && i < values.length; i++) loudest = Math.max(loudest, values[i]);
    out.push(loudest);
  }
  return out;
}

/** A moment in a sound or video, as people say it: tenths of a second for short ones. */
export function momentOf(seconds: number, length: number): string {
  if (length > 0 && length < 10) return `${(Math.round(seconds * 10) / 10).toFixed(1)} s`;
  return clockOf(seconds) || "0:00";
}

/** Where on a picture, or when in a sound or video, a comment is. */
export type Spot =
  | { kind: "point"; x: number; y: number; width: number; height: number; before: boolean }
  /** An area of a picture: its top left corner and size, in the picture's pixels. */
  | { kind: "area"; x: number; y: number; w: number; h: number; width: number; height: number; before: boolean }
  | { kind: "time"; at: number; length: number; before: boolean };

/** What tells one spot from another on the same file, so starting on the same one again keeps its draft. */
export function spotKey(spot: Spot): string {
  if (spot.kind === "point") return `p${spot.x},${spot.y}`;
  if (spot.kind === "area") return `a${spot.x},${spot.y},${spot.w},${spot.h}`;
  return `t${spot.at.toFixed(2)}`;
}

/**
 * The area between two points on a picture of `size`, in whole pixels and kept on the picture,
 * whichever way it was dragged.
 */
export function areaBetween(a: { x: number; y: number }, b: { x: number; y: number }, size: { w: number; h: number }) {
  const cx = (v: number) => Math.round(Math.min(size.w, Math.max(0, v)));
  const cy = (v: number) => Math.round(Math.min(size.h, Math.max(0, v)));
  const x0 = cx(Math.min(a.x, b.x));
  const x1 = cx(Math.max(a.x, b.x));
  const y0 = cy(Math.min(a.y, b.y));
  const y1 = cy(Math.max(a.y, b.y));
  return { x: x0, y: y0, w: x1 - x0, h: y1 - y0 };
}

/**
 * Where a card hangs from a mark: under it (`below` is the mark's bottom edge), or above it
 * (`above` its top) when there is no room down to `floor`; always inside a stage of `room`, 8
 * pixels from its sides, and starting at the mark's left edge `left` when it fits.
 */
export function cardAt(
  mark: { left: number; above: number; below: number },
  card: { w: number; h: number },
  room: { w: number; h: number },
  floor: number,
  gap = 10,
): { x: number; y: number } {
  let y = mark.below + gap;
  if (y + card.h > floor) {
    const up = mark.above - gap - card.h;
    y = up >= 8 ? up : Math.min(y, room.h - card.h - 8);
  }
  return { x: Math.max(8, Math.min(mark.left, room.w - card.w - 8)), y: Math.max(8, y) };
}

/** Words picked in a piece of writing: the block they are in (its first line's key) and which of their repeats there. */
export interface WordPick {
  block: string;
  nth: number;
}

/** Just what the message needs of a comment. */
export interface MessageComment {
  path: string;
  line: number;
  removed: boolean;
  quote: string;
  text: string;
  spot?: Spot;
}

function whereOf(c: MessageComment): string {
  const spot = c.spot;
  if (!spot) return c.removed ? `${c.path}, line ${c.line} before the change` : `${c.path}, line ${c.line}`;
  const side = spot.before ? ", before the change" : "";
  if (spot.kind === "time") return `${c.path}${side}, at ${momentOf(spot.at, spot.length)}`;
  if (spot.kind === "area") {
    const [x, y] = [Math.round(spot.x), Math.round(spot.y)];
    const [x2, y2] = [Math.round(spot.x + spot.w), Math.round(spot.y + spot.h)];
    return `${c.path}${side}, area x ${x}, y ${y} to x ${x2}, y ${y2} of ${spot.width}×${spot.height} px`;
  }
  return `${c.path}${side}, at x ${Math.round(spot.x)}, y ${Math.round(spot.y)} of ${spot.width}×${spot.height} px`;
}

/** The message the comments become: where each one is, the line it is on, and what to do. */
export function commentsMessage(comments: MessageComment[]): string {
  const parts = comments.map((c) => {
    const quote = !c.spot && c.quote.trim() ? `> ${c.quote.trim()}\n` : "";
    return `${whereOf(c)}\n${quote}${c.text.trim()}`;
  });
  return `Comments on the changes in Review:\n\n${parts.join("\n\n")}`;
}

/** Ways to order a shelf: by folder as Review lists files, by name, or new files first. */
export type MediaSort = "folder" | "name" | "new";

export const MEDIA_SORTS: { by: MediaSort; name: string }[] = [
  { by: "folder", name: "Folder" },
  { by: "name", name: "Name" },
  { by: "new", name: "New first" },
];

const NEW_FIRST: Record<string, number> = { added: 0, renamed: 1, modified: 1, deleted: 2 };
const nameIn = (path: string) => path.slice(path.lastIndexOf("/") + 1);

/**
 * Files in the order picked; numbers in names count up (shot-2 before shot-10). Ties keep Review's order.
 * New first goes by when each file changed, where that is known (a folder without git), else new files first.
 */
export function sortMedia<T extends { path: string; status?: string; modified?: number | null }>(files: T[], by: MediaSort): T[] {
  if (by === "folder") return files;
  const rank = (file: T) => (file.modified != null ? -file.modified : (NEW_FIRST[file.status ?? ""] ?? 1));
  return files
    .map((file, index) => ({ file, index }))
    .sort((a, b) => {
      const order =
        by === "name"
          ? nameIn(a.file.path).localeCompare(nameIn(b.file.path), undefined, { numeric: true, sensitivity: "base" })
          : rank(a.file) - rank(b.file);
      return order || a.index - b.index;
    })
    .map((each) => each.file);
}

/** A search's words, in lower case. */
export const wordsOf = (query: string) => query.toLowerCase().split(/\s+/).filter(Boolean);

/** Whether a path has every word of a search in it, anywhere. */
export function hasWords(path: string, words: string[]): boolean {
  const lower = path.toLowerCase();
  return words.every((word) => lower.includes(word));
}

/** A name cut into the parts a search found and the rest, so the found parts can be marked. */
export function markParts(text: string, words: string[]): { text: string; hit: boolean }[] {
  const lower = text.toLowerCase();
  if (words.length === 0 || lower.length !== text.length) return [{ text, hit: false }];
  const hit = Array.from({ length: text.length }, () => false);
  for (const word of words) {
    for (let at = lower.indexOf(word); at >= 0; at = lower.indexOf(word, at + word.length)) {
      for (let i = at; i < at + word.length; i++) hit[i] = true;
    }
  }
  const parts: { text: string; hit: boolean }[] = [];
  for (let i = 0; i < text.length; i++) {
    const last = parts[parts.length - 1];
    if (last && last.hit === hit[i]) last.text += text[i];
    else parts.push({ text: text[i], hit: hit[i] });
  }
  return parts.length > 0 ? parts : [{ text, hit: false }];
}

/** The gallery's shelves for a search and an order: the files each one shows, and how many it has in all. */
export function shelvesOf<T extends { path: string; binary: boolean; status?: string; modified?: number | null }>(files: T[], words: string[], by: MediaSort) {
  return SHELVES.map((shelf) => {
    const all = files.filter((file) => shelfOf(file) === shelf.kind);
    return { ...shelf, total: all.length, files: sortMedia(all.filter((file) => hasWords(file.path, words)), by) };
  }).filter((shelf) => shelf.files.length > 0);
}

/* ---------- A folder without git: its media by time ---------- */

/** How far back Review looks in a folder without git. */
export type SpanId = "turn" | "today" | "week" | "all";

export const SPANS: { id: SpanId; name: string }[] = [
  { id: "turn", name: "This turn" },
  { id: "today", name: "Today" },
  { id: "week", name: "Last 7 days" },
  { id: "all", name: "Everything" },
];

type Dated = { path: string; binary?: boolean; modified?: number | null };

/** Midnight before `at`, `days` days on (or back), in local time. */
function midnight(at: number, days = 0): number {
  const day = new Date(at);
  day.setHours(0, 0, 0, 0);
  day.setDate(day.getDate() + days);
  return day.getTime();
}

const SHORT_DATE = new Intl.DateTimeFormat("en-US", { month: "short", day: "numeric" });
const LONG_DATE = new Intl.DateTimeFormat("en-US", { month: "short", day: "numeric", year: "numeric" });

/** When a file changed, as its tile says it: `03:08` today, `Dec 6` on another day, with the year in another year. */
export function whenWords(at: number | null | undefined, now: number): string {
  if (at == null || !Number.isFinite(at) || at <= 0) return "";
  const then = new Date(at);
  if (at >= midnight(now) && at < midnight(now, 1)) {
    return `${String(then.getHours()).padStart(2, "0")}:${String(then.getMinutes()).padStart(2, "0")}`;
  }
  return (then.getFullYear() === new Date(now).getFullYear() ? SHORT_DATE : LONG_DATE).format(then);
}

/**
 * The day Review opens on: today, or when nothing on a shelf changed today, the latest day
 * something did, named by its date. `from` and `to` bound it, `to` excluded.
 */
export function dayOf(files: Dated[], now: number): { from: number; to: number; name: string } {
  const today = midnight(now);
  let latest = 0;
  for (const file of files) {
    if (shelfOf(file) && (file.modified ?? 0) > latest) latest = file.modified ?? 0;
  }
  if (latest === 0 || latest >= today) return { from: today, to: Infinity, name: "Today" };
  return { from: midnight(latest), to: midnight(latest, 1), name: SHORT_DATE.format(new Date(latest)) };
}

/** Whether a file is in a span. `turnAt` is when the open thread's latest turn began. */
function inSpan(file: Dated, span: SpanId, now: number, turnAt: number | null, day: { from: number; to: number }): boolean {
  const at = file.modified ?? 0;
  switch (span) {
    case "turn":
      return turnAt != null && at >= turnAt;
    case "today":
      return at >= day.from && at < day.to;
    case "week":
      return at >= midnight(now, -6);
    default:
      return true;
  }
}

/** A folder's media in a span, the newest first. Files on no shelf are left out. */
export function filesSince<T extends Dated>(files: T[], span: SpanId, now: number, turnAt: number | null): T[] {
  const day = dayOf(files, now);
  return files
    .filter((file) => shelfOf(file) && inSpan(file, span, now, turnAt, day))
    .sort((a, b) => (b.modified ?? 0) - (a.modified ?? 0));
}

/** How many of a folder's media files each span holds. "This turn" is left out with no turn. */
export function spanCounts(files: Dated[], now: number, turnAt: number | null): Partial<Record<SpanId, number>> {
  const day = dayOf(files, now);
  const counts: Partial<Record<SpanId, number>> = { today: 0, week: 0, all: 0 };
  if (turnAt != null) counts.turn = 0;
  for (const file of files) {
    if (!shelfOf(file)) continue;
    for (const { id } of SPANS) {
      if (counts[id] != null && inSpan(file, id, now, turnAt, day)) counts[id] = (counts[id] ?? 0) + 1;
    }
  }
  return counts;
}

/** The span picked in each project while Ruddy runs, like Review's side and sort. */
export const spanPicked = new Map<string, SpanId>();

/** The span shown: the one picked, but not "This turn" when there is no turn. */
export function spanShown(picked: SpanId | undefined, turnAt: number | null): SpanId {
  if (!picked || (picked === "turn" && turnAt == null)) return "today";
  return picked;
}

/** How many tiles a shelf shows at first, and how many more each "Show more" adds. */
export const SHELF_PAGE = 200;
