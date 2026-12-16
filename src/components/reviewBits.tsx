// Small pieces Review's file cards and its gallery share.
import { useEffect, useState } from "react";
import type { RefObject } from "react";
import { api } from "../lib/api";
import type { FileStatus } from "../lib/types";
import type { IconName } from "./Icon";

/** A file's change as a round mark, the words in its tooltip. */
export const BADGES: Record<FileStatus, IconName> = { added: "sprout", modified: "pencil", deleted: "remove", renamed: "forward" };
export const STATUS_WORDS: Record<FileStatus, string> = {
  added: "New file",
  modified: "Edited file",
  deleted: "Deleted file",
  renamed: "Renamed file",
};

export function message(error: unknown): string {
  if (typeof error === "string") return error;
  if (error instanceof Error) return error.message;
  return "Something went wrong.";
}

export function plural(n: number, word: string): string {
  return `${n} ${word}${n === 1 ? "" : "s"}`;
}

export function nameOf(path: string): string {
  return path.split("/").pop() ?? path;
}

export function folderOf(path: string): string {
  const at = path.lastIndexOf("/");
  return at > 0 ? path.slice(0, at) : "";
}

export function Counts({ added, removed }: { added: number; removed: number }) {
  return (
    <span className="rv-counts">
      {added > 0 && <span className="plus">+{added}</span>}
      {added > 0 && removed > 0 && " "}
      {removed > 0 && <span className="minus">−{removed}</span>}
    </span>
  );
}

/** True once the element has come near the screen. Pictures load only then. */
export function useSeen(ref: RefObject<HTMLElement | null>): boolean {
  const [seen, setSeen] = useState(false);
  useEffect(() => {
    const el = ref.current;
    if (seen || !el) return;
    if (typeof IntersectionObserver === "undefined") {
      setSeen(true);
      return;
    }
    const observer = new IntersectionObserver(
      (entries) => {
        if (entries.some((entry) => entry.isIntersecting)) setSeen(true);
      },
      { rootMargin: "300px" },
    );
    observer.observe(el);
    return () => observer.disconnect();
  }, [ref, seen]);
  return seen;
}

/** Pictures already asked for, so redraws while an agent works do not fetch them again. */
const pictureCache = new Map<string, Promise<string>>();

/** A picture of the project, now or at the last commit; `version` changes when the file does. */
export function loadPicture(projectId: string, path: string, before: boolean, version: string): Promise<string> {
  const key = `${projectId}|${path}|${before}|${version}`;
  let pending = pictureCache.get(key);
  if (!pending) {
    pending = api.reviewImage(projectId, path, before);
    pictureCache.set(key, pending);
    pending.catch(() => pictureCache.delete(key));
  }
  return pending;
}

/** The sound or video playing in the review. Another one started stops it. */
let playingNow: HTMLMediaElement | null = null;

export function playAlone(media: HTMLMediaElement) {
  if (playingNow && playingNow !== media) playingNow.pause();
  playingNow = media;
}
