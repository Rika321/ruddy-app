import { useEffect, useState } from "react";
import type { KeyboardEvent } from "react";
import { ANSWERS_LABEL, ANSWERS_TITLE, COMMON, answersOf, askable, memberOf, readsOf, tagOf, withMember } from "../lib/team";
import type { Offered } from "../lib/team";
import type { AgentStatus, Team, TeamMember } from "../lib/types";
import "../team.css";
import { AgentLogo } from "./AgentLogo";
import { CapIcon } from "./CapIcon";
import { capIcon, capLook } from "../lib/teamNote";
import { Icon } from "./Icon";
import { TeamModel } from "./TeamModel";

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

const FOLDER = "M3.5 6.5h6l2 2h9v10h-17z";

/**
 * Settings: who does what (candidate A of the roles mocks, with "set once" A). One row for each
 * agent with the model and reasoning it is given and what Ruddy asks it for, as tags: taken off,
 * added from the common ones, or written in your own words. The usual team is every project's,
 * or the open project's own. Under the rows, the lines Ruddy reads. An agent with no tag is not asked.
 */
export function WhoDoesWhat({ agents, off, team: every, onTeam: onEvery, offered, project, projectTeam, onProjectTeam }: Props) {
  /** The agent a tag is being written for, and the words so far. */
  const [draft, setDraft] = useState<{ id: string; text: string } | null>(null);
  /** Whether the open project's usual team is shown, not every project's. */
  const [forProject, setForProject] = useState(projectTeam !== null);

  // Another project: its own team is shown where it has one.
  useEffect(() => {
    setForProject(projectTeam !== null);
    setDraft(null);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [project?.id]);

  const onProject = forProject && project !== null;
  const team = onProject ? (projectTeam ?? every) : every;
  const onTeam = onProject ? (next: Team) => onProjectTeam(next) : onEvery;
  const ready = askable(agents, off) ?? [];
  const asked = ready.filter((a) => memberOf(team, a.id).on);

  /** Adds a tag. It switches on an agent that was not asked, with what was kept of it. */
  function add(id: string, words: string) {
    const member = memberOf(team, id);
    const tag = tagOf(words);
    setDraft(null);
    if (!tag || (member.on && member.tags.includes(tag))) return;
    onTeam(withMember(team, id, { on: true, tags: member.tags.includes(tag) ? member.tags : [...member.tags, tag] }));
  }

  /** Takes a tag off. With its last tag gone, the agent is not asked. */
  function remove(id: string, tag: string) {
    const tags = memberOf(team, id).tags.filter((t) => t !== tag);
    onTeam(withMember(team, id, tags.length ? { tags } : { tags, on: false }));
  }

  const change = (id: string, next: Partial<TeamMember>) => onTeam(withMember(team, id, next));

  /** A tag the project has and every project's team does not. */
  const isNew = (id: string, tag: string) => {
    if (!onProject) return false;
    const there = memberOf(every, id);
    return !there.on || !there.tags.includes(tag);
  };

  /** The arrows go between Every project and the project. */
  function onForKey(event: KeyboardEvent<HTMLElement>) {
    if (!["ArrowDown", "ArrowRight", "ArrowUp", "ArrowLeft"].includes(event.key)) return;
    event.preventDefault();
    const next = !onProject;
    setForProject(next);
    setDraft(null);
    const group = event.currentTarget;
    requestAnimationFrame(() => group.querySelector<HTMLElement>('[aria-checked="true"]')?.focus());
  }

  return (
    <section className="set-sec" aria-labelledby="set-team">
      <div className="set-head">
        <h2 id="set-team">Who does what</h2>
        {onProject && projectTeam && (
          <button type="button" className="tp-reset" title="Back to every project’s team" onClick={() => onProjectTeam(null)}>
            Reset
          </button>
        )}
        {project && (
          <div className="tp-scope who-for" role="radiogroup" aria-label="Usual team for" onKeyDown={onForKey}>
            <button
              type="button"
              role="radio"
              aria-checked={!onProject}
              tabIndex={onProject ? -1 : undefined}
              onClick={() => {
                setForProject(false);
                setDraft(null);
              }}
            >
              Every project
            </button>
            <button
              type="button"
              role="radio"
              aria-checked={onProject}
              tabIndex={onProject ? undefined : -1}
              title={projectTeam ? undefined : "Follows every project’s team until you change it here"}
              onClick={() => {
                setForProject(true);
                setDraft(null);
              }}
            >
              <svg className="tp-mark" viewBox="0 0 24 24" width={13} height={13} aria-hidden="true">
                <path d={FOLDER} />
              </svg>
              <span>{project.name}</span>
            </button>
          </div>
        )}
      </div>
      <div className="set-box">
        {agents.map((a) => {
          const can = ready.some((one) => one.id === a.id);
          const member = memberOf(team, a.id);
          const on = can && member.on;
          const tags = on ? member.tags : [];
          const adding = draft?.id === a.id;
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
                  {!adding &&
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
                  {adding ? (
                    <>
                      <input
                        type="text"
                        className="who-input"
                        value={draft.text}
                        placeholder="your own words"
                        aria-label={`Your own words for ${a.name}`}
                        autoComplete="off"
                        spellCheck={false}
                        autoFocus
                        onChange={(event) => setDraft({ id: a.id, text: event.target.value })}
                        onKeyDown={(event) => {
                          if (event.nativeEvent.isComposing) return;
                          if (event.key === "Enter") add(a.id, draft.text);
                          if (event.key === "Escape") setDraft(null);
                        }}
                        // Left empty, the field goes; with words in it, it waits for ↩.
                        onBlur={() => setDraft((was) => (was && was.id === a.id && !was.text.trim() ? null : was))}
                      />
                      <kbd className="tp-key" aria-hidden="true">
                        ↩
                      </kbd>
                    </>
                  ) : (
                    <button
                      type="button"
                      className="who-own"
                      aria-label={`Your own words for ${a.name}`}
                      title="Your own words"
                      onClick={() => setDraft({ id: a.id, text: "" })}
                    >
                      <Icon name="pencil" />
                    </button>
                  )}
                </div>
              )}
            </div>
          );
        })}
      </div>

      <label className="who-answers" title={ANSWERS_TITLE}>
        <button
          type="button"
          role="switch"
          className="tp-switch"
          aria-checked={answersOf(team)}
          onClick={() => onTeam({ ...team, answers: !answersOf(team) })}
        />
        {ANSWERS_LABEL}
      </label>

      <div className="who-reads">
        <h3 id="set-reads">Ruddy reads</h3>
        <div className="who-list" role="group" aria-labelledby="set-reads">
          {asked.map((a) => (
            <div key={a.id}>
              <span>{a.id}</span>
              <span>{a.name}</span>
              <span>{readsOf(memberOf(team, a.id)) || "—"}</span>
            </div>
          ))}
          {asked.length === 0 && <span className="none">Nobody yet</span>}
        </div>
      </div>
    </section>
  );
}
