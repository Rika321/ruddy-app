import { createContext, useContext, useEffect, useRef } from "react";
import type { ReactNode } from "react";
import { AFTER_THIS_TURN, KIND_ORDER, kindName, leadWord, offNote } from "../lib/commands";
import type { Choice, Command, CommandIconName, CommandKind } from "../lib/commands";
import "../commands.css";

const SHAPES: Record<CommandIconName, ReactNode> = {
  goal: <path d="M12 3a9 9 0 1 0 0 18a9 9 0 0 0 0-18M12 8a4 4 0 1 0 0 8a4 4 0 0 0 0-8M12 12h.01" />,
  loop: <path d="M17 2l4 4-4 4M3 11v-1a4 4 0 0 1 4-4h14M7 22l-4-4 4-4M21 13v1a4 4 0 0 1-4 4H3" />,
  btw: <path d="M21 12a8 8 0 0 1-11.8 7L4 20l1.1-4.6A8 8 0 1 1 21 12ZM9.6 9.6a2.5 2.5 0 1 1 3.6 2.2c-.7.4-1.2.9-1.2 1.7M12 16.6h.01" />,
  met: <path d="m5 12.5 4.5 4.5L19 7.5" />,
  pause: <path d="M9 6v12M15 6v12" />,
  compact: <path d="M4 14h6v6M20 10h-6V4M14 10l7-7M3 21l7-7" />,
  status: <path d="M12 3a9 9 0 1 0 0 18a9 9 0 0 0 0-18M12 11v6M12 7.5h.01" />,
  undo: <path d="M9 14L4 9l5-5M4 9h10a6 6 0 0 1 0 12h-3" />,
  mcp: <path d="M9 3v5M15 3v5M6 8h12v3a6 6 0 0 1-12 0zM12 17v4" />,
  usage: <path d="M4 20V10M10 20V4M16 20v-8M22 20H2" />,
  context: (
    <>
      <circle cx="12" cy="12" r="9" opacity="0.35" />
      <path d="M12 3a9 9 0 0 1 9 9" />
    </>
  ),
  rename: <path d="M4 20h4L19 9l-4-4L4 16zM13.5 6.5l4 4" />,
  copy: <path d="M9 9h11v11H9zM5 15H4V4h11v1" />,
  export: <path d="M12 3v12M7 10l5 5 5-5M4 21h16" />,
  fork: <path d="M6 3v12M18 9a3 3 0 1 0 0-6a3 3 0 0 0 0 6M6 21a3 3 0 1 0 0-6a3 3 0 0 0 0 6M18 9a9 9 0 0 1-9 9" />,
  plus: <path d="M12 5v14M5 12h14" />,
  stop: <path d="M7 7h10v10H7z" />,
  model: <path d="M21 8l-9-5-9 5v8l9 5 9-5zM3 8l9 5 9-5M12 13v8" />,
  reasoning: <path d="M9 18h6M10 22h4M12 2a7 7 0 0 0-4 12.7V16h8v-1.3A7 7 0 0 0 12 2Z" />,
  plan: <path d="M3 6h1M3 12h1M3 18h1M8 6h13M8 12h13M8 18h13" />,
  access: <path d="M12 3l8 3v6c0 4.5-3.2 7.8-8 9-4.8-1.2-8-4.5-8-9V6z" />,
  fast: <path d="M13 2L4 14h7l-1 8 9-12h-7z" />,
  skill: <path d="M12 3l1.8 5.2L19 10l-5.2 1.8L12 17l-1.8-5.2L5 10l5.2-1.8zM19 16l.8 2.2L22 19l-2.2.8L19 22l-.8-2.2L16 19l2.2-.8z" />,
  panel: <path d="M12 4v10M7 9h10M7 20h10" />,
  settings: <path d="M4 6h10M18 6h2M4 12h4M12 12h8M4 18h12M16 4v4M10 10v4M18 16v4" />,
  sidebar: <path d="M4 5h16v14H4zM9 5v14" />,
  theme: <path d="M20 14.5A8 8 0 0 1 9.5 4a8 8 0 1 0 10.5 10.5Z" />,
  dot: <path d="M12 12h.01" />,
};

export function CommandIcon({ name }: { name: CommandIconName }) {
  return (
    <svg className="cmd-i" viewBox="0 0 24 24" aria-hidden="true">
      {SHAPES[name]}
    </svg>
  );
}

/** The slash on the composer's button. */
export function SlashIcon() {
  return (
    <svg className="cmd-i" viewBox="0 0 24 24" aria-hidden="true">
      <path d="M9 20 15 4" />
    </svg>
  );
}

/** The words that start a command for the agent of the thread on screen. */
export const CommandWords = createContext<ReadonlySet<string>>(new Set());

/** A sent message's words, with the command it began with marked as one. */
export function Sent({ text }: { text: string }) {
  const lead = leadWord(text, useContext(CommandWords));
  if (!lead) return <>{text}</>;
  return (
    <>
      <span className="cmd-word">{lead}</span>
      {text.slice(lead.length)}
    </>
  );
}

export type KindPick = CommandKind | "all";

/** A command's settings, opened in place of the list. */
export interface Stage {
  command: Command;
  choices: Choice[];
}

