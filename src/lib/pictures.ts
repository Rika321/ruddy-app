// The pictures a thread's steps returned: which there are, in what order, and how each is described.

import { createContext } from "react";
import type { ToolItem } from "./turns";
import type { Picture, Thread } from "./types";

/** One picture, with the step it came from. */
export interface Shot {
  /** Its own within the thread. */
  key: string;
  picture: Picture;
  tool: ToolItem;
  /** Which of the step's pictures this is, counted from 1, and how many the step has. */
  n: number;
  of: number;
}

/** How the rows of a thread reach its pictures: where each is loaded from, and how one is opened. */
export interface PictureAccess {
  url(picture: Picture): string;
  open(shot: Shot): void;
}

/** Given by the thread view. Without it, rows show no pictures. */
export const PictureAccessContext = createContext<PictureAccess | null>(null);

/** The pictures of some steps, oldest first. */
export function shotsOf(tools: ToolItem[]): Shot[] {
  return tools.flatMap((tool) => {
    const pictures = tool.pictures ?? [];
    return pictures.map((picture, index) => ({
      key: `${tool.id}/${picture.file}`,
      picture,
      tool,
      n: index + 1,
      of: pictures.length,
    }));
  });
}

/** Every picture in a thread, oldest first: what the viewer steps through. */
export function threadShots(thread: Thread): Shot[] {
  return shotsOf(thread.items.filter((item): item is ToolItem => item.kind === "tool"));
}

const KINDS: Record<string, string> = {
  "image/png": "PNG",
  "image/jpeg": "JPEG",
  "image/gif": "GIF",
  "image/webp": "WebP",
};

/** `1280 × 800 · JPEG · 57 KB`, leaving out what is not known. */
export function describe(picture: Picture): string {
  const parts: string[] = [];
  if (picture.width > 0 && picture.height > 0) parts.push(`${picture.width} × ${picture.height}`);
  if (KINDS[picture.mediaType]) parts.push(KINDS[picture.mediaType]);
  if (picture.bytes >= 1024 * 1024) parts.push(`${(picture.bytes / 1024 / 1024).toFixed(1)} MB`);
  else if (picture.bytes > 0) parts.push(`${Math.max(1, Math.round(picture.bytes / 1024))} KB`);
  return parts.join(" · ");
}

/** What a picture is called for someone who cannot see it: the step it came from. */
export function nameOf(shot: Shot): string {
  const which = shot.of > 1 ? `Picture ${shot.n} of ${shot.of}` : "Picture";
  return `${which} from: ${shot.tool.summary}`;
}
