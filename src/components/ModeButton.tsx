import { useCallback, useEffect, useRef, useState } from "react";
import type { KeyboardEvent } from "react";
import { useDismiss } from "../lib/dismiss";
import { modesFor, pickedModel } from "../lib/options";
import type { AgentOptions, RunOptions } from "../lib/types";
import { Icon } from "./Icon";
import { ModeIcon } from "./ModeIcon";
import { placeStyle, sideFor, usePlace, wholeHeight } from "./ModelPicker";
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
  const menu = useRef<HTMLDivElement>(null);
  const close = useCallback(() => setOpen(false), []);
  useDismiss(wrap, open, close);

  // Over the button, or under it where the pane ends too soon above, as on a project's home in a short window.
  const place = usePlace(open, menu, (el) => ({ ...sideFor(wrap.current ?? el, wholeHeight(el)), narrow: false }));
  const placed = place !== null;

  // Once placed, the menu opens on what is picked, so the arrow keys go on from there.
  useEffect(() => {
    if (placed) menu.current?.querySelector<HTMLElement>('[aria-checked="true"]')?.focus();
  }, [placed]);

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
        title={mode.name}
        onClick={() => setOpen(!open)}
      >
        <ModeIcon mode={mode} small />
        <span className="mode-name">{mode.name}</span>
        <Icon name={open ? "down" : "up"} small />
      </button>
      {open && (
        <div ref={menu} className={place?.below ? "mode-menu below" : "mode-menu"} style={placeStyle(place)} role="menu" aria-label={asks} onKeyDown={onKeyDown}>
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
              <ModeIcon mode={m} />
              <span className="name">{m.name}</span>
              {m.value === mode.value && <Icon name="check" small />}
            </button>
          ))}
        </div>
      )}
    </div>
  );
}
