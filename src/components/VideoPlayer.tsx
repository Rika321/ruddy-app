// A video with Ruddy's own slim bar over its foot, in place of the window's controls. It plays
// and pauses at a press or with Space, and the bar goes away while the video plays undisturbed.

import { useEffect, useImperativeHandle, useRef, useState } from "react";
import type { CSSProperties, KeyboardEvent as ReactKeyboardEvent, PointerEvent as ReactPointerEvent, ReactNode, Ref } from "react";
import { clockOf } from "../lib/playable";
import "../lightbox.css";

const GLYPHS = {
  copy: (
    <>
      <rect x="9" y="9" width="11" height="11" rx="2" />
      <path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1" />
    </>
  ),
  check: <path d="M5 12.5 9.5 17 19 7.5" />,
  failed: <path d="M12 6v7.5M12 17.6v.2" />,
  close: <path d="M18 6 6 18M6 6l12 12" />,
  more: (
    <g fill="currentColor" stroke="none">
      <circle cx="5" cy="12" r="1.4" />
      <circle cx="12" cy="12" r="1.4" />
      <circle cx="19" cy="12" r="1.4" />
    </g>
  ),
  prev: <path d="m15 18-6-6 6-6" />,
  next: <path d="m9 18 6-6-6-6" />,
  play: <path d="M7 5.5v13l11-6.5z" fill="currentColor" stroke="none" />,
  pause: (
    <g fill="currentColor" stroke="none">
      <rect x="6.5" y="5" width="3.8" height="14" rx="1.2" />
      <rect x="13.7" y="5" width="3.8" height="14" rx="1.2" />
    </g>
  ),
  sound: <path d="M11 5 6 9H2v6h4l5 4V5zM15.5 8.5a5 5 0 0 1 0 7M18.8 5.8a9 9 0 0 1 0 12.4" />,
  muted: <path d="M11 5 6 9H2v6h4l5 4V5zM22 9l-6 6M16 9l6 6" />,
  full: <path d="M15 3h6v6M9 21H3v-6M21 3l-7 7M3 21l7-7" />,
  unfull: <path d="M20 10h-6V4M4 14h6v6M21 3l-7 7M3 21l7-7" />,
  dock: (
    <>
      <rect x="3" y="4" width="18" height="16" rx="2.5" />
      <path d="M14 4v16" />
    </>
  ),
  folder: <path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z" />,
  open: <path d="M15 3h6v6M10 14 21 3M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6" />,
} satisfies Record<string, ReactNode>;

/** The thin line icons of the viewer and its video bar, lighter than the app's own. */
export function Glyph({ name, size = 17 }: { name: keyof typeof GLYPHS; size?: number }) {
  return (
    <svg className="glyph" width={size} height={size} viewBox="0 0 24 24" aria-hidden="true">
      {GLYPHS[name]}
    </svg>
  );
}

/** With the pointer still for this long, the bar goes away from a playing video. */
export const IDLE_MS = 2200;
/** What an arrow key moves the video by, in seconds. */
const SKIP = 5;

type FullscreenBox = HTMLDivElement & { webkitRequestFullscreen?(): void };
type FullscreenDocument = Document & { webkitFullscreenElement?: Element | null; webkitExitFullscreen?(): void };

/** What fills the screen now, if anything does. */
export const fullscreenNow = (): Element | null => document.fullscreenElement ?? (document as FullscreenDocument).webkitFullscreenElement ?? null;

export function leaveFullscreen(): void {
  const page = document as FullscreenDocument;
  if (page.exitFullscreen) void page.exitFullscreen().catch(() => {});
  else page.webkitExitFullscreen?.();
}

interface Props {
  src: string;
  /** What it shows, for a screen reader. */
  label: string;
  /** The video itself. */
  ref?: Ref<HTMLVideoElement>;
  style?: CSSProperties;
  /** Plays as soon as it can. */
  autoPlay?: boolean;
  /** Where the first video starts, in seconds, and whether it starts silent. */
  initialTime?: number;
  initialMuted?: boolean;
  playbackRate?: number;
  loop?: boolean;
  onPlay?(video: HTMLVideoElement): void;
  onLoadedMetadata?(video: HTMLVideoElement): void;
  onError?(): void;
}

