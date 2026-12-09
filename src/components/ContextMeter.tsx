import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { CSSProperties, ReactNode, RefObject } from "react";
import "../context.css";
import { CommandIcon } from "./CommandMenu";
import { CopyButton } from "./CopyButton";
import { Icon } from "./Icon";
import { placeFor, samePlace } from "./ModelPicker";
import type { Place } from "./ModelPicker";
import {
  FULL_AT,
  WARN_AT,
  cardSentence,
  compactWords,
  contextText,
  ringLabel,
  stretches,
  tipLines,
  tokensShort,
} from "../lib/context";
import type { ContextCount } from "../lib/context";
import type { ContextFigures } from "../lib/types";

const ROUND = 2 * Math.PI * 7.5;

/** The ring's two circles: the track, and the arc that fills to the value from twelve o'clock. */
function Ring({ count, size = 18 }: { count: ContextCount; size?: number }) {
  // A sliver shows even near nothing, so a counted thread never looks like an empty one.
  const share = count.recounting ? 0 : Math.max(count.percent, 2) / 100;
  return (
    <svg className="ctx-svg" viewBox="0 0 20 20" width={size} height={size} aria-hidden="true">
      <circle className="track" cx="10" cy="10" r="7.5" />
      {share > 0 && (
        <circle className="arc" cx="10" cy="10" r="7.5" strokeDasharray={`${(ROUND * share).toFixed(2)} ${ROUND.toFixed(2)}`} transform="rotate(-90 10 10)" />
      )}
    </svg>
  );
}

/** The card's width over the box, at the box's right edge by the ring. A narrower box narrows it. */
const POP_WIDE = 440;
/** Room for the whole card above the box. With less there, and more below, it opens below. */
const POP_ROOMY = 320;

/**
 * The card floating over the thread, as the model's panel does: placed against the box, so opening
 * it moves nothing. A click outside it (but on the ring) or Esc closes it.
 */
function ContextPop(props: { ring: RefObject<HTMLElement | null>; button: RefObject<HTMLButtonElement | null>; onClose(): void; children: ReactNode }) {
  const { ring, button } = props;
  const pop = useRef<HTMLDivElement>(null);
  const [place, setPlace] = useState<Place | null>(null);
  const close = useRef(props.onClose);
  close.current = props.onClose;

  // Placed before it is drawn, and again if the window or the box changes size while it is open.
  useLayoutEffect(() => {
    const at = pop.current;
    if (!at) return;
    const measure = () => {
      const now = placeFor(at, POP_ROOMY, POP_WIDE);
      setPlace((was) => (samePlace(was, now) ? was : now));
    };
    measure();
    window.addEventListener("resize", measure);
    const watch = new ResizeObserver(measure);
    const box = at.closest(".composer");
    if (box) watch.observe(box);
    return () => {
      window.removeEventListener("resize", measure);
      watch.disconnect();
    };
  }, []);

  useEffect(() => {
    // The keys go into the card, and Esc gives them back to where they were (the box, after /context).
    const back = document.activeElement instanceof HTMLElement && document.activeElement !== document.body ? document.activeElement : null;
    pop.current?.querySelector<HTMLElement>('[role="dialog"]')?.focus({ preventScroll: true });
    const onDown = (event: MouseEvent) => {
      const at = event.target as Node;
      if (!pop.current?.contains(at) && !ring.current?.contains(at)) close.current();
    };
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || event.defaultPrevented) return;
      event.preventDefault();
      const inside = pop.current?.contains(document.activeElement) || document.activeElement === document.body;
      close.current();
      if (inside) (back?.isConnected ? back : button.current)?.focus({ preventScroll: true });
    };
    document.addEventListener("mousedown", onDown);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", onDown);
      document.removeEventListener("keydown", onKey);
    };
  }, [ring, button]);

  return (
    <div ref={pop} className={place?.below ? "ctx-pop below" : "ctx-pop"} style={place ? { maxHeight: place.height } : undefined}>
      {props.children}
    </div>
  );
}

/**
 * How full the thread's context is, beside the mic, as Claude Code's own app has it: quiet until
 * it matters. The percentage is written from 75%, when the ring turns amber; from 90% it is red.
 * Pointed at, it says the tokens and when the agent compacts; pressed, it opens the card, which
 * floats over the thread like the model's panel.
 */
