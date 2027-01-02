import { useEffect, useRef, useState } from "react";
import type { CSSProperties, ReactNode, RefObject } from "react";
import "../context.css";
import { CommandIcon } from "./CommandMenu";
import { CopyButton } from "./CopyButton";
import { Icon } from "./Icon";
import { placeFor, placeStyle, usePlace } from "./ModelPicker";
import {
  FULL_AT,
  WARN_AT,
  cardSentence,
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
  const place = usePlace(true, pop, (at) => placeFor(at, POP_ROOMY, POP_WIDE));
  const close = useRef(props.onClose);
  close.current = props.onClose;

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
    <div ref={pop} className={place?.below ? "ctx-pop below" : "ctx-pop"} style={placeStyle(place)}>
      {props.children}
    </div>
  );
}

/** How far the tip reaches past the ring on the right (context.css). */
const TIP_OUT = 6;

/** How far right the tip moves so that it starts inside the box: in a narrow pane its left side is cut off otherwise. */
function tipShift(ring: HTMLElement | null, tip: HTMLElement | null): number {
  const box = ring?.closest(".composer");
  if (!ring || !tip || !box) return 0;
  const left = ring.getBoundingClientRect().right + TIP_OUT - tip.getBoundingClientRect().width;
  return Math.max(0, Math.ceil(box.getBoundingClientRect().left - left));
}

/** Compact on the ring, near the end: now, or (while the agent works) queued for the end of the turn. */
export interface RingCompact {
  busy: boolean;
  queued: boolean;
  onCompact(): void;
}

/**
 * How full the thread's context is, beside the mic, as Claude Code's own app has it: quiet until
 * it matters. The percentage is written from 75%, when the ring turns amber; from 90% it is red
 * and the ring becomes a pill with Compact on it (candidate C of mockups/context-warning).
 * Pointed at, it says the tokens and when the agent compacts; pressed, it opens the card, which
 * floats over the thread like the model's panel.
 */
