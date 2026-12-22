import type { Attachment } from "./types";

/** Image types Claude takes as they are. Anything else is redrawn as PNG or JPEG. */
const SENDABLE = ["image/png", "image/jpeg", "image/gif", "image/webp"];
/** Longest side of an image sent to the agent. Claude scales bigger ones down anyway. */
const MAX_SIDE = 2000;
/** Claude reads images up to 5 MB; this leaves some room. */
const MAX_IMAGE_BYTES = 4.5 * 1024 * 1024;
const THUMB_SIDE = 240;

/** Most attachments one message may carry. The backend checks the same. */
export const MAX_ATTACHMENTS = 20;

/** A paste longer than this becomes an attachment instead of filling the box. */
export function isLongPaste(text: string): boolean {
  return text.length > 2000 || text.split("\n").length > 20;
}

/** The most a text attachment may hold. The backend checks the same. */
const MAX_TEXT_BYTES = 512 * 1024;

/** Why a paste is too long to attach, or null when it is not. */
export function pasteTooLong(text: string): string | null {
  const bytes = new TextEncoder().encode(text).length;
  if (bytes <= MAX_TEXT_BYTES) return null;
  const said = bytes < 1024 * 1024 ? `${Math.round(bytes / 1024)} KB` : `${(bytes / 1024 / 1024).toFixed(1)} MB`;
  return `That paste is ${said}, and a paste can be up to 512 KB. Save it to a file in the project and mention it with @ instead.`;
}

/** "52 lines", as a card says it. */
export function lines(text: string): string {
  const count = text.replace(/\n$/, "").split("\n").length;
  return count === 1 ? "1 line" : `${count} lines`;
}

/** "1.6 KB", as the sheet a text opens in says it. */
export function textSize(text: string): string {
  const bytes = new TextEncoder().encode(text).length;
  if (bytes < 1024) return bytes === 1 ? "1 byte" : `${bytes} bytes`;
  return bytes < 1024 * 1024 ? `${(bytes / 1024).toFixed(1)} KB` : `${(bytes / 1024 / 1024).toFixed(1)} MB`;
}

/** How many lines of a text its card keeps, and how much of each. Matches `attach::preview`. */
const PREVIEW_LINES = 4;
const PREVIEW_CHARS = 120;

/** The start of a text, as its card shows it: the first few lines, each cut short. */
export function previewOf(text: string): string {
  return text
    .split(/\r?\n/)
    .slice(0, PREVIEW_LINES)
    .map((line) => Array.from(line).slice(0, PREVIEW_CHARS).join(""))
    .join("\n");
}

/** Whether a text was made from a long paste ("Pasted text", "Pasted text 2"), not from a file. Matches `attach::is_paste`. */
export function isPaste(attachment: { kind: string; name: string }): boolean {
  return attachment.kind === "text" && /^Pasted text( \d+)?$/.test(attachment.name);
}

function size(bytes: number): string {
  return bytes < 1024 * 1024 ? `${Math.max(1, Math.round(bytes / 1024))} KB` : `${(bytes / 1024 / 1024).toFixed(1)} MB`;
}

/** A long paste, kept as an attachment. `n` numbers the second and later ones. */
export function pasted(text: string, n: number): Attachment {
  return {
    kind: "text",
    name: n > 1 ? `Pasted text ${n}` : "Pasted text",
    mediaType: "text/plain",
    data: text,
    detail: lines(text),
    thumb: null,
  };
}

/** "Screenshot 22.41.png", after the time it was taken. */
export function screenshotName(at: Date): string {
  const two = (n: number) => String(n).padStart(2, "0");
  return `Screenshot ${two(at.getHours())}.${two(at.getMinutes())}.png`;
}

function toBase64(bytes: Uint8Array): string {
  let binary = "";
  for (let i = 0; i < bytes.length; i += 0x8000) {
    binary += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  }
  return btoa(binary);
}

