// The pictures, videos and sound files a reply names. An agent can only hand a
// picture back shrunk, an animation as one still, and a video or a sound not at
// all, so the reply's own words are where such a file is found: every name in
// them that is a media file of the project is shown under the reply, as itself
// (src-tauri/src/media.rs).

import { createContext, useEffect, useMemo, useState } from "react";
import { api } from "./api";

export type MediaKind = "image" | "video" | "audio";

/** A media file of the project that a reply named. */
export interface MediaFile {
  /** The name as the reply wrote it. */
  name: string;
  /** Where it is in the project, with `/` between folders. */
  path: string;
  kind: MediaKind;
  /** `image/gif`, `video/mp4` and so on. */
  mediaType: string;
  bytes: number;
  /** When it was last written, in milliseconds. */
  modified: number;
}

/** The thread a reply is in, as far as its media goes. Given by the thread view. */
export interface MediaScope {
  projectId: string;
  /** The project's folder, to show a file in Finder. */
  root: string;
  /** Changes when the agent may have made or remade files: with each turn, and when one ends. */
  stamp: string;
}

export const MediaScopeContext = createContext<MediaScope | null>(null);

/** How the words of a reply reach its media: which name is which file, and how one is opened. */
export interface MediaLinks {
  byName: Map<string, MediaFile>;
  open(file: MediaFile): void;
}

/** Given around a reply's text. Without it, names in the text are only names. */
export const MediaLinksContext = createContext<MediaLinks | null>(null);

// The endings media.rs answers for.
const ENDINGS = "a?png|jpe?g|gif|webp|avif|hei[cf]|bmp|tiff?|ico|svg|mp4|m4v|mov|webm|mp3|wav|m4a|aac|flac|og[ga]|opus|aiff?|caf";
const IS_MEDIA = new RegExp(`\\.(?:${ENDINGS})$`, "i");
const SOUND = /\.(?:mp3|wav|m4a|aac|flac|og[ga]|opus|aiff?|caf)$/i;
const VIDEO = /\.(?:mp4|m4v|mov|webm)$/i;
// A path written out in running text. Names with spaces only count between backticks or in a link.
const BARE = new RegExp(`(?:~/|\\.{0,2}/)?[\\w@%+.-]+(?:/[\\w@%+.-]+)*\\.(?:${ENDINGS})(?![\\w-])`, "gi");
const FENCED = /(^|\n)[ \t]*(```|~~~)[^\n]*\n[\s\S]*?(?:\n[ \t]*\2[^\n]*|$)/g;
const ADDRESS = /\b[a-z][a-z0-9+.-]*:\/\/[^\s)>\]]+/gi;
/** A reply that lists more than this many is listing, not showing. */
const MAX_NAMES = 24;

/** Whether a file is a sound or a video the window plays, by its ending. */
export function playableKind(path: string): "audio" | "video" | null {
  if (SOUND.test(path)) return "audio";
  if (VIDEO.test(path)) return "video";
  return null;
}

/** The file a link in a reply points at, if it may be one of the project's: not an address on the web. */
export function linkName(href: string): string | null {
  let target = href.trim();
  if (target.startsWith("file://")) target = target.slice("file://".length);
  else if (/^[a-z][a-z0-9+.-]*:/i.test(target)) return null;
  target = target.replace(/[?#].*$/, "");
  try {
    target = decodeURIComponent(target);
  } catch {
    // Left as it is written.
  }
  return IS_MEDIA.test(target) ? target : null;
}

/** Every name in a reply's text that reads like a media file, in the order they come. */
export function namesIn(text: string): string[] {
  const names = new Set<string>();
  const add = (name: string) => {
    const trimmed = name.trim();
    if (trimmed.length <= 300 && IS_MEDIA.test(trimmed)) names.add(trimmed);
  };
  // A fenced block is a command or a listing, not the reply pointing at a file.
  let rest = text.replace(FENCED, "\n");
  rest = rest.replace(/`([^`\n]+)`/g, (_, code: string) => {
    add(code);
    return " ";
  });
  rest = rest.replace(/\]\(\s*<?([^)\n>]+?)>?(?:\s+"[^"\n]*")?\s*\)/g, (_, target: string) => {
    const name = linkName(target);
    if (name) add(name);
    return "] ";
  });
  rest = rest.replace(ADDRESS, " ");
  for (const match of rest.matchAll(BARE)) add(match[0]);
  return [...names].slice(0, MAX_NAMES);
}