export function ContextRing(props: { count: ContextCount; agentName: string; named: boolean; open: boolean; onToggle(): void; card?: ReactNode; onClose?(): void }) {
  const { count } = props;
  const ring = useRef<HTMLSpanElement>(null);
  const button = useRef<HTMLButtonElement>(null);
  const written = !count.recounting && count.percent >= WARN_AT;
  const lines = tipLines(count, props.agentName);
  return (
    <>
      {/* Before the ring, placed against the box: the row's own spacing and order stay as they are. */}
      {props.open && props.card && (
        <ContextPop ring={ring} button={button} onClose={props.onClose ?? props.onToggle}>
          {props.card}
        </ContextPop>
      )}
      <span ref={ring} className={`ctx-ring ${count.tone}${count.recounting ? " recounting" : ""}${props.open ? " open" : ""}`}>
        <button
          ref={button}
          type="button"
          className="ctx-ring-button"
          aria-label={ringLabel(count)}
          aria-haspopup="dialog"
          aria-expanded={props.open}
          onClick={props.onToggle}
        >
          <Ring count={count} />
          {written && <span className="ctx-pct">{count.percent}%</span>}
        </button>
        <span className="ctx-tip" aria-hidden="true">
          <strong>{lines[0]}</strong>
          {lines.slice(1).map((line) => (
            <span key={line} className="ctx-tip-line">
              {line}
            </span>
          ))}
          <span className="ctx-tip-hint">{props.named ? "Click to see what fills it" : "Click for more"}</span>
        </span>
      </span>
    </>
  );
}

/** Compact's button: now, or (while the agent works) queued for the end of the turn. */
function compactLabel(busy: boolean, queued: boolean): string {
  return queued ? "Compact queued" : busy ? "Compact after this turn" : "Compact now";
}

/** Close to the point where the agent compacts by itself: one line under the box, with Compact now. */
export function ContextNote(props: { count: ContextCount; agentName: string; canCompact: boolean; busy: boolean; queued: boolean; onCompact(): void }) {
  const { count } = props;
  if (count.recounting || count.percent < FULL_AT) return null;
  return (
    <p className="ctx-note" role="status">
      <svg className="ctx-warn" viewBox="0 0 24 24" aria-hidden="true">
        <path d="M12 3.5 2.8 19.5h18.4L12 3.5ZM12 10v4.5M12 17h.01" />
      </svg>
      <span className="ctx-note-words">
        <strong>{count.percent}% of the context used.</strong> {compactWords(count, props.agentName)}.
      </span>
      {props.canCompact && (
        <button type="button" className="ctx-note-act" disabled={props.queued} title={props.busy ? "Sent when this turn ends" : undefined} onClick={props.onCompact}>
          {compactLabel(props.busy, props.queued)}
        </button>
      )}
    </p>
  );
}

/** Claude Code's auto-compact window, as Claude's app offers it in its Context card. */
export interface AutoWindow {
  /** What it is on now: Claude Code's own pick for the model, or a size the user set. */
  value: "auto" | number;
  sizes: number[];
  /** How full the thread is: a size it has outgrown cannot be picked, as in Claude's app. */
  used: number;
  onPick(value: "auto" | number): void;
}

/** Sizes Claude Code takes (100k to 1M), as offered in Claude's app. */
const SIZES = [1_000_000, 800_000, 600_000, 400_000, 200_000];
/** A size this close to how full the thread is, or closer, cannot be picked (Claude's rule). */
const ROOM = 50_000;

/**
 * The window to offer for a Claude Code thread, from what Claude Code said with the card, or null
 * where Claude's app offers none: a window from the environment, a model it does not know, or one
 * of 200k and less that the user did not set.
 */
export function autoWindowOf(figures: ContextFigures | null | undefined, used: number, onPick: AutoWindow["onPick"]): AutoWindow | null {
  const window = figures?.window ?? 0;
  const source = figures?.source;
  if (!source || !window || source === "env" || source === "unknown-model") return null;
  const set = source === "settings";
  if (!set && window <= 200_000) return null;
  const sizes = [...new Set([...SIZES, ...(set ? [window] : [])])].sort((a, b) => b - a);
  return { value: set ? window : "auto", sizes, used, onPick };
}

/** One row: the window's name, and its choices. Picking one sends /autocompact to Claude Code. */
function AutoWindowRow({ auto, busy }: { auto: AutoWindow; busy: boolean }) {
  const choices: { value: "auto" | number; label: string; title?: string; off: boolean }[] = [
    { value: "auto", label: "Auto", title: "Recommended: the window Claude Code picks for the model", off: false },
    ...auto.sizes.map((size) => ({
      value: size,
      label: tokensShort(size),
      title: size !== auto.value && auto.used >= size - ROOM ? "Fuller than this already" : undefined,
      off: size !== auto.value && auto.used >= size - ROOM,
    })),
  ];
  return (
    <div className="ctx-auto">
      <span className="ctx-auto-name" id="ctx-auto-name">
        Auto-compact window
      </span>
      <span className="ctx-auto-picks" role="radiogroup" aria-labelledby="ctx-auto-name" title={busy ? "After this turn" : undefined}>
        {choices.map((choice) => {
          const picked = choice.value === auto.value;
          return (
            <button
              key={String(choice.value)}
              type="button"
              role="radio"
              aria-checked={picked}
              className={`ctx-auto-pick${picked ? " picked" : ""}`}
              disabled={busy || choice.off}
              title={busy ? undefined : choice.title}
              onClick={() => !picked && auto.onPick(choice.value)}
            >
              {choice.label}
            </button>
          );
        })}
      </span>
    </div>
  );
}

