import { useCallback, useEffect, useRef, useState } from "react";
import type { KeyboardEvent } from "react";
import { useDismiss } from "../lib/dismiss";
import { modesFor, pickedModel } from "../lib/options";
import type { AgentOptions, RunOptions } from "../lib/types";
import { Icon } from "./Icon";
import "../boxrow.css";

interface Props {
  offered: AgentOptions | null | undefined;
  picked: RunOptions;
  /** The agent the next message goes to, by name. */
  agentName: string;
  onMode(mode: string): void;
}

/**
 * What the agent may do without asking, as a button of its own at the left of the box's controls
 * (candidate A of the box mocks, after Codex's access button). The model picker's foot still has it too.
 */
export function ModeButton({ offered, picked, agentName, onMode }: Props) {
  const [open, setOpen] = useState(false);
  const wrap = useRef<HTMLDivElement>(null);
  const button = useRef<HTMLButtonElement>(null);
  const close = useCallback(() => setOpen(false), []);
  useDismiss(wrap, open, close);

  // The menu opens on what is picked, so the arrow keys go on from there.
  useEffect(() => {
    if (open) wrap.current?.querySelector<HTMLElement>('[role="menu"] [aria-checked="true"]')?.focus();
  }, [open]);

  if (!offered) return null;
  const modes = modesFor(pickedModel(picked, offered), offered);
  const mode = modes.find((m) => m.value === (picked.mode ?? offered.defaultMode)) ?? modes[0];
  if (!mode) return null;
  const asks = `What ${agentName} may do without asking`;

  function onKeyDown(event: KeyboardEvent<HTMLElement>) {
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      setOpen(false);
      button.current?.focus();
      return;
    }
    if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
    event.preventDefault();
    const items = [...(wrap.current?.querySelectorAll<HTMLElement>('[role="menuitemradio"]') ?? [])];
    const at = items.indexOf(event.target as HTMLElement);
    const step = event.key === "ArrowDown" ? 1 : -1;
    items[(at + step + items.length) % items.length]?.focus();
  }

  return (
    <div className="mode-wrap" ref={wrap}>
      <button
        ref={button}
        type="button"
        className={mode.risky ? "mode-btn risky" : "mode-btn"}
        aria-haspopup="menu"
        aria-expanded={open}
        aria-label={`${asks}: ${mode.name}`}
        title={mode.description || mode.name}
        onClick={() => setOpen(!open)}
      >
        <svg className="glyph" viewBox="0 0 24 24" width={15} height={15} fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
          <path d="M12 3 5 6v6c0 4.5 3 7.5 7 9 4-1.5 7-4.5 7-9V6z" />
          {mode.risky && <path d="m3 3 18 18" />}
        </svg>
        <span className="mode-name">{mode.name}</span>
        <Icon name={open ? "down" : "up"} small />
      </button>
      {open && (
        <div className="mode-menu" role="menu" aria-label={asks} onKeyDown={onKeyDown}>
          {modes.map((m) => (
            <button
              key={m.value}
              type="button"
              role="menuitemradio"
              aria-checked={m.value === mode.value}
              className={m.risky ? "mp-mode risky" : "mp-mode"}
              onClick={() => {
                onMode(m.value);
                setOpen(false);
                button.current?.focus();
              }}
            >
              <span className="text">
                <span className="name">{m.name}</span>
                <span className="desc">{m.description}</span>
              </span>
              {m.value === mode.value && <Icon name="check" small />}
            </button>
          ))}
        </div>
      )}
    </div>
  );
}
