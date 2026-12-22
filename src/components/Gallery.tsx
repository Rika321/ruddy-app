// Review for creators: a turn's pictures, sound, video and writing as a gallery, and one file at a time.
import { Fragment, createContext, useContext, useEffect, useLayoutEffect, useMemo, useReducer, useRef, useState } from "react";
import type { CSSProperties, ReactNode, MouseEvent as ReactMouseEvent, PointerEvent as ReactPointerEvent } from "react";
import { useEdges } from "../lib/scrollEdges";
import { api } from "../lib/api";
import { buildRows, lineKey, signature } from "../lib/diff";
import type { ChangedFile, GapRow, LineRow } from "../lib/diff";
import { SHELF_PAGE, areaBetween, cardAt, markParts, momentOf, peaks, resample, shelfOf, shelvesOf, whenWords, wordsOf } from "../lib/gallery";
import type { MediaSort, ShelfKind, Spot, WordPick } from "../lib/gallery";
import { countBefore, nthIndex, rowOfQuote, splitBlocks, squeeze } from "../lib/docBlocks";
import { FILES, isMac, keys } from "../lib/platform";
import {
  ZOOM_MAX,
  boxZoom,
  camCentre,
  camPart,
  camToImage,
  centreCam,
  clampCam,
  closerThanFit,
  detailLayout,
  easeCam,
  easeShare,
  finderOf,
  fitScale,
  flyAnchor,
  nudgeZoom,
  parsePercent,
  resizeFinder,
  scaleAt,
  sliderAt,
  wheelFactor,
  wheelKind,
  zoomAround,
} from "../lib/zoom";
import type { Cam, Pt, WheelKind } from "../lib/zoom";
import { Icon } from "./Icon";
import type { IconName } from "./Icon";
import { MinusGlyph, ZoomMap, typing } from "./ZoomPicture";
import { Markdown } from "./Markdown";
import { BADGES, Counts, STATUS_WORDS, folderOf, loadPicture, message, nameOf, playAlone, plural, useSeen } from "./reviewBits";
import "../gallery.css";
import { prefs } from "../lib/prefs";

export interface GalleryComment {
  id: number;
  path: string;
  key: string;
  line: number;
  removed: boolean;
  quote: string;
  text: string;
  spot?: Spot;
  pick?: WordPick;
}

/** A comment being written, or `editing` one already added. */
export type GalleryDraft = Omit<GalleryComment, "id"> & { editing?: number };

export interface GalleryActions {
  open(file: ChangedFile): void;
  appFor(file: ChangedFile): Promise<string | null>;
  reveal(file: ChangedFile): void;
  copy(path: string): void;
  ask(path: string): void;
  openGap(file: ChangedFile, gap: GapRow): void | Promise<void>;
  startComment(file: ChangedFile, row: LineRow): void;
  /** Starts a comment on words picked in a piece of writing; `row` is the line they start on. */
  startQuote(file: ChangedFile, row: LineRow, quote: string, pick: WordPick): void;
  editComment(id: number): void;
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
  /** A folder without git: its own media by time, with no status marks, each saying when it changed. */
  noGit?: boolean;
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

/** In a folder without git, the moment the gallery was drawn, to say when each file changed; else null. */
const FolderNow = createContext<number | null>(null);

/** When a file changed, in a folder without git; empty elsewhere. */
function useWhen(file: ChangedFile): string {
  const now = useContext(FolderNow);
  return now == null ? "" : whenWords(file.modified, now);
}

/** What a tile's info line says, then when the file changed. */
const withWhen = (info: string, when: string) => (when && info ? `${info} · ${when}` : info || when);

function Badge({ file, className }: { file: ChangedFile; className?: string }) {
  // Everything in a folder without git would be marked new.
  if (useContext(FolderNow) != null) return null;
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
  const when = useWhen(file);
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
        <span className="gl-info">{changedSize ? `${sizeWords(oldSize)} → ${sizeWords(size)}` : withWhen(sizeWords(size), when)}</span>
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
  const when = useWhen(file);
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
        <span className="gl-info">{failed ? "Can't play" : withWhen(info, when)}</span>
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
  const when = useWhen(file);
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
        <span className="gl-info">{withWhen(length ? momentOf(length, length) : "", when)}</span>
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
  const when = useWhen(file);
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
        {when ? <span className="gl-info">{when}</span> : <Counts added={file.added} removed={file.removed} />}
      </span>
    </button>
  );
}

/* ---------- Comments in the viewer ---------- */

function DraftBox({ n, draft, actions }: { n?: number; draft: GalleryDraft; actions: GalleryActions }) {
  const editing = draft.editing != null;
  return (
    <div className="gl-draft">
      {n != null && <b className="gl-pin still">{n}</b>}
      <div className="gl-draft-body">
        {draft.pick && <q className="gl-quote">{draft.quote}</q>}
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
            title={`${editing ? "Save" : "Add comment"}  ${keys("⌘↩")}`}
            onClick={actions.saveDraft}
          >
            {editing ? "Save" : "Add comment"}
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

/** Where a comment is on a picture: a point or an area. */
type PicSpot = Extract<Spot, { kind: "point" | "area" }>;
const onPicture = (spot: Spot | undefined): spot is PicSpot => spot?.kind === "point" || spot?.kind === "area";

/** An area being dragged out, in the picture's pixels, on the version it is drawn on. */
interface LiveArea {
  before: boolean;
  x: number;
  y: number;
  w: number;
  h: number;
}

/**
 * The comments drawn on one version of a picture: numbered pins and areas, the one being written,
 * and an area being dragged out. Saved ones open on a click, unless `still`.
 */
function Marks(props: {
  list: GalleryComment[];
  draft: GalleryDraft | null;
  before: boolean;
  size: Size;
  openId?: number | null;
  live?: LiveArea | null;
  still?: boolean;
}) {
  const { list, draft, before, size } = props;
  const here = (spot: Spot | undefined) => (onPicture(spot) && spot.before === before ? spot : null);
  const pc = (part: number, whole: number) => `${(part / whole) * 100}%`;
  const mark = (spot: PicSpot, n: number, className: string, comment?: GalleryComment) => {
    const left = pc(spot.x, size.w);
    const top = pc(spot.y, size.h);
    const id = comment && !props.still ? comment.id : undefined;
    if (spot.kind === "point") {
      return (
        <b key={comment?.id ?? "draft"} className={`gl-pin${id != null ? " pt" : ""}${className}`} data-cid={id} title={comment?.text} style={{ left, top }}>
          {n}
        </b>
      );
    }
    return (
      <div
        key={comment?.id ?? "draft"}
        className={`gl-area${className}`}
        data-cid={id}
        title={comment?.text}
        style={{ left, top, width: pc(spot.w, size.w), height: pc(spot.h, size.h) }}
      >
        <b className={`gl-pin${id != null ? " pt" : ""}`} data-cid={id}>
          {n}
        </b>
      </div>
    );
  };
  const placing = here(draft?.spot);
  const editing = draft?.editing;
  const live = props.live && props.live.before === before ? props.live : null;
  return (
    <>
      {list.map((comment, i) => {
        const spot = here(comment.spot);
        if (!spot || comment.id === editing) return null;
        return mark(spot, i + 1, comment.id === props.openId ? " on" : "", comment);
      })}
      {placing && mark(placing, editing != null ? list.findIndex((c) => c.id === editing) + 1 : list.length + 1, " on new")}
      {live && (
        <div className="gl-sel" style={{ left: pc(live.x, size.w), top: pc(live.y, size.h), width: pc(live.w, size.w), height: pc(live.h, size.h) }}>
          <span>
            {live.w}×{live.h}
          </span>
        </div>
      )}
    </>
  );
}

/** A card on the stage that hangs from a mark: under it, or above it when there is no room. */
function FloatCard(props: {
  mark: { left: number; above: number; below: number };
  room: Size;
  floor: number;
  className?: string;
  cardRef?: React.RefObject<HTMLDivElement | null>;
  children: ReactNode;
}) {
  const own = useRef<HTMLDivElement>(null);
  const ref = props.cardRef ?? own;
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const at = cardAt(props.mark, { w: el.offsetWidth, h: el.offsetHeight }, props.room, props.floor);
    el.style.left = `${at.x}px`;
    el.style.top = `${at.y}px`;
  });
  return (
    <div
      ref={ref}
      className={`gl-float${props.className ? ` ${props.className}` : ""}`}
      onPointerDown={(e) => e.stopPropagation()}
      onDoubleClick={(e) => e.stopPropagation()}
    >
      {props.children}
    </div>
  );
}

/* ---------- Zooming a picture: the floating dock ---------- */

/** The picture on its own, where a drag draws an area to comment on, or Detail. */
type Tool = "view" | "detail";
/** The main view, or the detail beside the overview. */
type Which = "main" | "det";

interface Rect {
  x: number;
  y: number;
  w: number;
  h: number;
}

interface Lens {
  cur: Cam;
  tgt: Cam;
  /** The view point the zoom eases around, or null for a plain move. */
  anchor: Pt | null;
}

/** Room kept at the bottom of the stage for the dock, so a fitted picture is not under it. */
const DOCK_ROOM = 64;
const FIT_PAD = 16;
const PORT_GAP = 16;
const CAPTION = 30;
const DETAIL_INSET = 12;
const DETAIL_GAP = 12;
const DETAIL_MIN = 1;
const DETAIL_MAX = 10;
/** How fast a held − or + glides: the scale's ratio per second is e to this. */
const HOLD_RATE = 1.6;
/** The legend in the corner, once closed, stays closed. */
const LEGEND_KEY = "ruddy.gallery.legend";