export function fromBase64(data: string): Uint8Array<ArrayBuffer> {
  const binary = atob(data);
  const bytes = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i++) bytes[i] = binary.charCodeAt(i);
  return bytes;
}

/**
 * Reads a pasted file, or one picked in the browser preview. One that cannot go inline (a song,
 * a video) is handed to `keep`, which keeps a copy for it to go by its path. Throws why it cannot be sent.
 */
export async function fromFile(file: File, keep: (file: File) => Promise<Attachment>): Promise<Attachment> {
  const bytes = new Uint8Array(await file.arrayBuffer());
  const name = file.name || (file.type.startsWith("image/") ? "Pasted image.png" : "Pasted file");
  if (file.type.startsWith("image/")) {
    return { kind: "image", name, mediaType: file.type, data: toBase64(bytes), detail: "", thumb: null };
  }
  const head = new TextDecoder().decode(bytes.subarray(0, 5));
  if (file.type === "application/pdf" || head.startsWith("%PDF")) {
    return { kind: "pdf", name, mediaType: "application/pdf", data: toBase64(bytes), detail: size(bytes.length), thumb: null };
  }
  if (!bytes.subarray(0, 8192).includes(0)) {
    try {
      const text = new TextDecoder("utf-8", { fatal: true }).decode(bytes);
      return { kind: "text", name, mediaType: "text/plain", data: text, detail: lines(text), thumb: null };
    } catch {
      // Not text after all.
    }
  }
  return keep(file);
}

async function decode(blob: Blob): Promise<ImageBitmap | HTMLImageElement> {
  try {
    return await createImageBitmap(blob);
  } catch {
    // Some formats (HEIC in older WebKit) only decode through an <img>.
    const url = URL.createObjectURL(blob);
    try {
      const img = new Image();
      img.src = url;
      await img.decode();
      return img;
    } finally {
      URL.revokeObjectURL(url);
    }
  }
}

function canvasFor(picture: ImageBitmap | HTMLImageElement, side: number, fill: boolean): HTMLCanvasElement {
  const scale = Math.min(1, side / Math.max(picture.width, picture.height));
  const canvas = document.createElement("canvas");
  canvas.width = Math.max(1, Math.round(picture.width * scale));
  canvas.height = Math.max(1, Math.round(picture.height * scale));
  const ctx = canvas.getContext("2d");
  if (!ctx) throw "This window cannot draw images.";
  if (fill) {
    // JPEG has no transparency: put see-through parts on white rather than black.
    ctx.fillStyle = "#ffffff";
    ctx.fillRect(0, 0, canvas.width, canvas.height);
  }
  ctx.drawImage(picture, 0, 0, canvas.width, canvas.height);
  return canvas;
}

function blobOf(canvas: HTMLCanvasElement, type: string, quality?: number): Promise<Blob> {
  return new Promise((resolve, reject) =>
    canvas.toBlob((blob) => (blob ? resolve(blob) : reject("The image could not be saved.")), type, quality),
  );
}

function renamed(name: string, type: string): string {
  const ext = type === "image/jpeg" ? "jpg" : "png";
  const stem = name.replace(/\.[^.]+$/, "");
  return `${stem}.${ext}`;
}

/**
 * Gets an attachment ready to send: images get a thumbnail, and are shrunk or
 * redrawn when Claude would not take them as they are.
 */
