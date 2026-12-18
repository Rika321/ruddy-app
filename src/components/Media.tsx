import { useContext, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { ReactNode } from "react";
import { api } from "../lib/api";
import { FollowContext } from "../lib/follow";
import { KIND_WORD, MediaLinksContext, MediaScopeContext, baseName, clockOf, describeMedia, useReplyMedia } from "../lib/media";
import type { Measured, MediaFile, MediaLinks, MediaScope } from "../lib/media";
import { Icon } from "./Icon";
import { CopyPicture, ViewerShell } from "./Pictures";
import { ZoomPill, ZoomWell, useZoom } from "./ZoomPicture";
import type { Zoom } from "./ZoomPicture";
import "../media.css";
import { FILES } from "../lib/platform";

/** How many files a reply shows before it counts the rest. */
const SHOWN = 8;
const NO_PATHS: readonly string[] = [];

const urlOf = (scope: MediaScope, file: MediaFile) => api.mediaUrl(scope.projectId, file);

interface TileProps {
  scope: MediaScope;
  file: MediaFile;
  sentPath?: string;
  onOpen(): void;
}

function SentFileTile({ path }: { path: string }) {
  const name = baseName(path.replace(/\\/g, "/"));
  return (
    <button
      type="button"
      className="media-tile file"
      aria-label={`Show ${name} in ${FILES}`}
      title={path}
      onClick={() => void api.revealFile(path).catch(() => {})}
    >
      <Icon name="file" small />
      <span className="media-name">{name}</span>
    </button>
  );
}

/** One file under a reply: the picture itself, a video's first frame, or a sound's name. Pressed, it opens. */
function Tile({ scope, file, sentPath, onOpen }: TileProps) {
  const [gone, setGone] = useState(false);
  const [seconds, setSeconds] = useState<number | null>(null);
  if (gone) return sentPath ? <SentFileTile path={sentPath} /> : null;

  const url = urlOf(scope, file);
  const name = baseName(file.path);
  const length = clockOf(seconds);
  const label = `${KIND_WORD[file.kind]}: ${file.path}`;

  if (file.kind === "audio") {
    return (
      <button type="button" className="media-tile sound" aria-label={label} title={file.path} onClick={onOpen}>
        <span className="media-play" aria-hidden="true">
          <Icon name="play" small />
        </span>
        <span className="media-words">
          <span className="media-name">{name}</span>
          <span className="media-note">{length ? `Sound · ${length}` : "Sound"}</span>
        </span>
        {/* Only asked how long it is. */}
        <audio src={url} preload="metadata" onLoadedMetadata={(event) => setSeconds(event.currentTarget.duration)} onError={() => setGone(true)} />
      </button>
    );
  }

  return (
    <button type="button" className={`media-tile ${file.kind}`} aria-label={label} title={file.path} onClick={onOpen}>
      <span className="media-frame">
        {file.kind === "video" ? (
          <>
            {/* A frame stands for the video; it plays once opened. */}
            <video
              src={url}
              muted
              playsInline
              preload="metadata"
              tabIndex={-1}
              onLoadedMetadata={(event) => {
                const video = event.currentTarget;
                setSeconds(video.duration);
                // Many videos open on black. A little way in says more about them.
                if (Number.isFinite(video.duration)) video.currentTime = Math.min(3, video.duration / 4);
              }}
              onError={() => setGone(true)}
            />
            <span className="media-play" aria-hidden="true">
              <Icon name="play" small />
            </span>
            {length && <span className="media-length">{length}</span>}
          </>
        ) : (
          <img src={url} alt="" loading="lazy" decoding="async" draggable={false} onError={() => setGone(true)} />
        )}
      </span>
      <span className="media-name">{name}</span>
    </button>
  );
}

/** The opened file: a picture as it is on disk, to zoom and move around, or a player. */
function Stage({ file, url, zoom, onMeasured }: { file: MediaFile; url: string; zoom: Zoom; onMeasured(measured: Measured): void }) {
  const [gone, setGone] = useState(false);
  const player = useRef<HTMLVideoElement & HTMLAudioElement>(null);

  // Space plays and pauses, wherever in the viewer the keyboard is.
  useEffect(() => {
    if (file.kind === "image") return;
    function onKey(event: KeyboardEvent) {
      const media = player.current;
      if (event.key !== " " || !media || event.target === media || event.target instanceof HTMLButtonElement) return;
      event.preventDefault();
      if (media.paused) void media.play().catch(() => {});
      else media.pause();
    }
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [file.kind]);

  if (gone) {
    return (
      <div className="viewer-well media-stage gone">
        <p className="viewer-gone">
          {file.kind === "image" ? "This picture could not be shown." : "This file could not be played here."} It may have been moved, or
          be in a format the window does not read.
        </p>
      </div>
    );
  }
  return (
    <div className={`viewer-well media-stage ${file.kind}`}>
      {file.kind === "image" && (
        <ZoomWell zoom={zoom} url={url} alt={file.path} onSize={(width, height) => onMeasured({ width, height })} onError={() => setGone(true)} />
      )}
      {file.kind === "video" && (
        <video
          ref={player}
          src={url}
          controls
          autoPlay
          playsInline
          onLoadedMetadata={(event) => {
            const video = event.currentTarget;
            onMeasured({ width: video.videoWidth, height: video.videoHeight, seconds: video.duration });
          }}
          onError={() => setGone(true)}
        />
      )}
      {file.kind === "audio" && (
        <audio
          ref={player}
          src={url}
          controls
          autoPlay
          onLoadedMetadata={(event) => onMeasured({ seconds: event.currentTarget.duration })}
          onError={() => setGone(true)}
        />
      )}
    </div>
  );
}

interface ViewerProps {
  scope: MediaScope;
  files: MediaFile[];
  at: number;
  onStep(by: number): void;
  onClose(): void;
}

function MediaViewer({ scope, files, at, onStep, onClose }: ViewerProps) {
  const file = files[at];
  const [measured, setMeasured] = useState<{ path: string; found: Measured }>({ path: "", found: {} });
  const zoom = useZoom(file?.path ?? "");
  if (!file) return null;

  const url = urlOf(scope, file);
  const word = KIND_WORD[file.kind];
  return (
    <ViewerShell
      noun={word.toLowerCase()}
      n={at + 1}
      of={files.length}
      head={
        <div className="step">
          <Icon name={file.kind === "audio" ? "sound" : file.kind === "video" ? "play" : "file"} small />
          <span className="what" title={file.path}>
            <span>{word}</span> <code>{file.path}</code>
          </span>
        </div>
      }
      foot={
        <>
          <span className="viewer-meta">{describeMedia(file, measured.path === file.path ? measured.found : {})}</span>
          {file.kind === "image" && <ZoomPill scale={zoom.scale} fit={zoom.fit} fitted={zoom.level === "fit"} onZoom={zoom.to} />}
          <span className="media-acts">
            <button
              type="button"
              className="mini"
              aria-label={`Show in ${FILES}`}
              title={`Show in ${FILES}`}
              onClick={() => void api.revealFile(`${scope.root.replace(/\/+$/, "")}/${file.path}`).catch(() => {})}
            >
              <Icon name="folder" small />
            </button>
            {file.kind === "image" && <CopyPicture key={file.path} url={url} />}
          </span>
        </>
      }
      onStep={onStep}
      onClose={onClose}
    >
      <Stage key={url} file={file} url={url} zoom={zoom} onMeasured={(found) => setMeasured({ path: file.path, found })} />
    </ViewerShell>
  );
}

/** Shows the files a turn sent along with any media named in its reply. */
export function WithMedia({
  text = "",
  sentPaths = NO_PATHS,
  quiet = false,
  children,
}: {
  text?: string;
  sentPaths?: readonly string[];
  /** No strip of tiles: the text's links and names still open their files here. */
  quiet?: boolean;
  children?: ReactNode;
}) {
  const scope = useContext(MediaScopeContext);
  const { files, byName } = useReplyMedia(scope, text, sentPaths);
  const [viewing, setViewing] = useState<string | null>(null);
  const links = useMemo<MediaLinks>(() => ({ byName, open: (file) => setViewing(file.path) }), [byName]);
  const at = viewing === null ? -1 : files.findIndex((file) => file.path === viewing);
  const strip = useRef<HTMLDivElement>(null);
  const sent = new Map<string, string>();
  const withoutPreview: string[] = [];
  for (const path of new Set(sentPaths)) {
    const file = byName.get(path);
    if (file) sent.set(file.path, path);
    else withoutPreview.push(path);
  }

  // The files are found a moment after the reply is drawn. If the thread was at its end, it stays there.
  // A thread that follows its agent (follow.ts) looks after that itself.
  const follow = useContext(FollowContext);
  useLayoutEffect(() => {
    if (follow) {
      follow.kick();
      return;
    }
    const scroller = strip.current?.closest(".scroll");
    if (!strip.current || !scroller) return;
    const below = scroller.scrollHeight - scroller.scrollTop - scroller.clientHeight;
    if (below <= strip.current.offsetHeight + 48) scroller.scrollTop = scroller.scrollHeight;
  }, [files.length, withoutPreview.length, follow]);

  const shown = files.slice(0, SHOWN);
  const more = files.length - shown.length;
  return (
    <MediaLinksContext.Provider value={links}>
      {children}
      {scope && !quiet && (files.length > 0 || withoutPreview.length > 0) && (
        <div className="media-strip" ref={strip} role="group" aria-label={sentPaths.length ? "Files sent in this turn" : "Files this reply names"}>
          {shown.map((file) => (
            <Tile key={`${file.path}@${file.modified}`} scope={scope} file={file} sentPath={sent.get(file.path)} onOpen={() => setViewing(file.path)} />
          ))}
          {withoutPreview.map((path) => <SentFileTile key={path} path={path} />)}
          {more > 0 && (
            <button type="button" className="media-more" aria-label={`${more} more`} title={`${more} more`} onClick={() => setViewing(files[SHOWN].path)}>
              +{more}
            </button>
          )}
        </div>
      )}
      {scope && at >= 0 && (
        <MediaViewer
          scope={scope}
          files={files}
          at={at}
          onStep={(by) => setViewing(files[(at + by + files.length) % files.length].path)}
          onClose={() => setViewing(null)}
        />
      )}
    </MediaLinksContext.Provider>
  );
}
