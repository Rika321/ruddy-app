import { useCallback, useEffect, useRef, useState } from "react";
import { api } from "../lib/api";
import { appsOf, sameApp, useAlwaysApps } from "../lib/apps";
import { useDismiss } from "../lib/dismiss";
import { AGENT_NAMES, isBusy } from "../lib/format";
import { closePiProviders, usePi } from "../lib/pi";
import type { ComputerApp, Project, Status } from "../lib/types";
import { AgentLogo } from "./AgentLogo";
import { AppTile } from "./AppTile";
import { Avatar } from "./Avatar";
import { Icon } from "./Icon";
import { Logo } from "./Logo";
import "../teamcards.css";
import { keys } from "../lib/platform";

/** The thread on screen, as much of it as the head shows. */
export interface OpenThread {
  id: string;
  title: string;
  agent: string;
  status: Status;
  lastActiveAt: number;
  parentTitle: string | null;
  /** A readable name for the model it last ran on, once known. */
  modelName: string | null;
  /** A fork that is being written, not a thread yet: it has no state and no menu. */
  draft?: boolean;
  /** Ruddy leads it: the duck stands where the agent's mark would. */
  ruddy?: boolean;
  /** Ruddy asked for it from another thread: the name it goes by, and that thread while it is still there. */
  asked?: { name: string; by: { id: string; title: string } | null } | null;
  /** What it asks to be allowed is with Ruddy, which may answer it. */
  withRuddy?: boolean;
  /** Apps on the computer it may use without asking, allowed for it alone. */
  apps?: ComputerApp[];
}

interface Props {
  project: Project | null;
  thread: OpenThread | null;
  sidebarOpen: boolean;
  reviewOpen: boolean;
  /** Changed files in the open project, or null before the first check. */
  changes: number | null;
  /** Settings is what the card shows: the head names it and offers the way back. */
  settings?: boolean;
  onCloseSettings?(): void;
  onToggleReview(): void;
  onStop(threadId: string): void;
  onRemoveProject(): void;
  /** Starts a fork of the open thread. */
  onFork?(): void;
  /** Opens the project's home, where a new thread starts. */
  onNew?(): void;
  /** Opens another thread: the one that asked for this one. */
  onOpenThread?(threadId: string): void;
  /** Opens Settings at the apps every thread may use. */
  onAlwaysApps?(): void;
  /**
   * The open thread's side chat: how many questions it holds, whether an answer waits unseen,
   * whether it shows, and why it cannot be had, for an agent that cannot answer on the side.
   */
  side?: { count: number; unseen: boolean; open: boolean; off: string | null } | null;
  onToggleSide?(): void;
}

/** Side chat, beside Review: a count of its questions, and a dot when an answer waits unseen. */
function SideButton({ side, onToggle }: { side: NonNullable<Props["side"]>; onToggle?(): void }) {
  const { count, off } = side;
  const fresh = side.unseen && !side.open;
  const label = off
    ? `Side chat, ${off}`
    : `Side chat${count ? `, ${count} ${count === 1 ? "question" : "questions"}` : ""}${fresh ? ", a new answer" : ""}`;
  return (
    <button
      type="button"
      className="head-review head-side"
      aria-pressed={off ? undefined : side.open}
      aria-disabled={off ? true : undefined}
      aria-label={label}
      aria-keyshortcuts="Meta+;"
      title={off ?? (side.open ? `Hide side chat  ${keys("⌘;")}` : `Side chat  ${keys("⌘;")}`)}
      onClick={() => {
        if (!off) onToggle?.();
      }}
    >
      <Icon name="side" small />
      <span className="word">Side chat</span>
      {count > 0 && !off && (
        <span className="count" aria-hidden="true">
          {count}
        </span>
      )}
      {fresh && !off && <span className="new" aria-hidden="true" />}
    </button>
  );
}

/** The open thread's state, when there is something to say: working, waiting on you, or stopped. */
function State({ status, withRuddy }: { status: Status; withRuddy?: boolean }) {
  if (status === "waiting" && withRuddy)
    return (
      <span className="head-state good" title="Ruddy may allow or deny this. You can answer first.">
        <span className="dot good live" aria-hidden="true" />
        <span className="txt">with Ruddy</span>
      </span>
    );
  if (status === "working")
    return (
      <span className="head-state good">
        <span className="dot good live" aria-hidden="true" />
        <span className="txt">working</span>
      </span>
    );
  if (status === "waiting")
    return (
      <span className="head-state bad">
        <span className="dot bad live" aria-hidden="true" />
        <span className="txt">waiting on you</span>
      </span>
    );
  if (status === "failed")
    return (
      <span className="head-state bad">
        <span className="dot bad" aria-hidden="true" />
        <span className="txt">stopped with an error</span>
      </span>
    );
  return null;
}