export function ContextRing(props: { count: ContextCount; agentName: string; named: boolean; open: boolean; onToggle(): void; card?: ReactNode; onClose?(): void; compact?: RingCompact }) {
  const { count, compact } = props;
  const ring = useRef<HTMLSpanElement>(null);
  const button = useRef<HTMLButtonElement>(null);
  const tip = useRef<HTMLSpanElement>(null);
  const [shift, setShift] = useState(0);
  // Found as the tip is asked for: the buttons beside the ring come and go, and move it.
  const placeTip = () => setShift(tipShift(ring.current, tip.current));
  const written = !count.recounting && count.percent >= WARN_AT;
  const nearEnd = Boolean(compact) && !count.recounting && count.percent >= FULL_AT;
  const lines = tipLines(count, props.agentName);
  return (
    <>
      {/* Before the ring, placed against the box: the row's own spacing and order stay as they are. */}
      {props.open && props.card && (
        <ContextPop ring={ring} button={button} onClose={props.onClose ?? props.onToggle}>
          {props.card}
        </ContextPop>
      )}
      <span
        ref={ring}
        className={`ctx-ring ${count.tone}${count.recounting ? " recounting" : ""}${props.open ? " open" : ""}${nearEnd ? " near-end" : ""}`}
        onPointerEnter={placeTip}
        onFocus={placeTip}
      >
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
        {nearEnd && compact && (
          <button
            type="button"
            className="ctx-ring-compact"
            aria-label={compact.queued ? "Compact queued" : "Compact"}
            disabled={compact.queued}
            title={compact.queued ? "Sent when this turn ends" : compact.busy ? "After this turn" : undefined}
            onClick={compact.onCompact}
          >
            <CommandIcon name="compact" />
            <span className="ctx-ring-compact-word">{compact.queued ? "Queued" : "Compact"}</span>
          </button>
        )}
        <span ref={tip} className="ctx-tip" style={shift ? { right: -TIP_OUT - shift } : undefined} aria-hidden="true">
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

/** The card's Compact: now, or (while the agent works) queued for the end of the turn. */
function compactLabel(busy: boolean, queued: boolean): string {
  return queued ? "Compact queued" : busy ? "Compact after this turn" : "Compact now";
}

/**
 * Where the agent compacts by itself, as Claude's app offers it in its Context card: a window for
 * Claude Code and Antigravity, a point in the model's window for Codex, Grok Build and Pi.
 */
export interface AutoWindow {
  /** What it is on now: the agent's own pick for the model, or a size the user set. */
  value: "auto" | number;
  /** The row's name. */
  label: string;
  /** A size this close to how full the thread is, or closer, cannot be picked. */
  room: number;
  /** The agent the window is for, as the card names it. */
  agentName: string;
  /** Where the agent compacts by itself, when the card knows it: shown on Auto. */
  autoAt?: number;
  sizes: number[];
  /** How full the thread is: a size it has outgrown cannot be picked, as in Claude's app. */
  used: number;
  onPick(value: "auto" | number): void;
}

/** Sizes Claude Code and Antigravity take (100k to 1M), as offered in Claude's app. */
const SIZES = [1_000_000, 800_000, 600_000, 400_000, 200_000];
/** A size this close to how full the thread is, or closer, cannot be picked (Claude's rule). */
const ROOM = 50_000;
/** Who chose it where Ruddy leaves it alone: the environment or the agent's config, a project's own settings, auto-compaction off, an unknown model. */
const NOT_PICKED_HERE = new Set(["env", "project", "disabled", "unknown-model"]);

/**
 * What to offer from what came with the card, or null where none is offered: chosen where Ruddy
 * leaves it alone (`NOT_PICKED_HERE`), or nothing to pick from. Claude Code and Antigravity offer
 * a window (not one of 200k and less that the user did not set); Codex, Grok Build and Pi a point
 * in the model's window, from the sizes that fit it.
 */
export function autoWindowOf(
  figures: ContextFigures | null | undefined,
  used: number,
  onPick: AutoWindow["onPick"],
  agentName = "Claude Code",
  agent = "claude",
): AutoWindow | null {
  const window = figures?.window ?? 0;
  const source = figures?.source;
  if (!source || !window || NOT_PICKED_HERE.has(source)) return null;
  const set = source === "settings";
  if (agent === "codex" || agent === "grok" || agent === "pi") {
    const at = figures?.compactsAt ?? 0;
    if (!at) return null;
    const offered = figures?.sizes ?? [];
    if (!offered.length && !set) return null;
    const sizes = [...new Set([...offered, ...(set ? [at] : [])])].sort((a, b) => b - a);
    const room = window < 150_000 ? 32_000 : ROOM;
    return { value: set ? at : "auto", label: "Auto-compact at", room, agentName, autoAt: set ? undefined : at, sizes, used, onPick };
  }
  if (!set && window <= 200_000) return null;
  const sizes = [...new Set([...SIZES, ...(set ? [window] : [])])].sort((a, b) => b - a);
  return { value: set ? window : "auto", label: "Auto-compact window", room: ROOM, agentName, autoAt: set ? undefined : window, sizes, used, onPick };
}

/** One row: the window's name, and its choices. Picking one tells the agent (Claude Code: /autocompact). */
function AutoWindowRow({ auto, busy }: { auto: AutoWindow; busy: boolean }) {
  // Antigravity's Auto is Ruddy's choice on Claude models (400k, as Claude Code's auto), its own on the others (512k).
  const whose =
    auto.agentName === "Claude Code"
      ? "the window Claude Code picks for the model"
      : auto.label === "Auto-compact at"
        ? `where ${auto.agentName} compacts by itself`
        : "the usual window for the model";
  const autoTitle = `Recommended: ${whose}${auto.autoAt ? ` (${tokensShort(auto.autoAt)})` : ""}`;
  const choices: { value: "auto" | number; label: string; title?: string; off: boolean }[] = [
    { value: "auto", label: "Auto", title: autoTitle, off: false },
    ...auto.sizes.map((size) => ({
      value: size,
      label: tokensShort(size),
      title: size !== auto.value && auto.used >= size - auto.room ? "Fuller than this already" : undefined,
      off: size !== auto.value && auto.used >= size - auto.room,
    })),
  ];
  return (
    <div className="ctx-auto">
      <span className="ctx-auto-name" id="ctx-auto-name">
        {auto.label}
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
  /** The agent's auto-compact window (Claude Code, Antigravity), where it can be picked. */
  autoWindow?: AutoWindow | null;
  onCompact(): void;
  onNewThread(): void;
  onDismiss(): void;
}) {
  const { count, asked, agentName } = props;
  const parts = stretches(count, asked.figures);
  const { lead, rest } = cardSentence(count, agentName);
  const note = [agentName, props.modelName, asked.pending && agentName === "Claude Code" ? "asking what fills it" : null]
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