/** What the card was asked for, and what came back: Claude Code names what fills its context. */
export interface ContextAsked {
  pending: boolean;
  figures?: ContextFigures | null;
  error?: string;
}

/**
 * The ring pressed, or /context: how full the thread is and what fills it, floating over the
 * thread from the ring. Compact now has the agent sum up the thread; New thread starts clean in the project.
 */
export function ContextCard(props: {
  count: ContextCount;
  agentName: string;
  modelName: string | null;
  asked: ContextAsked;
  /** The agent is at work or waits for an answer: compacting waits for the turn to end. */
  busy: boolean;
  /** Compact is queued for the end of the turn already. */
  queued: boolean;
  canCompact: boolean;
  /** Claude Code's auto-compact window, where it can be picked. */
  autoWindow?: AutoWindow | null;
  onCompact(): void;
  onNewThread(): void;
  onDismiss(): void;
}) {
  const { count, asked, agentName } = props;
  const parts = stretches(count, asked.figures);
  const { lead, rest } = cardSentence(count, agentName);
  const note = [agentName, props.modelName, asked.pending && agentName === "Claude Code" ? "asking what fills it" : "as of its last reply"]
    .filter(Boolean)
    .join(" · ");
  const used = parts.filter((part) => part.kind === "used");
  // Only said when Compact now cannot be pressed; what compacting does is the button's tooltip.
  const help = !props.canCompact ? `${agentName} compacts by itself; Ruddy cannot ask it to.` : null;
  return (
    <div className={`side-card ctx-card ${count.tone}`} role="dialog" aria-label="Context" tabIndex={-1}>
      <div className="side-head">
        <span className="ctx-head-ring" aria-hidden="true">
          <Ring count={count} size={16} />
        </span>
        <strong>Context</strong>
        <span className="side-note">{note}</span>
        <CopyButton text={contextText(count, agentName, parts)} label="Copy what fills the context" />
        <button type="button" className="round plain side-close" aria-label="Close" onClick={props.onDismiss}>
          <Icon name="close" small />
        </button>
      </div>
      <div
        className="ctx-bar"
        role="meter"
        aria-label="Context used"
        aria-valuemin={0}
        aria-valuemax={count.window}
        aria-valuenow={count.used}
        aria-valuetext={count.recounting ? "Compacted, not counted yet" : `${count.percent}% used, ${tokensShort(count.used)} of ${tokensShort(count.window)} tokens`}
      >
        {parts.map((part, index) => (
          <span
            key={part.name}
            className={`ctx-seg ${part.kind} c${Math.min(used.indexOf(part), 4)}`}
            style={{ "--share": `${part.share}%` } as CSSProperties}
            data-index={index}
          />
        ))}
      </div>
      <ul className="ctx-key" aria-label="What fills it">
        {parts.map((part) => (
          <li key={part.name} title={part.kind === "buffer" ? `${agentName} keeps this free, and compacts before it would use it` : undefined}>
            <span className={`ctx-swatch ${part.kind} c${Math.min(used.indexOf(part), 4)}`} aria-hidden="true" />
            <span className="ctx-key-name">{part.name}</span>
            <span className="ctx-key-count">{tokensShort(part.tokens)}</span>
          </li>
        ))}
      </ul>
      <p className="ctx-say" title={rest.replace(/\.$/, "")}>
        <strong>{lead}</strong>
      </p>
      {props.autoWindow && <AutoWindowRow auto={props.autoWindow} busy={props.busy} />}
      {asked.error && <p className="side-error">{asked.error}</p>}
      <div className="ctx-acts">
        {props.canCompact && (
          <button
            type="button"
            className="ctx-compact"
            disabled={props.queued || count.recounting}
            title={props.busy ? "Sent when this turn ends" : "The agent sums up the thread and carries on from the summary"}
            onClick={props.onCompact}
          >
            <CommandIcon name="compact" />
            {compactLabel(props.busy, props.queued)}
          </button>
        )}
        <button type="button" className="ctx-new" onClick={props.onNewThread}>
          New thread
        </button>
        {help && <span className="ctx-help">{help}</span>}
      </div>
    </div>
  );
}
