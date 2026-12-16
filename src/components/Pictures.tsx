import { useContext, useEffect, useRef, useState } from "react";
import type { ReactNode } from "react";
import { createPortal } from "react-dom";
import { PictureAccessContext as Access, describe, nameOf } from "../lib/pictures";
import type { Shot } from "../lib/pictures";
import { Icon } from "./Icon";
import { ZoomPill, ZoomWell, useZoom } from "./ZoomPicture";
import type { Zoom } from "./ZoomPicture";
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
    <button type="button" className="tile" aria-label={name} title={name} onClick={() => access.open(shot)}>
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

/** The picture as a PNG, which is what the clipboard takes. */
async function asPng(url: string): Promise<Blob> {
  const blob = await (await fetch(url)).blob();
  if (blob.type === "image/png") return blob;
  const source = URL.createObjectURL(blob);
  try {
    const image = new Image();
    image.src = source;
    await image.decode();
    const canvas = document.createElement("canvas");
    canvas.width = image.naturalWidth;
    canvas.height = image.naturalHeight;
    canvas.getContext("2d")?.drawImage(image, 0, 0);
    return await new Promise<Blob>((resolve, reject) =>
      canvas.toBlob((png) => (png ? resolve(png) : reject(new Error("The picture could not be drawn."))), "image/png"),
    );
  } finally {
    URL.revokeObjectURL(source);
  }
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
    try {
      // Asked for at once, while the press still counts, and handed the picture when it is ready.
      const item = new ClipboardItem({ "image/png": asPng(url) });
      navigator.clipboard.write([item]).then(
        () => show("copied"),
        () => show("failed"),
      );
    } catch {
      show("failed");
    }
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

function Frame({ shot, url, zoom }: { shot: Shot; url: string; zoom: Zoom }) {
  const [gone, setGone] = useState(false);
  const { width, height } = shot.picture;
  return (
    <div className="viewer-well">
      {gone ? (
        <p className="viewer-gone">This picture is no longer kept.</p>
      ) : (
        <ZoomWell zoom={zoom} url={url} alt={nameOf(shot)} width={width || undefined} height={height || undefined} onError={() => setGone(true)} />
      )}
    </div>
  );
}

interface ShellProps {
  /** What is open, in a word: "picture", "video". */
  noun: string;
  /** Which one it is, counted from 1, and of how many. */
  n: number;
  of: number;
  /** Where it came from, as the thread shows it. */
  head: ReactNode;
  /** What stands at the foot after the arrows: what it is, and what can be done with it. */
  foot: ReactNode;
  children: ReactNode;
  onStep(by: number): void;
  onClose(): void;
}

/** The card something opens in, over the window. Esc closes it, and the arrow keys go to the ones around it. */
export function ViewerShell({ noun, n, of, head, foot, children, onStep, onClose }: ShellProps) {
  const card = useRef<HTMLDivElement>(null);
  const latest = useRef({ onStep, onClose });
  latest.current = { onStep, onClose };

  useEffect(() => {
    const opener = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    card.current?.focus();

    function onKey(event: KeyboardEvent) {
      if (event.metaKey || event.ctrlKey || event.altKey) return;
      if (event.key === "Escape") latest.current.onClose();
      else if (event.key === "ArrowLeft") latest.current.onStep(-1);
      else if (event.key === "ArrowRight") latest.current.onStep(1);
      else if (event.key === "Tab") {
        // Tab stays among the viewer's own buttons while it is open.
        const stops = [...(card.current?.querySelectorAll<HTMLElement>("button:not(:disabled)") ?? [])];
        if (stops.length === 0) return;
        const here = stops.indexOf(document.activeElement as HTMLElement);
        const next = event.shiftKey ? (here <= 0 ? stops.length - 1 : here - 1) : (here + 1) % stops.length;
        stops[next].focus();
      } else return;
      // Nothing behind the viewer should act on the same key.
      event.preventDefault();
      event.stopPropagation();
    }

    window.addEventListener("keydown", onKey, true);
    return () => {
      window.removeEventListener("keydown", onKey, true);
      opener?.focus();
    };
  }, []);

  const alone = of < 2;
  const Noun = noun.charAt(0).toUpperCase() + noun.slice(1);
  return createPortal(
    <div className="viewer" role="dialog" aria-modal="true" aria-label={`${Noun} ${n} of ${of}`}>
      <button type="button" className="viewer-scrim" aria-label={`Close the ${noun}`} tabIndex={-1} onClick={onClose} />
      <div className="viewer-card" ref={card} tabIndex={-1}>
        <div className="viewer-head">
          {head}
          <span className="viewer-count">
            {n} of {of}
          </span>
          <button type="button" className="mini" aria-label="Close" title="Close  Esc" onClick={onClose}>
            <Icon name="close" small />
          </button>
        </div>
        {children}
        <div className="viewer-foot">
          <button type="button" className="round tap" aria-label={`Previous ${noun}`} title="Previous  ←" disabled={alone} onClick={() => onStep(-1)}>
            <Icon name="back" small />
          </button>
          <button type="button" className="round tap" aria-label={`Next ${noun}`} title="Next  →" disabled={alone} onClick={() => onStep(1)}>
            <Icon name="forward" small />
          </button>
          {foot}
        </div>
      </div>
    </div>,
    document.body,
  );
}

interface ViewerProps {
  /** Every picture in the thread, oldest first. */
  shots: Shot[];
  /** The one that is open. */
  at: number;
  /** The step it came from, as the thread shows it. */
  head: ReactNode;
  onStep(by: number): void;
  onClose(): void;
}

/** One picture a step returned, opened over the window. */
export function PictureViewer({ shots, at, head, onStep, onClose }: ViewerProps) {
  const access = useContext(Access);
  const shot = shots[at];
  const zoom = useZoom(shot?.key ?? "");
  if (!access || !shot) return null;

  const url = access.url(shot.picture);
  return (
    <ViewerShell
      noun="picture"
      n={at + 1}
      of={shots.length}
      head={head}
      foot={
        <>
          <span className="viewer-meta">{describe(shot.picture)}</span>
          <ZoomPill scale={zoom.scale} fit={zoom.fit} fitted={zoom.level === "fit"} onZoom={zoom.to} />
          <CopyPicture key={shot.key} url={url} />
        </>
      }
      onStep={onStep}
      onClose={onClose}
    >
      <Frame key={shot.key} shot={shot} url={url} zoom={zoom} />
    </ViewerShell>
  );
}