export interface ReplyMedia {
  /** Each file once, in the order the reply names them. */
  files: MediaFile[];
  /** Every name the reply uses for one of them. */
  byName: Map<string, MediaFile>;
}

const NONE: ReplyMedia = { files: [], byName: new Map() };

/** The media files a turn sent or named, once the app finds them in the project. */
export function useReplyMedia(scope: MediaScope | null, text: string, sentPaths: readonly string[]): ReplyMedia {
  const names = useMemo(() => [...new Set([...sentPaths, ...namesIn(text)])], [sentPaths, text]);
  const key = names.join("\n");
  const [found, setFound] = useState(NONE);
  const projectId = scope?.projectId;
  const stamp = scope?.stamp;

  useEffect(() => {
    if (!projectId || names.length === 0) {
      setFound(NONE);
      return;
    }
    let wanted = true;
    api.mediaFind(projectId, names).then(
      (files) => {
        if (!wanted) return;
        const byName = new Map<string, MediaFile>();
        const byPath = new Map<string, MediaFile>();
        for (const file of files) {
          if (!byPath.has(file.path)) byPath.set(file.path, file);
          byName.set(file.name, byPath.get(file.path) as MediaFile);
        }
        setFound({ files: [...byPath.values()], byName });
      },
      () => {},
    );
    return () => {
      wanted = false;
    };
    // `names` changes exactly when `key` does.
  }, [projectId, key, stamp]);

  return found;
}

export function baseName(path: string): string {
  return path.split("/").pop() || path;
}

const KINDS: Record<string, string> = {
  "image/png": "PNG",
  "image/jpeg": "JPEG",
  "image/gif": "GIF",
  "image/webp": "WebP",
  "image/avif": "AVIF",
  "image/heic": "HEIC",
  "image/bmp": "BMP",
  "image/tiff": "TIFF",
  "image/x-icon": "ICO",
  "image/svg+xml": "SVG",
  "video/mp4": "MP4",
  "video/quicktime": "QuickTime",
  "video/webm": "WebM",
  "audio/mpeg": "MP3",
  "audio/wav": "WAV",
  "audio/mp4": "M4A",
  "audio/aac": "AAC",
  "audio/flac": "FLAC",
  "audio/ogg": "Ogg",
  "audio/aiff": "AIFF",
  "audio/x-caf": "CAF",
};

/** `1:05` or `1:02:07`. Empty when the length is not known. */
export function clockOf(seconds: number | null | undefined): string {
  if (seconds == null || !Number.isFinite(seconds) || seconds < 0) return "";
  const whole = Math.round(seconds);
  const pad = (n: number) => String(n).padStart(2, "0");
  const hours = Math.floor(whole / 3600);
  const minutes = Math.floor((whole % 3600) / 60);
  return hours > 0 ? `${hours}:${pad(minutes)}:${pad(whole % 60)}` : `${minutes}:${pad(whole % 60)}`;
}

/** What the player found out about a file once it loaded. */
export interface Measured {
  width?: number;
  height?: number;
  seconds?: number;
}

/** `640 × 480 · GIF · 4.9 MB`, or `1920 × 1080 · 5:05 · MP4 · 57.2 MB`, leaving out what is not known. */
export function describeMedia(file: MediaFile, measured: Measured = {}): string {
  const parts: string[] = [];
  if (measured.width && measured.height) parts.push(`${measured.width} × ${measured.height}`);
  const length = clockOf(measured.seconds);
  if (length) parts.push(length);
  if (KINDS[file.mediaType]) parts.push(KINDS[file.mediaType]);
  if (file.bytes >= 1024 * 1024) parts.push(`${(file.bytes / 1024 / 1024).toFixed(1)} MB`);
  else if (file.bytes > 0) parts.push(`${Math.max(1, Math.round(file.bytes / 1024))} KB`);
  return parts.join(" · ");
}

export const KIND_WORD: Record<MediaKind, string> = { image: "Picture", video: "Video", audio: "Sound" };
