// The viewer over the window (components/MediaLightbox.tsx): what it shows, how it is asked for
// from anywhere, and where a video goes on when it moves between the viewer and the Page tab.

import { useSyncExternalStore } from "react";
import { fromBase64 } from "./attachments";
import { keptOf } from "./kept";
import { keyOf } from "./pages";
import type { PreviewTarget } from "./pages";

/** A picture or a video the viewer shows. */
export interface LightboxItem {
  /** Its own among the ones it is shown with. */
  key: string;
  kind: "image" | "video";
  name: string;
  /** Where it loads from, or what reads it once it is shown. */
  source: string | (() => Promise<Blob>);
  mediaType?: string;
  /** In pixels, when known before it loads. */
  width?: number;
  height?: number;
  /** The file it is, which the Page tab and other apps can open. */
  target?: PreviewTarget;
}

interface Opened {
  /** Fresh on each open, so replacing an open viewer resets its state and opener. */
  id: number;
  items: LightboxItem[];
  at: number;
  /** What was pressed, which takes the focus back. WebKit does not focus a button on a click. */
  opener: HTMLElement | null;
}

let nextId = 0;
let opened: Opened | null = null;
const watchers = new Set<() => void>();

function put(next: Opened | null) {
  opened = next;
  for (const watcher of watchers) watcher();
}

function watch(watcher: () => void): () => void {
  watchers.add(watcher);
  return () => watchers.delete(watcher);
}

/** Opens the viewer on the item at `at`, with the others beside it. */
export function openLightbox(items: LightboxItem[], at = 0, opener: HTMLElement | null = null): void {
  if (items[at]) put({ id: ++nextId, items, at, opener });
}

export function closeLightbox(): void {
  if (opened) put(null);
}

/** Goes to the next item (1) or the one before (-1), round the ends. */
export function stepLightbox(by: number): void {
  if (!opened) return;
  const count = opened.items.length;
  put({ ...opened, at: (opened.at + by + count) % count });
}

/** What the viewer shows now, or null while it is closed. */
export function useLightbox(): Opened | null {
  return useSyncExternalStore(watch, () => opened);
}

/** A picture a sent message carried, read only once it is shown. */
export function carriedItem(target: Extract<PreviewTarget, { kind: "attachment" }>): LightboxItem {
  return {
    key: keyOf(target),
    kind: "image",
    name: target.name,
    target,
    source: async () => {
      const carried = (await keptOf(target.messageId))[target.index];
      if (!carried) throw new Error("What this message carried is no longer kept.");
      return new Blob([fromBase64(carried.data)], { type: carried.mediaType });
    },
  };
}

const SEE_THROUGH = /\b(?:a?png|svg|webp|gif|avif|ico|icon)\b/i;

/** Whether a picture may have parts to see through, by its type, or else its name's ending. */
export function mayBeClear(mediaType: string | undefined, name: string): boolean {
  return SEE_THROUGH.test(mediaType || (name.split(".").pop() ?? ""));
}

// ---- A video on its way between the viewer and the Page tab ----

/** How a video was playing when it was handed over. */
export interface Handoff {
  time: number;
  playing: boolean;
  muted: boolean;
  rate: number;
  loop: boolean;
}

/** One that nobody took by then is not waited for any more. */
const HANDOFF_MS = 30_000;
const handoffs = new Map<string, Handoff & { at: number }>();

export function playbackOf(video: HTMLVideoElement): Handoff {
  return {
    time: video.currentTime,
    playing: !video.paused && !video.ended,
    muted: video.muted,
    rate: video.playbackRate,
    loop: video.loop,
  };
}

/** Leaves a video's playback for the next player of the same file, by the file's `keyOf`. */
export function setHandoff(key: string, handoff: Handoff): void {
  handoffs.set(key, { ...handoff, at: Date.now() });
}

/** What was left for a file, which stays there: a draw may be thrown away, and read it again. */
export function handoffOf(key: string): Handoff | null {
  const left = handoffs.get(key);
  return left && Date.now() - left.at < HANDOFF_MS ? left : null;
}

/** What was left for a file, taken. */
export function takeHandoff(key: string): Handoff | null {
  const left = handoffOf(key);
  handoffs.delete(key);
  return left;
}

// ---- A picture on the clipboard ----

/** The picture as a PNG, which is what the clipboard takes. */
async function asPng(url: string): Promise<Blob> {
  const blob = await (await fetch(url)).blob();
  if (blob.type === "image/png") return blob;
  const source = URL.createObjectURL(blob);
  try {
    const image = new Image();
    image.src = source;
    await image.decode();
    const canvas = document.createElement("canvas");
    canvas.width = image.naturalWidth;
    canvas.height = image.naturalHeight;
    canvas.getContext("2d")?.drawImage(image, 0, 0);
    return await new Promise<Blob>((resolve, reject) =>
      canvas.toBlob((png) => (png ? resolve(png) : reject(new Error("The picture could not be drawn."))), "image/png"),
    );
  } finally {
    URL.revokeObjectURL(source);
  }
}

/** Copies a picture. Call it in the press itself: WebKit lets only a fresh press write to the clipboard. */
export async function copyPicture(url: string): Promise<void> {
  // Asked for at once, and handed the picture when it is ready.
  await navigator.clipboard.write([new ClipboardItem({ "image/png": asPng(url) })]);
}
