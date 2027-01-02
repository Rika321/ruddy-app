// A file drawn in the Page tab by Ruddy itself: a document, code, a picture, a player or a PDF,
// from this computer or from what a sent message carried. Nothing of it runs, and no native view
// is laid over it.

import { memo, useDeferredValue, useEffect, useMemo, useRef, useState } from "react";
import type { CSSProperties, RefObject } from "react";
import { api } from "../lib/api";
import type { PreviewFile } from "../lib/api";
import { fromBase64, lines, textSize } from "../lib/attachments";
import type { Token } from "../lib/diff";
import { keptOf } from "../lib/kept";
import { carriedItem, handoffOf, mayBeClear, openLightbox, playbackOf, setHandoff, takeHandoff } from "../lib/lightbox";
import type { LightboxItem } from "../lib/lightbox";
import { LinkFolderContext, linkAppOf, openOutside, revealOutside } from "../lib/links";
import type { LinkApp } from "../lib/links";
import { MediaScopeContext, describeMedia } from "../lib/media";
import type { Measured, MediaKind } from "../lib/media";
import { justAsked, keyOf, onShowPage, sourceOf } from "../lib/pages";
import type { PreviewTarget } from "../lib/pages";
import { FILES } from "../lib/platform";
import { codeLines, documentText, previewKind } from "../lib/preview";
import type { Project } from "../lib/types";
import { CopyButton } from "./CopyButton";
import { Icon } from "./Icon";
import { Markdown } from "./Markdown";
import { ZoomStage } from "./MediaLightbox";
import { CopyPicture } from "./Pictures";
import { VideoPlayer } from "./VideoPlayer";
import { playAlone } from "./reviewBits";
import "../paste.css";

/** What there is to draw, wherever it came from. */
interface Loaded {
  name: string;
  kind: PreviewFile["kind"];
  /** Where a picture, a player or a PDF loads from. */
  url: string | null;
  text: string | null;
  mediaType: string;
  bytes: number;
  refused: PreviewFile["refused"];
  /** The file it is, links followed. Null for what a message carried inside it. */
  file: PreviewFile | null;
}

/** A Markdown file longer than this opens as its source: drawing it would hold up the window. */
const LONG_DOCUMENT = 200_000;
/** Lines drawn together; ones out of sight are laid out only when scrolled to. */
const CHUNK = 200;

function ofFile(file: PreviewFile): Loaded {
  const { name, kind, text, bytes, refused } = file;
  const url = kind === "text" || kind === "none" ? null : api.previewUrl(file);
  return { name, kind, url, text, mediaType: file.mediaType ?? "", bytes, refused, file };
}

async function load(target: PreviewTarget): Promise<Loaded> {
  if (target.kind === "preview" || target.type === "file") return ofFile(await api.previewFile(sourceOf(target)));
  const carried = (await keptOf(target.messageId))[target.index];
  if (!carried) throw "What this message carried is no longer kept.";
  const { name, kind, mediaType, data } = carried;
  if (kind === "text") return { name, kind, url: null, text: data, mediaType, bytes: 0, refused: null, file: null };
  const bytes = fromBase64(data);
  const url = URL.createObjectURL(new Blob([bytes], { type: mediaType }));
  return { name, kind: kind === "image" ? "image" : "pdf", url, text: null, mediaType, bytes: bytes.length, refused: null, file: null };
}

function letGo(shown: Loaded | null) {
  if (shown?.url && !shown.file) URL.revokeObjectURL(shown.url);
}

export interface Preview {
  target: PreviewTarget | null;
  shown: Loaded | null;
  /** Why there is nothing to draw. */
  error: string | null;
  app: LinkApp | null;
  /** The video that is drawn, which Pop out takes the place from. */
  video: RefObject<HTMLVideoElement | null>;
  measured: Measured;
  onMeasured(found: Measured): void;
  /** The picture, video or sound would not load. */
  broken: boolean;
  onBroken(): void;
  document: boolean;
  /** A document as it is written, not as it reads. */
  source: boolean;
  onSource(source: boolean): void;
}