interface Props {
  /** The rows to show: what was typed finds them, and the kind picked on the rail keeps them. */
  rows: Command[];
  /** How many rows each kind has for what was typed. */
  counts: Record<KindPick, number>;
  kind: KindPick;
  /** The row the keys are on. */
  active: number;
  /** A command's settings, when one is open. */
  stage: Stage | null;
  /** What was typed after the slash, for saying that nothing matches. */
  typed: string;
  agentName: string;
  /** No room above the composer: the list opens under it. */
  below: boolean;
  /** Too narrow for a rail beside the list: the kinds go across the top. */
  narrow: boolean;
  onKind(kind: KindPick): void;
  onActive(index: number): void;
  onPick(index: number): void;
  onBack(): void;
}

/**
 * The list "/" opens: the kinds of command on a rail, the commands beside it, and a line that
 * says what the one the keys are on will do. The box keeps the keyboard, so nothing in here
 * takes the focus: a press is kept from moving it.
 */
export function CommandMenu({ rows, counts, kind, active, stage, typed, agentName, below, narrow, onKind, onActive, onPick, onBack }: Props) {
  const list = useRef<HTMLDivElement>(null);
  // The row the keys are on stays in sight.
  useEffect(() => {
    list.current?.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: "nearest" });
  }, [active, stage, rows.length]);

  const look = ["cmd-menu", below && "below", narrow && "narrow", stage && "staged"].filter(Boolean).join(" ");
  const on = stage ? null : (rows[active] ?? null);

  return (
    <div className={look} onMouseDown={(event) => event.preventDefault()}>
      <div className="cmd-body">
        {!stage && (
          <div className="cmd-rail" role="tablist" aria-label="Kinds of command" aria-orientation={narrow ? "horizontal" : "vertical"}>
            {(["all", ...KIND_ORDER] as KindPick[]).map((id) => (
              <button
                key={id}
                type="button"
                role="tab"
                tabIndex={-1}
                aria-selected={kind === id}
                disabled={counts[id] === 0 && kind !== id}
                onClick={() => onKind(id)}
              >
                <span className="cmd-kind">{id === "all" ? "All" : kindName(id, agentName)}</span>
                <span className="cmd-count">{counts[id]}</span>
              </button>
            ))}
          </div>
        )}

        <div ref={list} className="cmd-list" role="listbox" aria-label={stage ? stage.command.name : "Commands"}>
          {stage ? (
            <>
              <button type="button" className="cmd-back" tabIndex={-1} onClick={onBack}>
                <svg className="cmd-i" viewBox="0 0 24 24" aria-hidden="true">
                  <path d="m15 6-6 6 6 6" />
                </svg>
                <strong>{stage.command.name}</strong>
                <span className="cmd-back-hint">⌫ goes back</span>
              </button>
              {stage.choices.length === 0 && <p className="cmd-none">Nothing by that name. ⌫ shows them all again.</p>}
              {stage.choices.map((choice, index) => (
                <button
                  key={choice.id}
                  type="button"
                  role="option"
                  tabIndex={-1}
                  className="cmd-row"
                  aria-selected={index === active}
                  onMouseMove={() => index !== active && onActive(index)}
                  onClick={() => onPick(index)}
                >
                  <CommandIcon name="dot" />
                  <span className="cmd-name">{choice.name}</span>
                  <span className="cmd-desc">{choice.desc}</span>
                  {choice.picked && (
                    <svg className="cmd-i cmd-picked" viewBox="0 0 24 24" role="img" aria-label="Picked">
                      <path d="m5 12.5 4.5 4.5L19 7.5" />
                    </svg>
                  )}
                </button>
              ))}
            </>
          ) : rows.length === 0 ? (
            <p className="cmd-none">
              {typed
                ? `No command matches /${typed}. ↩ sends it to ${agentName} as you wrote it.`
                : "Nothing of this kind here."}
            </p>
          ) : (
            rows.map((row, index) => (
              <button
                key={row.id}
                type="button"
                role="option"
                tabIndex={-1}
                className={row.kind === "agent" ? "cmd-row own" : "cmd-row"}
                aria-selected={index === active}
                aria-disabled={row.off ? true : undefined}
                onMouseMove={() => index !== active && onActive(index)}
                onClick={() => onPick(index)}
              >
                <CommandIcon name={row.icon} />
                <span className="cmd-name">{row.name}</span>
                <span className="cmd-desc">{row.off ?? (row.queued ? AFTER_THIS_TURN : row.desc)}</span>
                <span className="cmd-hint">{row.hint ?? row.typed}</span>
              </button>
            ))
          )}
        </div>
      </div>

      {on && (
        <div className="cmd-foot">
          <span className="cmd-word">{on.typed}</span>
          {on.words?.ghost && <span className="cmd-arg">{on.words.ghost}</span>}
          <span className="cmd-about">
            {on.off
              ? offNote(on)
              : on.queued
                ? "Sent when this turn ends."
                : on.words
                  ? (on.words.note ?? "")
                  : on.choices
                    ? `Opens what ${on.name.toLowerCase()} can be set to.`
                    : on.desc}
          </span>
          <span className="cmd-keys">↩ to pick</span>
        </div>
      )}
    </div>
  );
}