export function VideoPlayer({ src, label, ref, style, autoPlay, initialTime = 0, initialMuted = false, playbackRate = 1, loop = false, ...on }: Props) {
  const box = useRef<FullscreenBox>(null);
  const video = useRef<HTMLVideoElement>(null);
  const scrub = useRef<HTMLDivElement>(null);
  const [playing, setPlaying] = useState(false);
  /** The second it is at. The track follows more closely than that, without a draw. */
  const [second, setSecond] = useState(0);
  const [length, setLength] = useState(0);
  const [muted, setMuted] = useState(initialMuted);
  const [full, setFull] = useState(false);
  const [still, setStill] = useState(false);
  const [tip, setTip] = useState<number | null>(null);
  const [dragging, setDragging] = useState(false);
  /** Counts the presses on the video, each of which shows what it did for a moment. */
  const [pulse, setPulse] = useState(0);
  const started = useRef(false);
  /** The track is being dragged, and whether the video goes on once it is let go. */
  const drag = useRef<{ resume: boolean } | null>(null);
  /** Where to go once the jump under way is over: a video asked for every step of a drag falls behind. */
  const wanted = useRef<number | null>(null);
  const idle = useRef<number | undefined>(undefined);

  useImperativeHandle(ref, () => video.current as HTMLVideoElement, []);

  /** Puts the track where the video is. */
  function paint() {
    const media = video.current;
    if (!media) return;
    const whole = Number.isFinite(media.duration) ? media.duration : 0;
    const at = wanted.current ?? media.currentTime;
    scrub.current?.style.setProperty("--at", String(whole ? Math.min(1, at / whole) : 0));
    // The clock's last second is the length's own, which is rounded.
    setSecond(whole && at >= whole - 0.05 ? Math.round(whole) : Math.floor(at));
  }

  useEffect(() => {
    if (!playing) return;
    let frame = requestAnimationFrame(function follow() {
      paint();
      frame = requestAnimationFrame(follow);
    });
    return () => cancelAnimationFrame(frame);
  }, [playing]);

  useEffect(() => {
    if (video.current) video.current.playbackRate = playbackRate;
  }, [playbackRate]);

  useEffect(() => {
    const check = () => setFull(box.current !== null && fullscreenNow() === box.current);
    document.addEventListener("fullscreenchange", check);
    document.addEventListener("webkitfullscreenchange", check);
    return () => {
      document.removeEventListener("fullscreenchange", check);
      document.removeEventListener("webkitfullscreenchange", check);
    };
  }, []);

  useEffect(() => () => window.clearTimeout(idle.current), []);

  function wake() {
    setStill(false);
    window.clearTimeout(idle.current);
    idle.current = window.setTimeout(() => setStill(true), IDLE_MS);
  }

  function toggle() {
    const media = video.current;
    if (!media) return;
    if (media.paused) void media.play().catch(() => {});
    else media.pause();
    wake();
  }

  function seek(time: number) {
    const media = video.current;
    if (!media || !length) return;
    const at = Math.min(length, Math.max(0, time));
    if (media.seeking) wanted.current = at;
    else media.currentTime = at;
    paint();
    wake();
  }

  function toggleFull() {
    if (full) return leaveFullscreen();
    const el = box.current;
    if (el?.requestFullscreen) void el.requestFullscreen().catch(() => {});
    else el?.webkitRequestFullscreen?.();
  }

  /** How far along the track the pointer is, 0 to 1. */
  function partAt(event: ReactPointerEvent<HTMLDivElement>): number {
    const track = event.currentTarget.getBoundingClientRect();
    return Math.min(1, Math.max(0, (event.clientX - track.left) / Math.max(1, track.width)));
  }

  function endDrag() {
    const held = drag.current;
    drag.current = null;
    setDragging(false);
    if (!held) return;
    if (held.resume) void video.current?.play().catch(() => {});
    wake();
  }

  function onScrubKey(event: ReactKeyboardEvent) {
    const at = wanted.current ?? video.current?.currentTime ?? 0;
    if (event.key === "ArrowLeft" || event.key === "ArrowDown") seek(at - SKIP);
    else if (event.key === "ArrowRight" || event.key === "ArrowUp") seek(at + SKIP);
    else if (event.key === "Home") seek(0);
    else if (event.key === "End") seek(length);
    else return;
    event.preventDefault();
    event.stopPropagation();
  }

  return (
    <div
      ref={box}
      className={["vid", playing && still && !dragging && "still", full && "full"].filter(Boolean).join(" ")}
      style={style}
      role="group"
      aria-label={label}
      tabIndex={0}
      onPointerMove={wake}
      onFocus={wake}
      onKeyDown={(event) => {
        wake();
        // A button under the focus takes Space itself.
        if (event.key !== " " || (event.target as Element).closest("button")) return;
        event.preventDefault();
        event.stopPropagation();
        if (!event.repeat) video.current?.click();
      }}
    >
      <video
        ref={video}
        className="vid-el"
        src={src}
        playsInline
        preload="metadata"
        loop={loop}
        onClick={() => {
          toggle();
          setPulse((n) => n + 1);
        }}
        onPlay={(event) => {
          setPlaying(true);
          wake();
          on.onPlay?.(event.currentTarget);
        }}
        onPause={() => drag.current || setPlaying(false)}
        onEnded={() => {
          setPlaying(false);
          paint();
        }}
        onTimeUpdate={paint}
        onSeeked={(event) => {
          const next = wanted.current;
          wanted.current = null;
          if (next !== null) event.currentTarget.currentTime = next;
          paint();
        }}
        onVolumeChange={(event) => setMuted(event.currentTarget.muted)}
        onEmptied={() => {
          // Another video in its place starts from nothing.
          wanted.current = null;
          setPlaying(false);
          setLength(0);
          paint();
        }}
        onDurationChange={({ currentTarget: media }) => Number.isFinite(media.duration) && setLength(media.duration)}
        onLoadedMetadata={({ currentTarget: media }) => {
          // Loading sets the rate back.
          media.playbackRate = playbackRate;
          if (!started.current) {
            started.current = true;
            media.muted = initialMuted;
            if (initialTime > 0) media.currentTime = Math.min(initialTime, Number.isFinite(media.duration) ? media.duration : initialTime);
            if (autoPlay) void media.play().catch(() => {});
          }
          on.onLoadedMetadata?.(media);
          paint();
        }}
        onError={on.onError}
      />
      {pulse > 0 && (
        <span className="vid-pulse" key={pulse} aria-hidden="true">
          <Glyph name={playing ? "play" : "pause"} size={20} />
        </span>
      )}
      <div className="vid-foot">
        {/* A press on the bar leaves the focus where it is, so the keys go on doing what they did. */}
        <div className="vid-hud" onMouseDown={(event) => event.preventDefault()}>
          <button type="button" className="vid-btn" aria-label={playing ? "Pause" : "Play"} title={`${playing ? "Pause" : "Play"}  Space`} onClick={toggle}>
            <Glyph name={playing ? "pause" : "play"} size={15} />
          </button>
          <span className="vid-time">{clockOf(second)}</span>
          <div
            ref={scrub}
            className={dragging ? "vid-scrub drag" : "vid-scrub"}
            role="slider"
            tabIndex={0}
            aria-label="Where in the video"
            aria-valuemin={0}
            aria-valuemax={Math.round(length)}
            aria-valuenow={second}
            aria-valuetext={`${clockOf(second)} of ${clockOf(length)}`}
            aria-disabled={!length}
            onKeyDown={onScrubKey}
            onPointerDown={(event) => {
              const media = video.current;
              if (event.button !== 0 || !media || !length) return;
              event.currentTarget.setPointerCapture(event.pointerId);
              drag.current = { resume: !media.paused };
              setDragging(true);
              media.pause();
              seek(partAt(event) * length);
            }}
            onPointerMove={(event) => {
              const part = partAt(event);
              setTip(part);
              if (drag.current) seek(part * length);
            }}
            onPointerLeave={() => setTip(null)}
            onPointerUp={endDrag}
            onPointerCancel={endDrag}
            onLostPointerCapture={endDrag}
          >
            <span className="vid-track">
              <span className="vid-fill" />
              <span className="vid-knob" />
            </span>
            {tip !== null && length > 0 && (
              <span className="vid-tip" style={{ left: `${tip * 100}%` }} aria-hidden="true">
                {clockOf(Math.floor(tip * length))}
              </span>
            )}
          </div>
          <span className="vid-time end">{clockOf(length) || "–:––"}</span>
          {playbackRate !== 1 && <span className="vid-rate">{playbackRate}×</span>}
          <button
            type="button"
            className="vid-btn vid-mute"
            aria-label={muted ? "Unmute" : "Mute"}
            title={muted ? "Unmute" : "Mute"}
            onClick={() => {
              if (video.current) video.current.muted = !muted;
            }}
          >
            <Glyph name={muted ? "muted" : "sound"} size={15} />
          </button>
          <button
            type="button"
            className="vid-btn"
            aria-label={full ? "Leave full screen" : "Full screen"}
            title={full ? "Leave full screen  Esc" : "Full screen"}
            onClick={toggleFull}
          >
            <Glyph name={full ? "unfull" : "full"} size={15} />
          </button>
        </div>
      </div>
    </div>
  );
}
