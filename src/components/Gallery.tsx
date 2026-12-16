// Review for creators: a turn's pictures, sound, video and writing as a gallery, and one file at a time.
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { CSSProperties, PointerEvent as ReactPointerEvent } from "react";
import { api } from "../lib/api";
import { buildRows, lineKey, signature } from "../lib/diff";
import type { ChangedFile, GapRow, LineRow } from "../lib/diff";
import { markParts, momentOf, peaks, resample, shelfOf, shelvesOf, wordsOf } from "../lib/gallery";
import type { MediaSort, ShelfKind, Spot } from "../lib/gallery";
import { FILES, isMac, keys } from "../lib/platform";
import { clampCentre, inView, keepUnder, offsetFor, zoomTo } from "../lib/zoom";
import type { InView, ZoomLevel } from "../lib/zoom";
import { Icon } from "./Icon";
import type { IconName } from "./Icon";
import { ZoomMap, ZoomPill, useZoomGestures, zoomKey } from "./ZoomPicture";
import { Markdown } from "./Markdown";
import { BADGES, Counts, STATUS_WORDS, folderOf, loadPicture, message, nameOf, playAlone, plural, useSeen } from "./reviewBits";
import "../gallery.css";

export interface GalleryComment {
  id: number;
  path: string;
  key: string;
  line: number;
  removed: boolean;
  quote: string;
  text: string;
  spot?: Spot;
}

export type GalleryDraft = Omit<GalleryComment, "id">;

export interface GalleryActions {
  open(file: ChangedFile): void;
  appFor(file: ChangedFile): Promise<string | null>;
  reveal(file: ChangedFile): void;
  copy(path: string): void;
  ask(path: string): void;
  openGap(file: ChangedFile, gap: GapRow): void | Promise<void>;
  startComment(file: ChangedFile, row: LineRow): void;
  startSpot(file: ChangedFile, spot: Spot): void;
  editDraft(text: string): void;
  saveDraft(): void;
  cancelDraft(): void;
  removeComment(id: number): void;
}

interface Props {
  /** The turn's media files, in shelf order. */
  files: ChangedFile[];
  projectId: string;
  /** The file open on its own, or null for the gallery. */
  viewing: string | null;
  onView(path: string | null): void;
  comments: GalleryComment[];
  draft: GalleryDraft | null;
  copied: string | null;
  /** Unchanged lines fetched for writing, by file version. */
  revealed: Record<string, ReadonlyMap<number, string>>;
  actions: GalleryActions;
  /** What the gallery is searched for, and how its shelves are sorted. */
  query?: string;
  sortBy?: MediaSort;
}

/** One version of a file to show: as it is now, or as it was at the last commit. */
interface Side {
  path: string;
  before: boolean;
  label: "Before" | "After" | null;
}

function sidesOf(file: ChangedFile): Side[] {
  if (file.status === "added") return [{ path: file.path, before: false, label: null }];
  if (file.status === "deleted") return [{ path: file.path, before: true, label: null }];
  return [
    { path: file.oldPath ?? file.path, before: true, label: "Before" },
    { path: file.path, before: false, label: "After" },
  ];
}

interface Size {
  w: number;
  h: number;
}

const sizeWords = (s: Size | null | undefined) => (s ? `${s.w}×${s.h}` : "");

/** Small pictures (sprites, icons) are drawn with square pixels when they are made bigger. */
const isSmall = (s: Size | null | undefined) => Boolean(s && s.w <= 256 && s.h <= 256);

function useSidePicture(projectId: string, side: Side | null, version: string, enabled: boolean) {
  const [shown, setShown] = useState<{ url?: string; error?: string }>({});
  const path = side?.path;
  const before = side?.before;
  useEffect(() => {
    if (!enabled || path == null || before == null) return;
    let live = true;
    loadPicture(projectId, path, before, version).then(
      (url) => live && setShown({ url }),
      (err) => live && setShown({ error: message(err) }),
    );
    return () => {
      live = false;
    };
  }, [enabled, projectId, path, before, version]);
  return shown;
}

/* ---------- Sound shapes ---------- */

interface Wave {
  peaks: number[];
  duration: number;
}

const waveCache = new Map<string, Promise<Wave>>();
let decoder: AudioContext | null = null;
/** Bigger files than this are played but not drawn. */
const DRAW_UP_TO = 60 * 1024 * 1024;

function loadWave(url: string): Promise<Wave> {
  let pending = waveCache.get(url);
  if (!pending) {
    pending = (async () => {
      const response = await fetch(url);
      if (!response.ok) throw new Error(`Could not read the sound (${response.status}).`);
      if (Number(response.headers.get("content-length") ?? 0) > DRAW_UP_TO) throw new Error("Too long to draw.");
      const data = await response.arrayBuffer();
      decoder ??= new AudioContext();
      const sound = await decoder.decodeAudioData(data);
      const channels = Array.from({ length: sound.numberOfChannels }, (_, i) => sound.getChannelData(i));
      return { peaks: peaks(channels, 480), duration: sound.duration };
    })();
    waveCache.set(url, pending);
  }
  return pending;
}

/** The shape of a sound once read; null while it is read or when it cannot be. */
function useWave(url: string | null, enabled: boolean): Wave | null {
  const [wave, setWave] = useState<Wave | null>(null);
  useEffect(() => {
    if (!enabled || !url) return;
    let live = true;
    loadWave(url).then(
      (got) => live && setWave(got),
      () => live && setWave(null),
    );
    return () => {
      live = false;
    };
  }, [url, enabled]);
  return wave;
}

/** Calls `tick` on every frame while `on`, for a playhead that moves smoothly. */
function useFrames(on: boolean, tick: () => void) {
  const latest = useRef(tick);
  latest.current = tick;
  useEffect(() => {
    if (!on) return;
    let frame = requestAnimationFrame(function step() {
      latest.current();
      frame = requestAnimationFrame(step);
    });
    return () => cancelAnimationFrame(frame);
  }, [on]);
}

/** One bar and the gap after it, in pixels: how many bars a wave has follows its width. */
const BAR_STEP = 5;