function Glyph({ children }: { children: ReactNode }) {
  return (
    <svg className="i small" viewBox="0 0 24 24" aria-hidden="true" strokeWidth="2.4" strokeLinecap="round" strokeLinejoin="round">
      {children}
    </svg>
  );
}

const DETAIL_GLYPH = (
  <Glyph>
    <rect x="2.5" y="5" width="8.5" height="14" rx="2" />
    <rect x="13" y="5" width="8.5" height="14" rx="2" />
    <rect x="4.5" y="9" width="3.5" height="3.5" rx=".8" />
  </Glyph>
);

/** What a press does on the picture: an icon, a word and its keys. */
const LEGEND: { icon: IconName; word: string; keys: string }[] = [
  { icon: "areaComment", word: "Comment", keys: "Left-drag" },
  { icon: "pinNumber", word: "Pin", keys: "Click" },
  { icon: "grab", word: "Move", keys: "Right-drag" },
  { icon: "zoomIn", word: "Zoom", keys: `${isMac ? "⌘" : "Ctrl"} Scroll` },
];
const LEGEND_TIP = "Hold Z and drag to zoom into a box · Double-click to zoom · S for the detail split · Space-drag, middle-drag or two fingers also move";

function legendHidden(): boolean {
  try {
    return prefs.getItem(LEGEND_KEY) === "off";
  } catch {
    return false;
  }
}

const pctOf = (s: number) => `${Math.round(s * 100)}%`;
const inRect = (p: Pt, r: Rect) => p.x >= r.x && p.x <= r.x + r.w && p.y >= r.y && p.y <= r.y + r.h;
const within = (p: Pt, r: Rect): Pt => ({ x: Math.min(r.x + r.w, Math.max(r.x, p.x)), y: Math.min(r.y + r.h, Math.max(r.y, p.y)) });
const rectStyle = (r: Rect): CSSProperties => ({ left: r.x, top: r.y, width: r.w, height: r.h });
/** Until its size is known, a picture waits in the middle. */
const camStyle = (c: Cam, s: Size | null | undefined): CSSProperties =>
  s ? { left: c.x, top: c.y, width: s.w * c.s, height: s.h * c.s } : { left: "50%", top: "50%", transform: "translate(-50%, -50%)" };
const clampS = (s: number, min: number, max: number) => Math.min(max, Math.max(min, s));
/** The same point on a picture of another size: the same share across and down. */
const across = (p: Pt, from: Size, to: Size): Pt => ({ x: (p.x / from.w) * to.w, y: (p.y / from.h) * to.h });

interface DetailGeo {
  layout: "side" | "stack";
  ov: Rect;
  dt: Rect;
  /** The whole picture in the overview: its scale and its top left corner in the pane. */
  ovS: number;
  ovX: number;
  ovY: number;
  view: Size;
  /** The scale at which all of the picture shows in the detail. */
  fit: number;
  max: number;
}