/** Reads the file the Page tab shows, and again when it changes on disk. */
export function usePreview(target: PreviewTarget | null, projectId: string): Preview {
  const key = target ? keyOf(target) : "";
  const [found, setFound] = useState<{ key: string; shown: Loaded | null; error: string | null }>({ key: "", shown: null, error: null });
  const [app, setApp] = useState<{ path: string; app: LinkApp } | null>(null);
  const [sources, setSources] = useState<Record<string, boolean>>({});
  const [measured, setMeasured] = useState<{ url: string | null; found: Measured }>({ url: null, found: {} });
  const [broken, setBroken] = useState<string | null>(null);
  const video = useRef<HTMLVideoElement>(null);

  useEffect(() => {
    if (!target) return;
    let wanted = true;
    let last: Loaded | null = null;
    let timer: number | undefined;
    const read = () =>
      load(target).then(
        (shown) => {
          if (!wanted) return letGo(shown);
          const same = last?.file && shown.file && last.file.modified === shown.file.modified && last.bytes === shown.bytes;
          if (same) return;
          last = shown;
          setFound({ key, shown, error: null });
        },
        (err) => {
          if (!wanted) return;
          last = null;
          setFound({ key, shown: null, error: typeof err === "string" ? err : "It could not be read." });
        },
      );
    void read();
    // What a message carried inside it never changes. A file may: the agent writes it again, or you
    // do in another app, and come back.
    const onDisk = target.kind === "preview" || target.type === "file";
    const again = () => {
      timer ??= window.setTimeout(() => {
        timer = undefined;
        void read();
      }, 600);
    };
    const offFiles = onDisk ? api.onFiles((id) => id === projectId && again()) : null;
    if (onDisk) window.addEventListener("focus", again);
    return () => {
      wanted = false;
      window.clearTimeout(timer);
      offFiles?.();
      window.removeEventListener("focus", again);
      letGo(last);
    };
    // `target` is read through `key`: a new object for the same file is not a new file.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key, projectId]);

  // Until the new file is read, the one before it is not shown under its name.
  const shown = found.key === key ? found.shown : null;
  const path = shown?.file?.path;
  useEffect(() => {
    if (!path) return;
    let wanted = true;
    void linkAppOf(path).then((answer) => {
      if (wanted && answer) setApp({ path, app: answer });
    });
    return () => {
      wanted = false;
    };
  }, [path]);

  return {
    target,
    shown,
    error: found.key === key ? found.error : null,
    app: path && app?.path === path ? app.app : null,
    video,
    measured: shown && measured.url === shown.url ? measured.found : {},
    onMeasured: (next) => setMeasured({ url: shown?.url ?? null, found: next }),
    broken: Boolean(shown?.url && broken === shown.url),
    onBroken: () => setBroken(shown?.url ?? null),
    document: shown?.kind === "text" && previewKind(shown.name) === "markdown",
    source: sources[key] ?? (shown?.text?.length ?? 0) > LONG_DOCUMENT,
    onSource: (source) => setSources((was) => ({ ...was, [key]: source })),
  };
}

/** `120 lines · 4.1 KB`, `1920 × 1080 · PNG · 2.0 MB`, `PDF · 340 KB`. */
function about({ shown, measured }: Preview): string {
  if (!shown) return "";
  if (shown.text !== null) return `${lines(shown.text)} · ${textSize(shown.text)}`;
  const { name, mediaType, bytes } = shown;
  const words = describeMedia({ name, path: name, kind: shown.kind as MediaKind, mediaType, bytes, modified: 0 }, measured);
  return shown.kind === "pdf" ? `PDF · ${words}` : words;
}

/** What opens it outside Ruddy, or null when macOS has nothing that would. A PDF always has the way out. */
function openLabel({ app, shown }: Preview): string | null {
  if (app?.opens && app.app) return `Open in ${app.app}`;
  return !app || shown?.kind === "pdf" ? "Open in its app" : null;
}

interface PartProps {
  preview: Preview;
  onError(message: string): void;
}

/** Opens the picture or the video over the window. The video goes on from where it is, and stops here. */
function popOut({ target, shown, measured, video }: Preview, pressed: HTMLElement) {
  if (!target || !shown?.url) return;
  const item: LightboxItem =
    target.kind === "attachment" && !shown.file
      ? carriedItem(target)
      : { key: keyOf(target), kind: shown.kind === "video" ? "video" : "image", name: shown.name, source: shown.url, mediaType: shown.mediaType, target };
  if (video.current) {
    setHandoff(keyOf(target), playbackOf(video.current));
    video.current.pause();
  }
  openLightbox([{ ...item, width: measured.width, height: measured.height }], 0, pressed);
}

const said = (err: unknown) => (typeof err === "string" ? err : "It could not be opened.");

/** The Page tab's buttons for a file: how it is shown, a copy of it, and the way out of Ruddy. */
export function PreviewTools({ preview, onError }: PartProps) {
  const { target, shown, source } = preview;
  if (!target) return null;
  const open = openLabel(preview);
  const drawn = shown && !preview.broken;
  return (
    <>
      {preview.document && (
        <span className="pg-switch" role="group" aria-label="Show it">
          <button type="button" aria-pressed={!source} aria-label="Rendered" title="Rendered" onClick={() => preview.onSource(false)}>
            <Icon name="eye" small />
          </button>
          <button type="button" aria-pressed={source} aria-label="Source" title="Source" onClick={() => preview.onSource(true)}>
            <Icon name="code" small />
          </button>
        </span>
      )}
      {drawn && shown.text !== null && <CopyButton key={keyOf(target)} text={shown.text} label="Copy" />}
      {drawn && shown.kind === "image" && shown.url && <CopyPicture key={shown.url} url={shown.url} />}
      {drawn && (shown.kind === "image" || shown.kind === "video") && (
        <button type="button" className="mini" aria-label="Pop out" title="Pop out" onClick={(event) => popOut(preview, event.currentTarget)}>
          <Icon name="expand" small />
        </button>
      )}
      {open && (
        <button type="button" className="mini" aria-label={open} title={open} onClick={() => openOutside(sourceOf(target)).catch((err) => onError(said(err)))}>
          <Icon name="external" small />
        </button>
      )}
      <button
        type="button"
        className="mini"
        aria-label={`Show in ${FILES}`}
        title={`Show in ${FILES}`}
        onClick={() => revealOutside(sourceOf(target)).catch((err) => onError(said(err)))}
      >
        <Icon name="folder" small />
      </button>
    </>
  );
}

/** What a file is, beside its name. */
export function PreviewNote({ preview }: { preview: Preview }) {
  const words = about(preview);
  return words ? (
    <span className="pg-note" title={words}>
      {words}
    </span>
  ) : null;
}

const Chunk = memo(function Chunk({ from, rows }: { from: number; rows: Token[][] }) {
  return (
    <div className="sheet-chunk">
      {rows.map((row, index) => (
        <div key={index} className="sheet-line">
          <span className="sheet-num">{from + index + 1}</span>
          <span className="sheet-text">
            {row.length === 0
              ? " "
              : row.map((piece, at) =>
                  piece.className ? (
                    <span key={at} className={piece.className}>
                      {piece.text}
                    </span>
                  ) : (
                    piece.text
                  ),
                )}
          </span>
        </div>
      ))}
    </div>
  );
});

function Code({ text, name }: { text: string; name: string }) {
  const chunks = useMemo(() => {
    const rows = codeLines(text, name);
    const out: { from: number; rows: Token[][] }[] = [];
    for (let from = 0; from < rows.length; from += CHUNK) out.push({ from, rows: rows.slice(from, from + CHUNK) });
    return out;
  }, [text, name]);
  // The first screens at once, the rest of a long file as the window has time for it.
  const drawn = useDeferredValue(chunks, chunks.slice(0, 2));
  const last = chunks[chunks.length - 1];
  return (
    <div className="pg-code" tabIndex={0} aria-label={name} style={{ "--digits": String(last.from + last.rows.length).length } as CSSProperties}>
      {drawn.map((chunk) => (
        <Chunk key={chunk.from} from={chunk.from} rows={chunk.rows} />
      ))}
    </div>
  );
}

/** A sound or a video. Opened by a click it plays; found again on coming back to the tab, it waits. */
function Player({ preview, url, video, name }: { preview: Preview; url: string; video: boolean; name: string }) {
  const [plays] = useState(() => Boolean(preview.target && justAsked(preview.target)));
  if (video) return <Film preview={preview} url={url} name={name} plays={plays} />;
  return (
    <audio
      src={url}
      controls
      autoPlay={plays}
      aria-label={name}
      onLoadedMetadata={({ currentTarget: at }) => preview.onMeasured({ seconds: at.duration })}
      onError={preview.onBroken}
    />
  );
}

/** A video. One docked from the viewer over the window goes on here as it was there. */
function Film({ preview, url, name, plays }: { preview: Preview; url: string; name: string; plays: boolean }) {
  const { target, video } = preview;
  const key = target ? keyOf(target) : "";
  const [start] = useState(() => handoffOf(key));
  const [pace, setPace] = useState({ rate: start?.rate ?? 1, loop: start?.loop ?? false });
  useEffect(() => {
    takeHandoff(key);
    // Popped out and docked again, the video is still here, and is only told where to go on.
    return onShowPage((asked) => {
      const left = keyOf(asked) === key ? takeHandoff(key) : null;
      if (!left || !video.current) return;
      setPace({ rate: left.rate, loop: left.loop });
      video.current.currentTime = left.time;
      video.current.muted = left.muted;
      if (left.playing) void video.current.play().catch(() => {});
    });
  }, [key, video]);
  return (
    <VideoPlayer
      ref={video}
      src={url}
      label={name}
      autoPlay={start?.playing ?? plays}
      initialTime={start?.time}
      initialMuted={start?.muted}
      playbackRate={pace.rate}
      loop={pace.loop}
      onPlay={playAlone}
      onLoadedMetadata={(at) => preview.onMeasured({ width: at.videoWidth, height: at.videoHeight, seconds: at.duration })}
      onError={preview.onBroken}
    />
  );
}

/** Why a file is not drawn, and the ways to it that are left. */
function Instead({ preview, onError, head, why }: PartProps & { head: string; why?: string }) {
  const { target, shown } = preview;
  const open = openLabel(preview);
  return (
    <div className="pg-mid" role="status">
      <p className="pg-mid-head">{head}</p>
      {why && <p>{why}</p>}
      {target && shown && (
        <div className="pg-row">
          {open && (
            <button type="button" className="pill primary tap" onClick={() => openOutside(sourceOf(target)).catch((err) => onError(said(err)))}>
              {open}
            </button>
          )}
          <button type="button" className="pill tap" onClick={() => revealOutside(sourceOf(target)).catch((err) => onError(said(err)))}>
            Show in {FILES}
          </button>
        </div>
      )}
    </div>
  );
}

const BROKEN: Partial<Record<Loaded["kind"], string>> = {
  image: "This picture could not be shown",
  video: "This video could not be played",
  audio: "This sound could not be played",
};

/** What a picture that fits takes of the tab. */
const PICTURE_ROOM = (view: { w: number; h: number }) => ({ w: view.w - 24, h: view.h - 24 });

/** The file itself, in the Page tab's own box. */
export function PreviewBody({ preview, project, onError }: PartProps & { project: Project }) {
  const { target, shown, error } = preview;
  // Two files may have one name: each starts at its own top.
  const key = target ? keyOf(target) : shown?.name;
  const path = shown?.file?.path;
  const modified = shown?.file?.modified ?? 0;
  const scope = useMemo(() => ({ projectId: project.id, root: project.path, stamp: String(modified) }), [project.id, project.path, modified]);
  if (error) return <Instead preview={preview} onError={onError} head="Nothing to show" why={error} />;
  if (!shown) return null;
  if (shown.refused === "tooBig") return <Instead preview={preview} onError={onError} head="Too big to show here" why={about(preview)} />;
  if (shown.refused || shown.kind === "none") return <Instead preview={preview} onError={onError} head="Not something Ruddy can show" />;
  if (preview.broken) return <Instead preview={preview} onError={onError} head={BROKEN[shown.kind] ?? "It could not be shown"} />;

  if (shown.text !== null) {
    if (!preview.document || preview.source) return <Code key={key} text={shown.text} name={shown.name} />;
    return (
      <MediaScopeContext.Provider value={scope}>
        <LinkFolderContext.Provider value={path ? path.replace(/[\\/][^\\/]*$/, "") : ""}>
          <div key={key} className="pg-doc">
            <Markdown text={documentText(shown.text)} />
          </div>
        </LinkFolderContext.Provider>
      </MediaScopeContext.Provider>
    );
  }
  const url = shown.url;
  if (!url) return null;
  if (shown.kind === "image") {
    return (
      <div className="pg-picture">
        <ZoomStage
          key={key}
          url={url}
          alt={shown.name}
          clear={mayBeClear(shown.mediaType, shown.name)}
          room={PICTURE_ROOM}
          keys
          onSize={(width, height) => preview.onMeasured({ width, height })}
          onError={preview.onBroken}
        />
      </div>
    );
  }
  // Loaded as a plug-in, which asks the window's navigation rules for nothing (pane.rs): a frame is stopped there.
  if (shown.kind === "pdf") return <embed key={url} className="pg-pdf" type="application/pdf" src={url} title={shown.name} />;
  return (
    <div className="pg-player">
      <Player key={url} preview={preview} url={url} video={shown.kind === "video"} name={shown.name} />
    </div>
  );
}
