import { useContext, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { MouseEvent, ReactNode } from "react";
import { api } from "../lib/api";
import { FollowContext } from "../lib/follow";
import { openOutside } from "../lib/links";
import { KIND_WORD, MediaLinksContext, MediaScopeContext, baseName, clockOf, useReplyMedia } from "../lib/media";
import type { MediaFile, MediaLinks, MediaScope } from "../lib/media";
import { relativePath, showPage } from "../lib/pages";
import { FILES, addsToPick } from "../lib/platform";
import { targetOfFile } from "../lib/preview";
import { Icon } from "./Icon";
import "../media.css";

/** How many files a reply shows before it counts the rest. */
const SHOWN = 8;
const NO_PATHS: readonly string[] = [];

const urlOf = (scope: MediaScope, file: MediaFile) => api.mediaUrl(scope.projectId, file);
const wholePath = (scope: MediaScope, file: MediaFile) => `${scope.root.replace(/[\\/]+$/, "")}/${file.path}`;

interface TileProps {
  scope: MediaScope;
  file: MediaFile;
  sentPath?: string;
}

/** A file sent without a tile of its own kind. It opens in the Page tab, or shows in Finder if Ruddy cannot draw it. */
function SentFileTile({ path }: { path: string }) {
  const scope = useContext(MediaScopeContext);
  const name = baseName(path.replace(/\\/g, "/"));
  const target = targetOfFile(path, scope !== null && relativePath(path, scope.root) !== path);
  return (
    <button
      type="button"
      className="media-tile file"
      aria-label={target ? `Open ${name}` : `Show ${name} in ${FILES}`}
      title={path}
      onClick={(event) => {
        if (target && !addsToPick(event)) showPage(target);
        else if (target) void openOutside({ kind: "path", path }).catch(() => {});
        else void api.revealFile(path).catch(() => {});
      }}
    >
      <Icon name="file" small />
      <span className="media-name">{name}</span>
    </button>
  );
}

/** One file under a reply: the picture itself, a video's first frame, or a sound's name. Pressed, it opens in the Page tab. */
function Tile({ scope, file, sentPath }: TileProps) {
  const [gone, setGone] = useState(false);
  const [seconds, setSeconds] = useState<number | null>(null);
  if (gone) return sentPath ? <SentFileTile path={sentPath} /> : null;

  const url = urlOf(scope, file);
  const name = baseName(file.path);
  const length = clockOf(seconds);
  const label = `${KIND_WORD[file.kind]}: ${file.path}`;
  const onOpen = (event: MouseEvent) => {
    const path = wholePath(scope, file);
    if (addsToPick(event)) void openOutside({ kind: "path", path }).catch(() => {});
    else showPage({ kind: "preview", path });
  };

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
  const [all, setAll] = useState(false);
  const links = useMemo<MediaLinks>(
    () => ({ byName, open: (file) => scope && showPage({ kind: "preview", path: wholePath(scope, file) }) }),
    [byName, scope],
  );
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

  const shown = all ? files : files.slice(0, SHOWN);
  const more = files.length - shown.length;
  return (
    <MediaLinksContext.Provider value={links}>
      {children}
      {scope && !quiet && (files.length > 0 || withoutPreview.length > 0) && (
        <div className="media-strip" ref={strip} role="group" aria-label={sentPaths.length ? "Files sent in this turn" : "Files this reply names"}>
          {shown.map((file) => (
            <Tile key={`${file.path}@${file.modified}`} scope={scope} file={file} sentPath={sent.get(file.path)} />
          ))}
          {withoutPreview.map((path) => <SentFileTile key={path} path={path} />)}
          {more > 0 && (
            <button type="button" className="media-more" aria-label={`${more} more`} title={`${more} more`} onClick={() => setAll(true)}>
              +{more}
            </button>
          )}
        </div>
      )}
    </MediaLinksContext.Provider>
  );
}
