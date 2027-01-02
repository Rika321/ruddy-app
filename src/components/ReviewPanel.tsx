import { memo, startTransition, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { CSSProperties, ReactNode } from "react";
import { useEdges } from "../lib/scrollEdges";
import { api } from "../lib/api";
import { NEW_FILES_AT_ONCE, buildRows, foldNewFile, isPicture, lineKey, normalize, signature, toSplit } from "../lib/diff";
import type { ChangedFile, GapRow, LineRow, Row, Token } from "../lib/diff";
import { clockOf, playableKind } from "../lib/media";
import { NARROW, REVIEW } from "../lib/panels";
import type { FileStatus, InstalledPackage, PackageFolder, Review } from "../lib/types";
import { Icon } from "./Icon";
import { ResizeHandle } from "./ResizeHandle";
import type { Showing } from "./ResizeHandle";
import "../review.css";
import { FILES, isMac, keys } from "../lib/platform";
import { forgetLink, linkAppOf, linkFile } from "../lib/links";
import {
  MEDIA_SORTS,
  SPANS,
  commentsMessage,
  dayOf,
  filesSince,
  shelfOf,
  shelvesOf,
  sideFor,
  spanCounts,
  spanPicked,
  spanShown,
  splitMedia,
  spotKey,
  wordsOf,
} from "../lib/gallery";
import type { MediaSort, SpanId, Spot, WordPick } from "../lib/gallery";
import { Gallery } from "./Gallery";
import type { GalleryActions } from "./Gallery";
import { BADGES, Counts, STATUS_WORDS, folderOf, loadPicture, message, nameOf, playAlone, plural, useSeen } from "./reviewBits";
import { prefs } from "../lib/prefs";
import { CommitFoot } from "./CommitFoot";
import type { SendTarget, ToastAct } from "./CommitFoot";
import { VideoPlayer } from "./VideoPlayer";

interface Props {
  review: Review | null;
  projectId?: string;
  /** The project folder, for Show in Finder. */
  projectPath?: string;
  /** Where comments go: the open thread's title, or null when Ruddy will pick the thread. */
  target?: string | null;
  /** The review covers the whole card, with the files listed beside the diffs (mock D). */
  wide?: boolean;
  onWide?(wide: boolean): void;
  /** Lets a drag of the panel's edge take it away, and close it. */
  showing?: Showing;
  /** Shown in place of the panel's title: the tabs it shares the right pane with. */
  lead?: ReactNode;
  /** Ends the head beside the pane: the right pane's button, in place of a close button. Null for neither. */
  tail?: ReactNode;
  /** Narrow windows show the panel over the conversation, with a close button. */
  onClose(): void;
  /** Lists more of the project's own new files, past the ones left out. */
  onMore?(): void;
  /** Sends the comments as one message. Resolves to whether it went. */
  onSendComments?(text: string): Promise<boolean>;
  /** The commit card's side of things: whose files are whose, and where a message to commit goes. */
  commit?: CommitTo;
  /** Reads the review again, after git changed what it shows. */
  onRefresh?(): void;
  /** When the open thread's latest turn began, for "This turn" in a folder without git; null with no turn. */
  turnAt?: number | null;
  /** Another span was picked in a folder without git (kept in `spanPicked`), so the tab's count follows. */
  onSpan?(span: SpanId): void;
}

/** What the commit card needs from the app (CommitFoot). */
export interface CommitTo {
  ours: string[];
  oursName: string | null;
  target: SendTarget;
  about: string | null;
  onSend(text: string): Promise<boolean>;
  onView?(): void;
}

/** A note on one line, sent to the agent with the others. */
interface Comment {
  id: number;
  path: string;
  /** Which line: `n12` for line 12 now, `o12` for line 12 of the old version (a removed line). */
  key: string;
  line: number;
  removed: boolean;
  /** The line itself, so the agent can find it even if the numbers move. */
  quote: string;
  text: string;
  /** A spot on a picture or a moment in a sound or video, in place of a line. */
  spot?: Spot;
  /** Words picked in a piece of writing: which time they come in their block, and the block. */
  pick?: WordPick;
}

/** A comment being written, or `editing` one already added. */
type Draft = Omit<Comment, "id"> & { editing?: number };

const WRAP = "ruddy:review-wrap";
const LAYOUT = "ruddy:review-layout";
/** Media or code, as last picked in each project while Ruddy is open. */
const sidePicked = new Map<string, "media" | "code">();
/** How the gallery's shelves are sorted, by project, while Ruddy runs. */
const sortedIn = new Map<string, MediaSort>();

/** Sort: an arrow down beside lines getting shorter. */
function SortGlyph() {
  return (
    <svg className="i small" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d="M7 4v16M3.5 16.5 7 20l3.5-3.5" />
      <path d="M14 6h7M14 11h5M14 16h3" />
    </svg>
  );
}
/** Below this width the panel shows one column; side by side opens the wide review instead. */
const ROOM_FOR_SPLIT = 680;
/** Files with more changed lines than this start folded. */
const FOLD_OVER = 400;
/** How many unchanged lines one click opens. */
const OPEN_AT_ONCE = 200;

/** An opened package: its files once read, or why they could not be. */
interface PackageLoad {
  /** How many files it had when it was read, so a change reads it again. */
  count: number;
  files?: ChangedFile[];
  more?: number;
  error?: string;
}

function pkgKey(folder: string, name: string): string {
  return `${folder}\u0000${name}`;
}

/** 12480 → "12,480". */
function count(n: number): string {
  return n.toLocaleString("en-US");
}

function counted(n: number, word: string): string {
  return `${count(n)} ${word}${n === 1 ? "" : "s"}`;
}

/** Where a package's file sits in its folder of packages, past Python's site-packages: "cairosvg/", "bin/". */
function packageDir(path: string, folder: string): string {
  const inner = path.startsWith(folder) ? path.slice(folder.length) : path;
  const dir = folderOf(inner.replace(/^(lib\/python[^/]*|Lib)\/(site|dist)-packages\//, ""));
  return dir ? `${dir}/` : "";
}

/** "153 new files · 8 packages", or "5,000+ new files" when Ruddy stopped counting. */
function groupSummary(folder: PackageFolder): string {
  if (folder.capped) return `${count(folder.files)}+ new files`;
  return `${counted(folder.files, "new file")} · ${counted(folder.packages.length, "package")}`;
}

/** The count bar's words for the folders of packages: "153 more in .venv". */
function packageWords(folders: PackageFolder[], more: boolean): string {
  const files = folders.reduce((sum, f) => sum + f.files, 0);
  const total = `${count(files)}${folders.some((f) => f.capped) ? "+" : ""}`;
  const where = folders.length === 1 ? folders[0].path.replace(/\/$/, "") : "installed packages";
  return more ? `${total} more in ${where}` : `${total} new files in ${where}`;
}

function stored(key: string, fallback: string): string {
  try {
    return prefs.getItem(key) ?? fallback;
  } catch {
    return fallback;
  }
}

function store(key: string, value: string) {
  try {
    prefs.setItem(key, value);
  } catch {
    // Remembering is a nicety; the switch still works for this run.
  }
}

/** Folders in order, the project's own files last; files by name within. */
function byFolder(a: ChangedFile, b: ChangedFile): number {
  const fa = folderOf(a.path);
  const fb = folderOf(b.path);
  if (fa !== fb) {
    if (!fa) return 1;
    if (!fb) return -1;
    return fa.localeCompare(fb);
  }
  return nameOf(a.path).localeCompare(nameOf(b.path));
}

/** Words such as notes and READMEs, set in the reading font rather than as code. */
const WORDS_FILE = /\.(md|mdx|markdown|txt)$/i;

/** A small status mark for lists: a square with a plus, a dot, a minus or an arrow. */
function StatusMark({ status }: { status: FileStatus }) {
  return (
    <svg className={`rv-status ${status}`} viewBox="0 0 24 24" role="img" aria-label={STATUS_WORDS[status]}>
      <rect x="3.5" y="3.5" width="17" height="17" rx="5" />
      {status === "added" && <path d="M12 8v8M8 12h8" />}
      {status === "deleted" && <path d="M8 12h8" />}
      {status === "renamed" && <path d="M8 12h8m-3-3 3 3-3 3" />}
      {status === "modified" && <circle cx="12" cy="12" r="2.6" fill="currentColor" stroke="none" />}
    </svg>
  );
}

function Code({ tokens, className }: { tokens: Token[]; className: string }) {
  return (
    <span className={className}>
      {tokens.map((token, index) => (
        <span key={index} className={token.className || undefined}>
          {token.text}
        </span>
      ))}
    </span>
  );
}

/** Gives the file header held at the top of the list `data-stuck`, so it squares its top corners:
 * rounded, they would let the lines scrolling under it show through. An attribute, not a class,
 * so React's own className updates leave it alone. */
function markStuck(box: HTMLElement) {
  const top = box.getBoundingClientRect().top;
  const cards = box.querySelectorAll<HTMLElement>(".rv-file.open:not(.rv-group)");
  // In page order the cards' tops only grow: find the last one that starts above the list's top.
  let low = 0;
  let high = cards.length - 1;
  let found = -1;
  while (low <= high) {
    const mid = (low + high) >> 1;
    if (cards[mid].getBoundingClientRect().top < top) {
      found = mid;
      low = mid + 1;
    } else {
      high = mid - 1;
    }
  }
  let stuck: HTMLElement | null = null;
  if (found >= 0) {
    const card = cards[found];
    const head = card.querySelector<HTMLElement>(":scope > .rv-fhead");
    // Held, it has moved down from its place under the card's 2px top border.
    if (head && head.getBoundingClientRect().top - card.getBoundingClientRect().top > 3) stuck = head;
  }
  box.querySelectorAll<HTMLElement>(".rv-fhead[data-stuck]").forEach((was) => {
    if (was !== stuck) was.removeAttribute("data-stuck");
  });
  if (stuck && !stuck.hasAttribute("data-stuck")) stuck.setAttribute("data-stuck", "");
}

function Picture(props: {
  projectId: string;
  path: string;
  before: boolean;
  /** Changes when the file changes, so a stale picture is fetched again. */
  version: string;
  label: string | null;
  gone?: boolean;
}) {
  const { projectId, path, before, version, label, gone } = props;
  const box = useRef<HTMLDivElement>(null);
  const seen = useSeen(box);
  const [shown, setShown] = useState<{ url?: string; error?: string }>({});
  useEffect(() => {
    if (!seen) return;
    let live = true;
    const pending = loadPicture(projectId, path, before, version);
    pending.then(
      (url) => live && setShown({ url }),
      (err) => live && setShown({ error: message(err) }),
    );
    return () => {
      live = false;
    };
  }, [seen, projectId, path, before, version]);

  return (
    <div className={gone ? "rv-pic gone" : "rv-pic"} ref={box}>
      {label && <span className="rv-pic-label">{label}</span>}
      <div className="rv-frame">
        {shown.url ? (
          <img src={shown.url} alt={label ? `${nameOf(path)}, ${label.toLowerCase()}` : nameOf(path)} />
        ) : (
          <span>{shown.error ?? "Loading the picture…"}</span>
        )}
      </div>
    </div>
  );
}

/** Before and after, or the one side a new or deleted picture has. */
function Pictures({ file, projectId }: { file: ChangedFile; projectId: string }) {
  const version = signature(file);
  if (file.status === "added") {
    return (
      <div className="rv-pics">
        <Picture projectId={projectId} path={file.path} before={false} version={version} label={null} />
      </div>
    );
  }
  if (file.status === "deleted") {
    return (
      <div className="rv-pics">
        <Picture projectId={projectId} path={file.path} before version={version} label="Before" gone />
      </div>
    );
  }
  return (
    <div className="rv-pics">
      <Picture projectId={projectId} path={file.oldPath ?? file.path} before version={version} label="Before" />
      <Picture projectId={projectId} path={file.path} before={false} version={version} label="After" />
    </div>
  );
}

/** A play button, a bar to seek on, and the time. The file is asked for once its card comes near the screen. */
function SoundPlayer({ url, label }: { url: string; label: string }) {
  const box = useRef<HTMLDivElement>(null);
  const audio = useRef<HTMLAudioElement>(null);
  const seen = useSeen(box);
  const [playing, setPlaying] = useState(false);
  const [at, setAt] = useState(0);
  const [length, setLength] = useState(0);
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    setAt(0);
    setLength(0);
    setFailed(false);
  }, [url]);

  function toggle() {
    const media = audio.current;
    if (!media) return;
    if (media.paused) void media.play().catch(() => {});
    else media.pause();
  }

  const done = length > 0 ? Math.min(100, (at / length) * 100) : 0;
  return (
    <div className={playing ? "rv-sound playing" : "rv-sound"} ref={box} title={failed ? "This file could not be played." : undefined}>
      <button
        type="button"
        className="rv-play"
        aria-label={playing ? `Pause ${label}` : `Play ${label}`}
        disabled={failed || !seen}
        onClick={toggle}
      >
        <Icon name={playing ? "pause" : "play"} small />
      </button>
      <input
        type="range"
        className="rv-seek"
        aria-label={`Where in ${label}`}
        min={0}
        max={length || 1}
        step="any"
        value={at}
        disabled={failed || length === 0}
        style={{ "--done": `${done}%` } as CSSProperties}
        onChange={(event) => {
          const media = audio.current;
          const to = Number(event.currentTarget.value);
          if (media) media.currentTime = to;
          setAt(to);
        }}
      />
      <span className="rv-time">{failed ? "Can't play" : `${clockOf(at) || "0:00"} / ${length > 0 ? clockOf(length) : "–:––"}`}</span>
      {seen && (
        <audio
          ref={audio}
          src={url}
          preload="metadata"
          onLoadedMetadata={(event) => setLength(Number.isFinite(event.currentTarget.duration) ? event.currentTarget.duration : 0)}
          onDurationChange={(event) => Number.isFinite(event.currentTarget.duration) && setLength(event.currentTarget.duration)}
          onTimeUpdate={(event) => setAt(event.currentTarget.currentTime)}
          onPlay={(event) => {
            playAlone(event.currentTarget);
            setPlaying(true);
          }}
          onPause={() => setPlaying(false)}
          onEnded={(event) => {
            event.currentTarget.currentTime = 0;
            setAt(0);
          }}
          onError={() => {
            setFailed(true);
            setPlaying(false);
          }}
        />
      )}
    </div>
  );
}

/** A video in its card. The file is asked for once its card comes near the screen. */
function VideoCard({ url, label }: { url: string; label: string }) {
  const box = useRef<HTMLDivElement>(null);
  const seen = useSeen(box);
  const [failed, setFailed] = useState(false);
  return (
    <div className="rv-frame" ref={box}>
      {failed ? (
        <span>Can't play</span>
      ) : (
        seen && <VideoPlayer src={url} label={label} onPlay={playAlone} onError={() => setFailed(true)} />
      )}
    </div>
  );
}

/** Before and after of a changed sound or video, or the one side a new or deleted one has. */
function Players({ file, projectId, kind }: { file: ChangedFile; projectId: string; kind: "audio" | "video" }) {
  const version = signature(file);
  const sides =
    file.status === "added"
      ? [{ path: file.path, before: false, label: null }]
      : file.status === "deleted"
        ? [{ path: file.path, before: true, label: "Before" }]
        : [
            { path: file.oldPath ?? file.path, before: true, label: "Before" },
            { path: file.path, before: false, label: "After" },
          ];
  return (
    <div className={kind === "audio" ? "rv-sounds" : "rv-pics"}>
      {sides.map((side) => {
        const url = api.reviewMediaUrl(projectId, side.path, side.before, version);
        const name = side.label ? `${nameOf(side.path)}, ${side.label.toLowerCase()}` : nameOf(side.path);
        return (
          <div key={side.label ?? "now"} className={file.status === "deleted" ? "rv-pic gone" : "rv-pic"}>
            {side.label && <span className="rv-pic-label">{side.label}</span>}
            {kind === "audio" ? <SoundPlayer url={url} label={name} /> : <VideoCard url={url} label={name} />}
          </div>
        );
      })}
    </div>
  );
}

interface FileActions {
  toggle(path: string): void;
  openGap(file: ChangedFile, gap: GapRow): void | Promise<void>;
  setWhole(file: ChangedFile, whole: boolean): void;
  open(file: ChangedFile): void;
  appFor(file: ChangedFile): Promise<string | null>;
  showAll(path: string): void;
  setMode(path: string, mode: "picture" | "source"): void;
  menu(path: string | null): void;
  reveal(file: ChangedFile): void;
  copy(path: string): void;
  ask(path: string): void;
  startComment(file: ChangedFile, row: LineRow): void;
  editDraft(text: string): void;
  saveDraft(): void;
  cancelDraft(): void;
  removeComment(id: number): void;
}

interface FileProps {
  file: ChangedFile;
  projectId: string;
  open: boolean;
  split: boolean;
  showAll: boolean;
  revealed: ReadonlyMap<number, string> | undefined;
  loadingGap: number | null;
  gapError: string | undefined;
  mode: "picture" | "source";
  menuOpen: boolean;
  copied: boolean;
  comments: Comment[] | undefined;
  draft: Draft | null;
  actions: FileActions;
  /** Every unmodified line shown, not only the changes around them. */
  whole: boolean;
}

const EMPTY: ReadonlyMap<number, string> = new Map();

/** The ⋯ menu of a card's header: under it, or over it when the list has too little room below and more above. */
function CardMenu({ label, children }: { label: string; children: ReactNode }) {
  const box = useRef<HTMLDivElement>(null);
  const [up, setUp] = useState(false);
  // Measured as it opens, before it shows: how tall it is depends on what the file can do.
  useLayoutEffect(() => {
    const menu = box.current;
    const head = menu?.parentElement?.getBoundingClientRect();
    const list = menu?.closest(".rv-scroll")?.getBoundingClientRect();
    if (!menu || !head || !list) return;
    const past = menu.getBoundingClientRect().bottom - list.bottom;
    setUp(past > 0 && head.top - list.top > list.bottom - head.bottom);
  }, []);
  return (
    <div ref={box} className={up ? "rv-pop rv-menu up" : "rv-pop rv-menu"} role="menu" aria-label={label}>
      {children}
    </div>
  );
}

/** One changed file: a header that stays at the top while you read it, then its changes. */
const FileCard = memo(function FileCard(props: FileProps) {
  const { file, open, split, actions, comments, draft } = props;
  const name = nameOf(file.path);
  const folder = folderOf(file.path);
  const svg = /\.svg$/i.test(file.path) && !file.binary;
  const picture = (file.binary && isPicture(file.path)) || (svg && props.mode === "picture");
  const playable = file.binary ? playableKind(file.path) : null;
  const hasLines = !file.binary && file.lines.length > 0;
  const gone = file.status === "deleted";
  // A new file is whole already once its tail is shown; a deleted one has nothing to open.
  const canWhole = hasLines && !picture && (file.status === "modified" || file.status === "renamed");
  // Who opens the file, asked only when you point at the button or open the menu.
  const [app, setApp] = useState<string | null>(null);
  const askApp = () => {
    if (!gone) void actions.appFor(file).then(setApp);
  };

  const rows = useMemo(() => {
    if (!open || !hasLines || picture) return [] as Row[];
    return foldNewFile(buildRows(file, props.revealed ?? EMPTY), file, props.showAll);
  }, [open, hasLines, picture, file, props.revealed, props.showAll]);

  // Whole file: every known stretch of unmodified lines opened, a long one in steps as it shrinks.
  const opening = useRef(false);
  useEffect(() => {
    if (!props.whole || !open || opening.current) return;
    const gaps = rows.filter((row): row is GapRow => row.type === "gap" && row.known);
    if (gaps.length === 0) return;
    opening.current = true;
    void (async () => {
      try {
        for (const gap of gaps) await actions.openGap(file, gap);
      } finally {
        opening.current = false;
      }
    })();
  }, [props.whole, open, rows, file, actions]);

  // Comments sit under their line, keyed by its number now (or before, for a removed line).
  const byLine = useMemo(() => {
    const map = new Map<string, Comment[]>();
    for (const comment of comments ?? []) map.set(comment.key, [...(map.get(comment.key) ?? []), comment]);
    return map;
  }, [comments]);

  function notes(row: LineRow | null) {
    if (!row) return null;
    const key = lineKey(row);
    const here = byLine.get(key);
    const writing = draft && draft.key === key ? draft : null;
    if (!here && !writing) return null;
    return (
      <>
        {here?.map((comment) => (
          <div key={comment.id} className="rv-comment" role="note" aria-label={`Your comment on line ${comment.line}`}>
            <span className="rv-you" aria-hidden="true">
              You
            </span>
            <div className="rv-comment-body">
              <span className="rv-comment-meta">Line {comment.line} · goes to the agent when you send</span>
              <p>{comment.text}</p>
            </div>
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
        ))}
        {writing && (
          <div className="rv-comment draft">
            <span className="rv-you" aria-hidden="true">
              You
            </span>
            <div className="rv-comment-body">
              <label className="rv-comment-meta">
                Comment on line {writing.line}
                <textarea
                  autoFocus
                  value={writing.text}
                  placeholder="Ask the agent to change something here"
                  onChange={(event) => actions.editDraft(event.target.value)}
                  onKeyDown={(event) => {
                    if (event.key === "Escape") {
                      event.preventDefault();
                      actions.cancelDraft();
                    } else if (event.key === "Enter" && (event.metaKey || event.ctrlKey)) {
                      event.preventDefault();
                      actions.saveDraft();
                    }
                  }}
                  style={{ marginTop: 6 }}
                />
              </label>
              <div className="rv-comment-actions">
                <button type="button" className="pill" onClick={actions.cancelDraft}>
                  Cancel
                </button>
                <button
                  type="button"
                  className="pill primary"
                  disabled={!writing.text.trim()}
                  title={`Add comment  ${keys("⌘↩")}`}
                  onClick={actions.saveDraft}
                >
                  Add comment
                </button>
              </div>
            </div>
          </div>
        )}
      </>
    );
  }

  function addButton(row: LineRow) {
    const line = row.new ?? row.old ?? 0;
    return (
      <button
        type="button"
        className="rv-add"
        aria-label={`Comment on line ${line}`}
        title={`Comment on line ${line}`}
        onClick={() => actions.startComment(file, row)}
      >
        +
      </button>
    );
  }

  function gapButton(gap: GapRow, key: string) {
    const count = gap.to - gap.from + 1;
    const loading = props.loadingGap === gap.from;
    let label = "Unchanged lines";
    if (gap.known) {
      if (loading) label = "Opening…";
      else if (count > OPEN_AT_ONCE) label = `${count} unmodified lines · show ${OPEN_AT_ONCE}`;
      else label = plural(count, "unmodified line");
    }
    return (
      <button
        key={key}
        type="button"
        className="rv-fold"
        disabled={!gap.known || loading}
        onClick={() => actions.openGap(file, gap)}
        title={gap.known ? "Show these lines" : undefined}
      >
        <span className="rv-fold-label">
          <Icon name="unfold" small />
          {label}
        </span>
      </button>
    );
  }

  function moreButton(count: number, key: string) {
    return (
      <button key={key} type="button" className="rv-fold rv-fold-more" onClick={() => actions.showAll(file.path)}>
        <span className="rv-fold-label">
          <Icon name="unfold" small />
          Show {plural(count, "more line")}
        </span>
      </button>
    );
  }

  let body = null;
  if (open) {
    const parts = [];
    if (svg) {
      parts.push(
        <div key="bar" className="rv-picbar">
          <span className="rv-seg" role="group" aria-label="Show">
            <button
              type="button"
              aria-pressed={props.mode === "picture"}
              onClick={() => actions.setMode(file.path, "picture")}
            >
              Picture
            </button>
            <button
              type="button"
              aria-pressed={props.mode === "source"}
              onClick={() => actions.setMode(file.path, "source")}
            >
              Source
            </button>
          </span>
        </div>,
      );
    }
    if (picture) {
      parts.push(<Pictures key="pics" file={file} projectId={props.projectId} />);
    } else if (playable) {
      parts.push(<Players key="play" file={file} projectId={props.projectId} kind={playable} />);
    } else if (file.binary) {
      parts.push(
        <p key="binary" className="rv-caption">
          A binary file. There are no lines to show.
        </p>,
      );
    } else if (file.note) {
      parts.push(
        <p key="note" className="rv-caption">
          {file.note}
        </p>,
      );
    } else if (rows.length === 0) {
      parts.push(
        <p key="empty" className="rv-caption">
          {file.status === "renamed"
            ? `Moved from ${file.oldPath ?? "elsewhere"}, with nothing changed inside.`
            : "No changes to show."}
        </p>,
      );
    } else if (split) {
      parts.push(
        <div key="rows" className="rv-rows split">
          {toSplit(rows).map((row, index) => {
            if (row.type === "gap") return gapButton(row, `g${index}`);
            if (row.type === "more") return moreButton(row.count, `m${index}`);
            const { left, right } = row;
            const anchor = right ?? left;
            return (
              <div key={`p${index}`}>
                <div className="rv-pair">
                  <span className={`rv-num rv-cell ${left ? left.kind : "blank"}`}>
                    {anchor && addButton(anchor)}
                    {left?.old}
                  </span>
                  {left ? (
                    <Code tokens={left.tokens} className={`rv-code rv-cell ${left.kind}`} />
                  ) : (
                    <span className="rv-code rv-cell blank" />
                  )}
                  <span className={`rv-num right rv-cell ${right ? right.kind : "blank"}`}>{right?.new}</span>
                  {right ? (
                    <Code tokens={right.tokens} className={`rv-code rv-cell ${right.kind}`} />
                  ) : (
                    <span className="rv-code rv-cell blank" />
                  )}
                </div>
                {notes(left && left !== right && left.kind === "del" ? left : null)}
                {notes(right)}
              </div>
            );
          })}
        </div>,
      );
    } else {
      parts.push(
        <div key="rows" className="rv-rows">
          {rows.map((row, index) => {
            if (row.type === "gap") return gapButton(row, `g${index}`);
            if (row.type === "more") return moreButton(row.count, `m${index}`);
            // A run of added or removed lines is drawn as one rounded block.
            const before = rows[index - 1];
            const after = rows[index + 1];
            const first = before?.type !== "line" || before.kind !== row.kind ? " first" : "";
            const last = after?.type !== "line" || after.kind !== row.kind ? " last" : "";
            return (
              <div key={`l${index}`}>
                <div className={`rv-line ${row.kind}${first}${last}`}>
                  <span className="rv-num">{row.kind === "del" ? row.old : row.new}</span>
                  {/* The comment button covers the mark, not the number. */}
                  <span className="rv-mark">
                    {addButton(row)}
                    {row.kind === "add" ? "+" : row.kind === "del" ? "−" : ""}
                  </span>
                  <Code tokens={row.tokens} className="rv-code" />
                </div>
                {notes(row)}
              </div>
            );
          })}
        </div>,
      );
    }
    if (props.gapError) {
      parts.push(
        <p key="gap-error" className="rv-caption">
          {props.gapError}
        </p>,
      );
    }
    if (file.truncated && !picture) {
      parts.push(
        <p key="truncated" className="rv-caption">
          The rest of this change is too long to show here.
        </p>,
      );
    }
    body = <div className="rv-fbody">{parts}</div>;
  }

  const commentCount = comments?.length ?? 0;
  const where = file.status === "renamed" && file.oldPath ? `from ${file.oldPath}` : folder ? `${folder}/` : "";

  return (
    <section
      className={`rv-file${open ? " open" : ""}${WORDS_FILE.test(file.path) ? " rv-words" : ""}`}
      data-path={file.path}
      data-status={file.status}
      aria-label={file.path}
    >
      <div className={props.menuOpen ? "rv-fhead menu-open" : "rv-fhead"}>
        <button
          type="button"
          className="mini rv-chev"
          aria-expanded={open}
          aria-label={`${open ? "Fold" : "Unfold"} ${name}`}
          title={open ? "Fold" : "Unfold"}
          onClick={() => actions.toggle(file.path)}
        >
          <Icon name="right" small />
        </button>
        <span className={`rv-badge ${file.status}`} role="img" aria-label={STATUS_WORDS[file.status]} title={STATUS_WORDS[file.status]}>
          <Icon name={BADGES[file.status]} small />
        </span>
        <span className="rv-name" title={file.path}>
          {name}
        </span>
        <span className="rv-dir" title={file.status === "renamed" ? `Renamed from ${file.oldPath}` : file.path}>
          {/* The bidi marks keep the path's own order, trailing slash included, while the box trims it from the left. */}
          <span className="rv-dir-path">&lrm;{where}&lrm;</span>
        </span>
        {commentCount > 0 && (
          <span className="rv-count" title={plural(commentCount, "comment")}>
            <Icon name="comment" small />
            {commentCount}
          </span>
        )}
        <Counts added={file.added} removed={file.removed} />
        {!gone && (
          <button
            type="button"
            className="mini rv-open"
            aria-label={app ? `Open in ${app}` : `Open ${name}`}
            title={app ? `Open in ${app}` : "Open"}
            onPointerEnter={askApp}
            onFocus={askApp}
            onClick={() => actions.open(file)}
          >
            <Icon name="external" small />
          </button>
        )}
        <button
          type="button"
          className="mini"
          aria-haspopup="menu"
          aria-expanded={props.menuOpen}
          aria-label={`More for ${name}`}
          title="More"
          data-menu-toggle
          onClick={() => {
            if (!props.menuOpen) askApp();
            actions.menu(props.menuOpen ? null : file.path);
          }}
        >
          <Icon name="more" small />
        </button>
        {props.menuOpen && (
          <CardMenu label={name}>
            {!gone && (
              <button type="button" role="menuitem" className="rv-item" onClick={() => actions.open(file)}>
                <Icon name="external" />
                {app ? `Open in ${app}` : "Open"}
              </button>
            )}
            {canWhole && (
              <button type="button" role="menuitem" className="rv-item" onClick={() => actions.setWhole(file, !props.whole)}>
                <Icon name={props.whole ? "fold" : "unfold"} />
                {props.whole ? "Changes only" : "Whole file"}
              </button>
            )}
            {!gone && <div className="rv-sep" role="separator" />}
            {file.status !== "deleted" && (
              <button type="button" role="menuitem" className="rv-item" onClick={() => actions.reveal(file)}>
                <Icon name="folder" />
                Show in {FILES}
              </button>
            )}
            <button type="button" role="menuitem" className="rv-item" onClick={() => actions.copy(file.path)}>
              <Icon name={props.copied ? "check" : "copy"} />
              {props.copied ? "Copied" : "Copy path"}
            </button>
            {!gone && <div className="rv-sep" role="separator" />}
            {file.status !== "deleted" && (
              <button
                type="button"
                role="menuitem"
                className="rv-item"
                title={`Puts @${name} in your message`}
                onClick={() => actions.ask(file.path)}
              >
                <Icon name="mention" />
                Ask about this file
              </button>
            )}
          </CardMenu>
        )}
      </div>
      {body}
    </section>
  );
});

/** What has changed in the project folder since the last commit: every file in one scroll. */
export function ReviewPanel(props: Props) {
  const { review, onClose } = props;
  const projectId = props.projectId ?? "";
  const wide = props.wide ?? false;
  const everyFile = useMemo(() => (review?.files ?? []).map(normalize), [review]);
  /** A folder without git that holds media: Review shows it by when it changed, since a span picked from the chip. */
  const folderMode = !!review && !review.isRepo && everyFile.some((f) => shelfOf(f));
  const turnAt = props.turnAt ?? null;
  const [, setSpanAgain] = useState(0);
  const span = spanShown(spanPicked.get(projectId), turnAt);
  const [spanOpen, setSpanOpen] = useState(false);
  // eslint-disable-next-line react-hooks/exhaustive-deps -- read again with each review, so a new day is seen.
  const now = useMemo(() => Date.now(), [review, span, turnAt]);
  const files = useMemo(
    () =>
      folderMode
        ? // Kept by folder, so Folder sorts the shelves by folder; New first, the opening order, goes by time.
          filesSince(everyFile, span, now, turnAt).sort(byFolder)
        : [...everyFile].sort(byFolder),
    [everyFile, folderMode, span, now, turnAt],
  );
  const spanCount = useMemo(() => (folderMode ? spanCounts(everyFile, now, turnAt) : {}), [everyFile, folderMode, now, turnAt]);
  const dayName = useMemo(() => (folderMode ? dayOf(everyFile, now).name : "Today"), [everyFile, folderMode, now]);
  const { media, code } = useMemo(
    () => (folderMode ? { media: files, code: [] as ChangedFile[] } : splitMedia(files)),
    [files, folderMode],
  );
  const [, setPickedAgain] = useState(0);
  /** Media and code each have a side when a turn changed both; the switch picks one. */
  const both = media.length > 0 && code.length > 0;
  // Writing goes with the media, but only pictures, sound and video decide where Review opens.
  const shown = useMemo(() => media.filter((f) => shelfOf(f) !== "writing").length, [media]);
  let side: "media" | "code" = media.length === 0 && !folderMode ? "code" : "media";
  if (both) side = sidePicked.get(projectId) ?? sideFor(shown, code.length);
  /** The files the code side shows: all of them, or what is not media. */
  const deck = side === "code" ? code : media;
  /** The picture, sound, video or writing open on its own in the gallery. */
  const [viewing, setViewing] = useState<string | null>(null);
  const viewed = side === "media" && viewing && media.some((f) => f.path === viewing) ? viewing : null;
  /** The gallery's search: open or not, and what it looks for. */
  const [finding, setFinding] = useState(false);
  const [mediaQuery, setMediaQuery] = useState("");
  const [sorting, setSorting] = useState<{ projectId: string; by: MediaSort } | null>(null);
  /** How the shelves open: by folder after a turn, the newest first in a folder without git. */
  const firstSort: MediaSort = folderMode ? "new" : "folder";
  const mediaSort = sorting?.projectId === projectId ? sorting.by : (sortedIn.get(projectId) ?? firstSort);
  const findField = useRef<HTMLInputElement>(null);

  function stopFinding() {
    setFinding(false);
    setMediaQuery("");
  }

  function sortGallery(by: MediaSort) {
    sortedIn.set(projectId, by);
    setSorting({ projectId, by });
  }

  // Another project's review starts without a search.
  useEffect(() => {
    setFinding(false);
    setMediaQuery("");
    setSpanOpen(false);
  }, [projectId]);

  function pickSpan(next: SpanId) {
    spanPicked.set(projectId, next);
    setSpanAgain((n) => n + 1);
    setSpanOpen(false);
    props.onSpan?.(next);
  }

  // The span menu closes on a click anywhere else, or on Escape, before Escape leaves the wide review.
  useEffect(() => {
    if (!spanOpen) return;
    const onDown = (event: MouseEvent) => {
      const target = event.target instanceof Element ? event.target : null;
      if (!target?.closest(".rv-span")) setSpanOpen(false);
    };
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      event.preventDefault();
      event.stopPropagation();
      setSpanOpen(false);
    };
    // Heard on the way down: a press on the head drags the window, and goes no further than that.
    document.addEventListener("mousedown", onDown, true);
    window.addEventListener("keydown", onKey, true);
    return () => {
      document.removeEventListener("mousedown", onDown, true);
      window.removeEventListener("keydown", onKey, true);
    };
  }, [spanOpen]);

  const [wrap, setWrap] = useState(() => stored(WRAP, "on") === "on");
  const [layout, setLayout] = useState<"unified" | "split">(() =>
    stored(LAYOUT, "unified") === "split" ? "split" : "unified",
  );
  /** Files folded or unfolded by hand; the rest follow their size. */
  const [toggled, setToggled] = useState<Record<string, boolean>>({});
  const [showAll, setShowAll] = useState<Record<string, boolean>>({});
  const [whole, setWhole] = useState<Record<string, boolean>>({});
  /** Unchanged lines fetched to fill gaps, by file version and line number. */
  const [revealed, setRevealed] = useState<Record<string, Map<number, string>>>({});
  const [loadingGap, setLoadingGap] = useState<{ version: string; from: number } | null>(null);
  const [gapErrors, setGapErrors] = useState<Record<string, string>>({});
  const [modes, setModes] = useState<Record<string, "picture" | "source">>({});
  const [menuFor, setMenuFor] = useState<string | null>(null);
  const [copied, setCopied] = useState<string | null>(null);
  const [jumpOpen, setJumpOpen] = useState(false);
  const [query, setQuery] = useState("");
  const [comments, setComments] = useState<Comment[]>([]);
  const [draft, setDraft] = useState<Draft | null>(null);
  const [sending, setSending] = useState(false);
  const [toast, setToastWords] = useState<{ words: string; act?: ToastAct } | null>(null);
  const setToast = useCallback((words: string | null, act?: ToastAct) => setToastWords(words === null ? null : { words, act }), []);
  const [current, setCurrent] = useState<string | null>(null);
  const [roomy, setRoomy] = useState(false);
  /** Folders of installed packages opened, by path. They start folded. */
  const [groupsOpen, setGroupsOpen] = useState<Record<string, boolean>>({});
  /** Packages opened, by folder and name, with their files once read. */
  const [pkgs, setPkgs] = useState<Record<string, PackageLoad>>({});
  /** Files of opened packages shown as cards; the rest show as one-line rows. */
  const [pkgCards, setPkgCards] = useState<Record<string, boolean>>({});
  const packages = useMemo(() => review?.packages ?? [], [review]);
  const panel = useRef<HTMLElement>(null);
  const scroller = useRef<HTMLDivElement>(null);
  const scrollerEdges = useEdges(scroller);
  const nextId = useRef(1);

  // Side by side needs room: the wide review, or a panel dragged wide enough.
  useEffect(() => {
    const el = panel.current;
    if (!el || typeof ResizeObserver === "undefined") return;
    // A long diff takes a while to draw the other way: in slices, so an edge being dragged keeps moving.
    const observer = new ResizeObserver(() => {
      const now = el.getBoundingClientRect().width >= ROOM_FOR_SPLIT;
      startTransition(() => setRoomy(now));
    });
    observer.observe(el);
    return () => observer.disconnect();
  }, []);
  const split = layout === "split" && (wide || roomy);

  const isOpen = useCallback((file: ChangedFile) => toggled[file.path] ?? file.lines.length <= FOLD_OVER, [toggled]);

  // The latest values, for handlers that stay the same between renders.
  const latest = useRef({ props, files, draft, comments, jumpOpen, packages, pkgs });
  latest.current = { props, files, draft, comments, jumpOpen, packages, pkgs };

  function pickSide(next: "media" | "code") {
    sidePicked.set(projectId, next);
    setPickedAgain((n) => n + 1);
    setJumpOpen(false);
    setQuery("");
    stopFinding();
  }

  const actions = useMemo<FileActions>(
    () => ({
      toggle(path) {
        // A package's file folds back into its one-line row.
        if (latest.current.packages.some((folder) => path.startsWith(folder.path))) {
          setPkgCards((was) => ({ ...was, [path]: !was[path] }));
          return;
        }
        setToggled((was) => {
          const file = latest.current.files.find((f) => f.path === path);
          const open = was[path] ?? (file ? file.lines.length <= FOLD_OVER : true);
          return { ...was, [path]: !open };
        });
      },
      async openGap(file, gap) {
        const version = signature(file);
        const to = Math.min(gap.to, gap.from + OPEN_AT_ONCE - 1);
        setLoadingGap({ version, from: gap.from });
        try {
          const lines = await api.reviewLines(latest.current.props.projectId ?? "", file.path, gap.from, to);
          if (lines.length === 0) throw new Error("they have changed since. Wait for the review to refresh.");
          setRevealed((was) => {
            const map = new Map(was[version] ?? []);
            lines.forEach((text, index) => map.set(gap.from + index, text));
            return { ...was, [version]: map };
          });
          setGapErrors(({ [version]: _gone, ...rest }) => rest);
        } catch (err) {
          setGapErrors((was) => ({ ...was, [version]: `Could not open those lines: ${message(err)}` }));
        } finally {
          setLoadingGap(null);
        }
      },
      showAll: (path) => setShowAll((was) => ({ ...was, [path]: true })),
      setWhole(file, on) {
        setMenuFor(null);
        setWhole((was) => ({ ...was, [file.path]: on }));
        if (!on) {
          // Back to the changes: the lines opened since are folded away again.
          const version = signature(file);
          setRevealed(({ [version]: _gone, ...rest }) => rest);
        }
      },
      async appFor(file) {
        const found = await linkFile(latest.current.props.projectId ?? null, signature(file), file.path);
        if (!found || found.kind !== "file") return null;
        const app = await linkAppOf(found.path);
        return app?.opens ? app.app : null;
      },
      async open(file) {
        setMenuFor(null);
        const projectId = latest.current.props.projectId ?? null;
        const version = signature(file);
        try {
          const found = await linkFile(projectId, version, file.path);
          if (!found || found.kind !== "file") throw new Error(`${nameOf(file.path)} is no longer there.`);
          const how = await api.linkOpen(found.path);
          setToast(how.how === "app" && how.app ? `Opened in ${how.app}` : `Shown in ${FILES}`);
        } catch (err) {
          forgetLink(projectId, version, file.path);
          setToast(message(err));
        }
      },
      setMode: (path, mode) => setModes((was) => ({ ...was, [path]: mode })),
      menu: (path) => {
        setMenuFor(path);
        setCopied(null);
      },
      reveal(file) {
        setMenuFor(null);
        const root = (latest.current.props.projectPath ?? "").replace(/\/+$/, "");
        if (root) api.revealFile(`${root}/${file.path}`).catch(() => {});
      },
      copy(path) {
        void navigator.clipboard?.writeText(path).then(
          () => setCopied(path),
          () => setCopied(null),
        );
      },
      ask(path) {
        setMenuFor(null);
        // The open composer listens for this and adds @path where its cursor is.
        window.dispatchEvent(new CustomEvent("ruddy:mention", { detail: path }));
        const now = latest.current.props;
        if (now.wide) now.onWide?.(false);
        if (window.matchMedia(NARROW).matches) now.onClose();
      },
      startComment(file, row) {
        const key = lineKey(row);
        const removed = row.new == null;
        setDraft((was) =>
          was && was.path === file.path && was.key === key
            ? was
            : { path: file.path, key, line: (removed ? row.old : row.new) ?? 0, removed, quote: row.text, text: "" },
        );
        setToast(null);
      },
      editDraft: (text) => setDraft((was) => (was ? { ...was, text } : was)),
      saveDraft() {
        const writing = latest.current.draft;
        if (!writing || !writing.text.trim()) return;
        const { editing, ...comment } = writing;
        const text = comment.text.trim();
        if (editing != null) setComments((was) => was.map((c) => (c.id === editing ? { ...c, text } : c)));
        else setComments((was) => [...was, { ...comment, text, id: nextId.current++ }]);
        setDraft(null);
      },
      cancelDraft: () => setDraft(null),
      removeComment: (id) => setComments((was) => was.filter((c) => c.id !== id)),
    }),
    [],
  );

  const galleryActions = useMemo<GalleryActions>(
    () => ({
      open: actions.open,
      appFor: actions.appFor,
      reveal: actions.reveal,
      copy: actions.copy,
      ask: actions.ask,
      openGap: actions.openGap,
      startComment: actions.startComment,
      startQuote(file, row, quote, pick) {
        const removed = row.new == null;
        const key = `${pick.block}~${pick.nth}~${quote.slice(0, 40)}`;
        setDraft((was) =>
          was && was.path === file.path && was.key === key
            ? was
            : { path: file.path, key, line: (removed ? row.old : row.new) ?? 0, removed, quote, text: "", pick },
        );
        setToast(null);
      },
      editComment(id) {
        const comment = latest.current.comments.find((c) => c.id === id);
        if (!comment) return;
        const { id: editing, ...rest } = comment;
        setDraft({ ...rest, editing });
        setToast(null);
      },
      startSpot(file, spot) {
        const key = spotKey(spot);
        // A comment half written on this file stays; otherwise the new spot starts one.
        setDraft((was) =>
          was && was.path === file.path && was.text.trim()
            ? was
            : { path: file.path, key, line: 0, removed: false, quote: "", text: "", spot },
        );
        setToast(null);
      },
      editDraft: actions.editDraft,
      saveDraft: actions.saveDraft,
      cancelDraft: actions.cancelDraft,
      removeComment: actions.removeComment,
    }),
    [actions],
  );

  // Menus close on a click anywhere else, or on Escape; Escape also leaves the wide review.
  useEffect(() => {
    // The jump list and the wide review's list share one search; closing the jump list clears it.
    const closeJump = () => {
      if (!latest.current.jumpOpen) return;
      setJumpOpen(false);
      setQuery("");
    };
    const onDown = (event: MouseEvent) => {
      const target = event.target instanceof Element ? event.target : null;
      if (!target?.closest(".rv-menu, [data-menu-toggle]")) setMenuFor(null);
      if (!target?.closest(".rv-jump, [data-jump-toggle]")) closeJump();
    };
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || event.defaultPrevented || latest.current.draft) return;
      setMenuFor(null);
      closeJump();
      if (latest.current.props.wide) latest.current.props.onWide?.(false);
    };
    // On the way down, as the span menu's.
    document.addEventListener("mousedown", onDown, true);
    window.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", onDown, true);
      window.removeEventListener("keydown", onKey);
    };
  }, []);

  // The file at the top of the scroll, to mark in the wide review's list.
  useEffect(() => {
    const box = scroller.current;
    if (!box || !wide) return;
    let frame = 0;
    const onScroll = () => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(() => {
        const top = box.getBoundingClientRect().top + 8;
        const cards = Array.from(box.querySelectorAll<HTMLElement>(".rv-file"));
        const first = cards.find((card) => card.getBoundingClientRect().bottom > top);
        setCurrent(first?.dataset.path ?? null);
      });
    };
    onScroll();
    box.addEventListener("scroll", onScroll, { passive: true });
    return () => {
      cancelAnimationFrame(frame);
      box.removeEventListener("scroll", onScroll);
    };
  }, [wide, files]);

  // Marks the header stuck at the top of the list, after every redraw and while scrolling. The
  // list is a new element when the review widens, so this subscribes again each time.
  useEffect(() => {
    const box = scroller.current;
    if (!box) return;
    let frame = 0;
    const onScroll = () => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(() => markStuck(box));
    };
    markStuck(box);
    box.addEventListener("scroll", onScroll, { passive: true });
    return () => {
      cancelAnimationFrame(frame);
      box.removeEventListener("scroll", onScroll);
    };
  });

  useEffect(() => {
    if (!toast) return;
    const timer = window.setTimeout(() => setToast(null), toast.act ? 6000 : 4000);
    return () => window.clearTimeout(timer);
  }, [toast]);

  function goTo(path: string) {
    setJumpOpen(false);
    setQuery("");
    setToggled((was) => ({ ...was, [path]: true }));
    setCurrent(path);
    requestAnimationFrame(() => scrollListTo(`[data-path="${CSS.escape(path)}"]`));
  }

  /** Opens a folder of packages and brings its row into view, from the count bar or the file list. */
  function openGroup(path: string) {
    setJumpOpen(false);
    setQuery("");
    setGroupsOpen((was) => ({ ...was, [path]: true }));
    requestAnimationFrame(() => scrollListTo(`[data-group="${CSS.escape(path)}"]`));
  }

  /** Scrolls the list alone so what `selector` finds sits at its top. Not scrollIntoView: that
   * scrolls every box around it too, and the card, which hides its overflow, would slide. */
  function scrollListTo(selector: string) {
    const list = scroller.current;
    const target = list?.querySelector(selector);
    if (!list || !target) return;
    list.scrollTop += target.getBoundingClientRect().top - list.getBoundingClientRect().top;
  }

  /** Reads an opened package's files, keeping what it showed until they arrive. */
  const loadPackage = useCallback(
    (folder: PackageFolder, pkg: InstalledPackage) => {
      const key = pkgKey(folder.path, pkg.name);
      setPkgs((was) => ({ ...was, [key]: { ...was[key], count: pkg.files, error: undefined } }));
      api.reviewPackage(projectId, folder.path, pkg.name).then(
        (got) =>
          setPkgs((was) =>
            key in was ? { ...was, [key]: { count: pkg.files, files: got.files.map(normalize), more: got.more } } : was,
          ),
        (err) => setPkgs((was) => (key in was ? { ...was, [key]: { count: pkg.files, error: message(err) } } : was)),
      );
    },
    [projectId],
  );

  function togglePackage(folder: PackageFolder, pkg: InstalledPackage) {
    const key = pkgKey(folder.path, pkg.name);
    if (pkgs[key]) setPkgs(({ [key]: _closed, ...rest }) => rest);
    else loadPackage(folder, pkg);
  }

  // An open package whose files changed (an agent installing more) is read again.
  useEffect(() => {
    for (const folder of packages) {
      for (const pkg of folder.packages) {
        const load = latest.current.pkgs[pkgKey(folder.path, pkg.name)];
        if (load && load.count !== pkg.files) loadPackage(folder, pkg);
      }
    }
  }, [packages, loadPackage]);

  function revealFolder(path: string) {
    setMenuFor(null);
    const root = (props.projectPath ?? "").replace(/\/+$/, "");
    if (root) api.revealFile(`${root}/${path.replace(/\/+$/, "")}`).catch(() => {});
  }

  function pickLayout(next: "unified" | "split") {
    setLayout(next);
    store(LAYOUT, next);
    // A narrow panel has no room for two columns: the wide review opens for them.
    if (next === "split" && !wide && !roomy) props.onWide?.(true);
  }

  function toggleWrap() {
    setWrap((was) => {
      store(WRAP, was ? "off" : "on");
      return !was;
    });
  }

  const anyOpen = deck.some(isOpen);
  function foldAll() {
    setToggled(Object.fromEntries(deck.map((f) => [f.path, !anyOpen])));
  }

  async function send() {
    if (comments.length === 0 || !props.onSendComments) return;
    setSending(true);
    try {
      const ok = await props.onSendComments(commentsMessage(comments));
      if (ok) {
        setToast(`Sent ${plural(comments.length, "comment")} ${props.target ? `to ${props.target}` : "to the agent"}.`);
        setComments([]);
        setDraft(null);
      }
    } finally {
      setSending(false);
    }
  }

  const added = deck.reduce((sum, f) => sum + f.added, 0);
  const removed = deck.reduce((sum, f) => sum + f.removed, 0);
  const commentsByPath = useMemo(() => {
    const map: Record<string, Comment[]> = {};
    for (const c of comments) (map[c.path] ??= []).push(c);
    return map;
  }, [comments]);

  const needle = query.trim().toLowerCase();
  const listed = needle ? deck.filter((f) => f.path.toLowerCase().includes(needle)) : deck;
  const folders: { name: string; files: ChangedFile[] }[] = [];
  for (const file of listed) {
    const name = folderOf(file.path) || "Project folder";
    const last = folders[folders.length - 1];
    if (last && last.name === name) last.files.push(file);
    else folders.push({ name, files: [file] });
  }
  const listedPackages = needle
    ? packages.filter(
        (folder) =>
          folder.path.toLowerCase().includes(needle) || folder.packages.some((p) => p.name.toLowerCase().includes(needle)),
      )
    : packages;

  const list = (
    <>
      {folders.map((folder) => (
        <div key={folder.name}>
          <p className="rv-folder" title={folder.name}>
            <Icon name="folder" small />
            {folder.name}
          </p>
          {folder.files.map((file) => {
            const count = commentsByPath[file.path]?.length ?? 0;
            return (
              <button
                key={file.path}
                type="button"
                className="rv-tree-file"
                aria-current={wide && current === file.path}
                title={file.path}
                onClick={() => goTo(file.path)}
              >
                <StatusMark status={file.status} />
                <span className="rv-tree-name">{nameOf(file.path)}</span>
                {count > 0 && (
                  <span className="rv-count" title={plural(count, "comment")}>
                    <Icon name="comment" small />
                    {count}
                  </span>
                )}
                <Counts added={file.added} removed={file.removed} />
              </button>
            );
          })}
        </div>
      ))}
      {listedPackages.length > 0 && (
        <div className="rv-tree-packages">
          <p className="rv-folder">
            <Icon name="box" small />
            Installed packages
          </p>
          {listedPackages.map((folder) => (
            <button
              key={folder.path}
              type="button"
              className="rv-tree-file"
              title={folder.path}
              onClick={() => openGroup(folder.path)}
            >
              <Icon name="box" small />
              <span className="rv-tree-name">{folder.path}</span>
              <span className="rv-pkg-files">
                {folder.capped ? `${count(folder.files)}+ files` : counted(folder.files, "file")}
              </span>
              {folder.added != null && <Counts added={folder.added} removed={0} />}
            </button>
          ))}
        </div>
      )}
      {folders.length === 0 && listedPackages.length === 0 && <p className="rv-note">No matching files.</p>}
    </>
  );

  const find = (
    <label className="rv-find">
      <Icon name="search" small />
      <input
        type="text"
        value={query}
        placeholder={`Find in ${plural(deck.length, "changed file")}`}
        aria-label="Find a changed file"
        autoFocus={!wide}
        onChange={(event) => setQuery(event.target.value)}
        onKeyDown={(event) => {
          if (event.key !== "Enter") return;
          if (listed[0]) goTo(listed[0].path);
          else if (listedPackages[0]) openGroup(listedPackages[0].path);
        }}
      />
    </label>
  );

  const layoutSwitch = (
    <span className="rv-seg" role="group" aria-label="Diff layout">
      <button type="button" aria-pressed={!split} title="One column" onClick={() => pickLayout("unified")}>
        <Icon name="rows" small />
        {wide && <span className="rv-seg-label">One column</span>}
      </button>
      <button
        type="button"
        aria-pressed={split}
        title={wide || roomy ? "Side by side" : "Side by side opens the wide review"}
        onClick={() => pickLayout("split")}
      >
        <Icon name="columns" small />
        {wide && <span className="rv-seg-label">Side by side</span>}
      </button>
    </span>
  );

  const wrapButton = (
    <button
      type="button"
      className="mini"
      aria-pressed={wrap}
      aria-label="Wrap long lines"
      title={wrap ? "Stop wrapping long lines" : "Wrap long lines"}
      onClick={toggleWrap}
    >
      <Icon name="wrap" small />
    </button>
  );

  const ownTitlebar = document.documentElement.dataset.titlebar === "own";
  const closeButton = (
    <button type="button" className="mini rv-close" aria-label="Close review" title="Close" onClick={onClose}>
      <Icon name="close" small />
    </button>
  );

  const hasFiles = files.length > 0;
  const hasChanges = hasFiles || packages.length > 0;
  /** The gallery's shelves are in view, not one file opened from them. */
  const shelvesShown = (hasChanges || folderMode) && side === "media" && !viewed;
  const shelvesLatest = useRef(shelvesShown);
  shelvesLatest.current = shelvesShown;

  // ⌘F finds in the gallery while its shelves are in view, unless you are typing somewhere else.
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      const held = isMac ? event.metaKey && !event.ctrlKey : event.ctrlKey && !event.metaKey;
      if (!held || event.altKey || event.shiftKey || event.key.toLowerCase() !== "f" || !shelvesLatest.current) return;
      const target = event.target instanceof Element ? event.target : null;
      if (target?.closest("input, textarea, [contenteditable]") && !target.closest(".review")) return;
      event.preventDefault();
      setFinding(true);
      requestAnimationFrame(() => findField.current?.select());
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);
  let notice = null;
  if (review === null) notice = "Checking for changes…";
  else if (!review.isRepo && !folderMode) notice = "This folder is not a git repository, so there are no changes to review.";
  // Nothing to review in a repository: one quiet line, the branch beside it.
  const clean = review !== null && review.isRepo && !hasChanges;

  function cardFor(file: ChangedFile, open: boolean) {
    const version = signature(file);
    return (
      <FileCard
        key={file.path}
        file={file}
        projectId={projectId}
        open={open}
        split={split}
        showAll={showAll[file.path] ?? false}
        revealed={revealed[version]}
        loadingGap={loadingGap && loadingGap.version === version ? loadingGap.from : null}
        gapError={gapErrors[version]}
        mode={modes[file.path] ?? (file.status === "added" ? "picture" : "source")}
        menuOpen={menuFor === file.path}
        copied={copied === file.path}
        comments={commentsByPath[file.path]}
        draft={draft && draft.path === file.path ? draft : null}
        actions={actions}
        whole={whole[file.path] ?? false}
      />
    );
  }

  /** One package in an opened folder of packages; opened, its files as one-line rows that open as cards. */
  function packageRow(folder: PackageFolder, pkg: InstalledPackage) {
    const key = pkgKey(folder.path, pkg.name);
    const load = pkgs[key];
    return (
      <div key={key} className="rv-pkg-item">
        <button
          type="button"
          className={load ? "rv-pkg open" : "rv-pkg"}
          aria-expanded={Boolean(load)}
          onClick={() => togglePackage(folder, pkg)}
        >
          <Icon name="right" small />
          <span className="rv-pkg-name">{pkg.name}</span>
          {pkg.version && <span className="rv-pkg-version">{pkg.version}</span>}
          <span className="rv-gap-fill" />
          <span className="rv-pkg-files">{counted(pkg.files, "file")}</span>
          {pkg.added != null && <Counts added={pkg.added} removed={0} />}
        </button>
        {load && (
          <div className="rv-pkg-body">
            {!load.files && !load.error && <p className="rv-group-note">Reading its files…</p>}
            {load.error && <p className="rv-group-note">Could not read its files: {load.error}</p>}
            {load.files?.map((file) =>
              pkgCards[file.path] ? (
                cardFor(file, true)
              ) : (
                <button
                  key={file.path}
                  type="button"
                  className="rv-pkg-file"
                  title={file.path}
                  onClick={() => setPkgCards((was) => ({ ...was, [file.path]: true }))}
                >
                  <StatusMark status={file.status} />
                  <span className="rv-pkg-fname">{nameOf(file.path)}</span>
                  <span className="rv-pkg-dir">{packageDir(file.path, folder.path)}</span>
                  <Counts added={file.added} removed={file.removed} />
                </button>
              ),
            )}
            {Boolean(load.more) && (
              <p className="rv-group-note">
                {counted(load.more ?? 0, "more file")} in {pkg.name} {load.more === 1 ? "isn’t" : "aren’t"} shown.
              </p>
            )}
          </div>
        )}
      </div>
    );
  }

  const left = review?.more;
  const moreLine = left && left.count > 0 && (
    <div className="rv-more">
      <span>
        {counted(left.count, "more new file")}
        {left.folder ? ` in ${left.folder}` : ""} {left.count === 1 ? "isn’t" : "aren’t"} shown.
      </span>
      {props.onMore && (
        <button type="button" className="pill" onClick={props.onMore}>
          Show {count(Math.min(left.count, NEW_FILES_AT_ONCE))} more
        </button>
      )}
    </div>
  );

  // Each folder of installed packages: one row after the project's own files, folded.
  const groups = packages.map((folder) => {
    const name = folder.path.replace(/\/+$/, "");
    const open = !folder.capped && (groupsOpen[folder.path] ?? false);
    const menuOpen = menuFor === folder.path;
    return (
      <section
        key={folder.path}
        className={open ? "rv-file rv-group open" : "rv-file rv-group"}
        data-group={folder.path}
        aria-label={`Installed packages in ${name}`}
      >
        <div className={menuOpen ? "rv-fhead menu-open" : "rv-fhead"}>
          {folder.capped ? (
            <span className="rv-group-pad" />
          ) : (
            <button
              type="button"
              className="mini rv-chev"
              aria-expanded={open}
              aria-label={`${open ? "Fold" : "Unfold"} ${name}`}
              title={open ? "Fold" : "Unfold"}
              onClick={() => setGroupsOpen((was) => ({ ...was, [folder.path]: !open }))}
            >
              <Icon name="right" small />
            </button>
          )}
          <span className="rv-badge packages" role="img" aria-label="Packages" title="Packages">
            <Icon name="box" small />
          </span>
          <span className="rv-name" title={folder.path}>
            {folder.path}
          </span>
          <span className="rv-group-sum">{groupSummary(folder)}</span>
          {folder.added != null && <Counts added={folder.added} removed={0} />}
          <button
            type="button"
            className="mini"
            aria-haspopup="menu"
            aria-expanded={menuOpen}
            aria-label={`More for ${name}`}
            title="More"
            data-menu-toggle
            onClick={() => actions.menu(menuOpen ? null : folder.path)}
          >
            <Icon name="more" small />
          </button>
          {menuOpen && (
            <CardMenu label={name}>
              <button type="button" role="menuitem" className="rv-item" onClick={() => revealFolder(folder.path)}>
                <Icon name="folder" />
                Show in {FILES}
              </button>
              <button type="button" role="menuitem" className="rv-item" onClick={() => actions.copy(folder.path)}>
                <Icon name={copied === folder.path ? "check" : "copy"} />
                {copied === folder.path ? "Copied" : "Copy path"}
              </button>
            </CardMenu>
          )}
        </div>
        {folder.capped && (
          <p className="rv-group-note">
            Too many to list, so none are shown here. Ruddy stopped counting at {count(folder.files)}. To leave them out
            for good, add {folder.path} to .gitignore.
          </p>
        )}
        {open && (
          <div className="rv-group-body">
            {folder.packages.map((pkg) => packageRow(folder, pkg))}
            <p className="rv-group-note">
              Folded because {name} holds installed packages. A package’s files are read when you open it.
            </p>
          </div>
        )}
      </section>
    );
  });

  const packagesLink = packages.length > 0 && (
    <button type="button" className="rv-link" onClick={() => openGroup(packages[0].path)}>
      {packageWords(packages, hasFiles)}
    </button>
  );

  const cards =
    folderMode && media.length === 0 ? (
      <div className="gl-scroll">
        <p className="gl-none">No files</p>
      </div>
    ) : side === "media" ? (
      <Gallery
        files={media}
        projectId={projectId}
        viewing={viewed}
        onView={setViewing}
        comments={comments}
        draft={draft}
        copied={copied}
        revealed={revealed}
        actions={galleryActions}
        query={mediaQuery}
        sortBy={mediaSort}
        noGit={folderMode}
      />
    ) : (
      <div className={wrap ? "rv-scroll wrap" : "rv-scroll"} ref={scrollerEdges}>
        {notice && <p className="rv-note">{notice}</p>}
        {clean && (
          <p className="rv-clean" role="status" title="No changes since the last commit">
            <Icon name="check" small />
            <span>All committed</span>
            {review.branch && <span className="rv-clean-branch">{review.branch}</span>}
          </p>
        )}
        {deck.map((file) => cardFor(file, isOpen(file)))}
        {moreLine}
        {groups}
      </div>
    );

  /** A folder without git: how far back the gallery looks, with each span's count. */
  const spanName = (id: SpanId) => (id === "today" ? dayName : (SPANS.find((s) => s.id === id)?.name ?? ""));
  const older = review?.more?.count ?? 0;
  const spanChip = folderMode && (
    <span className="rv-span">
      <button
        type="button"
        className="rv-chip"
        aria-haspopup="menu"
        aria-expanded={spanOpen}
        title={`This folder has no git: its pictures, sound, video and writing by when each changed${
          older > 0 ? `. ${count(older)} older ${older === 1 ? "file isn’t" : "files aren’t"} listed` : ""
        }`}
        onClick={() => setSpanOpen(!spanOpen)}
      >
        <Icon name="clock" small />
        <span className="rv-span-name">{spanName(span)}</span>
        <span className="gl-n">{(spanCount[span] ?? 0).toLocaleString()}</span>
        <Icon name="down" small />
      </button>
      {spanOpen && (
        <div className="rv-pop rv-menu rv-span-menu" role="menu" aria-label="Since" data-tauri-drag-region="false">
          {SPANS.filter((each) => spanCount[each.id] != null).map((each) => (
            <button
              key={each.id}
              type="button"
              role="menuitemradio"
              aria-checked={each.id === span}
              className="rv-item"
              title={each.id === "turn" ? "Changed since this thread’s latest turn began" : undefined}
              onClick={() => pickSpan(each.id)}
            >
              <span className="rv-span-tick">{each.id === span && <Icon name="check" small />}</span>
              {spanName(each.id)}
              <span className="rv-span-n">{(spanCount[each.id] ?? 0).toLocaleString()}</span>
            </button>
          ))}
        </div>
      )}
    </span>
  );

  /** Media | Code, when a turn changed both: each with its count. */
  const sideSwitch = both && (
    <span className="gl-switch" role="group" aria-label="Show">
      <button
        type="button"
        aria-pressed={side === "media"}
        title={`Media: ${plural(media.length, "file")}`}
        onClick={() => pickSide("media")}
      >
        <Icon name="image" small />
        <span className="gl-word">Media</span>
        <span className="gl-n">{media.length}</span>
      </button>
      <button
        type="button"
        aria-pressed={side === "code"}
        title={`Code: ${plural(code.length, "file")}`}
        onClick={() => pickSide("code")}
      >
        <Icon name="code" small />
        <span className="gl-word">Code</span>
        <span className="gl-n">{code.length}</span>
      </button>
    </span>
  );

  /** The gallery's search field: Enter opens the first file found, Esc puts the search away. */
  const mediaFind = (
    <label className="rv-find gl-find">
      <Icon name="search" small />
      <input
        ref={findField}
        type="text"
        value={mediaQuery}
        placeholder={`Find in ${plural(media.length, "file")}`}
        aria-label="Find media"
        autoFocus
        onChange={(event) => setMediaQuery(event.target.value)}
        onKeyDown={(event) => {
          if (event.key === "Escape") {
            event.preventDefault();
            stopFinding();
          } else if (event.key === "Enter") {
            const first = shelvesOf(media, wordsOf(mediaQuery), mediaSort)[0]?.files[0];
            if (first) setViewing(first.path);
          }
        }}
      />
      <button type="button" className="gl-clear" aria-label="Stop finding" title="Close  Esc" onClick={stopFinding}>
        <Icon name="close" small />
      </button>
    </label>
  );

  const sortPills = (
    <div className="gl-sorts" role="group" aria-label="Sort">
      <SortGlyph />
      {MEDIA_SORTS.map((each) => (
        <button key={each.by} type="button" aria-pressed={mediaSort === each.by} onClick={() => sortGallery(each.by)}>
          {each.name}
        </button>
      ))}
    </div>
  );

  const findButton = (
    <button
      type="button"
      className={mediaSort === firstSort ? "mini" : "mini gl-sorted"}
      aria-label="Find and sort"
      title={`Find and sort  ${keys("⌘F")}`}
      onClick={() => setFinding(true)}
    >
      <Icon name="search" small />
    </button>
  );

  const wideButton = (
    <button
      type="button"
      className="mini"
      aria-label="Open the wide review"
      title={side === "media" ? "Wide review" : "Wide review: the files beside the changes"}
      onClick={() => props.onWide?.(true)}
    >
      <Icon name="expand" small />
    </button>
  );

  const toastNote = toast && (
    <div className="rv-toast" role="status">
      <Icon name="check" small />
      {toast.words}
      {toast.act && (
        <button
          type="button"
          className="rv-toast-act"
          onClick={() => {
            toast.act?.run();
            setToast(null);
          }}
        >
          {toast.act.name}
        </button>
      )}
    </div>
  );

  const tray = comments.length > 0 && (
    <div className="rv-tray" role="region" aria-label="Comments to send">
      <Icon name="comment" />
      <span title={`Sent to ${props.target ?? "the thread Ruddy picks"} as one message, with where each one is`}>
        <strong>{plural(comments.length, "comment")}</strong>
      </span>
      <button type="button" className="pill" onClick={() => setComments([])} disabled={sending}>
        Discard
      </button>
      <button
        type="button"
        className="pill primary"
        onClick={() => void send()}
        disabled={sending || !props.onSendComments}
      >
        {sending ? "Sending…" : "Send"}
      </button>
    </div>
  );

  const branchState = review?.state;
  /** The foot shows while there is something to commit, push, open or undo. */
  const footWanted =
    !!review?.isRepo &&
    ((review.files?.length ?? 0) > 0 ||
      (branchState?.ahead ?? 0) > 0 ||
      (!!review.branch && review.branch !== (branchState?.main ?? "main") && !!branchState?.upstream));
  const foot =
    review && props.commit && footWanted ? (
      <CommitFoot
        projectId={projectId}
        review={review}
        files={files}
        packages={packages}
        ours={props.commit.ours}
        oursName={props.commit.oursName}
        target={props.commit.target}
        about={props.commit.about}
        onSend={props.commit.onSend}
        onView={props.commit.onView}
        onRefresh={() => props.onRefresh?.()}
        onToast={setToast}
      />
    ) : null;

  if (wide) {
    const totals = hasFiles && !folderMode && (side === "code" || !both) && (
      <span className="rv-totals">
        {plural(deck.length, "file")}
        {side === "code" && (
          <>
            {" · "}
            <Counts added={added} removed={removed} />
          </>
        )}
      </span>
    );
    return (
      <aside className="col review wide" aria-label="Review changes" ref={panel}>
        <ResizeHandle panel={REVIEW} edge="left" label="Resize review" showing={props.showing} />
        <div className="rv-head" data-tauri-drag-region="deep">
          <button
            type="button"
            className="rv-chip rv-back"
            onClick={() => props.onWide?.(false)}
            title="Back to the conversation  Esc"
          >
            <Icon name="back" small />
            <span className="rv-back-word">Conversation</span>
          </button>
          <h2>Review</h2>
          {sideSwitch}
          {spanChip}
          {(totals || (side === "code" && packagesLink)) && (
            <span className="rv-extra">
              {totals}
              {side === "code" && packagesLink}
            </span>
          )}
          <span className="rv-head-tools" role="group" aria-label="Review tools">
            {side === "code" && wrapButton}
            {side === "code" && layoutSwitch}
            {side === "code" && hasFiles && (
              <button type="button" className="rv-text-btn" onClick={foldAll}>
                {anyOpen ? "Fold all" : "Unfold all"}
              </button>
            )}
            {shelvesShown && !finding && findButton}
            <button
              type="button"
              className="mini"
              aria-label="Back to the side panel"
              title="Back to the side panel"
              onClick={() => props.onWide?.(false)}
            >
              <Icon name="shrink" small />
            </button>
            {/* On Windows the window's own Close is right beside it: the two ways back are enough there. */}
            {!ownTitlebar && closeButton}
          </span>
        </div>
        <div className="rv-main">
          {hasChanges && side === "code" && (
            <nav className="rv-tree" aria-label="Changed files">
              {find}
              {list}
            </nav>
          )}
          <div className="rv-files">
            {shelvesShown && finding && (
              <div className="gl-findbar">
                {mediaFind}
                {sortPills}
              </div>
            )}
            {cards}
            {tray}
            {toastNote}
          </div>
        </div>
      </aside>
    );
  }

  return (
    <aside className="col review" aria-label="Review changes" ref={panel}>
      <ResizeHandle panel={REVIEW} edge="left" label="Resize review" showing={props.showing} />
      <div className="rv-head" data-tauri-drag-region="deep">
        {props.lead ?? <h2>Review</h2>}
        {props.tail === undefined ? closeButton : props.tail}
      </div>
      {shelvesShown && (
        <div className="rv-sub">
          {finding
            ? mediaFind
            : sideSwitch || spanChip || (
                <span className="gl-total" title={plural(media.length, "file")}>
                  <Icon name="image" small />
                  {plural(media.length, "file")}
                </span>
              )}
          <span className="rv-tools">
            {!finding && findButton}
            {wideButton}
          </span>
        </div>
      )}
      {shelvesShown && finding && sortPills}
      {hasChanges && side === "code" && (
        <div className="rv-sub code">
          {sideSwitch}
          {hasFiles && (
            <button
              type="button"
              className="rv-chip"
              aria-haspopup="dialog"
              aria-expanded={jumpOpen}
              aria-label={both ? "Go to a file" : plural(deck.length, "file")}
              title={both ? "Go to a file" : plural(deck.length, "file")}
              data-jump-toggle
              onClick={() => {
                if (jumpOpen) setQuery("");
                setJumpOpen(!jumpOpen);
              }}
            >
              <Icon name="file" small />
              {!both && deck.length.toLocaleString()}
              {!both && <span className="rv-chip-word">{deck.length === 1 ? " file" : " files"}</span>}
              <Icon name="down" small />
            </button>
          )}
          {(hasFiles || packagesLink) && (
            <span className="rv-extra">
              {hasFiles && <Counts added={added} removed={removed} />}
              {packagesLink}
            </span>
          )}
          <span className="rv-tools" role="group" aria-label="Diff tools">
            {wrapButton}
            <button
              type="button"
              className="mini"
              aria-pressed={split}
              aria-label="Side by side"
              title={roomy ? "Side by side" : "Side by side opens the wide review"}
              onClick={() => pickLayout(split ? "unified" : "split")}
            >
              <Icon name="columns" small />
            </button>
            {hasFiles && (
              <button
                type="button"
                className="mini"
                aria-label={anyOpen ? "Fold all" : "Unfold all"}
                title={anyOpen ? "Fold all" : "Unfold all"}
                onClick={foldAll}
              >
                <Icon name={anyOpen ? "fold" : "unfold"} small />
              </button>
            )}
            {wideButton}
          </span>
        </div>
      )}
      <div className="rv-files">
        {cards}
        {toastNote}
      </div>
      {/* The commit foot sits under the code. With only media changed, it sits under the gallery. */}
      {tray || ((!hasChanges || side === "code" || code.length === 0) && foot)}
      {jumpOpen && (
        <div className="rv-pop rv-jump" role="dialog" aria-label="Go to a changed file">
          {find}
          <div className="rv-jump-list">{list}</div>
        </div>
      )}
    </aside>
  );
}