export async function prepare(attachment: Attachment): Promise<Attachment> {
  if (attachment.kind !== "image") return attachment;
  const original = new Blob([fromBase64(attachment.data)], { type: attachment.mediaType });
  let picture: ImageBitmap | HTMLImageElement;
  try {
    picture = await decode(original);
  } catch {
    throw `${attachment.name} could not be opened as an image.`;
  }
  const thumb = canvasFor(picture, THUMB_SIDE, true).toDataURL("image/jpeg", 0.8);
  const detail = `${picture.width} × ${picture.height}`;

  const tooBig = Math.max(picture.width, picture.height) > MAX_SIDE;
  const tooHeavy = original.size > MAX_IMAGE_BYTES;
  if (SENDABLE.includes(attachment.mediaType) && !tooBig && !tooHeavy) {
    if ("close" in picture) picture.close();
    return { ...attachment, thumb, detail };
  }
  let out = await blobOf(canvasFor(picture, MAX_SIDE, false), "image/png");
  if (out.size > MAX_IMAGE_BYTES) out = await blobOf(canvasFor(picture, MAX_SIDE, true), "image/jpeg", 0.85);
  if ("close" in picture) picture.close();
  if (out.size > MAX_IMAGE_BYTES) throw `${attachment.name} is still over 5 MB after shrinking it.`;
  return {
    ...attachment,
    name: out.type === attachment.mediaType ? attachment.name : renamed(attachment.name, out.type),
    mediaType: out.type,
    data: toBase64(new Uint8Array(await out.arrayBuffer())),
    thumb,
    detail,
  };
}

/** Append speech to a draft without inserting spaces inside Chinese sentences. */
export function joined(base: string, more: string): string {
  const head = base.trimEnd();
  if (!more) return head;
  const tail = more.trimStart();
  if (!head || !tail) return head || tail;
  return head + (compact(head, tail) ? "" : " ") + tail;
}

/** Whether `tail` follows `head` without a space: Chinese after Chinese, or closing punctuation. */
function compact(head: string, tail: string): boolean {
  return /^[，。！？、；：）”》]/u.test(tail) ||
    (/[\p{Script=Han}，。！？、；：（“《]$/u.test(head) && /^\p{Script=Han}/u.test(tail));
}

/**
 * The space speech needs where it meets the words around it. More than `joined` knows: in the
 * middle of a draft it can land inside brackets or quotes, or in front of a full stop.
 */
function gap(head: string, tail: string): string {
  if (!head || !tail || /\s$/.test(head) || /^\s/.test(tail) || compact(head, tail)) return "";
  // Just inside an opening bracket or quote, or just before a closing one.
  if (/[([{（“‘《「『【]$/u.test(head) || /(?:^|[\s([{])["'`]$/.test(head)) return "";
  if (/^[)\]}）”’》」』】…]/u.test(tail) || /^["'`](?:$|[\s,.!?;:)\]}])/.test(tail)) return "";
  // Punctuation that ends something, not the dot of ".env" or "./src".
  if (/^[,.!?;:]+(?:$|[\s)\]}"'`\p{Script=Han}])/u.test(tail)) return "";
  // Chinese next to a full-width bracket.
  if (/[\p{Script=Han}，。！？、；：）”》」』】]$/u.test(head) && /^[\p{Script=Han}（“《「『【]/u.test(tail)) return "";
  return " ";
}

/** A draft with speech put in it. `before + inserted + after` is always `text`. */
export interface Inserted {
  text: string;
  before: string;
  /** The speech, with the space it needs in front of it. */
  inserted: string;
  /** What follows, with the space it needs in front of it. */
  after: string;
  /** Where the cursor goes: right after the speech. */
  caret: number;
}

/**
 * Puts speech in a draft at the cursor, or in place of what is selected. The draft's own spaces
 * and line breaks stay as they are. With nothing heard the draft is unchanged, selection and all.
 */
export function insertSpeech(draft: string, start: number, end: number, heard: string): Inserted {
  const speech = heard.trim();
  if (!speech) return { text: draft, before: draft.slice(0, end), inserted: "", after: draft.slice(end), caret: end };
  const before = draft.slice(0, start);
  const rest = draft.slice(end);
  const inserted = gap(before, speech) + speech;
  const after = gap(speech, rest) + rest;
  return { text: before + inserted + after, before, inserted, after, caret: before.length + inserted.length };
}
