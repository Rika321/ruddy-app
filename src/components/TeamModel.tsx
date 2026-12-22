import { useEffect, useRef, useState } from "react";
import type { KeyboardEvent } from "react";
import { createPortal } from "react-dom";
import { FULL_LABEL, canBeFast, foldModels, fullTitle, isFast, levelName, levelsFor, modelWords, modelsFor, resolvedWords, withDefault, withLevel, withModel, workerMode } from "../lib/team";
import { cliDefault, defaultEffortName, pickTitle, resolvePick } from "../lib/options";
import type { AgentOptions, TeamMember } from "../lib/types";
import { floatStyle, useFloatPlace } from "../lib/floatMenu";
import "../team.css";
import { Icon } from "./Icon";

interface Props {
  /** The agent's id, for what full control means on it. */
  agent: string;
  /** The agent's name, for what is read out. */
  name: string;
  member: TeamMember;
  /** What the agent has listed. */
  offered: AgentOptions | null | undefined;
  /** The manager, where there is one: Full control's tooltip names the mode the agent works in without it. */
  lead?: { agent: string; mode?: string | null } | null;
  onChange(change: Partial<TeamMember>): void;
}

function Check() {
  return (
    <svg className="tp-mark" viewBox="0 0 24 24" width={14} height={14} aria-hidden="true">
      <path d="m5 12.5 4.5 4.5L19 7.5" />
    </svg>
  );
}

/** On the chip of an agent with full control: a shield with a line through, as Full access has. */
export function FullMark() {
  return (
    <svg className="tp-full-mark" viewBox="0 0 24 24" width={13} height={13} aria-hidden="true">
      <path d="M12 3 5 6v6c0 4.5 3 7.5 7 9 4-1.5 7-4.5 7-9V6zM3 3l18 18" />
    </svg>
  );
}

/** Standard or Fast, under an agent's models, where the model it runs on has a fast output. */
export function SpeedPick({ member, offered, onChange }: { member: TeamMember; offered: AgentOptions | null | undefined; onChange(change: Partial<TeamMember>): void }) {
  if (!canBeFast(member, offered)) return null;
  const fast = isFast(member);
  return (
    <div className="tp-speed" role="group" aria-label="Speed">
      <button type="button" aria-pressed={!fast} onClick={() => onChange({ speed: null })}>
        Standard
      </button>
      <button type="button" aria-pressed={fast} onClick={() => onChange({ speed: "fast" })}>
        <svg viewBox="0 0 24 24" width={12} height={12} aria-hidden="true">
          <path d="M13 2 4 14h7l-1 8 9-12h-7z" fill="currentColor" />
        </svg>
        Fast
      </button>
    </div>
  );
}

/** Full control, at the foot of an agent's model menu: a switch, in red while it is on. */
export function FullSwitch({ agent, member, offered, lead, onChange }: Pick<Props, "agent" | "member" | "offered" | "lead" | "onChange">) {
  // Without it, the agent works at the manager's level (team.rs mode_of): its tooltip names that mode.
  const autoOk = offered?.models.find((m) => m.value === (member.model ?? null))?.autoMode ?? true;
  const off = lead ? workerMode(lead.agent, lead.mode ?? null, agent, false, autoOk) : null;
  const offName = off ? (offered?.modes.find((m) => m.value === off)?.name ?? null) : null;
  return (
    <div className="tp-access">
      <button
        type="button"
        role="switch"
        className="tp-full"
        aria-checked={Boolean(member.full)}
        title={offName ? `${fullTitle(agent)}\nOff: ${offName}` : fullTitle(agent)}
        onClick={() => onChange({ full: !member.full })}
      >
        <span className="tp-switch" aria-hidden="true" />
        <span>{FULL_LABEL}</span>
      </button>
    </div>
  );
}

/**
 * What an agent's model menu holds, in the Team panel and in Settings: Default and its models (the
 * older ones of a long list folded under one line), beside the reasoning levels; speed and full
 * control on one line under them.
 */
