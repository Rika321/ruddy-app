import { useContext, useEffect, useRef, useState } from "react";
import type { ReactNode } from "react";
import { copyPicture } from "../lib/lightbox";
import type { LightboxItem } from "../lib/lightbox";
import { PictureAccessContext as Access, nameOf } from "../lib/pictures";
import type { Shot } from "../lib/pictures";
import { Icon } from "./Icon";
import { MediaLightbox } from "./MediaLightbox";
import "../pictures.css";

/** How many pictures a row shows before it counts the rest. */
const SHOWN = 3;

const plural = (n: number) => `${n} earlier ${n === 1 ? "picture" : "pictures"}`;

function Tile({ shot }: { shot: Shot }) {
  const access = useContext(Access);
  const [gone, setGone] = useState(false);
  if (!access) return null;

  if (gone) {
    const note = "This picture is no longer kept";
    return <span className="tile gone" role="img" aria-label={note} title={note} />;
  }
  const name = nameOf(shot);
  return (
    <button
      type="button"
      className="tile"
      aria-label={name}
      title={name}
      onClick={(event) => {
        // WebKit does not focus a button on a click, and the viewer gives the focus back to what had it.
        event.currentTarget.focus({ preventScroll: true });
        access.open(shot);
      }}
    >
      <img src={access.url(shot.picture)} alt="" loading="lazy" decoding="async" draggable={false} onError={() => setGone(true)} />
    </button>
  );
}

/**
 * The pictures of a row, newest last. A row shows three and counts the earlier ones;
 * the stylesheet brings that down to one where the conversation is narrow.
 */
export function Tiles({ shots }: { shots: Shot[] }) {
  const access = useContext(Access);
  if (!access || shots.length === 0) return null;

  const shown = shots.slice(-SHOWN);
  const earlier = shots.length - shown.length;
  return (
    <span className="tiles">
      {earlier > 0 && (
        <button type="button" className="earlier wide" aria-label={plural(earlier)} title={plural(earlier)} onClick={() => access.open(shots[0])}>
          +{earlier}
        </button>
      )}
      {shots.length > 1 && (
        <button
          type="button"
          className="earlier tight"
          aria-label={plural(shots.length - 1)}
          title={plural(shots.length - 1)}
          onClick={() => access.open(shots[0])}
        >
          +{shots.length - 1}
        </button>
      )}
      {shown.map((shot) => (
        <Tile key={shot.key} shot={shot} />
      ))}
    </span>
  );
}

export function CopyPicture({ url }: { url: string }) {
  const [state, setState] = useState<"idle" | "copied" | "failed">("idle");
  const timer = useRef<number | undefined>(undefined);

  useEffect(() => () => window.clearTimeout(timer.current), []);

  function show(next: "copied" | "failed") {
    setState(next);
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => setState("idle"), 1600);
  }

  function onClick() {
    copyPicture(url).then(
      () => show("copied"),
      () => show("failed"),
    );
  }

  const said = state === "copied" ? "Copied" : state === "failed" ? "Could not copy the picture" : "";
  return (
    <button type="button" className="mini" aria-label="Copy the picture" title={said || "Copy the picture"} onClick={onClick}>
      <Icon name={state === "copied" ? "check" : state === "failed" ? "alert" : "copy"} small />
      <span className="sr-only" role="status">
        {said}
      </span>
    </button>
  );
}

interface ViewerProps {
  /** Every picture in the thread, oldest first. */
  shots: Shot[];
  /** The one that is open. */
  at: number;
  /** The step it came from, as the thread shows it. The viewer names the step in its caption instead. */
  head?: ReactNode;
  onStep(by: number): void;
  onClose(): void;
}

/** One picture a step returned, opened over the window. */
export function PictureViewer({ shots, at, onStep, onClose }: ViewerProps) {
  const access = useContext(Access);
  if (!access || !shots[at]) return null;

  const items = shots.map(
    ({ key, picture, tool }): LightboxItem => ({
      key,
      kind: "image",
      // A worker's card has no step to name (TeamCards.tsx): there the worker and the file tell them apart.
      name: tool.name ? tool.summary : `${tool.summary} · ${picture.file}`,
      source: access.url(picture),
      mediaType: picture.mediaType,
      width: picture.width,
      height: picture.height,
    }),
  );
  return <MediaLightbox items={items} at={at} onStep={onStep} onClose={onClose} />;
}
