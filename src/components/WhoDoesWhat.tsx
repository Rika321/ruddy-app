import { useEffect, useRef, useState } from "react";
import type { KeyboardEvent } from "react";
import { ANSWERS_LABEL, ANSWERS_TITLE, COMMON, PRESETS, answersOf, askable, managerTagsOf, memberOf, tagOf, withManagerTags, withMember } from "../lib/team";
import type { Offered, Preset } from "../lib/team";
import {
  copyKind,
  forgetKind,
  forgetMine,
  keepTeamIn,
  kindOf,
  kindTeam,
  nameTaken,
  nextName,
  presetNamed,
  readKinds,
  renameKind,
  restoreKind,
  sameName,
} from "../lib/assemble";
import type { Kinds, OwnKind } from "../lib/assemble";
import type { AgentStatus, Team, TeamMember } from "../lib/types";
import "../team.css";
import { AgentLogo } from "./AgentLogo";
import { Logo } from "./Logo";
import { CapGroups, capSearch } from "./CapGroups";
import { CapIcon } from "./CapIcon";
import { capIcon, capLook } from "../lib/teamNote";
import { Icon } from "./Icon";
import { Mark } from "./Mark";
import { TeamModel } from "./TeamModel";
import { BIN, COPY, Drawing, EVERY, FOLDER, MORE, RENAME, UNDO, YOURS } from "./Drawing";

interface Props {
  agents: AgentStatus[];
  /** Agents switched off in the section above. Ruddy does not ask them. */
  off: string[];
  /** The usual team for every project. */
  team: Team;
  /** Keeps a change to it, at once. */
  onTeam(team: Team): void;
  /** What each agent has listed, for its model and reasoning. */
  offered: Offered;
  /** The project open behind Settings, which can have a usual team of its own. */
  project: { id: string; name: string } | null;
  /** That project's own usual team, or null while it follows every project's. */
  projectTeam: Team | null;
  /** Keeps a change to the project's own, at once; null takes it away. */
  onProjectTeam(team: Team | null): void;
}

/** What the rows show: a usual team, or a kind of work by its name. */
type Shown = { kind: null } | { kind: string };

/**
 * Settings: who does what (candidate A of the roles mocks, with "set once" A). One row for each
 * agent with the model and reasoning it is given and what Ruddy asks it for, as tags: taken off,
 * added from the common ones, or picked from every capability, which its "+" opens under the row
 * (candidate A of the Settings list mocks) with a search that also takes your own words. One picker
 * in the head (candidate A of the kinds mocks) says what the rows change, at once: every project's
 * usual team, the open project's own, or a kind of work, Ruddy's or yours, as the Team panel's Start
 * from and Save keep them. An agent with no tag is not asked.
 */