/** The project's menu on its home: its folder, and Remove from Ruddy. */
function ProjectMenu({ project, onRemove }: { project: Project; onRemove(): void }) {
  const [open, setOpen] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  const close = useCallback(() => setOpen(false), []);
  useDismiss(box, open, close);
  useEffect(close, [project.id, close]);

  return (
    <div className="head-menu" ref={box}>
      <button
        type="button"
        className="rb"
        aria-label={`${project.name} menu`}
        aria-haspopup="menu"
        aria-expanded={open}
        onClick={() => setOpen((was) => !was)}
      >
        <Icon name="more" />
      </button>
      {open && (
        <div className="proj-menu" role="menu" aria-label={project.name}>
          <span className="path">{project.path}</span>
          <button
            type="button"
            role="menuitem"
            className="danger"
            onClick={() => {
              setOpen(false);
              onRemove();
            }}
          >
            <Icon name="remove" small />
            Remove from Ruddy
          </button>
        </div>
      )}
    </div>
  );
}

/**
 * The apps on the computer the thread may use without asking (candidate A of the computer use
 * mocks): its own, then the ones every thread may use. × stops one, and the next step in it asks again.
 */
function AppsButton({ thread, onAlwaysApps }: { thread: OpenThread; onAlwaysApps?(): void }) {
  const always = useAlwaysApps();
  const own = thread.apps ?? [];
  const rows = appsOf(own, always);
  const [open, setOpen] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  const close = useCallback(() => setOpen(false), []);
  useDismiss(box, open, close);
  useEffect(close, [thread.id, close]);
  // Only Codex uses apps on the computer: other threads show the button once they have an app of their own.
  if (rows.length === 0 || (own.length === 0 && thread.agent !== "codex")) return null;

  const forget = (app: ComputerApp, everywhere: boolean) => {
    const mine = own.find((one) => sameApp(one, app));
    if (mine) void api.forgetApp(thread.id, mine.id);
    if (everywhere) void api.forgetApp(null, app.id);
  };
  return (
    <div className="head-menu" ref={box}>
      <button
        type="button"
        className="head-apps"
        aria-haspopup="dialog"
        aria-expanded={open}
        aria-label={`Apps this thread may use: ${rows.length}`}
        title="Apps"
        onClick={() => setOpen((was) => !was)}
      >
        <Icon name="apps" small />
        <span className="word">Apps</span>
        <span className="count" aria-hidden="true">
          {rows.length}
        </span>
      </button>
      {open && (
        <div className="apps-pop" role="dialog" aria-label="Apps this thread may use">
          <h3>Apps this thread may use</h3>
          {rows.map(({ app, always: everywhere }) => (
            <div key={app.id} className="apps-row">
              <AppTile name={app.name} size={24} />
              <span className="name" title={app.id}>
                {app.name}
              </span>
              <span className="scope">{everywhere ? "Always" : "This thread"}</span>
              <button
                type="button"
                className="rb"
                aria-label={`Stop allowing ${app.name}`}
                title={everywhere ? "Stop allowing in every thread" : "Stop allowing"}
                onClick={() => forget(app, everywhere)}
              >
                <Icon name="close" small />
              </button>
            </div>
          ))}
          <div className="apps-sep" />
          <button
            type="button"
            className="apps-more"
            onClick={() => {
              setOpen(false);
              onAlwaysApps?.();
            }}
          >
            Always-allowed apps
            <span className="grow" />
            <Icon name="right" small />
          </button>
        </div>
      )}
    </div>
  );
}

/** The open thread's menu (candidate A of the New thread and Fork mocks): Fork thread, and New thread, by name only; what each does is its tooltip. */
function ThreadMenu({ thread, project, onFork, onNew }: { thread: OpenThread; project: Project; onFork(): void; onNew(): void }) {
  const [open, setOpen] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  const close = useCallback(() => setOpen(false), []);
  useDismiss(box, open, close);
  useEffect(close, [thread.id, close]);

  return (
    <div className="head-menu" ref={box}>
      <button
        type="button"
        className="rb"
        aria-label="Thread menu"
        aria-haspopup="menu"
        aria-expanded={open}
        onClick={() => setOpen((was) => !was)}
      >
        <Icon name="more" />
      </button>
      {open && (
        <div className="proj-menu thread-menu" role="menu" aria-label={thread.title}>
          <button
            type="button"
            role="menuitem"
            title={
              isBusy(thread)
                ? "Takes everything up to the last finished turn. The turn under way stays here."
                : "A new thread with this conversation. This one stays as it is."
            }
            onClick={() => {
              setOpen(false);
              onFork();
            }}
          >
            <Icon name="fork" small />
            <span className="what">Fork thread</span>
          </button>
          <button
            type="button"
            role="menuitem"
            title={`In ${project.name}, without this conversation`}
            onClick={() => {
              setOpen(false);
              onNew();
            }}
          >
            <Icon name="compose" small />
            <span className="what">New thread</span>
            <kbd>{keys("⌘N")}</kbd>
          </button>
        </div>
      )}
    </div>
  );
}

