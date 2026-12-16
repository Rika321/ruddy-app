// Which files the window plays, and how long they are, as people read it. No imports, so tests load it as is.

const SOUND = /\.(?:mp3|wav|m4a|aac|flac|og[ga]|opus|aiff?|caf)$/i;
const VIDEO = /\.(?:mp4|m4v|mov|webm)$/i;

/** Whether a file is a sound or a video the window plays, by its ending. */
export function playableKind(path: string): "audio" | "video" | null {
  if (SOUND.test(path)) return "audio";
  if (VIDEO.test(path)) return "video";
  return null;
}

/** `1:05` or `1:02:07`. Empty when the length is not known. */
export function clockOf(seconds: number | null | undefined): string {
  if (seconds == null || !Number.isFinite(seconds) || seconds < 0) return "";
  const whole = Math.round(seconds);
  const pad = (n: number) => String(n).padStart(2, "0");
  const hours = Math.floor(whole / 3600);
  const minutes = Math.floor((whole % 3600) / 60);
  return hours > 0 ? `${hours}:${pad(minutes)}:${pad(whole % 60)}` : `${minutes}:${pad(whole % 60)}`;
}