export function WhoDoesWhat({ agents, off, team: every, onTeam: onEvery, offered, project, projectTeam, onProjectTeam }: Props) {
  /** The agent whose every capability is open under its row, and the words in its search. */
  const [open, setOpen] = useState<string | null>(null);
  const [query, setQuery] = useState("");
  /** Each agent's "+", to go back to when its list closes from the keyboard. */
  const pluses = useRef(new Map<string, HTMLButtonElement>());
  /** Whether the open project's usual team is shown, not every project's. */
  const [forProject, setForProject] = useState(projectTeam !== null);
  /** The kinds you kept (~/.ruddy/kinds.json), and the one the rows change, if any. */
  const [kinds, setKinds] = useState<Kinds>(readKinds);
  const [shown, setShown] = useState<Shown>({ kind: null });
  /** The picker's menu, or the kind's ⋯, while open; a new kind's name being written; a kind's new name. */
  const [menu, setMenu] = useState<"pick" | "more" | null>(null);
  const [newName, setNewName] = useState<string | null>(null);
  const [renaming, setRenaming] = useState<string | null>(null);
  /** A kind just deleted, and where it was, for Undo. */
  const [gone, setGone] = useState<{ kind: OwnKind; at: number } | null>(null);
  const head = useRef<HTMLDivElement>(null);

  /** Opens an agent's list, or closes the one open. */
  function show(id: string | null) {
    setOpen(id);
    setQuery("");
  }

  // Another project: its own team is shown where it has one.
  useEffect(() => {
    setForProject(projectTeam !== null);
    show(null);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [project?.id]);

  const onProject = forProject && project !== null;
  const usual = onProject ? (projectTeam ?? every) : every;
  const ready = askable(agents, off) ?? [];
  const ids = ready.map((one) => one.id);
  const kind = shown.kind;
  const preset = presetNamed(kind);
  const own = kind && !preset ? (kinds.own.find((k) => sameName(k.name, kind)) ?? null) : null;
  // A kind you wrote with no team yet asks no one, until a tag is added.
  const kindNow = kind ? (kindTeam(kind, every, ids, offered, kinds) ?? { ...every, members: Object.fromEntries(ids.map((id) => [id, { ...memberOf(every, id), on: false, tags: [] }])) }) : null;
  const team = kindNow ?? usual;
  const onTeam = kind
    ? (next: Team) => setKinds(keepTeamIn(kind, next))
    : onProject
      ? (next: Team) => onProjectTeam(next)
      : onEvery;
  const mine = (name: string) => {
    const p = presetNamed(name);
    return Boolean(p && kinds.mine[p.id]);
  };

  /** Shows a usual team, or a kind. */
  function pick(next: Shown, toProject?: boolean) {
    setShown(next);
    if (toProject !== undefined) setForProject(toProject);
    setMenu(null);
    setNewName(null);
    setRenaming(null);
    setGone(null);
    show(null);
    requestAnimationFrame(() => head.current?.querySelector<HTMLElement>(".who-pick")?.focus());
  }

  /** A new kind, made from the rows shown now, and shown. */
  function makeKind(name: string) {
    setKinds(keepTeamIn(name, team));
    pick({ kind: name });
  }

  function commitRename() {
    if (!kind || renaming === null) return;
    const to = kindOf(renaming);
    if (to && !sameName(to, kind)) {
      const next = renameKind(kind, to);
      if (!next) return;
      setKinds(next);
      setShown({ kind: to });
    }
    setRenaming(null);
    requestAnimationFrame(() => head.current?.querySelector<HTMLElement>(".who-pick")?.focus());
  }

  function copyOf(name: string) {
    const made = copyKind(name, team);
    setKinds(made.kinds);
    pick({ kind: made.name });
    setRenaming(made.name);
  }

  function deleteKind(gonner: OwnKind) {
    const at = kinds.own.findIndex((k) => sameName(k.name, gonner.name));
    setKinds(forgetKind(gonner.name));
    pick({ kind: null });
    setGone({ kind: gonner, at });
  }

  function backToRuddys(which: Preset) {
    setKinds(forgetMine(which));
    setMenu(null);
  }

  // A menu closes on a click outside the head, and on Esc, back on its button.
  useEffect(() => {
    if (!menu) return;
    const away = (event: PointerEvent) => {
      if (!head.current?.contains(event.target as Node)) {
        setMenu(null);
        setNewName(null);
      }
    };
    document.addEventListener("pointerdown", away);
    return () => document.removeEventListener("pointerdown", away);
  }, [menu]);

  function onHeadKey(event: KeyboardEvent<HTMLElement>) {
    if (event.key === "Escape" && menu) {
      event.preventDefault();
      event.stopPropagation();
      const from = menu;
      setMenu(null);
      setNewName(null);
      head.current?.querySelector<HTMLElement>(from === "pick" ? ".who-pick" : ".who-kind-more")?.focus();
      return;
    }
    const target = event.target as HTMLElement;
    const inMenu = target.closest<HTMLElement>('[role="menu"]');
    if (inMenu && (event.key === "ArrowDown" || event.key === "ArrowUp") && target.tagName !== "INPUT") {
      event.preventDefault();
      const items = [...inMenu.querySelectorAll<HTMLElement>('[role^="menuitem"]')];
      const at = items.indexOf(target);
      const step = event.key === "ArrowDown" ? 1 : -1;
      items[at < 0 ? 0 : (at + step + items.length) % items.length]?.focus();
    }
  }

  /** Adds a tag. It switches on an agent that was not asked, with what was kept of it. */
  function add(id: string, words: string) {
    const member = memberOf(team, id);
    const tag = tagOf(words);
    if (!tag || (member.on && member.tags.includes(tag))) return;
    onTeam(withMember(team, id, { on: true, tags: member.tags.includes(tag) ? member.tags : [...member.tags, tag] }));
  }

  /** Takes a tag off. With its last tag gone, the agent is not asked. */
  function remove(id: string, tag: string) {
    const tags = memberOf(team, id).tags.filter((t) => t !== tag);
    onTeam(withMember(team, id, tags.length ? { tags } : { tags, on: false }));
  }

  const change = (id: string, next: Partial<TeamMember>) => onTeam(withMember(team, id, next));

  /** A capability pressed in the list: on if it was off, off if it was on. */
  function flip(id: string, cap: string, tags: string[]) {
    if (tags.includes(cap)) remove(id, cap);
    else add(id, cap);
  }

  /** A tag the project has and every project's team does not. */
  const isNew = (id: string, tag: string) => {
    if (!onProject || kind) return false;
    const there = memberOf(every, id);
    return !there.on || !there.tags.includes(tag);
  };

  const newKind = newName === null ? "" : kindOf(newName);
  const newTaken = Boolean(newKind) && nameTaken(newKind, kinds);
  const checked = <Mark name="check" size={13} />;

  /** A usual team, or a kind of work: Ruddy's, then yours, then a new one from the rows shown. */
  const pickMenu = (
    <div className="who-menu who-pick-menu" role="menu" aria-label="What to change">
      <div className="tp-save-label">Usual swarm</div>
      <button type="button" role="menuitemradio" aria-checked={!kind && !onProject} autoFocus={!kind && !onProject} onClick={() => pick({ kind: null }, false)}>
        <Drawing d={EVERY} size={15} />
        <span>Every project</span>
        {!kind && !onProject && checked}
      </button>
      {project && (
        <button
          type="button"
          role="menuitemradio"
          aria-checked={!kind && onProject}
          autoFocus={!kind && onProject}
          title={projectTeam ? undefined : "Follows every project’s swarm until you change it here"}
          onClick={() => pick({ kind: null }, true)}
        >
          <Drawing d={FOLDER} size={15} />
          <span>{project.name}</span>
          {!kind && onProject && checked}
        </button>
      )}
      <div className="tp-start-sep" role="separator" />
      <div className="tp-save-label">Kind of work</div>
      {[...PRESETS.map((p) => ({ name: p.name, preset: p as Preset | null })), ...kinds.own.map((k) => ({ name: k.name, preset: null as Preset | null }))].map(
        ({ name, preset: p }, i) => {
          const on = Boolean(kind) && sameName(kind as string, name);
          return (
            <div key={p ? p.id : `own:${name}`} className="who-menu-row">
              {i === PRESETS.length && <div className="tp-start-sep" role="separator" />}
              <button
                type="button"
                role="menuitemradio"
                aria-checked={on}
                autoFocus={on}
                data-preset={p?.id}
                data-kind={p ? undefined : "yours"}
                onClick={() => pick({ kind: name })}
              >
                <Drawing d={p ? p.icon : YOURS} size={15} className="tp-preset-icon" />
                <span>{name}</span>
                {mine(name) && <em className="tp-mine">yours</em>}
                {on && checked}
              </button>
            </div>
          );
        },
      )}
      {newName === null ? (
        <button type="button" role="menuitem" onClick={() => setNewName(nextName(kind ?? "My swarm", kinds))}>
          <Mark name="plus" size={15} />
          <span>New kind…</span>
        </button>
      ) : (
        <label className="tp-kind-field tp-new-kind" data-taken={newTaken || undefined} title={newTaken ? "A kind has this name already" : undefined}>
          <Drawing d={YOURS} size={15} className="tp-preset-icon" />
          <input
            type="text"
            value={newName}
            aria-label="Name of the new kind"
            aria-invalid={newTaken}
            autoComplete="off"
            spellCheck={false}
            autoFocus
            onFocus={(event) => event.currentTarget.select()}
            onChange={(event) => setNewName(event.target.value)}
            onKeyDown={(event) => {
              if (event.key !== "Enter" || event.nativeEvent.isComposing) return;
              event.preventDefault();
              if (newKind && !newTaken) makeKind(newKind);
            }}
          />
          {newKind && !newTaken && (
            <kbd className="tp-key" aria-hidden="true">
              ↩
            </kbd>
          )}
        </label>
      )}
    </div>
  );

  return (
    <section className="set-sec" aria-labelledby="set-team">
      <div className="set-head" ref={head} onKeyDown={onHeadKey}>
        <h2 id="set-team">Who does what</h2>
        {!kind && onProject && projectTeam && (
          <button type="button" className="tp-reset" title="Back to every project’s swarm" onClick={() => onProjectTeam(null)}>
            Reset
          </button>
        )}
        {gone && (
          <span className="who-gone" role="status">
            <span className="who-gone-words">
              <span className="who-gone-name" title={gone.kind.name}>
                {gone.kind.name}
              </span>
              <span className="who-gone-end"> is deleted</span>
            </span>
            <button
              type="button"
              onClick={() => {
                setKinds(restoreKind(gone.kind, gone.at));
                pick({ kind: gone.kind.name });
              }}
            >
              <Drawing d={UNDO} size={13} />
              Undo
            </button>
          </span>
        )}
        <div className="who-pick-wrap">
          {kind && renaming === null && (
            <button
              type="button"
              className="who-kind-more"
              aria-label={`More for ${kind}`}
              aria-haspopup="menu"
              aria-expanded={menu === "more"}
              title="More"
              onClick={() => setMenu(menu === "more" ? null : "more")}
            >
              <Drawing d={MORE} size={16} />
            </button>
          )}
          {menu === "more" && kind && (
            <div className="who-menu who-acts" role="menu" aria-label={`What to do with ${kind}`}>
              {preset && mine(kind) && (
                <button type="button" role="menuitem" autoFocus onClick={() => backToRuddys(preset)}>
                  <Drawing d={UNDO} size={14} />
                  <span>Back to Ruddy’s</span>
                </button>
              )}
              {own && (
                <button
                  type="button"
                  role="menuitem"
                  autoFocus
                  onClick={() => {
                    setMenu(null);
                    setRenaming(own.name);
                  }}
                >
                  <Drawing d={RENAME} size={14} />
                  <span>Rename</span>
                </button>
              )}
              <button type="button" role="menuitem" autoFocus={!own && !(preset && mine(kind))} title={`As ${nextName(kind, kinds)}`} onClick={() => copyOf(kind)}>
                <Drawing d={COPY} size={14} />
                <span>Make a copy</span>
              </button>
              {own && (
                <button type="button" role="menuitem" data-bad onClick={() => deleteKind(own)}>
                  <Drawing d={BIN} size={14} />
                  <span>Delete</span>
                </button>
              )}
            </div>
          )}
          {kind && renaming !== null ? (
            <label
              className="tp-kind-field who-rename"
              data-taken={(nameTaken(kindOf(renaming), kinds, kind) || undefined) as boolean | undefined}
              title={nameTaken(kindOf(renaming), kinds, kind) ? "A kind has this name already" : undefined}
            >
              <Drawing d={YOURS} size={15} className="tp-preset-icon" />
              <input
                type="text"
                value={renaming}
                aria-label={`New name for ${kind}`}
                autoComplete="off"
                spellCheck={false}
                autoFocus
                onFocus={(event) => event.currentTarget.select()}
                onChange={(event) => setRenaming(event.target.value)}
                onBlur={commitRename}
                onKeyDown={(event) => {
                  if (event.nativeEvent.isComposing) return;
                  if (event.key === "Enter") {
                    event.preventDefault();
                    commitRename();
                  } else if (event.key === "Escape") {
                    event.preventDefault();
                    event.stopPropagation();
                    setRenaming(null);
                  }
                }}
              />
            </label>
          ) : (
            <button
              type="button"
              className="who-pick"
              data-preset={preset?.id}
              data-kind={kind && !preset ? "yours" : undefined}
              aria-haspopup="menu"
              aria-expanded={menu === "pick"}
              aria-label={kind ? `Kind of work: ${kind}` : `Usual swarm for ${onProject && project ? project.name : "every project"}`}
              title={kind ? "Kind of work" : "Usual swarm"}
              onClick={() => setMenu(menu === "pick" ? null : "pick")}
            >
              <Drawing d={kind ? (preset ? preset.icon : YOURS) : onProject ? FOLDER : EVERY} size={15} className={kind ? "tp-preset-icon" : undefined} />
              <span className="who-pick-name">{kind ?? (onProject && project ? project.name : "Every project")}</span>
              {kind && mine(kind) && <em className="tp-mine">yours</em>}
              <Icon name="down" small />
            </button>
          )}
          {menu === "pick" && pickMenu}
        </div>
      </div>
      <div className="set-box">
        {(() => {
          const mgrId = "ruddy";
          const tags = managerTagsOf(team);
          const listing = open === mgrId;
          const search = listing ? capSearch(tags, query) : null;
          const addMgr = (words: string) => {
            const tag = tagOf(words);
            if (!tag || tags.includes(tag)) return;
            onTeam(withManagerTags(team, [...tags, tag]));
          };
          const removeMgr = (tag: string) => onTeam(withManagerTags(team, tags.filter((t) => t !== tag)));
          const flipMgr = (cap: string) => (tags.includes(cap) ? removeMgr(cap) : addMgr(cap));
          const isNewMgr = (tag: string) => onProject && !kind && !managerTagsOf(every).includes(tag);
          return (
            <div className="who-row" key={mgrId} data-on={true}>
              <span className="set-logo" aria-hidden="true">
                <Logo cell={1.05} />
              </span>
              <h3 title="Optional: what Ruddy itself leans toward doing directly. Empty leaves it open.">Ruddy</h3>
              <div className="who-tags">
                {tags.map((tag) => (
                  <span className="who-tag" key={tag} data-new={isNewMgr(tag)} data-look={capLook(tag)}>
                    <CapIcon name={capIcon(tag)} />
                    {tag}
                    <button type="button" className="tp-x" aria-label={`Remove ${tag} from Ruddy`} onClick={() => removeMgr(tag)}>
                      <svg className="tp-mark" viewBox="0 0 24 24" width={11} height={11} aria-hidden="true">
                        <path d="M6 6l12 12M18 6 6 18" />
                      </svg>
                    </button>
                  </span>
                ))}
                {!listing &&
                  ["plans the work", "writes code"]
                    .filter((tag) => !tags.includes(tag))
                    .slice(0, 2)
                    .map((tag) => (
                      <button type="button" className="who-sugg" key={tag} data-look={capLook(tag)} onClick={() => addMgr(tag)}>
                        <svg className="tp-mark" viewBox="0 0 24 24" width={12} height={12} aria-hidden="true">
                          <path d="M12 5v14M5 12h14" />
                        </svg>
                        <CapIcon name={capIcon(tag)} />
                        {tag}
                      </button>
                    ))}
                <button
                  type="button"
                  className="tp-more who-more"
                  ref={(button) => {
                    if (button) pluses.current.set(mgrId, button);
                    else pluses.current.delete(mgrId);
                  }}
                  aria-expanded={listing}
                  aria-controls={listing ? "who-list-ruddy" : undefined}
                  aria-label="More for Ruddy"
                  title={listing ? "Close" : "More"}
                  onClick={() => show(listing ? null : mgrId)}
                >
                  <Mark name="plus" size={16} />
                </button>
              </div>
              {listing && search && (
                <div className="who-list-open" id="who-list-ruddy" role="group" aria-label="Every capability for Ruddy">
                  <label className="tp-search">
                    <Icon name="search" small />
                    <input
                      type="text"
                      value={query}
                      placeholder="Search, or write your own"
                      aria-label="Search, or write your own, for Ruddy"
                      autoComplete="off"
                      spellCheck={false}
                      autoFocus
                      onChange={(event) => setQuery(event.target.value)}
                      onKeyDown={(event) => {
                        if (event.nativeEvent.isComposing) return;
                        if (event.key === "Enter" && search.word) {
                          event.preventDefault();
                          addMgr(search.word);
                          setQuery("");
                        }
                        if (event.key === "Escape") {
                          event.preventDefault();
                          show(null);
                          pluses.current.get(mgrId)?.focus();
                        }
                      }}
                    />
                    {search.addable && (
                      <kbd className="tp-key" aria-hidden="true">
                        ↩
                      </kbd>
                    )}
                  </label>
                  <CapGroups
                    tags={tags}
                    query={query}
                    onFlip={flipMgr}
                    onAdd={() => {
                      addMgr(search.word);
                      setQuery("");
                    }}
                  />
                </div>
              )}
            </div>
          );
        })()}
        {agents.map((a) => {
          const can = ready.some((one) => one.id === a.id);
          const member = memberOf(team, a.id);
          const on = can && member.on;
          const tags = on ? member.tags : [];
          const listing = can && open === a.id;
          const search = listing ? capSearch(tags, query) : null;
          return (
            <div className="who-row" key={a.id} data-on={on}>
              <span className="set-logo" aria-hidden="true">
                <AgentLogo agent={a.id} size={18} />
              </span>
              <h3>{a.name}</h3>
              {!on && (
                <span
                  className="who-off"
                  title={
                    can
                      ? `Ruddy does not ask ${a.name}. A tag switches it on.`
                      : off.includes(a.id)
                        ? `${a.name} is switched off under Agents.`
                        : `${a.name} is not ready: see Agents.`
                  }
                >
                  Off
                </span>
              )}
              {on && <TeamModel agent={a.id} name={a.name} member={member} offered={offered[a.id]} onChange={(next) => change(a.id, next)} />}
              {can && (
                <div className="who-tags">
                  {tags.map((tag) => (
                    <span className="who-tag" key={tag} data-new={isNew(a.id, tag)} data-look={capLook(tag)}>
                      <CapIcon name={capIcon(tag)} />
                      {tag}
                      <button type="button" className="tp-x" aria-label={`Remove ${tag} from ${a.name}`} onClick={() => remove(a.id, tag)}>
                        <svg className="tp-mark" viewBox="0 0 24 24" width={11} height={11} aria-hidden="true">
                          <path d="M6 6l12 12M18 6 6 18" />
                        </svg>
                      </button>
                    </span>
                  ))}
                  {!listing &&
                    COMMON.filter((tag) => !tags.includes(tag))
                      .slice(0, 2)
                      .map((tag) => (
                        <button type="button" className="who-sugg" key={tag} data-look={capLook(tag)} onClick={() => add(a.id, tag)}>
                          <svg className="tp-mark" viewBox="0 0 24 24" width={12} height={12} aria-hidden="true">
                            <path d="M12 5v14M5 12h14" />
                          </svg>
                          <CapIcon name={capIcon(tag)} />
                          {tag}
                        </button>
                      ))}
                  <button
                    type="button"
                    className="tp-more who-more"
                    ref={(button) => {
                      if (button) pluses.current.set(a.id, button);
                      else pluses.current.delete(a.id);
                    }}
                    aria-expanded={listing}
                    aria-controls={listing ? `who-list-${a.id}` : undefined}
                    aria-label={`More for ${a.name}`}
                    title={listing ? "Close" : "More"}
                    onClick={() => show(listing ? null : a.id)}
                  >
                    <Mark name="plus" size={16} />
                  </button>
                </div>
              )}
              {listing && search && (
                <div className="who-list-open" id={`who-list-${a.id}`} role="group" aria-label={`Every capability for ${a.name}`}>
                  <label className="tp-search">
                    <Icon name="search" small />
                    <input
                      type="text"
                      value={query}
                      placeholder="Search, or write your own"
                      aria-label={`Search, or write your own, for ${a.name}`}
                      autoComplete="off"
                      spellCheck={false}
                      autoFocus
                      onChange={(event) => setQuery(event.target.value)}
                      onKeyDown={(event) => {
                        if (event.nativeEvent.isComposing) return;
                        if (event.key === "Enter" && search.word) {
                          event.preventDefault();
                          // A listed one typed out is pressed like any other.
                          add(a.id, search.word);
                          setQuery("");
                        }
                        if (event.key === "Escape") {
                          event.preventDefault();
                          show(null);
                          pluses.current.get(a.id)?.focus();
                        }
                      }}
                    />
                    {search.addable && (
                      <kbd className="tp-key" aria-hidden="true">
                        ↩
                      </kbd>
                    )}
                  </label>
                  <CapGroups
                    tags={tags}
                    query={query}
                    onFlip={(cap) => flip(a.id, cap, tags)}
                    onAdd={() => {
                      add(a.id, search.word);
                      setQuery("");
                    }}
                  />
                </div>
              )}
            </div>
          );
        })}
      </div>

      {!kind && (
      <label className="who-answers" title={ANSWERS_TITLE} data-find="answers">
        <button
          type="button"
          role="switch"
          className="tp-switch"
          aria-checked={answersOf(team)}
          onClick={() => onTeam({ ...team, answers: !answersOf(team) })}
        />
        {ANSWERS_LABEL}
      </label>
      )}
    </section>
  );
}