/**
 * The head of the card (layout A): the open thread's title, agent and state with
 * Stop while it runs, then the Review switch and the thread's menu. On a project's
 * home it holds the project's menu. Dragging it moves the window. With the projects hidden it
 * starts after the window buttons and the sidebar button, which App.tsx keeps
 * in the same place either way.
 */
export function CardHead({ project, thread, sidebarOpen, reviewOpen, changes, settings, ...props }: Props) {
  const count = changes ?? 0;
  // A fork being written of a thread Ruddy asked for is no such thread itself.
  const asked = thread && !thread.draft ? (thread.asked ?? null) : null;
  const asker = asked?.by ?? null;
  // Settings has one page under it, for Pi's providers: the head names it and leads back.
  const providersOpen = usePi().page;
  if (settings) {
    return (
      <header className="card-head" data-tauri-drag-region="deep">
        {providersOpen && (
          <button type="button" className="set-btn quiet head-back" onClick={closePiProviders}>
            <Icon name="back" small />
            Settings
          </button>
        )}
        <h1 className="head-title">{providersOpen ? "Pi’s providers" : "Settings"}</h1>
        <span className="grow" />
        <button type="button" className="set-btn head-done" title="Done  Esc" onClick={props.onCloseSettings}>
          Done
        </button>
      </header>
    );
  }
  return (
    <header className="card-head" data-tauri-drag-region="deep">
      {project && !sidebarOpen && (
        <span className="head-project" title={project.path}>
          <Avatar seed={project.name} size={24} />
          {!thread && <span className="name">{project.name}</span>}
        </span>
      )}
      {thread && (
        <>
          {/* A thread Ruddy asked for leads back to the thread that asked, and goes by the name it has there. */}
          {asker && (
            <button
              type="button"
              className="head-crumb"
              aria-label={`Back to ${asker.title}`}
              title={asker.title}
              onClick={() => props.onOpenThread?.(asker.id)}
            >
              <svg className="i" viewBox="0 0 24 24" aria-hidden="true">
                <path d="m15 6-6 6 6 6" />
              </svg>
              <Logo cell={1} />
              <span className="name">{asker.title}</span>
            </button>
          )}
          <h1 className="head-title" title={asked ? `${asked.name} · ${thread.title}` : thread.title}>
            {asked?.name ?? thread.title}
          </h1>
          {thread.ruddy ? (
            <span className="head-agent ruddy">
              <Logo cell={1} />
              Ruddy
              {thread.modelName && <span className="model"> · {thread.modelName}</span>}
            </span>
          ) : (
            <span className="head-agent" title={asker ? (AGENT_NAMES[thread.agent] ?? thread.agent) : undefined}>
              <AgentLogo agent={thread.agent} size={13} />
              <span className="name">{AGENT_NAMES[thread.agent] ?? thread.agent}</span>
              {thread.modelName && <span className="model"> · {thread.modelName}</span>}
            </span>
          )}
          {!thread.draft && <State status={thread.status} withRuddy={thread.withRuddy} />}
          {!thread.draft && isBusy(thread) && (
            <button type="button" className="head-stop" onClick={() => props.onStop(thread.id)}>
              <Icon name="stop" small />
              <span className="txt">Stop</span>
            </button>
          )}
        </>
      )}
      <span className="grow" />
      {thread && !thread.draft && <AppsButton thread={thread} onAlwaysApps={props.onAlwaysApps} />}
      {thread && !thread.draft && props.side && <SideButton side={props.side} onToggle={props.onToggleSide} />}
      {project && (
        <button
          type="button"
          className="head-review"
          aria-pressed={reviewOpen}
          aria-label={`${reviewOpen ? "Hide" : "Show"} review${count ? `, ${count} changed ${count === 1 ? "file" : "files"}` : ""}`}
          onClick={props.onToggleReview}
        >
          <Icon name="panel" small />
          <span className="word">Review</span>
          {count > 0 && (
            <span className="count" aria-hidden="true">
              {count}
            </span>
          )}
        </button>
      )}
      {project && !thread && <ProjectMenu project={project} onRemove={props.onRemoveProject} />}
      {project && thread && !thread.draft && props.onFork && props.onNew && (
        <ThreadMenu thread={thread} project={project} onFork={props.onFork} onNew={props.onNew} />
      )}
    </header>
  );
}
