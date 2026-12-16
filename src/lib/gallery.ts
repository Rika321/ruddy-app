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
export function shelfOf(file: { path: string; binary: boolean }): ShelfKind | null {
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
  | { kind: "time"; at: number; length: number; before: boolean };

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