/** A sound as bars. `played` (0 to 1) colours them up to the playhead; a press or drag seeks. */
function Bars(props: {
  values: number[] | null;
  top: number;
  played: number;
  active?: boolean;
  head?: boolean;
  width?: number;
  pins?: { at: number; n: number }[];
  label: string;
  onSeek?(fraction: number): void;
}) {
  const { top, played, onSeek } = props;
  const box = useRef<HTMLDivElement>(null);
  const [bars, setBars] = useState(32);
  useEffect(() => {
    const el = box.current;
    if (!el || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(() => setBars(Math.max(6, Math.min(240, Math.floor((el.clientWidth + 2) / BAR_STEP)))));
    observer.observe(el);
    return () => observer.disconnect();
  }, []);
  const values = useMemo(
    () => (props.values ? resample(props.values, bars) : Array.from({ length: bars }, () => 0)),
    [props.values, bars],
  );
  function seek(event: ReactPointerEvent<HTMLDivElement>) {
    if (!onSeek) return;
    const rect = event.currentTarget.getBoundingClientRect();
    onSeek(Math.min(1, Math.max(0, (event.clientX - rect.left) / rect.width)));
  }
  return (
    <div
      ref={box}
      className={props.active === false ? "gl-wave" : "gl-wave active"}
      style={{ width: `${(props.width ?? 1) * 100}%` }}
      role={onSeek ? "slider" : undefined}
      aria-label={props.label}
      aria-valuemin={onSeek ? 0 : undefined}
      aria-valuemax={onSeek ? 100 : undefined}
      aria-valuenow={onSeek ? Math.round(played * 100) : undefined}
      onPointerDown={(event) => {
        if (!onSeek) return;
        event.currentTarget.setPointerCapture(event.pointerId);
        seek(event);
      }}
      onPointerMove={(event) => {
        if (event.buttons === 1 && event.currentTarget.hasPointerCapture(event.pointerId)) seek(event);
      }}
    >
      {values.map((value, i) => (
        <span
          key={i}
          className={(i + 0.5) / values.length <= played ? "on" : undefined}
          style={{ height: `${Math.max(8, Math.min(100, (value / (top || 1)) * 100))}%` }}
        />
      ))}
      {props.head && <i className="gl-head" style={{ left: `${Math.min(1, played) * 100}%` }} />}
      {props.pins?.map((pin) => (
        <b key={pin.n} className="gl-tpin" style={{ left: `${pin.at * 100}%` }}>
          {pin.n}
        </b>
      ))}
    </div>
  );
}

/* ---------- The gallery ---------- */

function Badge({ file, className }: { file: ChangedFile; className?: string }) {
  return (
    <span
      className={`rv-badge ${file.status}${className ? ` ${className}` : ""}`}
      role="img"
      aria-label={STATUS_WORDS[file.status]}
      title={STATUS_WORDS[file.status]}
    >
      <Icon name={BADGES[file.status]} small />
    </span>
  );
}

/** A file's name, with the words searched for marked. */
function Name({ path, words }: { path: string; words: string[] }) {
  const name = nameOf(path);
  if (words.length === 0) return <span className="gl-name">{name}</span>;
  return (
    <span className="gl-name">
      {markParts(name, words).map((part, i) => (part.hit ? <mark key={i}>{part.text}</mark> : <span key={i}>{part.text}</span>))}
    </span>
  );
}

interface TileProps {
  file: ChangedFile;
  count: number;
  /** The words searched for, to mark in the name. */
  words: string[];
  onOpen(): void;
}

function CommentCount({ count }: { count: number }) {
  if (count === 0) return null;
  return (
    <span className="rv-count gl-count" title={plural(count, "comment")}>
      <Icon name="comment" small />
      {count}
    </span>
  );
}

function PictureTile({ file, projectId, count, words, onOpen }: TileProps & { projectId: string }) {
  const box = useRef<HTMLSpanElement>(null);
  const seen = useSeen(box);
  const version = signature(file);
  const sides = sidesOf(file);
  const main = sides[sides.length - 1];
  const was = sides.length === 2 ? sides[0] : null;
  const now = useSidePicture(projectId, main, version, seen);
  const then = useSidePicture(projectId, was, version, seen && Boolean(was));
  const [size, setSize] = useState<Size | null>(null);
  const [oldSize, setOldSize] = useState<Size | null>(null);
  const changedSize = size && oldSize && (size.w !== oldSize.w || size.h !== oldSize.h);
  return (
    <button type="button" className={file.status === "deleted" ? "gl-tile gone" : "gl-tile"} title={file.path} onClick={onOpen}>
      <span className="gl-thumb" ref={box}>
        {now.url ? (
          <img
            src={now.url}
            alt=""
            className={isSmall(size) ? "px" : undefined}
            onLoad={(e) => setSize({ w: e.currentTarget.naturalWidth, h: e.currentTarget.naturalHeight })}
          />
        ) : (
          now.error && <span className="gl-wait">Can't show it</span>
        )}
        {then.url && (
          <span className="gl-was" title="Before">
            <img
              src={then.url}
              alt=""
              className={isSmall(oldSize) ? "px" : undefined}
              onLoad={(e) => setOldSize({ w: e.currentTarget.naturalWidth, h: e.currentTarget.naturalHeight })}
            />
          </span>
        )}
        <Badge file={file} className="gl-tag" />
        <CommentCount count={count} />
      </span>
      <span className="gl-cap">
        <Name path={file.path} words={words} />
        <span className="gl-info">{changedSize ? `${sizeWords(oldSize)} → ${sizeWords(size)}` : sizeWords(size)}</span>
      </span>
    </button>
  );
}

function SoundRow({ file, projectId, count, words, onOpen }: TileProps & { projectId: string }) {
  const box = useRef<HTMLDivElement>(null);
  const audio = useRef<HTMLAudioElement>(null);
  const seen = useSeen(box);
  const version = signature(file);
  const sides = sidesOf(file);
  const main = sides[sides.length - 1];
  const url = api.reviewMediaUrl(projectId, main.path, main.before, version);
  const oldUrl = sides.length === 2 ? api.reviewMediaUrl(projectId, sides[0].path, true, version) : null;
  const wave = useWave(url, seen);
  const oldWave = useWave(oldUrl, seen);
  const [playing, setPlaying] = useState(false);
  const [at, setAt] = useState(0);
  const [length, setLength] = useState(0);
  const [failed, setFailed] = useState(false);
  useFrames(playing, () => audio.current && setAt(audio.current.currentTime));
  const duration = wave?.duration || length;
  const info =
    oldWave && wave && Math.abs(oldWave.duration - wave.duration) > 0.05
      ? `${momentOf(oldWave.duration, oldWave.duration)} → ${momentOf(wave.duration, wave.duration)}`
      : duration
        ? momentOf(duration, duration)
        : "";
  function toggle() {
    const media = audio.current;
    if (!media) return;
    if (media.paused) void media.play().catch(() => setFailed(true));
    else media.pause();
  }
  return (
    <div className={file.status === "deleted" ? "gl-srow gone" : "gl-srow"} ref={box}>
      <button
        type="button"
        className="gl-play"
        aria-label={playing ? `Pause ${nameOf(file.path)}` : `Play ${nameOf(file.path)}`}
        title={failed ? "This file could not be played." : undefined}
        disabled={failed || !seen}
        onClick={toggle}
      >
        <Icon name={playing ? "pause" : "play"} small />
      </button>
      <button type="button" className="gl-sname" title={file.path} onClick={onOpen}>
        <Name path={file.path} words={words} />
        <span className="gl-info">{failed ? "Can't play" : info}</span>
      </button>
      <Bars
        values={wave?.peaks ?? null}
        top={Math.max(...(wave?.peaks ?? [1]), 0.01)}
        played={duration ? at / duration : 0}
        head={playing || at > 0}
        label={`Where in ${nameOf(file.path)}`}
        onSeek={(fraction) => {
          const media = audio.current;
          if (!media || !duration) return;
          media.currentTime = fraction * duration;
          setAt(media.currentTime);
        }}
      />
      <CommentCount count={count} />
      <Badge file={file} />
      {seen && (
        <audio
          ref={audio}
          src={url}
          preload="metadata"
          onLoadedMetadata={(e) => Number.isFinite(e.currentTarget.duration) && setLength(e.currentTarget.duration)}
          onPlay={(e) => {
            playAlone(e.currentTarget);
            setPlaying(true);
          }}
          onPause={() => setPlaying(false)}
          onEnded={(e) => {
            e.currentTarget.currentTime = 0;
            setAt(0);
          }}
          onError={() => setFailed(true)}
        />
      )}
    </div>
  );
}

function VideoTile({ file, projectId, count, words, onOpen }: TileProps & { projectId: string }) {
  const box = useRef<HTMLSpanElement>(null);
  const seen = useSeen(box);
  const sides = sidesOf(file);
  const main = sides[sides.length - 1];
  const url = api.reviewMediaUrl(projectId, main.path, main.before, signature(file));
  const [length, setLength] = useState(0);
  const [failed, setFailed] = useState(false);
  return (
    <button type="button" className={file.status === "deleted" ? "gl-tile wide gone" : "gl-tile wide"} title={file.path} onClick={onOpen}>
      <span className="gl-thumb video" ref={box}>
        {seen && !failed && (
          <video
            src={`${url}#t=0.1`}
            preload="metadata"
            muted
            playsInline
            tabIndex={-1}
            onLoadedMetadata={(e) => Number.isFinite(e.currentTarget.duration) && setLength(e.currentTarget.duration)}
            onError={() => setFailed(true)}
          />
        )}
        {failed && <span className="gl-wait">Can't play</span>}
        <span className="gl-bigplay" aria-hidden="true">
          <Icon name="play" />
        </span>
        <Badge file={file} className="gl-tag" />
        <CommentCount count={count} />
      </span>
      <span className="gl-cap">
        <Name path={file.path} words={words} />
        <span className="gl-info">{length ? momentOf(length, length) : ""}</span>
      </span>
    </button>
  );
}

/** A changed passage as plain words, Markdown's marks taken off. */
function plainOf(text: string): string {
  return text
    .replace(/^\s{0,3}(#{1,6}\s+|[-*+]\s+|>\s?|\d+\.\s+)/, "")
    .replace(/[*_`]+/g, "")
    .replace(/\[([^\]]*)\]\([^)]*\)/g, "$1");
}

function WritingTile({ file, count, words, onOpen }: TileProps) {
  const first = file.lines.findIndex((l) => l.kind === "add" || l.kind === "del");
  const shown = file.lines.slice(first < 0 ? 0 : first).filter((l) => l.kind !== "gap" && l.text.trim()).slice(0, 4);
  const whole = file.status === "added" || file.status === "deleted";
  return (
    <button type="button" className="gl-page" title={file.path} onClick={onOpen}>
      <span className="gl-peek">
        {shown.map((line, i) =>
          line.kind === "del" && !whole ? (
            <del key={i}>{plainOf(line.text)}</del>
          ) : line.kind === "add" && !whole ? (
            <ins key={i}>{plainOf(line.text)}</ins>
          ) : (
            <span key={i}>{plainOf(line.text)}</span>
          ),
        )}
      </span>
      <Badge file={file} className="gl-tag" />
      <span className="gl-cap row">
        <Name path={file.path} words={words} />
        <CommentCount count={count} />
        <Counts added={file.added} removed={file.removed} />
      </span>
    </button>
  );
}

/* ---------- Comments in the viewer ---------- */

function DraftBox({ n, draft, actions }: { n?: number; draft: GalleryDraft; actions: GalleryActions }) {
  return (
    <div className="gl-draft">
      {n != null && <b className="gl-pin still">{n}</b>}
      <div className="gl-draft-body">
        <textarea
          autoFocus
          value={draft.text}
          aria-label="Your comment"
          placeholder="Ask the agent to change something here"
          onChange={(event) => actions.editDraft(event.target.value)}
          onKeyDown={(event) => {
            if (event.key === "Escape") {
              event.preventDefault();
              event.stopPropagation();
              actions.cancelDraft();
            } else if (event.key === "Enter" && (event.metaKey || event.ctrlKey)) {
              event.preventDefault();
              actions.saveDraft();
            }
          }}
        />
        <div className="rv-comment-actions">
          <button type="button" className="pill" onClick={actions.cancelDraft}>
            Cancel
          </button>
          <button
            type="button"
            className="pill primary"
            disabled={!draft.text.trim()}
            title={`Add comment  ${keys("⌘↩")}`}
            onClick={actions.saveDraft}
          >
            Add comment
          </button>
        </div>
      </div>
    </div>
  );
}

function NoteItem(props: { n?: number; comment: GalleryComment; pair: boolean; onPick?(spot: Spot): void; actions: GalleryActions }) {
  const { comment, actions } = props;
  const spot = comment.spot;
  return (
    <div className="gl-note" role="note">
      {props.n != null && <b className="gl-pin still">{props.n}</b>}
      <p>
        {spot?.kind === "time" && (
          <button type="button" className="gl-at" title="Go there" onClick={() => props.onPick?.(spot)}>
            {momentOf(spot.at, spot.length)}
          </button>
        )}
        {spot && spot.before && props.pair && <span className="gl-at plain">Before</span>}
        {comment.text}
      </p>
      <button
        type="button"
        className="mini"
        aria-label="Delete this comment"
        title="Delete"
        onClick={() => actions.removeComment(comment.id)}
      >
        <Icon name="remove" small />
      </button>
    </div>
  );
}

/** The spot and moment comments on a file, numbered as their pins are, and the one being written. */
function Notes(props: {
  list: GalleryComment[];
  draft: GalleryDraft | null;
  pair: boolean;
  onPick?(spot: Spot): void;
  actions: GalleryActions;
}) {
  const { list, draft } = props;
  if (list.length === 0 && !draft) return null;
  return (
    <div className="gl-notes">
      {list.map((comment, i) => (
        <NoteItem key={comment.id} n={i + 1} comment={comment} pair={props.pair} onPick={props.onPick} actions={props.actions} />
      ))}
      {draft && <DraftBox n={list.length + 1} draft={draft} actions={props.actions} />}
    </div>
  );
}

/* ---------- One picture ---------- */

type Mode = "split" | "swipe" | "fade";
/** The last way of comparing picked, kept for the next picture. */
let lastMode: Mode | null = null;

function Pins({ list, draft, before, size }: { list: GalleryComment[]; draft: GalleryDraft | null; before: boolean; size: Size }) {
  const at = (spot: Spot | undefined) => (spot?.kind === "point" && spot.before === before ? spot : null);
  const placing = at(draft?.spot);
  return (
    <>
      {list.map((comment, i) => {
        const spot = at(comment.spot);
        return (
          spot && (
            <b key={comment.id} className="gl-pin" style={{ left: `${(spot.x / size.w) * 100}%`, top: `${(spot.y / size.h) * 100}%` }}>
              {i + 1}
            </b>
          )
        );
      })}
      {placing && (
        <b className="gl-pin new" style={{ left: `${(placing.x / size.w) * 100}%`, top: `${(placing.y / size.h) * 100}%` }}>
          {list.length + 1}
        </b>
      )}
    </>
  );
}

function PictureView({ file, projectId, list, draft, actions }: ViewProps) {
  const version = signature(file);
  const sides = sidesOf(file);
  const pair = sides.length === 2;
  const first = useSidePicture(projectId, sides[0], version, true);
  const second = useSidePicture(projectId, sides[1] ?? null, version, pair);
  const pics = pair ? [first, second] : [first];
  const [sizes, setSizes] = useState<(Size | null)[]>([null, null]);
  const same = pair && sizes[0] && sizes[1] && sizes[0].w === sizes[1].w && sizes[0].h === sizes[1].h;
  const [picked, setPicked] = useState<Mode | null>(lastMode);
  // Swipe and fade lay one version over the other, so they need both the same size: until the
  // sizes are known, the picked way (swipe at first) is assumed to work.
  const differ = Boolean(pair && sizes[0] && sizes[1] && !same);
  const mode: Mode | "one" = !pair ? "one" : differ ? "split" : (picked ?? "swipe");
  const [zoom, setZoom] = useState<ZoomLevel>("fit");
  /** Side by side and zoomed, both pictures show the same part: this point is in the middle of each. */
  const [centre, setCentre] = useState({ fx: 0.5, fy: 0.5 });
  /** The part of the picture in view while it is bigger than the stage, for the little map. */
  const [shown, setShown] = useState<InView | null>(null);
  const [moving, setMoving] = useState(false);
  const [swipeAt, setSwipeAt] = useState(0.5);
  const [fadeAt, setFadeAt] = useState(0.5);
  const stage = useRef<HTMLDivElement>(null);
  const [room, setRoom] = useState<Size>({ w: 0, h: 0 });
  /** A point of a picture to keep under the pointer once a zoom is drawn. */
  const anchor = useRef<{ u: number; v: number; x: number; y: number; index: number } | null>(null);
  /** The middle of the view to scroll to once the stage is drawn, after a change of way. */
  const goTo = useRef<{ fx: number; fy: number } | null>(null);
  /** Set by a drag, so the click that ends it does not start a comment. */
  const dragged = useRef(false);
  const pinchFrom = useRef(1);

  useEffect(() => {
    const el = stage.current;
    if (!el || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(() => setRoom({ w: el.clientWidth, h: el.clientHeight }));
    observer.observe(el);
    return () => observer.disconnect();
  }, []);

  const main = sizes[pair ? 1 : 0] ?? sizes[0];
  const widest = Math.max(sizes[0]?.w ?? 0, sizes[1]?.w ?? 0);
  const tallest = Math.max(sizes[0]?.h ?? 0, sizes[1]?.h ?? 0);
  let fit = 1;
  if (widest && tallest && room.w && room.h) {
    const pad = 32;
    const across = mode === "split" ? (room.w - pad - 16) / 2 : room.w - pad;
    const down = room.h - pad - (mode === "split" ? 28 : 0);
    fit = Math.max(0.01, Math.min(across / widest, down / tallest));
    // Made bigger, a picture grows by whole steps, so every pixel stays a square of the same size.
    if (fit > 1) fit = Math.floor(fit);
  }
  const scale = zoom === "fit" ? fit : zoom;
  const crisp = scale > 1;
  const box = (s: Size | null | undefined): CSSProperties => (s ? { width: s.w * scale, height: s.h * scale } : {});
  /** Side by side and zoomed, each picture shows in a view of its own, and the two move together. */
  const ported = mode === "split" && zoom !== "fit";
  const portW = Math.max(60, Math.floor((room.w - 32 - 16) / 2));
  const portH = Math.max(60, room.h - 32 - 28);
  const whole = (s: Size | null | undefined) => ({ w: (s?.w ?? 1) * scale, h: (s?.h ?? 1) * scale });
  /** A picture's view side by side: the room it has, or less when it is smaller than that. */
  const portOf = (s: Size | null | undefined) => {
    const size = whole(s);
    return { w: Math.min(portW, Math.ceil(size.w)), h: Math.min(portH, Math.ceil(size.h)) };
  };
  const mainPort = portOf(main);
  const latest = useRef({ scale, fit, ported, main, mainPort });
  latest.current = { scale, fit, ported, main, mainPort };

  /** Measures the part of the picture in view, for the little map. */
  function measure() {
    const el = stage.current;
    const pic = el?.querySelector<HTMLElement>(".gl-center > .gl-pic");
    if (!el || !pic || latest.current.ported) return setShown(null);
    const p = pic.getBoundingClientRect();
    const s = el.getBoundingClientRect();
    const left = s.left + el.clientLeft;
    const top = s.top + el.clientTop;
    if (p.width <= el.clientWidth + 1 && p.height <= el.clientHeight + 1) return setShown(null);
    const part = (n: number) => Math.round(Math.min(1, Math.max(0, n)) * 1000) / 1000;
    const x = part((left - p.left) / p.width);
    const y = part((top - p.top) / p.height);
    const next = { x, y, w: part((left + el.clientWidth - p.left) / p.width) - x, h: part((top + el.clientHeight - p.top) / p.height) - y };
    setShown((was) => (was && was.x === next.x && was.y === next.y && was.w === next.w && was.h === next.h ? was : next));
  }

  // After a zoom, the point that was under the pointer is put back under it.
  useLayoutEffect(() => {
    const el = stage.current;
    if (!el) return;
    const a = anchor.current;
    const g = goTo.current;
    anchor.current = null;
    goTo.current = null;
    if (ported) {
      const port = el.querySelectorAll<HTMLElement>(".gl-port")[a?.index ?? 0];
      const size = sizes[a?.index ?? 0];
      if (a && port && size) {
        const p = port.getBoundingClientRect();
        const w = size.w * scale;
        const h = size.h * scale;
        const view = portOf(size);
        setCentre({ fx: keepUnder(a.u, a.x - p.left - port.clientLeft, view.w, w), fy: keepUnder(a.v, a.y - p.top - port.clientTop, view.h, h) });
      }
    } else {
      const pic = el.querySelector<HTMLElement>(".gl-center > .gl-pic");
      if (pic && g) {
        el.scrollLeft = pic.offsetLeft + g.fx * pic.offsetWidth - el.clientWidth / 2;
        el.scrollTop = pic.offsetTop + g.fy * pic.offsetHeight - el.clientHeight / 2;
      } else if (pic && a) {
        const s = el.getBoundingClientRect();
        el.scrollLeft = pic.offsetLeft + a.u * pic.offsetWidth - (a.x - s.left - el.clientLeft);
        el.scrollTop = pic.offsetTop + a.v * pic.offsetHeight - (a.y - s.top - el.clientTop);
      }
    }
    measure();
  });

  /** Zooms to `level`, keeping the point under (x, y) where it is; without one, the middle of the view stays. */
  function zoomAt(level: ZoomLevel, x?: number, y?: number) {
    const el = stage.current;
    if (!el) return;
    if (level === "fit") {
      setCentre({ fx: 0.5, fy: 0.5 });
      return setZoom("fit");
    }
    if (x == null || y == null) {
      // Side by side, the shared middle stays as it is.
      if (mode === "split") return setZoom(level);
      const s = el.getBoundingClientRect();
      x = s.left + el.clientLeft + el.clientWidth / 2;
      y = s.top + el.clientTop + el.clientHeight / 2;
    }
    const shots = [...el.querySelectorAll<HTMLElement>(".gl-pic")];
    let index = 0;
    let best = Infinity;
    shots.forEach((shot, i) => {
      const r = shot.getBoundingClientRect();
      const off = Math.max(r.left - (x as number), 0, (x as number) - r.right);
      if (off < best) {
        best = off;
        index = i;
      }
    });
    const r = shots[index]?.getBoundingClientRect();
    if (r && r.width && r.height) anchor.current = { u: (x - r.left) / r.width, v: (y - r.top) / r.height, x, y, index: mode === "split" ? index : 0 };
    setZoom(level);
  }

  useZoomGestures(stage, {
    onPinch(factor, x, y, start) {
      const now = latest.current;
      if (start) pinchFrom.current = now.scale;
      zoomAt(zoomTo((start ? now.scale : pinchFrom.current) * factor, now.fit), x, y);
    },
    onScroll(dx, dy) {
      // The stage scrolls by itself; side by side, the views move together.
      const now = latest.current;
      if (!now.ported || !now.main) return false;
      const w = now.main.w * now.scale;
      const h = now.main.h * now.scale;
      setCentre((was) => ({ fx: clampCentre(was.fx + dx / w, now.mainPort.w, w), fy: clampCentre(was.fy + dy / h, now.mainPort.h, h) }));
      return true;
    },
  });

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      const now = latest.current;
      const level = zoomKey(event, now.scale, now.fit);
      if (level == null) return;
      event.preventDefault();
      zoomAt(level);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });

  /** A drag moves around a picture bigger than its view. */
  function startMove(event: ReactPointerEvent<HTMLDivElement>) {
    const el = stage.current;
    if (event.button !== 0 || !el || (event.target as Element).closest(".gl-handle, .gl-draft, .gl-note, .zoom-map")) return;
    if (!ported && el.scrollWidth <= el.clientWidth && el.scrollHeight <= el.clientHeight) return;
    const from = { x: event.clientX, y: event.clientY, left: el.scrollLeft, top: el.scrollTop, ...centre };
    const size = whole(main);
    dragged.current = false;
    const move = (e: PointerEvent) => {
      const dx = e.clientX - from.x;
      const dy = e.clientY - from.y;
      if (!dragged.current && Math.hypot(dx, dy) < 4) return;
      if (!dragged.current) {
        dragged.current = true;
        setMoving(true);
      }
      if (ported) setCentre({ fx: clampCentre(from.fx - dx / size.w, mainPort.w, size.w), fy: clampCentre(from.fy - dy / size.h, mainPort.h, size.h) });
      else {
        el.scrollLeft = from.left - dx;
        el.scrollTop = from.top - dy;
      }
    };
    const up = () => {
      setMoving(false);
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
      window.removeEventListener("pointercancel", up);
      // The click that ends a drag comes before this.
      setTimeout(() => {
        dragged.current = false;
      }, 0);
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
    window.addEventListener("pointercancel", up);
  }

  /** The little map: a press there puts that part in the middle. */
  function go(fx: number, fy: number) {
    const el = stage.current;
    if (ported) {
      const size = whole(main);
      return setCentre({ fx: clampCentre(fx, mainPort.w, size.w), fy: clampCentre(fy, mainPort.h, size.h) });
    }
    const pic = el?.querySelector<HTMLElement>(".gl-center > .gl-pic");
    if (!el || !pic) return;
    el.scrollLeft = pic.offsetLeft + fx * pic.offsetWidth - el.clientWidth / 2;
    el.scrollTop = pic.offsetTop + fy * pic.offsetHeight - el.clientHeight / 2;
  }

  function pick(next: Mode) {
    lastMode = next;
    // Zoomed, the same part stays in view from one way of comparing to the next.
    if (zoom !== "fit") {
      if (next === "split" && shown) setCentre({ fx: shown.x + shown.w / 2, fy: shown.y + shown.h / 2 });
      else if (next !== "split" && ported) goTo.current = centre;
    }
    setPicked(next);
  }

  /** A press on the picture starts a comment there, on the version under the pointer. */
  function place(event: React.MouseEvent<HTMLDivElement>, index: number, sized: Size | null | undefined) {
    if (dragged.current || !sized || (event.target as Element).closest(".gl-handle")) return;
    const rect = event.currentTarget.getBoundingClientRect();
    const fx = (event.clientX - rect.left) / rect.width;
    const fy = (event.clientY - rect.top) / rect.height;
    let side = sides[index];
    if (mode === "swipe") side = fx < swipeAt ? sides[0] : sides[1];
    actions.startSpot(file, {
      kind: "point",
      x: Math.round(fx * sized.w),
      y: Math.round(fy * sized.h),
      width: sized.w,
      height: sized.h,
      before: side.before,
    });
  }

  const onLoad = (index: number) => (e: React.SyntheticEvent<HTMLImageElement>) => {
    const s = { w: e.currentTarget.naturalWidth, h: e.currentTarget.naturalHeight };
    setSizes((was) => (was[index]?.w === s.w && was[index]?.h === s.h ? was : Object.assign([...was], { [index]: s })));
  };

  const img = (index: number, style?: CSSProperties, className?: string) =>
    pics[index].url ? (
      <img
        src={pics[index].url}
        alt={sides[index].label ?? nameOf(file.path)}
        className={className}
        // Hidden until its size is known, so it does not show at full size for a moment first.
        style={sizes[index] ? style : { ...style, visibility: "hidden" }}
        onLoad={onLoad(index)}
        draggable={false}
      />
    ) : (
      <span className="gl-wait">{pics[index].error ? "Can't show it" : ""}</span>
    );

  function dragHandle(event: ReactPointerEvent<HTMLSpanElement>) {
    const frame = event.currentTarget.parentElement;
    if (!frame) return;
    event.currentTarget.setPointerCapture(event.pointerId);
    const move = (e: PointerEvent) => {
      const rect = frame.getBoundingClientRect();
      setSwipeAt(Math.min(1, Math.max(0, (e.clientX - rect.left) / rect.width)));
    };
    const up = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
  }

  let body;
  if (ported) {
    body = (
      <div className="gl-split ported">
        {sides.map((side, index) => {
          const size = whole(sizes[index]);
          const view = portOf(sizes[index]);
          return (
            <figure key={side.label}>
              <div className="gl-port" style={{ width: view.w + 4, height: view.h + 4 }}>
                <div
                  className={crisp ? "gl-pic crisp" : "gl-pic"}
                  style={{ ...box(sizes[index]), left: offsetFor(centre.fx, view.w, size.w), top: offsetFor(centre.fy, view.h, size.h) }}
                  onClick={(e) => place(e, index, sizes[index])}
                >
                  {img(index)}
                  {sizes[index] && <Pins list={list} draft={draft} before={side.before} size={sizes[index] as Size} />}
                </div>
              </div>
              <figcaption>{side.label}</figcaption>
            </figure>
          );
        })}
      </div>
    );
  } else if (mode === "split") {
    body = (
      <div className="gl-split">
        {sides.map((side, index) => (
          <figure key={side.label}>
            <div className={crisp ? "gl-pic crisp" : "gl-pic"} style={box(sizes[index])} onClick={(e) => place(e, index, sizes[index])}>
              {img(index)}
              {sizes[index] && <Pins list={list} draft={draft} before={side.before} size={sizes[index] as Size} />}
            </div>
            <figcaption>{side.label}</figcaption>
          </figure>
        ))}
      </div>
    );
  } else if (mode === "swipe" || mode === "fade") {
    body = (
      <div className={crisp ? "gl-pic crisp gl-over" : "gl-pic gl-over"} style={box(main)} onClick={(e) => place(e, 1, main)}>
        {img(0)}
        {img(1, mode === "swipe" ? { clipPath: `inset(0 0 0 ${swipeAt * 100}%)` } : { opacity: fadeAt }, "gl-top")}
        {mode === "swipe" && (
          <span className="gl-handle" style={{ left: `${swipeAt * 100}%` }} onPointerDown={dragHandle}>
            <span className="gl-knob">
              <Icon name="back" small />
              <Icon name="forward" small />
            </span>
          </span>
        )}
        <span className="gl-side l">Before</span>
        <span className="gl-side r">After</span>
        {main && <Pins list={list} draft={draft} before size={main} />}
        {main && <Pins list={list} draft={draft} before={false} size={main} />}
      </div>
    );
  } else {
    body = (
      <div className={crisp ? "gl-pic crisp" : "gl-pic"} style={box(sizes[0])} onClick={(e) => place(e, 0, sizes[0])}>
        {img(0)}
        {sizes[0] && <Pins list={list} draft={draft} before={sides[0].before} size={sizes[0]} />}
      </div>
    );
  }

  const mapView = ported && main ? inView(centre.fx, centre.fy, mainPort, whole(main)) : shown;
  const mapUrl = pics[pair ? 1 : 0]?.url ?? pics[0].url;
  return (
    <>
      <div className={`gl-stagewrap${mapView ? " movable" : ""}${moving ? " moving" : ""}${ported ? " ported" : ""}`}>
        <div className={zoom === "fit" ? "gl-stage check" : "gl-stage check zoomed"} ref={stage} onPointerDown={startMove} onScroll={measure}>
          <div className="gl-center">{body}</div>
        </div>
        {mapView && mapUrl && main && <ZoomMap url={mapUrl} view={mapView} aspect={main.w / main.h} crisp={crisp || isSmall(main)} onGo={go} />}
      </div>
      <div className="gl-ctrl">
        {pair && (
          <span className="rv-tools" role="group" aria-label="Compare">
            <button
              type="button"
              className="mini"
              aria-pressed={mode === "split"}
              aria-label="Side by side"
              title="Side by side"
              onClick={() => pick("split")}
            >
              <Icon name="columns" small />
            </button>
            <button
              type="button"
              className="mini"
              aria-pressed={mode === "swipe"}
              aria-label="Swipe"
              title={differ ? "Swipe needs the same size before and after" : "Swipe"}
              disabled={differ}
              onClick={() => pick("swipe")}
            >
              <Icon name="swipe" small />
            </button>
            <button
              type="button"
              className="mini"
              aria-pressed={mode === "fade"}
              aria-label="Fade"
              title={differ ? "Fade needs the same size before and after" : "Fade"}
              disabled={differ}
              onClick={() => pick("fade")}
            >
              <Icon name="fade" small />
            </button>
          </span>
        )}
        {mode === "fade" && (
          <input
            type="range"
            className="gl-fade"
            aria-label="Before to after"
            min={0}
            max={1}
            step={0.01}
            value={fadeAt}
            onChange={(e) => setFadeAt(Number(e.currentTarget.value))}
          />
        )}
        <span className="gl-info">{differ ? `${sizeWords(sizes[0])} → ${sizeWords(sizes[1])}` : sizeWords(main)}</span>
        <span className="rv-gap-fill" />
        <ZoomPill scale={scale} fit={fit} fitted={zoom === "fit"} onZoom={(level) => zoomAt(level)} />
      </div>
      <Notes list={list.filter((c) => c.spot)} draft={draft} pair={pair} actions={actions} />
    </>
  );
}

/* ---------- One sound ---------- */

function SoundView({ file, projectId, list, draft, actions }: ViewProps) {
  const version = signature(file);
  const sides = sidesOf(file);
  const pair = sides.length === 2;
  const urls = sides.map((s) => api.reviewMediaUrl(projectId, s.path, s.before, version));
  const waves = [useWave(urls[0], true), useWave(urls[1] ?? null, pair)];
  const audios = useRef<(HTMLAudioElement | null)[]>([]);
  const [lengths, setLengths] = useState<number[]>([0, 0]);
  const [side, setSide] = useState(sides.length - 1);
  const [at, setAt] = useState(0);
  const [playing, setPlaying] = useState(false);
  const [failed, setFailed] = useState(false);
  useFrames(playing, () => {
    const media = audios.current[side];
    if (media) setAt(media.currentTime);
  });

  const lengthOf = (i: number) => waves[i]?.duration || lengths[i] || 0;
  const longest = Math.max(lengthOf(0), pair ? lengthOf(1) : 0);
  const top = Math.max(0.01, ...(waves[0]?.peaks ?? [0]), ...((pair && waves[1]?.peaks) || [0]));

  function toggle() {
    const media = audios.current[side];
    if (!media) return;
    if (media.paused) void media.play().catch(() => setFailed(true));
    else media.pause();
  }

  /** Listens to the other version from the same moment. */
  function choose(index: number, time = at) {
    const was = audios.current[side];
    const next = audios.current[index];
    const going = playing;
    if (index !== side) was?.pause();
    if (next) {
      next.currentTime = Math.min(time, lengthOf(index) || time);
      setAt(next.currentTime);
      if (going) void next.play().catch(() => setFailed(true));
    }
    setSide(index);
  }

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      const target = event.target instanceof Element ? event.target : null;
      if (event.key !== " " || target?.closest("textarea, input, button, video, [contenteditable]")) return;
      event.preventDefault();
      toggle();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });

  const spots = list.filter((c) => c.spot?.kind === "time");
  return (
    <>
      <div className="gl-stage sound">
        {sides.map((s, i) => {
          const length = lengthOf(i);
          const pins = spots
            .map((c, n) => ({ spot: c.spot, n: n + 1 }))
            .filter((p) => p.spot?.kind === "time" && p.spot.before === s.before && length)
            .map((p) => ({ at: (p.spot as { at: number }).at / length, n: p.n }));
          const writing = draft?.spot;
          if (writing?.kind === "time" && writing.before === s.before && length) {
            pins.push({ at: writing.at / length, n: spots.length + 1 });
          }
          return (
            <div key={i} className={i === side ? "gl-track on" : "gl-track"}>
              {pair && (
                <button type="button" className="gl-tlabel" aria-pressed={i === side} onClick={() => choose(i)}>
                  {s.label}
                </button>
              )}
              <div className="gl-lane">
                <Bars
                  values={waves[i]?.peaks ?? null}
                  width={longest ? length / longest : 1}
                  top={top}
                  played={length ? at / length : 0}
                  active={i === side}
                  head={at > 0 || playing}
                  pins={pins}
                  label={s.label ? `Where in ${s.label.toLowerCase()}` : `Where in ${nameOf(file.path)}`}
                  onSeek={(fraction) => choose(i, fraction * length)}
                />
              </div>
              <span className="gl-time">{length ? momentOf(length, length) : ""}</span>
            </div>
          );
        })}
      </div>
      <div className="gl-ctrl">
        <button
          type="button"
          className="gl-play big"
          aria-label={playing ? "Pause" : "Play"}
          title={failed ? "This file could not be played." : `${playing ? "Pause" : "Play"}  Space`}
          disabled={failed}
          onClick={toggle}
        >
          <Icon name={playing ? "pause" : "play"} small />
        </button>
        <span className="gl-clock">{failed ? "Can't play" : momentOf(at, lengthOf(side))}</span>
        <span className="rv-gap-fill" />
        <button
          type="button"
          className="gl-round"
          aria-label="Comment here"
          title={`Comment at ${momentOf(at, lengthOf(side))}`}
          onClick={() => {
            audios.current[side]?.pause();
            actions.startSpot(file, { kind: "time", at, length: lengthOf(side), before: sides[side].before });
          }}
        >
          <Icon name="comment" small />
        </button>
        {pair && (
          <span className="gl-seg" role="group" aria-label="Listen to">
            {sides.map((s, i) => (
              <button key={i} type="button" aria-pressed={i === side} title={`${s.label}, from the same moment`} onClick={() => choose(i)}>
                {s.label}
              </button>
            ))}
          </span>
        )}
      </div>
      <Notes
        list={spots}
        draft={draft}
        pair={pair}
        onPick={(spot) => spot.kind === "time" && choose(spot.before || !pair ? 0 : 1, spot.at)}
        actions={actions}
      />
      {sides.map((_, i) => (
        <audio
          key={i}
          ref={(el) => {
            audios.current[i] = el;
          }}
          src={urls[i]}
          preload="metadata"
          onLoadedMetadata={(e) => {
            const d = e.currentTarget.duration;
            if (Number.isFinite(d)) setLengths((was) => Object.assign([...was], { [i]: d }));
          }}
          onPlay={(e) => {
            playAlone(e.currentTarget);
            setPlaying(true);
          }}
          onPause={() => setPlaying(false)}
          onEnded={() => setPlaying(false)}
          onError={() => i === side && setFailed(true)}
        />
      ))}
    </>
  );
}

/* ---------- One video ---------- */

function VideoView({ file, projectId, list, draft, actions }: ViewProps) {
  const version = signature(file);
  const sides = sidesOf(file);
  const pair = sides.length === 2;
  const [side, setSide] = useState(sides.length - 1);
  const video = useRef<HTMLVideoElement>(null);
  const resume = useRef<{ at: number; play: boolean } | null>(null);
  const [failed, setFailed] = useState(false);
  const url = api.reviewMediaUrl(projectId, sides[side].path, sides[side].before, version);

  function choose(index: number, at?: number) {
    const now = video.current;
    if (index === side) {
      if (now && at != null) now.currentTime = at;
      return;
    }
    resume.current = { at: at ?? now?.currentTime ?? 0, play: Boolean(now && !now.paused) };
    setFailed(false);
    setSide(index);
  }

  const spots = list.filter((c) => c.spot?.kind === "time");
  return (
    <>
      <div className="gl-stage video">
        {failed ? (
          <span className="gl-wait">Can't play</span>
        ) : (
          <video
            ref={video}
            src={url}
            controls
            playsInline
            preload="metadata"
            aria-label={nameOf(file.path)}
            onPlay={(e) => playAlone(e.currentTarget)}
            onLoadedMetadata={(e) => {
              const wanted = resume.current;
              resume.current = null;
              if (!wanted) return;
              e.currentTarget.currentTime = Math.min(wanted.at, e.currentTarget.duration || wanted.at);
              if (wanted.play) void e.currentTarget.play().catch(() => {});
            }}
            onError={() => setFailed(true)}
          />
        )}
      </div>
      <div className="gl-ctrl">
        <span className="rv-gap-fill" />
        <button
          type="button"
          className="gl-round"
          aria-label="Comment here"
          title="Comment at this moment"
          onClick={() => {
            const now = video.current;
            now?.pause();
            actions.startSpot(file, { kind: "time", at: now?.currentTime ?? 0, length: now?.duration || 0, before: sides[side].before });
          }}
        >
          <Icon name="comment" small />
        </button>
        {pair && (
          <span className="gl-seg" role="group" aria-label="Watch">
            {sides.map((s, i) => (
              <button key={i} type="button" aria-pressed={i === side} title={`${s.label}, from the same moment`} onClick={() => choose(i)}>
                {s.label}
              </button>
            ))}
          </span>
        )}
      </div>
      <Notes
        list={spots}
        draft={draft}
        pair={pair}
        onPick={(spot) => spot.kind === "time" && choose(spot.before || !pair ? 0 : sides.length - 1, spot.at)}
        actions={actions}
      />
    </>
  );
}

/* ---------- One piece of writing ---------- */

const EMPTY: ReadonlyMap<number, string> = new Map();
const MARKDOWN = /\.(md|mdx|markdown)$/i;

type Piece = { type: "gap"; gap: GapRow } | { type: "run"; kind: LineRow["kind"]; rows: LineRow[] };

function WritingView({ file, list, draft, actions, revealed }: ViewProps) {
  const rows = useMemo(() => buildRows(file, revealed ?? EMPTY), [file, revealed]);
  const pieces = useMemo(() => {
    const out: Piece[] = [];
    for (const row of rows) {
      if (row.type === "gap") out.push({ type: "gap", gap: row });
      else if (row.type === "line") {
        const last = out[out.length - 1];
        if (last?.type === "run" && last.kind === row.kind) last.rows.push(row);
        else out.push({ type: "run", kind: row.kind, rows: [row] });
      }
    }
    return out;
  }, [rows]);
  const markdown = MARKDOWN.test(file.path);
  const whole = file.status === "added" ? " new" : file.status === "deleted" ? " gone" : "";
  return (
    <div className="gl-stage doc">
      <div className={`gl-doc${markdown ? "" : " plain"}${whole}`}>
        {pieces.map((piece, i) => {
          if (piece.type === "gap") {
            const count = piece.gap.to - piece.gap.from + 1;
            return (
              <button
                key={`g${i}`}
                type="button"
                className="rv-fold"
                disabled={!piece.gap.known}
                title={piece.gap.known ? "Show these lines" : undefined}
                onClick={() => actions.openGap(file, piece.gap)}
              >
                <span className="rv-fold-label">
                  <Icon name="unfold" small />
                  {piece.gap.known ? plural(count, "unmodified line") : "Unchanged lines"}
                </span>
              </button>
            );
          }
          const keysHere = new Set(piece.rows.map(lineKey));
          const here = list.filter((c) => !c.spot && keysHere.has(c.key));
          const writing = draft && !draft.spot && keysHere.has(draft.key) ? draft : null;
          const text = piece.rows.map((r) => r.text).join("\n");
          return (
            <div key={`r${i}`}>
              <div className={`gl-run ${piece.kind}`}>
                {markdown ? <Markdown text={text} /> : <p className="gl-plain">{text}</p>}
                <button
                  type="button"
                  className="gl-add"
                  aria-label="Comment on this"
                  title="Comment on this"
                  onClick={() => actions.startComment(file, piece.rows[0])}
                >
                  <Icon name="comment" small />
                </button>
              </div>
              {here.map((c) => (
                <NoteItem key={c.id} comment={c} pair={false} actions={actions} />
              ))}
              {writing && <DraftBox draft={writing} actions={actions} />}
            </div>
          );
        })}
        {file.truncated && <p className="rv-caption">The rest of this change is too long to show here.</p>}
      </div>
    </div>
  );
}

/* ---------- The viewer ---------- */

interface ViewProps {
  file: ChangedFile;
  projectId: string;
  /** This file's comments. */
  list: GalleryComment[];
  /** The comment being written on this file. */
  draft: GalleryDraft | null;
  actions: GalleryActions;
  revealed?: ReadonlyMap<number, string>;
}

function Viewer(props: {
  file: ChangedFile;
  index: number;
  count: number;
  onStep(by: number): void;
  onBack(): void;
  projectId: string;
  list: GalleryComment[];
  draft: GalleryDraft | null;
  copied: boolean;
  revealed?: ReadonlyMap<number, string>;
  actions: GalleryActions;
}) {
  const { file, index, count, actions } = props;
  const kind = shelfOf(file);
  const gone = file.status === "deleted";
  const name = nameOf(file.path);
  const folder = folderOf(file.path);
  const [menu, setMenu] = useState(false);
  const [app, setApp] = useState<string | null>(null);
  const latest = useRef(props);
  latest.current = props;

  // Escape goes back to the gallery and the arrows step through it, unless you are typing.
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      const target = event.target instanceof Element ? event.target : null;
      const typing = target?.closest("textarea, input, video, [contenteditable], [role='slider']");
      if (typing || event.defaultPrevented) return;
      const now = latest.current;
      if (event.key === "Escape") {
        event.preventDefault();
        if (menu) setMenu(false);
        else now.onBack();
      } else if (event.key === "ArrowLeft" && now.index > 0) {
        event.preventDefault();
        now.onStep(-1);
      } else if (event.key === "ArrowRight" && now.index < now.count - 1) {
        event.preventDefault();
        now.onStep(1);
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [menu]);

  useEffect(() => {
    if (!menu) return;
    const onDown = (event: MouseEvent) => {
      if (!(event.target instanceof Element && event.target.closest(".gl-menu, [data-gl-menu]"))) setMenu(false);
    };
    document.addEventListener("mousedown", onDown);
    return () => document.removeEventListener("mousedown", onDown);
  }, [menu]);

  const view: ViewProps = { file, projectId: props.projectId, list: props.list, draft: props.draft, actions, revealed: props.revealed };
  return (
    <div className="gl-view">
      <div className="gl-vbar">
        <button type="button" className="gl-round" aria-label="Back to all" title="All  Esc" onClick={props.onBack}>
          <Icon name="back" small />
        </button>
        <Badge file={file} />
        <span className="gl-vname" title={file.path}>
          {name}
        </span>
        <span className="gl-vdir" title={file.path}>
          &lrm;{folder ? `${folder}/` : ""}&lrm;
        </span>
        <span className="rv-gap-fill" />
        <span className="gl-step">
          <button
            type="button"
            className="mini"
            aria-label="Previous"
            title="Previous  ←"
            disabled={index === 0}
            onClick={() => props.onStep(-1)}
          >
            <Icon name="back" small />
          </button>
          {index + 1} of {count}
          <button
            type="button"
            className="mini"
            aria-label="Next"
            title="Next  →"
            disabled={index === count - 1}
            onClick={() => props.onStep(1)}
          >
            <Icon name="forward" small />
          </button>
        </span>
        <button
          type="button"
          className="mini"
          aria-haspopup="menu"
          aria-expanded={menu}
          aria-label={`More for ${name}`}
          title="More"
          data-gl-menu
          onClick={() => {
            if (!menu && !gone) void actions.appFor(file).then(setApp);
            setMenu(!menu);
          }}
        >
          <Icon name="more" small />
        </button>
        {menu && (
          <div className="rv-pop rv-menu gl-menu" role="menu" aria-label={name}>
            {!gone && (
              <button
                type="button"
                role="menuitem"
                className="rv-item"
                onClick={() => {
                  setMenu(false);
                  actions.open(file);
                }}
              >
                <Icon name="external" />
                {app ? `Open in ${app}` : "Open"}
              </button>
            )}
            {!gone && (
              <button
                type="button"
                role="menuitem"
                className="rv-item"
                onClick={() => {
                  setMenu(false);
                  actions.reveal(file);
                }}
              >
                <Icon name="folder" />
                Show in {FILES}
              </button>
            )}
            <button type="button" role="menuitem" className="rv-item" onClick={() => actions.copy(file.path)}>
              <Icon name={props.copied ? "check" : "copy"} />
              {props.copied ? "Copied" : "Copy path"}
            </button>
            {!gone && <div className="rv-sep" role="separator" />}
            {!gone && (
              <button
                type="button"
                role="menuitem"
                className="rv-item"
                onClick={() => {
                  setMenu(false);
                  actions.ask(file.path);
                }}
              >
                <Icon name="mention" />
                <span>
                  Ask about this file
                  <small>Puts @{name} in your message</small>
                </span>
              </button>
            )}
          </div>
        )}
      </div>
      {kind === "picture" ? (
        <PictureView {...view} />
      ) : kind === "sound" ? (
        <SoundView {...view} />
      ) : kind === "video" ? (
        <VideoView {...view} />
      ) : (
        <WritingView {...view} />
      )}
    </div>
  );
}

/* ---------- Shelves that fold ---------- */

function Caret() {
  return (
    <svg className="caret" viewBox="0 0 12 12" aria-hidden="true">
      <path d="M4 2.2 8.6 6 4 9.8z" />
    </svg>
  );
}

const SHELF_ICONS: Record<ShelfKind, IconName> = { picture: "image", sound: "sound", video: "play", writing: "file" };

function PeekPicture({ file, projectId }: { file: ChangedFile; projectId: string }) {
  const sides = sidesOf(file);
  const now = useSidePicture(projectId, sides[sides.length - 1], signature(file), true);
  return <span className="gl-stack-one">{now.url && <img src={now.url} alt="" draggable={false} />}</span>;
}

/** A folded shelf's first few, fanned like a little stack: pictures as themselves, the rest as their icon. */
function Peek({ files, kind, projectId }: { files: ChangedFile[]; kind: ShelfKind; projectId: string }) {
  return (
    <span className="gl-stack" aria-hidden="true">
      {kind === "picture"
        ? files.slice(0, 4).map((file) => <PeekPicture key={file.path} file={file} projectId={projectId} />)
        : files.slice(0, 3).map((file) => (
            <span key={file.path} className="gl-stack-one">
              <Icon name={SHELF_ICONS[kind]} small />
            </span>
          ))}
    </span>
  );
}

/** Shelves folded, by project, while Ruddy runs. */
const foldedIn = new Map<string, ReadonlySet<ShelfKind>>();
const NONE: ReadonlySet<ShelfKind> = new Set();
const ALT_CLICK = isMac ? "⌥-click" : "Alt-click";

/** The turn's media: shelves of tiles, or one file opened from them. */
export function Gallery(props: Props) {
  const { files, projectId, viewing, onView, comments, draft } = props;
  const counts = useMemo(() => {
    const map: Record<string, number> = {};
    for (const c of comments) map[c.path] = (map[c.path] ?? 0) + 1;
    return map;
  }, [comments]);
  const words = useMemo(() => wordsOf(props.query ?? ""), [props.query]);
  const sortBy = props.sortBy ?? "folder";
  const shelves = useMemo(() => shelvesOf(files, words, sortBy), [files, words, sortBy]);
  const [folds, setFolds] = useState<{ projectId: string; shut: ReadonlySet<ShelfKind> } | null>(null);
  const folded = folds?.projectId === projectId ? folds.shut : (foldedIn.get(projectId) ?? NONE);

  /** Folds a shelf or opens it; with ⌥, every shelf follows it. */
  function fold(kind: ShelfKind, all: boolean) {
    const next = new Set(folded);
    const shut = !folded.has(kind);
    for (const shelf of all ? shelves : shelves.filter((s) => s.kind === kind)) {
      if (shut) next.add(shelf.kind);
      else next.delete(shelf.kind);
    }
    foldedIn.set(projectId, next);
    setFolds({ projectId, shut: next });
  }

  // The viewer steps through what the gallery shows, in its order; a file opened from elsewhere, through all.
  const order = shelves.filter((s) => !folded.has(s.kind)).flatMap((s) => s.files);
  const steps = viewing && order.some((f) => f.path === viewing) ? order : files;
  const index = viewing ? steps.findIndex((f) => f.path === viewing) : -1;
  const open = index >= 0 ? steps[index] : null;
  const tile = (file: ChangedFile) => ({ file, count: counts[file.path] ?? 0, words, onOpen: () => onView(file.path) });
  return (
    <>
      {/* Kept while a file is open, so the scroll and what has loaded are there on the way back. */}
      <div className="gl-scroll" hidden={Boolean(open)}>
        {shelves.map((shelf) => {
          const shut = folded.has(shelf.kind);
          return (
            <section key={shelf.kind} className={shut ? "gl-shelf shut" : "gl-shelf"} aria-label={shelf.name}>
              <h3 className="gl-shead">
                <button
                  type="button"
                  className="gl-fold"
                  aria-expanded={!shut}
                  title={`${shut ? "Unfold" : "Fold"}  ·  ${ALT_CLICK} for every shelf`}
                  onClick={(event) => fold(shelf.kind, event.altKey)}
                >
                  <Caret />
                  {shelf.name}
                  <span className="gl-n">{words.length > 0 ? `${shelf.files.length} of ${shelf.total}` : shelf.total}</span>
                  {shut && <Peek files={shelf.files} kind={shelf.kind} projectId={projectId} />}
                </button>
              </h3>
              {shut ? null : shelf.kind === "sound" ? (
                <div className="gl-slist">
                  {shelf.files.map((file) => (
                    <SoundRow key={file.path} projectId={projectId} {...tile(file)} />
                  ))}
                </div>
              ) : (
                <div className={`gl-grid ${shelf.kind}`}>
                  {shelf.files.map((file) =>
                    shelf.kind === "picture" ? (
                      <PictureTile key={file.path} projectId={projectId} {...tile(file)} />
                    ) : shelf.kind === "video" ? (
                      <VideoTile key={file.path} projectId={projectId} {...tile(file)} />
                    ) : (
                      <WritingTile key={file.path} {...tile(file)} />
                    ),
                  )}
                </div>
              )}
            </section>
          );
        })}
        {words.length > 0 && shelves.length === 0 && <p className="gl-none">Nothing matches “{props.query?.trim()}”</p>}
      </div>
      {open && (
        <Viewer
          key={open.path}
          file={open}
          index={index}
          count={steps.length}
          onStep={(by) => onView(steps[Math.min(steps.length - 1, Math.max(0, index + by))].path)}
          onBack={() => onView(null)}
          projectId={projectId}
          list={comments.filter((c) => c.path === open.path)}
          draft={draft && draft.path === open.path ? draft : null}
          copied={props.copied === open.path}
          revealed={props.revealed[signature(open)]}
          actions={props.actions}
        />
      )}
    </>
  );
}