export function ModelMenuBody({ agent, name, member, offered, lead, onChange }: Props) {
  const [older, setOlder] = useState(false);
  const models = modelsFor(offered);
  const levels = levelsFor(member, offered);
  const fold = foldModels(models);
  // What Default comes to, beside it: the agent's own model and level, and on the picked model its own level.
  const usual = cliDefault(offered);
  const usualLevel = defaultEffortName(member, offered);
  const now = resolvePick(member, offered);
  const ownLevel = Boolean(now?.ownEffort);
  // The model in use stays in sight when its line is folded, and so does its check mark.
  const olderShown = older ? fold.older : fold.older.filter((model) => model.value === member.model);
  const hidden = fold.older.length - olderShown.length;
  const tabStop = (on: boolean) => (on ? undefined : -1);
  return (
    <>
      <div className="tp-cols">
        <div className="tp-models" role="radiogroup" aria-label="Model">
          <button
            type="button"
            role="radio"
            aria-checked={!member.model}
            tabIndex={tabStop(!member.model)}
            className={usual?.words ? "two" : undefined}
            title={`Its own setting in ${name}${offered?.defaultSource ? `\n${offered.defaultSource}` : ""}`}
            onClick={() => onChange(withModel(member, null, offered))}
          >
            <span className="mi-stack">
              <span>Default</span>
              {usual?.words && <span className="mi-res">{usual.words}</span>}
            </span>
            {!member.model && <Check />}
          </button>
          {[...fold.newer, ...olderShown].map((model) => {
            const on = member.model === model.value;
            return (
              <button
                key={model.value}
                type="button"
                role="radio"
                aria-checked={on}
                tabIndex={tabStop(on)}
                title={model.description || undefined}
                onClick={() => onChange(withModel(member, model, offered))}
              >
                <span>{model.name}</span>
                {on && <Check />}
              </button>
            );
          })}
          {(older || hidden > 0) && (
            <button type="button" className="tp-older" aria-expanded={older} onClick={() => setOlder(!older)}>
              <svg className="tp-mark" viewBox="0 0 24 24" width={13} height={13} aria-hidden="true">
                <path d={older ? "m6 15 6-6 6 6" : "m6 9 6 6 6-6"} />
              </svg>
              {older ? "Hide older models" : `Show ${hidden} older model${hidden === 1 ? "" : "s"}`}
            </button>
          )}
        </div>
        <div className="tp-levels" role="radiogroup" aria-label="Reasoning">
          <h3>Reasoning</h3>
          {levels.length > 0 && (
            <button
              type="button"
              role="radio"
              aria-checked={!ownLevel}
              tabIndex={tabStop(!ownLevel)}
              title={`Its own setting in ${name}`}
              onClick={() => onChange(withLevel(null))}
            >
              <span>Default</span>
              {usualLevel && <span className="mi-res">({usualLevel})</span>}
              {!ownLevel && <Check />}
            </button>
          )}
          {levels.map((level) => {
            const on = ownLevel && member.effort === level;
            return (
              <button
                key={level}
                type="button"
                role="radio"
                aria-checked={on}
                tabIndex={tabStop(on)}
                onClick={() => onChange(withLevel(level))}
              >
                <span>{levelName(level)}</span>
                {on && <Check />}
              </button>
            );
          })}
          {levels.length === 0 && <p>None</p>}
        </div>
      </div>
      {now && !now.follows && usual?.words && (
        <button type="button" className="rd-reset" onClick={() => onChange(withDefault(member, offered))}>
          <Icon name="reset" small />
          <span>
            Use CLI default <span className="mi-res">({usual.words})</span>
          </span>
        </button>
      )}
      <div className="tp-foot">
        <SpeedPick member={member} offered={offered} onChange={onChange} />
        <FullSwitch agent={agent} member={member} offered={offered} lead={lead} onChange={onChange} />
      </div>
    </>
  );
}

/**
 * Settings: the model and reasoning an agent is given on the usual team, as the Team panel picks
 * them, and full control. The menu is drawn over the page, so the card the chip sits in does not cut it off.
 */