/** The overview and the detail: side by side or one above the other, whichever shows the picture bigger. */
function detailGeo(room: Size, bottom: number, img: Size): DetailGeo {
  const area = { w: Math.max(160, room.w - DETAIL_INSET * 2), h: Math.max(160, room.h - bottom - DETAIL_INSET) };
  const layout = detailLayout(area, img, DETAIL_GAP);
  const ov =
    layout === "side"
      ? { x: DETAIL_INSET, y: DETAIL_INSET, w: (area.w - DETAIL_GAP) / 2, h: area.h }
      : { x: DETAIL_INSET, y: DETAIL_INSET, w: area.w, h: (area.h - DETAIL_GAP) / 2 };
  const dt = layout === "side" ? { ...ov, x: ov.x + ov.w + DETAIL_GAP } : { ...ov, y: ov.y + ov.h + DETAIL_GAP };
  const ovS = Math.max(0.001, Math.min((ov.w - 20) / img.w, (ov.h - 44) / img.h));
  const view = { w: dt.w, h: dt.h };
  const fit = Math.min(view.w / img.w, view.h / img.h);
  return {
    layout,
    ov,
    dt,
    ovS,
    ovX: (ov.w - img.w * ovS) / 2,
    ovY: 34 + (ov.h - 44 - img.h * ovS) / 2,
    view,
    fit,
    max: Math.max(DETAIL_MAX, Math.min(ZOOM_MAX, fit * 3)),
  };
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
  const [tool, setTool] = useState<Tool>("view");
  /** In Detail on a pair, the version looked at closely: After unless Before is picked. */
  const [detailSide, setDetailSide] = useState(1);
  const [swipeAt, setSwipeAt] = useState(0.5);
  const [fadeAt, setFadeAt] = useState(0.5);
  const [moving, setMoving] = useState(false);
  const [spaceDown, setSpaceDown] = useState(false);
  /** Z held: a drag draws a box to zoom into. */
  const [zDown, setZDown] = useState(false);
  /** The area being dragged out, and the saved comment opened by a click on its mark. */
  const [live, setLive] = useState<LiveArea | null>(null);
  const [openId, setOpenId] = useState<number | null>(null);
  const [held, setHeld] = useState<0 | 1 | -1>(0);
  const [pop, setPop] = useState(false);
  const [custom, setCustom] = useState("");
  const [legendOff, setLegendOff] = useState(legendHidden);
  const [slid, setSlid] = useState(false);
  /** The box being dragged in Box zoom, in stage pixels, and the view it is in. */
  const [marq, setMarq] = useState<{ a: Pt; b: Pt; port: number } | null>(null);
  const stage = useRef<HTMLDivElement>(null);
  const [room, setRoom] = useState<Size>({ w: 0, h: 0 });
  const [, redraw] = useReducer((n: number) => n + 1, 0);
  /** Both views' cameras, as drawn now and where they are heading; eased each frame. */
  const anim = useRef({
    main: { cur: { s: 1, x: 0, y: 0 }, tgt: { s: 1, x: 0, y: 0 }, anchor: null } as Lens,
    det: { cur: { s: 1, x: 0, y: 0 }, tgt: { s: 1, x: 0, y: 0 }, anchor: null } as Lens,
    raf: 0,
    last: 0,
    held: 0 as 0 | 1 | -1,
    /** What the cameras were last laid out for, to keep the same part in view when that changes. */
    mainWas: null as { img: Size; view: Size; fit: number } | null,
    detWas: null as { img: Size; view: Size } | null,
  });
  /** Set by a drag, so the click that ends it does not start a comment. */
  const dragged = useRef(false);
  const spaceRef = useRef(false);
  const zRef = useRef(false);
  const draftRef = useRef(draft);
  draftRef.current = draft;
  const draftCard = useRef<HTMLDivElement>(null);
  /** The spot and area comments on this picture, numbered in this order. */
  const spots = list.filter((c) => onPicture(c.spot));
  const boxCancel = useRef<(() => void) | null>(null);
  const wheelLock = useRef<{ kind: WheelKind; at: number }>({ kind: "zoom", at: 0 });
  const pinch = useRef<{ on: boolean; from: number; which: Which }>({ on: false, from: 1, which: "main" });
  const holdTimer = useRef(0);

  useLayoutEffect(() => {
    const el = stage.current;
    if (!el) return;
    const measure = () => setRoom((was) => (was.w === el.clientWidth && was.h === el.clientHeight ? was : { w: el.clientWidth, h: el.clientHeight }));
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    return () => observer.disconnect();
  }, []);

  useEffect(() => () => cancelAnimationFrame(anim.current.raf), []);

  const openGone = openId != null && !spots.some((c) => c.id === openId);
  useEffect(() => {
    if (openGone) setOpenId(null);
  }, [openGone]);

  /* The layout: one view, or two side by side; the detail's panes. */
  const bottom = DOCK_ROOM;
  const mainIdx = pair ? 1 : 0;
  const mainImg = sizes[mainIdx] ?? sizes[0];
  const split = mode === "split";
  const viewH = Math.max(60, room.h - bottom);
  let views: Rect[];
  if (split) {
    const w = Math.max(60, (room.w - FIT_PAD * 2 - PORT_GAP) / 2);
    const h = Math.max(60, viewH - FIT_PAD - CAPTION);
    views = [
      { x: FIT_PAD, y: FIT_PAD, w, h },
      { x: FIT_PAD + w + PORT_GAP, y: FIT_PAD, w, h },
    ];
  } else {
    views = [{ x: 0, y: 0, w: Math.max(60, room.w), h: viewH }];
  }
  const view: Size = { w: views[0].w, h: views[0].h };
  const known = sizes.filter((s): s is Size => s != null);
  let fit = 1;
  if (mainImg && room.w && room.h) fit = split ? Math.min(...known.map((s) => fitScale(view, s, 4))) : fitScale(view, mainImg, FIT_PAD);
  const maxS = Math.max(ZOOM_MAX, fit);
  const dIdx = pair ? detailSide : 0;
  const dImg = sizes[dIdx] ?? mainImg;
  const det = tool === "detail" && dImg && room.w ? detailGeo(room, bottom, dImg) : null;
  const geo = { views, view, fit, maxS, mainImg, dImg, dIdx, det, tool, room, bottom, split, pop, openId };
  const geoRef = useRef(geo);
  geoRef.current = geo;

  function boundsOf(which: Which): { img: Size; view: Size; min: number; max: number } | null {
    const g = geoRef.current;
    if (which === "main") return g.mainImg ? { img: g.mainImg, view: g.view, min: g.fit, max: g.maxS } : null;
    return g.det && g.dImg ? { img: g.dImg, view: g.det.view, min: DETAIL_MIN, max: g.det.max } : null;
  }

  const activeLens = (): Which => (geoRef.current.tool === "detail" ? "det" : "main");

  function tick(t: number) {
    const a = anim.current;
    const dt = Math.max(0, Math.min(64, t - a.last)) / 1000;
    a.last = t;
    if (a.held) {
      const which = activeLens();
      const b = boundsOf(which);
      if (b) {
        const L = a[which];
        const mid = { x: b.view.w / 2, y: b.view.h / 2 };
        L.tgt = zoomAround(L.tgt, clampS(L.tgt.s * Math.exp(a.held * HOLD_RATE * dt), b.min, b.max), mid, b.img, b.view);
        L.anchor = mid;
      }
    }
    const k = easeShare(dt);
    const m = easeCam(a.main.cur, a.main.tgt, k, a.main.anchor);
    const d = easeCam(a.det.cur, a.det.tgt, k, a.det.anchor);
    a.main.cur = m.cam;
    a.det.cur = d.cam;
    redraw();
    a.raf = !m.done || !d.done || a.held ? requestAnimationFrame(tick) : 0;
  }

  function kick() {
    const a = anim.current;
    if (a.raf) return;
    a.last = performance.now();
    a.raf = requestAnimationFrame(tick);
  }

  /** Eases to scale `s`, keeping the point under `p` (view pixels) where it is; without one, the middle. */
  function zoomAt(which: Which, s: number, p?: Pt) {
    const b = boundsOf(which);
    if (!b) return;
    const L = anim.current[which];
    const at = p ?? { x: b.view.w / 2, y: b.view.h / 2 };
    L.tgt = zoomAround(L.tgt, clampS(s, b.min, b.max), at, b.img, b.view);
    L.anchor = at;
    kick();
  }

  /** Flies straight to the view with the picture's point (`ix`, `iy`) in the middle at scale `s`. */
  function flyTo(which: Which, ix: number, iy: number, s: number) {
    const b = boundsOf(which);
    if (!b) return;
    const L = anim.current[which];
    L.tgt = centreCam(ix, iy, clampS(s, b.min, b.max), b.img, b.view);
    L.anchor = flyAnchor(L.cur, L.tgt);
    kick();
  }

  function panBy(which: Which, dx: number, dy: number) {
    const b = boundsOf(which);
    if (!b) return;
    const L = anim.current[which];
    L.tgt = clampCam({ ...L.tgt, x: L.tgt.x + dx, y: L.tgt.y + dy }, b.img, b.view);
    L.cur = clampCam({ ...L.cur, x: L.cur.x + dx, y: L.cur.y + dy }, b.img, b.view);
    L.anchor = null;
    kick();
  }

  function jump(which: Which, cam: Cam) {
    const L = anim.current[which];
    L.cur = cam;
    L.tgt = cam;
    L.anchor = null;
    redraw();
  }

  function fitMain() {
    const img = geoRef.current.mainImg;
    if (img) flyTo("main", img.w / 2, img.h / 2, geoRef.current.fit);
  }

  /** Fit, or a scale: the dock's menu and the keys 0, 1 and 2. */
  function preset(to: "fit" | number) {
    const which = activeLens();
    if (to === "fit") {
      if (which === "main") fitMain();
      else zoomAt("det", DETAIL_MIN);
    } else zoomAt(which, to);
  }

  function nudge(dir: 1 | -1, by = 0.15) {
    const which = activeLens();
    const b = boundsOf(which);
    if (b) zoomAt(which, nudgeZoom(anim.current[which].tgt.s, dir, b.min, b.max, by));
  }

  // Laid out anew (the stage resized, a way of comparing picked, a size known): the same part
  // stays in view, and a picture that fitted still fits.
  const mainKey = mainImg ? `${mainImg.w}x${mainImg.h}:${view.w}x${view.h}:${fit}` : "";
  useLayoutEffect(() => {
    const a = anim.current;
    if (!mainImg || !room.w) return;
    const was = a.mainWas;
    const atFit = !was || a.main.tgt.s <= was.fit * 1.002;
    let cam: Cam;
    if (atFit) cam = centreCam(mainImg.w / 2, mainImg.h / 2, fit, mainImg, view);
    else {
      const c = across(camCentre(a.main.tgt, was.view), was.img, mainImg);
      cam = centreCam(c.x, c.y, clampS(a.main.tgt.s, fit, maxS), mainImg, view);
    }
    a.main = { cur: cam, tgt: cam, anchor: null };
    a.mainWas = { img: mainImg, view, fit };
    redraw();
    // The key holds everything the layout depends on.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [mainKey]);

  const detKey = det && dImg ? `${dImg.w}x${dImg.h}:${dIdx}:${det.view.w}x${det.view.h}` : "";
  useLayoutEffect(() => {
    const a = anim.current;
    if (!det || !dImg) return;
    const was = a.detWas;
    if (was) {
      const c = across(camCentre(a.det.tgt, was.view), was.img, dImg);
      const cam = centreCam(c.x, c.y, clampS(a.det.tgt.s, DETAIL_MIN, det.max), dImg, det.view);
      a.det = { cur: cam, tgt: cam, anchor: null };
    }
    a.detWas = { img: dImg, view: det.view };
    redraw();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [detKey]);

  function pickTool(next: Tool) {
    const g = geoRef.current;
    const was = g.tool;
    if (next === was) return;
    setPop(false);
    const a = anim.current;
    if (next === "detail" && g.dImg && g.mainImg) {
      // The detail starts where the main view was looking, at the same closeness, or close up on the middle.
      const dg = detailGeo(g.room, g.bottom, g.dImg);
      const zoomed = a.main.tgt.s > g.fit * 1.03;
      const c = zoomed ? across(camCentre(a.main.tgt, g.view), g.mainImg, g.dImg) : { x: g.dImg.w / 2, y: g.dImg.h / 2 };
      const s = clampS(zoomed ? a.main.tgt.s : Math.max(1, dg.fit * 2), DETAIL_MIN, dg.max);
      const cam = centreCam(c.x, c.y, s, g.dImg, dg.view);
      a.det = { cur: cam, tgt: cam, anchor: null };
      a.detWas = { img: g.dImg, view: dg.view };
    }
    if (was === "detail" && g.det && g.dImg && g.mainImg) {
      // Leaving the detail, the main view flies to the part it was showing.
      const d = a.det.tgt;
      const c = across(camCentre(d, g.det.view), g.dImg, g.mainImg);
      const span = across({ x: g.det.view.w / d.s, y: g.det.view.h / d.s }, g.dImg, g.mainImg);
      flyTo("main", c.x, c.y, Math.min(g.view.w / span.x, g.view.h / span.y));
    }
    setTool(next);
  }

  function pickMode(next: Mode) {
    lastMode = next;
    setPicked(next);
  }

  function hideLegend() {
    setLegendOff(true);
    try {
      prefs.setItem(LEGEND_KEY, "off");
    } catch {
      // Private windows may refuse; the legend stays hidden until the viewer opens again.
    }
  }

  /** A point in the stage's own pixels, inside its border. */
  function local(e: { clientX: number; clientY: number }): Pt {
    const el = stage.current;
    if (!el) return { x: 0, y: 0 };
    const r = el.getBoundingClientRect();
    return { x: e.clientX - r.left - el.clientLeft, y: e.clientY - r.top - el.clientTop };
  }

  const portAt = (p: Pt) => {
    const v = geoRef.current.views;
    return v.length === 2 && p.x >= v[1].x - PORT_GAP / 2 ? 1 : 0;
  };

  /** Which view a stage point is over, and the point in that view's pixels. */
  function lensAt(p: Pt): { which: Which; at: Pt } | null {
    const g = geoRef.current;
    if (g.tool !== "detail") {
      const o = g.views[portAt(p)];
      return { which: "main", at: { x: p.x - o.x, y: p.y - o.y } };
    }
    if (!g.det) return null;
    if (inRect(p, g.det.dt)) return { which: "det", at: { x: p.x - g.det.dt.x, y: p.y - g.det.dt.y } };
    // Over the overview, a zoom goes around the middle of the detail.
    if (inRect(p, g.det.ov)) return { which: "det", at: { x: g.det.view.w / 2, y: g.det.view.h / 2 } };
    return null;
  }

  /** Follows a drag from a press until it ends; the end gets whether it moved. */
  function follow(e: ReactPointerEvent, onMove: (p: Pt, from: Pt) => void, onEnd?: (p: Pt, ev: PointerEvent, cancelled: boolean) => void) {
    const from = local(e);
    dragged.current = false;
    const move = (ev: PointerEvent) => {
      const p = local(ev);
      if (!dragged.current && Math.hypot(p.x - from.x, p.y - from.y) < 4) return;
      dragged.current = true;
      onMove(p, from);
    };
    const stop = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
      window.removeEventListener("pointercancel", cancel);
      boxCancel.current = null;
      setMoving(false);
      // The click that ends a drag comes before this.
      setTimeout(() => {
        dragged.current = false;
      }, 0);
    };
    const up = (ev: PointerEvent) => {
      stop();
      onEnd?.(local(ev), ev, false);
    };
    const cancel = (ev: PointerEvent) => {
      stop();
      onEnd?.(local(ev), ev, true);
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
    window.addEventListener("pointercancel", cancel);
    return stop;
  }

  /**
   * The version of the picture under a stage point, how it is drawn there, and the point on it in
   * its own pixels. Side by side, the view it is in; swiping, the side of the handle it is on.
   */
  function pictureAt(p: Pt): { before: boolean; size: Size; cam: Cam; o: Rect; at: Pt } | null {
    const g = geoRef.current;
    const port = g.split ? portAt(p) : 0;
    const o = g.views[port];
    const cam = g.split ? camFor(port) : anim.current.main.cur;
    const index = g.split ? port : !pair ? 0 : mode === "swipe" && camToImage(cam, { x: p.x - o.x, y: p.y - o.y }).x < swipeAt * (g.mainImg?.w ?? 0) ? 0 : 1;
    const size = g.split || !pair ? sizes[index] : g.mainImg;
    if (!size) return null;
    return { before: sides[index].before, size, cam, o, at: camToImage(cam, { x: p.x - o.x, y: p.y - o.y }) };
  }

  /** A comment half written asks to be finished before another is started: the card shakes. */
  function nudgeDraft() {
    const el = draftCard.current;
    if (!el) return;
    el.classList.remove("nudge");
    void el.offsetWidth;
    el.classList.add("nudge");
    el.querySelector("textarea")?.focus({ preventScroll: true });
  }

  function onStageDown(e: ReactPointerEvent<HTMLDivElement>) {
    const target = e.target as Element;
    if (target.closest(".gl-handle, .zoom-map, .gl-dock, .gl-legend, .gl-ptag, .gl-float")) return;
    // The right and middle buttons move the picture, and so does the left one with Space held.
    const pan = e.button === 1 || e.button === 2 || (e.button === 0 && spaceRef.current);
    if (e.button !== 0 && !pan) return;
    setPop(false);
    const g = geoRef.current;
    if (g.tool === "detail") return detailDown(e);
    const p0 = local(e);
    const m = anim.current.main;
    if (pan) {
      const start = { ...m.cur };
      follow(e, (p) => {
        const b = boundsOf("main");
        if (!b) return;
        setMoving(true);
        jump("main", clampCam({ s: start.s, x: start.x + p.x - p0.x, y: start.y + p.y - p0.y }, b.img, b.view));
      });
      return;
    }
    if (zRef.current) {
      // Z held: a box to zoom into; a click goes twice as close, or back out with Alt.
      const port = portAt(p0);
      const o = g.views[port];
      const stop = follow(
        e,
        (p) => setMarq({ a: within(p0, o), b: within(p, o), port }),
        (p, ev, cancelled) => {
          setMarq(null);
          if (cancelled) return;
          const b = boundsOf("main");
          if (!b) return;
          const a = { x: within(p0, o).x - o.x, y: within(p0, o).y - o.y };
          const z = { x: within(p, o).x - o.x, y: within(p, o).y - o.y };
          const box = dragged.current ? boxZoom(m.cur, a, z, b.view, b.min, b.max) : null;
          if (box) flyTo("main", box.cx, box.cy, box.s);
          else if (!dragged.current) zoomAt("main", m.tgt.s * (ev.altKey ? 0.5 : 2), a);
        },
      );
      boxCancel.current = () => {
        stop();
        setMarq(null);
      };
      return;
    }
    // A drag draws an area to comment on; a click drops a pin, or opens the comment it is on.
    const cid = target.closest("[data-cid]")?.getAttribute("data-cid");
    const hit = pictureAt(p0);
    const busy = Boolean(draftRef.current?.text.trim());
    if (cid == null) setOpenId(null);
    const areaTo = (p: Pt) => {
      if (!hit) return null;
      const to = camToImage(hit.cam, { x: p.x - hit.o.x, y: p.y - hit.o.y });
      return { ...areaBetween(hit.at, to, hit.size), before: hit.before };
    };
    const stop = follow(
      e,
      (p) => {
        if (!busy) setLive(areaTo(p));
      },
      (p, _ev, cancelled) => {
        setLive(null);
        if (cancelled || !hit) return;
        if (dragged.current) {
          const area = areaTo(p);
          // Too thin to see is no area.
          if (!area || area.w * hit.cam.s < 4 || area.h * hit.cam.s < 4) return;
          if (busy) return nudgeDraft();
          actions.startSpot(file, { kind: "area", x: area.x, y: area.y, w: area.w, h: area.h, width: hit.size.w, height: hit.size.h, before: hit.before });
          return;
        }
        if (cid != null) {
          const d = draftRef.current;
          if (d && !d.text.trim()) actions.cancelDraft();
          setOpenId(Number(cid));
          return;
        }
        const { x, y } = hit.at;
        if (x < 0 || y < 0 || x > hit.size.w || y > hit.size.h) return;
        if (busy) return nudgeDraft();
        actions.startSpot(file, { kind: "point", x: Math.round(x), y: Math.round(y), width: hit.size.w, height: hit.size.h, before: hit.before });
      },
    );
    boxCancel.current = () => {
      stop();
      setLive(null);
    };
  }

  function detailDown(e: ReactPointerEvent<HTMLDivElement>) {
    const g = geoRef.current;
    const dg = g.det;
    const img = g.dImg;
    if (!dg || !img) return;
    const p0 = local(e);
    const d = anim.current.det;
    if (inRect(p0, dg.dt)) {
      const start = { ...d.cur };
      follow(e, (p) => {
        setMoving(true);
        jump("det", clampCam({ s: start.s, x: start.x + p.x - p0.x, y: start.y + p.y - p0.y }, img, dg.view));
      });
      return;
    }
    if (!inRect(p0, dg.ov)) return;
    const toImg = (q: Pt): Pt => ({ x: (q.x - dg.ov.x - dg.ovX) / dg.ovS, y: (q.y - dg.ov.y - dg.ovY) / dg.ovS });
    const handle = (e.target as HTMLElement).dataset?.h;
    if (handle) {
      // A corner: the opposite one stays put.
      const f = finderOf(d.cur, img, dg.view);
      const fixed = { x: handle.includes("w") ? f.x + f.w : f.x, y: handle.includes("n") ? f.y + f.h : f.y };
      follow(e, (p) => {
        const z = resizeFinder(fixed, toImg(p), img, dg.view, DETAIL_MIN, dg.max);
        jump("det", centreCam(z.cx, z.cy, z.s, img, dg.view));
      });
    } else if ((e.target as Element).closest(".gl-finder")) {
      const c = camCentre(d.cur, dg.view);
      const q0 = toImg(p0);
      const off = { x: q0.x - c.x, y: q0.y - c.y };
      follow(e, (p) => {
        const q = toImg(p);
        jump("det", centreCam(q.x - off.x, q.y - off.y, d.cur.s, img, dg.view));
      });
    } else {
      // Elsewhere on the overview: the finder glides there, and follows a drag from there.
      const q0 = toImg(p0);
      flyTo("det", q0.x, q0.y, d.tgt.s);
      follow(e, (p) => {
        const q = toImg(p);
        const L = anim.current.det;
        L.tgt = centreCam(q.x, q.y, L.tgt.s, img, dg.view);
        L.anchor = null;
        kick();
      });
    }
  }

  function onStageDouble(e: React.MouseEvent<HTMLDivElement>) {
    const g = geoRef.current;
    if (g.tool !== "view" || spaceRef.current || zRef.current) return;
    if ((e.target as Element).closest(".zoom-map, .gl-dock, .gl-legend, .gl-handle, .gl-float")) return;
    const hit = lensAt(local(e));
    if (!hit) return;
    // The click before it dropped a pin: a pin with nothing written goes.
    const d = draftRef.current;
    if (d && d.editing == null && d.spot?.kind === "point" && !d.text.trim()) actions.cancelDraft();
    if (anim.current.main.tgt.s > g.fit * 1.01) fitMain();
    else zoomAt("main", Math.max(closerThanFit(g.fit), g.fit * 2), hit.at);
  }

  /* Wheel, pinch and keys, read through a ref so the listeners are added once. */
  const handlers = { zoomAt, panBy, nudge, preset, pickTool, lensAt, local, boundsOf, jump, actions };
  const fns = useRef(handlers);
  fns.current = handlers;

  useEffect(() => {
    const el = stage.current?.parentElement;
    if (!el) return;
    const onWheel = (event: WheelEvent) => {
      const target = event.target instanceof Element ? event.target : null;
      // The dock's menu lets a wheel be; over the dock and the tips it does nothing, and the app
      // never zooms as a whole here.
      if (!event.ctrlKey && !event.metaKey && target?.closest(".gl-zpop, .gl-float")) return;
      event.preventDefault();
      if (target?.closest(".gl-dock, .gl-legend, .gl-float")) return;
      const f = fns.current;
      if (pinch.current.on) return;
      const hit = f.lensAt(f.local(event));
      if (!hit) return;
      const L = anim.current[hit.which];
      const b = f.boundsOf(hit.which);
      if (!b) return;
      // A trackpad sends a stream of events: the first decides what all of it does.
      const now = performance.now();
      let kind: WheelKind;
      if (now - wheelLock.current.at < 180) kind = wheelLock.current.kind;
      else {
        kind = wheelKind({
          deltaX: event.deltaX,
          deltaY: event.deltaY,
          deltaMode: event.deltaMode,
          ctrlKey: event.ctrlKey,
          metaKey: event.metaKey,
          wheelDeltaY: (event as WheelEvent & { wheelDeltaY?: number }).wheelDeltaY,
        });
        if (kind === "pan" && L.tgt.s <= b.min * 1.01) kind = "zoom";
      }
      wheelLock.current = { kind, at: now };
      if (kind === "pan") {
        const unit = event.deltaMode === 1 ? 16 : event.deltaMode === 2 ? 400 : 1;
        f.panBy(hit.which, -event.deltaX * unit, -event.deltaY * unit);
      } else {
        // A pinch comes as ⌃ with small steps and zooms fast; ⌘ or Ctrl with a wheel's notches, at a wheel's pace.
        const pinched = kind === "pinch" && event.ctrlKey && !event.metaKey && event.deltaMode === 0 && Math.abs(event.deltaY) < 50;
        f.zoomAt(hit.which, L.tgt.s * wheelFactor(event.deltaY, event.deltaMode, pinched), hit.at);
      }
    };
    // WebKit reports a trackpad pinch as gesture events, with a scale from where it started.
    type Gesture = Event & { scale: number; clientX: number; clientY: number };
    const onStart = (event: Event) => {
      event.preventDefault();
      const g = event as Gesture;
      const hit = fns.current.lensAt(fns.current.local(g));
      pinch.current = { on: true, which: hit?.which ?? "main", from: anim.current[hit?.which ?? "main"].tgt.s };
    };
    const onChange = (event: Event) => {
      event.preventDefault();
      const g = event as Gesture;
      const f = fns.current;
      const hit = f.lensAt(f.local(g));
      const which = pinch.current.which;
      const b = f.boundsOf(which);
      if (!b || !hit || hit.which !== which) return;
      f.jump(which, zoomAround(anim.current[which].cur, clampS(pinch.current.from * g.scale, b.min, b.max), hit.at, b.img, b.view));
    };
    const onEnd = (event: Event) => {
      event.preventDefault();
      pinch.current.on = false;
    };
    el.addEventListener("wheel", onWheel, { passive: false });
    el.addEventListener("gesturestart", onStart);
    el.addEventListener("gesturechange", onChange);
    el.addEventListener("gestureend", onEnd);
    return () => {
      el.removeEventListener("wheel", onWheel);
      el.removeEventListener("gesturestart", onStart);
      el.removeEventListener("gesturechange", onChange);
      el.removeEventListener("gestureend", onEnd);
    };
  }, []);

  // Added once, on mount and so before the viewer's own: Escape here closes the menu, a box being
  // dragged or the detail before it can go back to the gallery.
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.defaultPrevented || typing(event)) return;
      const f = fns.current;
      const g = geoRef.current;
      const key = event.key;
      if (key === "Escape") {
        const d = draftRef.current;
        if (g.pop) setPop(false);
        else if (boxCancel.current) boxCancel.current();
        else if (g.openId != null) setOpenId(null);
        else if (d && onPicture(d.spot) && !d.text.trim()) f.actions.cancelDraft();
        else if (g.tool === "detail") f.pickTool("view");
        else return;
        event.preventDefault();
        return;
      }
      if (event.altKey) return;
      if (key === "+" || key === "=") f.nudge(1, 0.25);
      else if (key === "-" || key === "_") f.nudge(-1, 0.25);
      else if (key === "0") f.preset("fit");
      else if (event.metaKey || event.ctrlKey) return;
      else if (key === " ") {
        spaceRef.current = true;
        if (!event.repeat) setSpaceDown(true);
      } else if (key === "1") f.preset(1);
      else if (key === "2") f.preset(2);
      else if (key.toLowerCase() === "z") {
        zRef.current = true;
        if (!event.repeat) setZDown(true);
      } else if (key.toLowerCase() === "s") {
        if (!event.repeat) f.pickTool(g.tool === "detail" ? "view" : "detail");
      } else return;
      event.preventDefault();
    };
    const onUp = (event: KeyboardEvent) => {
      if (event.key.toLowerCase() === "z" && zRef.current) {
        zRef.current = false;
        setZDown(false);
        return;
      }
      if (event.key !== " " || !spaceRef.current) return;
      event.preventDefault();
      spaceRef.current = false;
      setSpaceDown(false);
    };
    const onBlur = () => {
      spaceRef.current = false;
      setSpaceDown(false);
      zRef.current = false;
      setZDown(false);
      anim.current.held = 0;
      setHeld(0);
    };
    window.addEventListener("keydown", onKey, true);
    window.addEventListener("keyup", onUp, true);
    window.addEventListener("blur", onBlur);
    return () => {
      window.removeEventListener("keydown", onKey, true);
      window.removeEventListener("keyup", onUp, true);
      window.removeEventListener("blur", onBlur);
    };
  }, []);

  useEffect(() => {
    if (!pop) return;
    const onDown = (event: PointerEvent) => {
      if (!(event.target instanceof Element && event.target.closest(".gl-pctwrap"))) setPop(false);
    };
    document.addEventListener("pointerdown", onDown);
    return () => document.removeEventListener("pointerdown", onDown);
  }, [pop]);

  /* The dock's − and +: a tap nudges, a hold glides until let go. */
  function holdStart(dir: 1 | -1, e: ReactPointerEvent<HTMLButtonElement>) {
    if (e.button !== 0) return;
    e.preventDefault();
    e.currentTarget.setPointerCapture(e.pointerId);
    setPop(false);
    nudge(dir);
    window.clearTimeout(holdTimer.current);
    holdTimer.current = window.setTimeout(() => {
      anim.current.held = dir;
      setHeld(dir);
      kick();
    }, 220);
  }

  function holdEnd() {
    window.clearTimeout(holdTimer.current);
    if (!anim.current.held) return;
    anim.current.held = 0;
    setHeld(0);
  }

  function slideTo(e: { clientX: number }, rail: Element) {
    const which = activeLens();
    const b = boundsOf(which);
    if (!b) return;
    const r = rail.getBoundingClientRect();
    zoomAt(which, scaleAt((e.clientX - r.left) / Math.max(1, r.width), b.min, b.max));
  }

  function slideStart(e: ReactPointerEvent<HTMLDivElement>) {
    if (e.button !== 0) return;
    const rail = e.currentTarget.querySelector(".gl-zrail");
    if (!rail) return;
    e.preventDefault();
    e.currentTarget.focus();
    setPop(false);
    setSlid(true);
    slideTo(e, rail);
    const move = (ev: PointerEvent) => slideTo(ev, rail);
    const up = () => {
      setSlid(false);
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
      window.removeEventListener("pointercancel", up);
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
    window.addEventListener("pointercancel", up);
  }

  function choose(to: "fit" | number) {
    preset(to);
    setPop(false);
  }

  function goCustom() {
    const s = parsePercent(custom);
    if (s != null) choose(s);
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

  /* Drawing it */
  const cur = anim.current.main.cur;
  const crisp = cur.s > 1;
  const picClass = (more = "") => `gl-pic${crisp ? " crisp" : ""}${more}`;
  /** Side by side, each version shows the same part, the same share across and down. */
  const camFor = (index: number): Cam => {
    const s = sizes[index];
    const cur = anim.current.main.cur;
    if (index === mainIdx || !s || !mainImg) return cur;
    const c = across(camCentre(cur, view), mainImg, s);
    return centreCam(c.x, c.y, cur.s, s, view);
  };

  const marksOf = (before: boolean) => ({ list: spots, draft, before, openId, live });

  /**
   * Where a comment's mark is on the stage, for a card to hang from: its left edge, and the top and
   * bottom of its pin or area. Null in Detail, or for a version not in view.
   */
  const markOnStage = (spot: Spot | undefined): { left: number; above: number; below: number } | null => {
    if (tool === "detail" || !onPicture(spot)) return null;
    let port = 0;
    if (split) port = sides.findIndex((side) => side.before === spot.before);
    else if (!pair && sides[0].before !== spot.before) return null;
    if (port < 0 || !(split ? sizes[port] : mainImg)) return null;
    const c = split ? camFor(port) : cur;
    const x = views[port].x + c.x + spot.x * c.s;
    const y = views[port].y + c.y + spot.y * c.s;
    if (spot.kind === "point") return { left: x - 2, above: y - 24, below: y + 4 };
    return { left: x, above: y - 14, below: y + spot.h * c.s };
  };
  /** Cards keep clear of the dock and the tips. */
  const floor = room.h - DOCK_ROOM - 6;
  const draftMark = draft && onPicture(draft.spot) ? markOnStage(draft.spot) : null;
  const opened = openId != null && openId !== draft?.editing ? spots.find((c) => c.id === openId) : undefined;
  const openedMark = opened ? markOnStage(opened.spot) : null;
  const numberOf = (id: number | undefined) => (id == null ? spots.length + 1 : spots.findIndex((c) => c.id === id) + 1);

  let body: ReactNode;
  if (tool === "detail") {
    body = null;
  } else if (split) {
    body = sides.map((side, index) => (
      <Fragment key={side.label}>
        <div className="gl-port" style={rectStyle(views[index])}>
          <div className={picClass()} style={camStyle(camFor(index), sizes[index])}>
            {img(index)}
            {sizes[index] && <Marks {...marksOf(side.before)} size={sizes[index] as Size} />}
          </div>
        </div>
        <span className="gl-portcap" style={{ left: views[index].x, top: views[index].y + views[index].h + 6, width: views[index].w }}>
          <span>{side.label}</span>
        </span>
      </Fragment>
    ));
  } else if (mode === "swipe" || mode === "fade") {
    body = (
      <div className={picClass(" gl-over")} style={camStyle(cur, mainImg)}>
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
        {mainImg && <Marks {...marksOf(true)} size={mainImg} />}
        {mainImg && <Marks {...marksOf(false)} size={mainImg} />}
      </div>
    );
  } else {
    body = (
      <div className={picClass()} style={camStyle(cur, sizes[0])}>
        {img(0)}
        {sizes[0] && <Marks {...marksOf(sides[0].before)} size={sizes[0]} />}
      </div>
    );
  }

  let detail: ReactNode = null;
  if (det && dImg) {
    const dc = anim.current.det.cur;
    const f = finderOf(dc, dImg, det.view);
    const fw = f.w * det.ovS;
    const fh = f.h * det.ovS;
    const fy = det.ovY + f.y * det.ovS;
    const side = sides[dIdx];
    detail = (
      <>
        <div className="gl-pane gl-ov" style={rectStyle(det.ov)}>
          <span className="gl-ptag">
            Overview
            {pair && (
              <span className="gl-ptag-pick" role="group" aria-label="Version">
                {sides.map((s, i) => (
                  <button key={s.label} type="button" aria-pressed={i === dIdx} onClick={() => setDetailSide(i)}>
                    {s.label}
                  </button>
                ))}
              </span>
            )}
          </span>
          <div
            className={`gl-pic gl-ovpic${det.ovS > 1 ? " crisp" : ""}`}
            style={{ left: det.ovX, top: det.ovY, width: dImg.w * det.ovS, height: dImg.h * det.ovS }}
          >
            {img(dIdx)}
            <Marks list={spots} draft={draft} before={side.before} size={dImg} still />
          </div>
          <div
            className={`gl-finder${fw < 36 || fh < 36 ? " tiny" : ""}${moving ? " drag" : ""}`}
            style={{ left: det.ovX + f.x * det.ovS, top: fy, width: fw, height: fh }}
          >
            <i className="gl-fh nw" data-h="nw" />
            <i className="gl-fh ne" data-h="ne" />
            <i className="gl-fh sw" data-h="sw" />
            <i className="gl-fh se" data-h="se" />
            <span className={fy + fh + 24 > det.ov.h ? "gl-fl up" : "gl-fl"}>
              {Math.round(f.w)}×{Math.round(f.h)} px
            </span>
          </div>
        </div>
        <div className="gl-pane gl-dt" style={rectStyle(det.dt)}>
          <span className="gl-ptag">
            Detail <b>{pctOf(dc.s)}</b>
          </span>
          <div className={`gl-pic${dc.s > 1 ? " crisp" : ""}`} style={camStyle(dc, dImg)}>
            {img(dIdx)}
            <Marks list={spots} draft={draft} before={side.before} size={dImg} still />
          </div>
        </div>
      </>
    );
  }

  /* The dock's readout */
  const which: Which = det ? "det" : "main";
  const nowS = anim.current[which].cur.s;
  const min = det ? DETAIL_MIN : fit;
  const max = det ? det.max : maxS;
  const atFit = !det && nowS <= fit * 1.004;
  const knob = sliderAt(nowS, min, max);
  const tick100 = sliderAt(1, min, max);
  const mapView = !det && mainImg ? camPart(cur, mainImg, view) : null;
  const mapUrl = pics[mainIdx]?.url ?? pics[0].url;
  let marqTo = "";
  if (marq && mainImg) {
    const o = views[marq.port];
    const z = boxZoom(cur, { x: marq.a.x - o.x, y: marq.a.y - o.y }, { x: marq.b.x - o.x, y: marq.b.y - o.y }, view, fit, maxS);
    if (z) marqTo = `→ ${pctOf(z.s)}`;
  }

  return (
    <>
      <div
        className={`gl-stagewrap gl-cv t-${tool}${moving ? " moving" : ""}${spaceDown ? " spacing" : zDown ? " zooming" : ""}`}
      >
        <div
          className={`gl-stage check${det ? " detail" : ""}`}
          ref={stage}
          onPointerDown={onStageDown}
          onDoubleClick={onStageDouble}
          onMouseDown={(e) => {
            // No scrolling by the middle button: it moves the picture.
            if (e.button === 1) e.preventDefault();
          }}
          onContextMenu={(e) => {
            if (!(e.target as Element).closest(".gl-float")) e.preventDefault();
          }}
        >
          {body}
          {detail}
          {marq && (
            <div
              className="gl-marq"
              style={{
                left: Math.min(marq.a.x, marq.b.x),
                top: Math.min(marq.a.y, marq.b.y),
                width: Math.abs(marq.b.x - marq.a.x),
                height: Math.abs(marq.b.y - marq.a.y),
              }}
            >
              {marqTo && <span>{marqTo}</span>}
            </div>
          )}
          {draft && draftMark && (
            <FloatCard key={`d${draft.editing ?? draft.key}`} mark={draftMark} room={room} floor={floor} cardRef={draftCard}>
              <DraftBox n={numberOf(draft.editing)} draft={draft} actions={actions} />
            </FloatCard>
          )}
          {opened && openedMark && (
            <FloatCard key={`o${opened.id}`} mark={openedMark} room={room} floor={floor}>
              <div className="gl-note gl-card" role="note">
                <b className="gl-pin still">{numberOf(opened.id)}</b>
                <p>{opened.text}</p>
                <button
                  type="button"
                  className="mini"
                  aria-label="Edit this comment"
                  title="Edit"
                  onClick={() => {
                    setOpenId(null);
                    actions.editComment(opened.id);
                  }}
                >
                  <Icon name="pencil" small />
                </button>
                <button
                  type="button"
                  className="mini"
                  aria-label="Delete this comment"
                  title="Delete"
                  onClick={() => {
                    setOpenId(null);
                    actions.removeComment(opened.id);
                  }}
                >
                  <Icon name="remove" small />
                </button>
              </div>
            </FloatCard>
          )}
        </div>
        {mapView && mapUrl && mainImg && (
          <ZoomMap
            url={mapUrl}
            view={mapView}
            aspect={mainImg.w / mainImg.h}
            crisp={crisp || isSmall(mainImg)}
            onGo={(fx, fy) => {
              const L = anim.current.main;
              L.tgt = centreCam(fx * mainImg.w, fy * mainImg.h, L.tgt.s, mainImg, view);
              L.anchor = null;
              kick();
            }}
          />
        )}
        {!legendOff && tool !== "detail" && (
          <div className="gl-legend" title={LEGEND_TIP}>
            {LEGEND.map((row) => (
              <Fragment key={row.word}>
                <Icon name={row.icon} small />
                <span>{row.word}</span>
                <kbd>{row.keys}</kbd>
              </Fragment>
            ))}
            <button type="button" className="gl-legend-x" aria-label="Hide" title="Hide" onClick={hideLegend}>
              <Icon name="close" small />
            </button>
          </div>
        )}
        <div className="gl-dock" role="toolbar" aria-label="Zoom">
          <span className="gl-tools">
            <button
              type="button"
              aria-pressed={tool === "detail"}
              aria-label="Detail"
              title="Detail: the whole picture beside a close-up  S"
              onClick={() => pickTool(tool === "detail" ? "view" : "detail")}
            >
              {DETAIL_GLYPH}
            </button>
          </span>
          <span className="gl-dsep" />
          <button
            type="button"
            className={held === -1 ? "gl-zb held" : "gl-zb"}
            aria-label="Zoom out"
            title="Zoom out  −  Hold to keep going"
            disabled={nowS <= min * 1.001 && held !== -1}
            onPointerDown={(e) => holdStart(-1, e)}
            onPointerUp={holdEnd}
            onPointerCancel={holdEnd}
            onLostPointerCapture={holdEnd}
            onClick={(e) => e.detail === 0 && nudge(-1)}
          >
            <MinusGlyph />
          </button>
          <div
            className={slid ? "gl-zslider on" : "gl-zslider"}
            role="slider"
            tabIndex={0}
            aria-label="Zoom"
            aria-valuemin={Math.round(min * 100)}
            aria-valuemax={Math.round(max * 100)}
            aria-valuenow={Math.round(nowS * 100)}
            aria-valuetext={pctOf(nowS)}
            title="Drag to zoom"
            onPointerDown={slideStart}
            onKeyDown={(e) => {
              const dir = e.key === "ArrowRight" || e.key === "ArrowUp" ? 1 : e.key === "ArrowLeft" || e.key === "ArrowDown" ? -1 : 0;
              if (!dir) return;
              e.preventDefault();
              e.stopPropagation();
              nudge(dir);
            }}
          >
            <span className="gl-zrail">
              <span className="gl-ztrack" />
              <span className="gl-zfill" style={{ width: `${knob * 100}%` }} />
              {tick100 > 0.02 && tick100 < 0.98 && <span className="gl-ztick" style={{ left: `${tick100 * 100}%` }} title="100%" />}
              <span className="gl-zknob" style={{ left: `${knob * 100}%` }} />
            </span>
          </div>
          <button
            type="button"
            className={held === 1 ? "gl-zb held" : "gl-zb"}
            aria-label="Zoom in"
            title="Zoom in  +  Hold to keep going"
            disabled={nowS >= max * 0.999 && held !== 1}
            onPointerDown={(e) => holdStart(1, e)}
            onPointerUp={holdEnd}
            onPointerCancel={holdEnd}
            onLostPointerCapture={holdEnd}
            onClick={(e) => e.detail === 0 && nudge(1)}
          >
            <Icon name="plus" small />
          </button>
          <span className="gl-pctwrap">
            <button
              type="button"
              className="gl-pct"
              aria-haspopup="menu"
              aria-expanded={pop}
              title="Zoom to…"
              onClick={() => {
                setCustom("");
                setPop(!pop);
              }}
            >
              {det ? <small>Detail</small> : atFit ? <small>Fit</small> : null}
              {pctOf(nowS)}
            </button>
            {pop && (
              <div className="gl-zpop" role="menu" aria-label="Zoom to">
                {!det && (
                  <button type="button" role="menuitem" onClick={() => choose("fit")}>
                    Fit <kbd>0</kbd>
                  </button>
                )}
                <button type="button" role="menuitem" onClick={() => choose(1)}>
                  100% <kbd>1</kbd>
                </button>
                <button type="button" role="menuitem" onClick={() => choose(2)}>
                  200% <kbd>2</kbd>
                </button>
                <button type="button" role="menuitem" onClick={() => choose(4)}>
                  400%
                </button>
                <form
                  className="gl-zcustom"
                  onSubmit={(e) => {
                    e.preventDefault();
                    goCustom();
                  }}
                >
                  <input
                    value={custom}
                    inputMode="decimal"
                    placeholder="Custom %"
                    aria-label="Custom zoom, in percent"
                    onChange={(e) => setCustom(e.currentTarget.value)}
                    onKeyDown={(e) => {
                      if (e.key !== "Escape") return;
                      e.preventDefault();
                      e.stopPropagation();
                      setPop(false);
                    }}
                  />
                  <button type="submit" disabled={parsePercent(custom) == null}>
                    Go
                  </button>
                </form>
              </div>
            )}
          </span>
        </div>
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
              onClick={() => pickMode("split")}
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
              onClick={() => pickMode("swipe")}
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
              onClick={() => pickMode("fade")}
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
        <span className="gl-info">{differ ? `${sizeWords(sizes[0])} → ${sizeWords(sizes[1])}` : sizeWords(mainImg)}</span>
      </div>
      <Notes list={spots} draft={draftMark ? null : draft} pair={pair} actions={actions} />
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

// Writing reads as a page of blocks. Words picked on it, or a whole block, take a comment:
// the words stay marked, a dot in the rail beside the block opens the comment, and every
// comment waits in the tray to go to the agent together (as Antigravity's artifact review).

const EMPTY: ReadonlyMap<number, string> = new Map();
const MARKDOWN = /\.(md|mdx|markdown)$/i;

interface Block {
  kind: LineRow["kind"];
  rows: LineRow[];
  /** Its first line's key, which names it. */
  id: string;
  keys: Set<string>;
  text: string;
}

type Piece = { type: "gap"; gap: GapRow } | { type: "block"; block: Block };

/** Words picked on the page, waiting for Comment, and where the Comment button goes. */
interface Picked {
  block: Block;
  quote: string;
  nth: number;
  x: number;
  y: number;
}

/** Names of the two marks on commented words: all of them, and the one open or being written. */
const MARK = "gl-said";
const MARK_ON = "gl-said-on";
const canMark = typeof CSS !== "undefined" && "highlights" in CSS && typeof Highlight !== "undefined";

/** The letters under `el`, spacing left out, with where each one is. */
function lettersOf(el: Element): { text: string; at: [Text, number][] } {
  const walker = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
  let text = "";
  const at: [Text, number][] = [];
  for (let node = walker.nextNode() as Text | null; node; node = walker.nextNode() as Text | null) {
    const data = node.data;
    for (let i = 0; i < data.length; i++) {
      if (/\s/.test(data[i])) continue;
      text += data[i];
      at.push([node, i]);
    }
  }
  return { text, at };
}

/** The nth place `quote` is shown in `el`, as a range, or null when the page no longer has it. */
function rangeOf(el: Element, quote: string, nth: number): Range | null {
  const { text, at } = lettersOf(el);
  const needle = squeeze(quote);
  const from = nthIndex(text, needle, nth);
  if (from < 0) return null;
  const range = document.createRange();
  const [startNode, startAt] = at[from];
  const [endNode, endAt] = at[from + needle.length - 1];
  range.setStart(startNode, startAt);
  range.setEnd(endNode, endAt + 1);
  return range;
}

/** The words picked in one block of `doc`, cut at the block's end, or null. */
function pickedIn(doc: HTMLElement, blocks: Map<string, Block>): Picked | null {
  const selection = window.getSelection();
  if (!selection || selection.isCollapsed || selection.rangeCount === 0) return null;
  const range = selection.getRangeAt(0);
  const start = range.startContainer;
  const textEl = (start instanceof Element ? start : start.parentElement)?.closest(".gl-blk-text");
  const blockEl = textEl?.closest<HTMLElement>("[data-blk]");
  const block = blockEl && blocks.get(blockEl.dataset.blk ?? "");
  if (!textEl || !block || !doc.contains(textEl)) return null;
  const clip = range.cloneRange();
  if (!textEl.contains(range.endContainer)) clip.setEnd(textEl, textEl.childNodes.length);
  const quote = clip.toString().replace(/\s+/g, " ").trim();
  const needle = squeeze(quote);
  if (!needle) return null;
  const before = document.createRange();
  before.setStart(textEl, 0);
  before.setEnd(clip.startContainer, clip.startOffset);
  const nth = countBefore(lettersOf(textEl).text, needle, squeeze(before.toString()).length);
  const box = clip.getBoundingClientRect();
  const frame = doc.getBoundingClientRect();
  const x = Math.min(Math.max(box.left + box.width / 2 - frame.left, 56), frame.width - 56);
  return { block, quote, nth, x, y: box.top - frame.top };
}

/** The text place under a point, for a click on marked words. */
function caretAt(x: number, y: number): { node: Node; offset: number } | null {
  const doc = document as Document & { caretRangeFromPoint?(x: number, y: number): Range | null };
  if (typeof doc.caretPositionFromPoint === "function") {
    const at = doc.caretPositionFromPoint(x, y);
    return at && { node: at.offsetNode, offset: at.offset };
  }
  const range = doc.caretRangeFromPoint?.(x, y);
  return range ? { node: range.startContainer, offset: range.startOffset } : null;
}

/** `folder`: a folder without git, where every line read is the file's own, as new as its first ones. */
function blocksOf(rows: ReturnType<typeof buildRows>, folder: boolean): Piece[] {
  const runs: ({ type: "gap"; gap: GapRow } | { type: "run"; kind: LineRow["kind"]; rows: LineRow[] })[] = [];
  for (const row of rows) {
    if (row.type === "gap") runs.push({ type: "gap", gap: row });
    else if (row.type === "line") {
      const kind = folder ? "add" : row.kind;
      const last = runs[runs.length - 1];
      if (last?.type === "run" && last.kind === kind) last.rows.push(row);
      else runs.push({ type: "run", kind, rows: [row] });
    }
  }
  return runs.flatMap((run): Piece[] =>
    run.type === "gap"
      ? [run]
      : splitBlocks(run.rows).map((part) => ({
          type: "block",
          block: {
            kind: run.kind,
            rows: part,
            id: lineKey(part[0]),
            keys: new Set(part.map(lineKey)),
            text: part.map((r) => r.text).join("\n"),
          },
        })),
  );
}

/** Which block a comment on this file belongs to. */
const inBlock = (c: GalleryDraft, block: Block) => !c.spot && (c.pick ? c.pick.block === block.id : block.keys.has(c.key));

function WritingView({ file, list, draft, actions, revealed }: ViewProps) {
  /** In a folder without git only the first lines come with the file; the rest is read here, a part at a time. */
  const folder = useContext(FolderNow) != null;
  const rows = useMemo(() => buildRows(file, revealed ?? EMPTY), [file, revealed]);
  const pieces = useMemo(() => blocksOf(rows, folder), [rows, folder]);
  const blocks = useMemo(() => {
    const map = new Map<string, Block>();
    for (const piece of pieces) if (piece.type === "block") map.set(piece.block.id, piece.block);
    return map;
  }, [pieces]);
  const missing = folder ? rows.find((row): row is GapRow => row.type === "gap" && row.known) : undefined;
  const asked = useRef(new Set<string>());
  const missingKey = missing ? `${signature(file)}:${missing.from}` : null;
  useEffect(() => {
    // Each part asked once: one that could not be read is not asked again and again.
    if (!missing || !missingKey || asked.current.has(missingKey)) return;
    asked.current.add(missingKey);
    void actions.openGap(file, missing);
    // eslint-disable-next-line react-hooks/exhaustive-deps -- asked again only for another part.
  }, [missingKey]);
  const markdown = MARKDOWN.test(file.path);
  const whole = file.status === "added" ? " new" : file.status === "deleted" ? " gone" : "";
  const doc = useRef<HTMLDivElement>(null);
  const [picked, setPicked] = useState<Picked | null>(null);
  const [openId, setOpenId] = useState<number | null>(null);
  /** Where each comment's words are on the page, for a click on them. */
  const marks = useRef(new Map<number, Range>());
  const writing = draft && !draft.spot ? draft : null;

  const readPick = () => {
    if (doc.current) setPicked(pickedIn(doc.current, blocks));
  };

  const comment = (on: Picked) => {
    const lines = on.block.rows.filter((r) => r.text.trim());
    const row = rowOfQuote(lines.length > 0 ? lines : on.block.rows, on.quote);
    actions.startQuote(file, row, on.quote, { block: on.block.id, nth: on.nth });
    window.getSelection()?.removeAllRanges();
    setPicked(null);
    setOpenId(null);
  };

  // Picked words lose their button when the pick goes.
  useEffect(() => {
    const onChange = () => {
      if (window.getSelection()?.isCollapsed) setPicked(null);
    };
    document.addEventListener("selectionchange", onChange);
    return () => document.removeEventListener("selectionchange", onChange);
  }, []);

  // C or ⌘⌥M comments on the picked words; Escape lets go of them, or closes an open comment.
  // Listened for once, from the start, so it comes before the viewer's Escape (back to all).
  const keyState = useRef({ picked, openId, comment });
  keyState.current = { picked, openId, comment };
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      const { picked, openId, comment } = keyState.current;
      if ((!picked && openId == null) || typing(event) || event.defaultPrevented) return;
      const plainC = event.key.toLowerCase() === "c" && !event.metaKey && !event.ctrlKey && !event.altKey;
      const chord = event.code === "KeyM" && event.altKey && (event.metaKey || event.ctrlKey);
      if (picked && (plainC || chord)) {
        event.preventDefault();
        event.stopImmediatePropagation();
        comment(picked);
      } else if (event.key === "Escape") {
        event.preventDefault();
        event.stopImmediatePropagation();
        if (picked) {
          window.getSelection()?.removeAllRanges();
          setPicked(null);
        } else setOpenId(null);
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, []);

  // Mark the commented words, and more strongly the open one and the one being written.
  useLayoutEffect(() => {
    const root = doc.current;
    if (!canMark || !root) return;
    const found = new Map<number, Range>();
    const find = (c: GalleryDraft) => {
      if (!c.pick) return null;
      const el = root.querySelector(`[data-blk="${CSS.escape(c.pick.block)}"] .gl-blk-text`);
      return el ? rangeOf(el, c.quote, c.pick.nth) : null;
    };
    for (const c of list) {
      const range = find(c);
      if (range) found.set(c.id, range);
    }
    marks.current = found;
    const loud = (id: number) => id === openId || id === writing?.editing;
    const on = [...found].filter(([id]) => loud(id)).map(([, r]) => r);
    const off = [...found].filter(([id]) => !loud(id)).map(([, r]) => r);
    const live = writing && writing.editing == null ? find(writing) : null;
    if (live) on.push(live);
    CSS.highlights.set(MARK, new Highlight(...off));
    CSS.highlights.set(MARK_ON, new Highlight(...on));
  });
  useEffect(
    () => () => {
      if (!canMark) return;
      CSS.highlights.delete(MARK);
      CSS.highlights.delete(MARK_ON);
    },
    [],
  );

  const onClick = (event: ReactMouseEvent) => {
    if (!window.getSelection()?.isCollapsed) return;
    if ((event.target as Element).closest("button, a, textarea, .gl-note, .gl-draft")) return;
    const at = caretAt(event.clientX, event.clientY);
    if (!at) return;
    for (const [id, range] of marks.current) {
      if (range.isPointInRange(at.node, at.offset)) {
        setOpenId((was) => (was === id ? null : id));
        return;
      }
    }
  };

  return (
    <div className="gl-stage doc">
      <div ref={doc} className={`gl-doc${markdown ? "" : " plain"}${whole}`} onMouseUp={readPick} onKeyUp={readPick} onClick={onClick}>
        {pieces.map((piece, i) => {
          if (piece.type === "gap") {
            if (folder) {
              return piece.gap === missing ? (
                <p key={`g${i}`} className="rv-caption gl-reading" role="status">
                  Reading…
                </p>
              ) : null;
            }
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
          const block = piece.block;
          const here = list.filter((c) => inBlock(c, block));
          const draftHere = writing && inBlock(writing, block) ? writing : null;
          const open = here.find((c) => c.id === openId && c.id !== writing?.editing);
          const noted = here.some((c) => !c.pick) || (draftHere && !draftHere.pick);
          const first = block.rows.find((r) => r.text.trim()) ?? block.rows[0];
          return (
            <div key={block.id} className="gl-unit">
              <div className={`gl-blk ${block.kind}${noted ? " noted" : ""}`} data-blk={block.id}>
                <div className="gl-blk-text">{markdown ? <Markdown text={block.text} /> : <p className="gl-plain">{block.text}</p>}</div>
                <div className="gl-rail">
                  {here.map((c) => (
                    <button
                      key={c.id}
                      type="button"
                      className={`gl-dot${c.id === openId || c.id === writing?.editing ? " on" : ""}`}
                      aria-label="Open this comment"
                      aria-expanded={c.id === openId}
                      title={c.text}
                      onClick={() => setOpenId((was) => (was === c.id ? null : c.id))}
                    >
                      <Icon name="comment" small />
                    </button>
                  ))}
                  {draftHere && draftHere.editing == null && (
                    <span className="gl-dot on" aria-hidden>
                      <Icon name="comment" small />
                    </span>
                  )}
                  <button
                    type="button"
                    className="gl-add"
                    aria-label="Comment on this"
                    title={`Comment on this · or pick words, then ${keys("C")}`}
                    onClick={() => {
                      setOpenId(null);
                      actions.startComment(file, first);
                    }}
                  >
                    <Icon name="plus" small />
                  </button>
                </div>
              </div>
              {open && (
                <div className="gl-note gl-card" role="note">
                  <p>{open.text}</p>
                  <button
                    type="button"
                    className="mini"
                    aria-label="Edit this comment"
                    title="Edit"
                    onClick={() => {
                      setOpenId(null);
                      actions.editComment(open.id);
                    }}
                  >
                    <Icon name="pencil" small />
                  </button>
                  <button
                    type="button"
                    className="mini"
                    aria-label="Delete this comment"
                    title="Delete"
                    onClick={() => {
                      setOpenId(null);
                      actions.removeComment(open.id);
                    }}
                  >
                    <Icon name="remove" small />
                  </button>
                </div>
              )}
              {draftHere && <DraftBox draft={draftHere} actions={actions} />}
            </div>
          );
        })}
        {file.truncated && <p className="rv-caption">The rest of this change is too long to show here.</p>}
        {picked && (
          <button
            type="button"
            className="gl-pickchip"
            style={{ left: picked.x, top: picked.y }}
            title={`Comment  ${keys("C")}`}
            onMouseDown={(event) => event.preventDefault()}
            onClick={() => comment(picked)}
          >
            <Icon name="comment" small />
            Comment
          </button>
        )}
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
    // Heard on the way down: a press on the head drags the window, and goes no further than that.
    document.addEventListener("mousedown", onDown, true);
    return () => document.removeEventListener("mousedown", onDown, true);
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
  const edges = useEdges<HTMLDivElement>();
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
  /** In a folder without git a shelf can hold thousands: how many each one shows, past the first page. */
  const [pages, setPages] = useState<{ projectId: string; shown: Partial<Record<ShelfKind, number>> }>({ projectId, shown: {} });
  const shownOf = (kind: ShelfKind) =>
    props.noGit ? ((pages.projectId === projectId ? pages.shown[kind] : undefined) ?? SHELF_PAGE) : Infinity;
  const now = props.noGit ? Date.now() : null;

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
    <FolderNow.Provider value={now}>
      {/* Kept while a file is open, so the scroll and what has loaded are there on the way back. */}
      <div className="gl-scroll" hidden={Boolean(open)} ref={edges}>
        {shelves.map((shelf) => {
          const shut = folded.has(shelf.kind);
          const limit = shownOf(shelf.kind);
          const here = shelf.files.length > limit ? shelf.files.slice(0, limit) : shelf.files;
          const rest = shelf.files.length - here.length;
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
                  <span className="gl-n">
                    {words.length > 0 ? `${shelf.files.length} of ${shelf.total}` : props.noGit ? shelf.total.toLocaleString() : shelf.total}
                  </span>
                  {shut && <Peek files={shelf.files} kind={shelf.kind} projectId={projectId} />}
                </button>
              </h3>
              {shut ? null : shelf.kind === "sound" ? (
                <div className="gl-slist">
                  {here.map((file) => (
                    <SoundRow key={file.path} projectId={projectId} {...tile(file)} />
                  ))}
                </div>
              ) : (
                <div className={`gl-grid ${shelf.kind}`}>
                  {here.map((file) =>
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
              {!shut && rest > 0 && (
                <button
                  type="button"
                  className="pill gl-more"
                  title={`${rest.toLocaleString()} more in ${shelf.name}`}
                  onClick={() =>
                    setPages((was) => ({
                      projectId,
                      shown: { ...(was.projectId === projectId ? was.shown : {}), [shelf.kind]: limit + SHELF_PAGE },
                    }))
                  }
                >
                  Show {Math.min(rest, SHELF_PAGE).toLocaleString()} more
                </button>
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
    </FolderNow.Provider>
  );
}