export function TeamModel({ agent, name, member, offered, onChange }: Props) {
  const [open, setOpen] = useState(false);
  const chip = useRef<HTMLButtonElement>(null);
  const box = useRef<HTMLDivElement>(null);
  const words = modelWords(member, offered);
  // The model and level it runs on, named also on Default: quiet then, crisp when picked.
  const resolved = resolvedWords(member, offered);
  const shown = resolved?.words ?? words ?? "Default";
  const follows = resolved ? resolved.follows : words === null;
  // Under the chip where the whole menu fits, else over it.
  const place = useFloatPlace(open ? agent : null, () => chip.current, box, "down");

  // It opens on what is picked.
  useEffect(() => {
    if (open && place) box.current?.querySelector<HTMLElement>('[aria-checked="true"]')?.focus();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open, place === null]);

  // A press elsewhere, a scroll of the page under it or a new window size closes it.
  useEffect(() => {
    if (!open) return;
    const outside = (target: EventTarget | null) =>
      !box.current?.contains(target as Node) && !chip.current?.contains(target as Node);
    const onDown = (event: MouseEvent) => {
      if (outside(event.target)) setOpen(false);
    };
    const onScroll = (event: Event) => {
      if (!box.current?.contains(event.target as Node)) setOpen(false);
    };
    const onResize = () => setOpen(false);
    document.addEventListener("mousedown", onDown);
    document.addEventListener("scroll", onScroll, true);
    window.addEventListener("resize", onResize);
    return () => {
      document.removeEventListener("mousedown", onDown);
      document.removeEventListener("scroll", onScroll, true);
      window.removeEventListener("resize", onResize);
    };
  }, [open]);

  function shut() {
    setOpen(false);
    chip.current?.focus();
  }

  function onKeyDown(event: KeyboardEvent<HTMLElement>) {
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      shut();
      return;
    }
    const target = event.target as HTMLElement;
    const groups = [...(box.current?.querySelectorAll<HTMLElement>('[role="radiogroup"], .tp-speed, .tp-access') ?? [])];
    const group = target.closest<HTMLElement>('[role="radiogroup"], .tp-speed, .tp-access');
    // Tab goes between the groups and the switch; past either end it is back on the chip.
    if (event.key === "Tab" && group) {
      const at = groups.indexOf(group) + (event.shiftKey ? -1 : 1);
      if (at < 0 || at >= groups.length) {
        event.preventDefault();
        shut();
      }
      return;
    }
    // The arrows move within a group and pick as they go.
    const arrow = ["ArrowDown", "ArrowRight", "ArrowUp", "ArrowLeft"].indexOf(event.key);
    if (!group || arrow < 0 || !target.matches('[role="radio"]')) return;
    event.preventDefault();
    const items = [...group.querySelectorAll<HTMLElement>('[role="radio"]')];
    const next = items[(items.indexOf(target) + (arrow < 2 ? 1 : -1) + items.length) % items.length];
    next?.focus();
    next?.click();
  }

  const label = `Model and reasoning for ${name}`;

  return (
    <>
      <button
        ref={chip}
        type="button"
        className={follows ? "tp-model who-model rd follow" : "tp-model who-model rd own"}
        data-picked={words !== null}
        aria-haspopup="dialog"
        aria-expanded={open}
        aria-label={`${label}: ${follows ? "Default, " : ""}${shown}${member.full ? `, ${FULL_LABEL.toLowerCase()}` : ""}`}
        title={pickTitle(name, member, offered) ?? "Model and reasoning"}
        onClick={() => setOpen(!open)}
      >
        {member.full && <FullMark />}
        <span className="tp-model-text">{shown}</span>
        <Icon name="down" small />
      </button>
      {open &&
        createPortal(
          <div
            ref={box}
            className="tp-menu tp-float who-float"
            role="dialog"
            aria-label={label}
            style={floatStyle(place)}
            onKeyDown={onKeyDown}
          >
            <ModelMenuBody agent={agent} name={name} member={member} offered={offered} onChange={onChange} />
          </div>,
          document.body,
        )}
    </>
  );
}
