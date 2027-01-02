import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { api } from "../lib/api";
import { appsOf, sameApp, useAlwaysApps } from "../lib/apps";
import { useDismiss } from "../lib/dismiss";
import { AGENT_NAMES, isBusy } from "../lib/format";
import { closePiProviders, usePi } from "../lib/pi";
import type { ComputerApp, Project, Status } from "../lib/types";
import { AgentLogo } from "./AgentLogo";
import { AppTile } from "./AppTile";
import { Icon } from "./Icon";
import { Logo } from "./Logo";
import { PickerFloat } from "./PickerFloat";
import { ProjectFolder } from "./Sidebar";
import { Broom } from "./StorageSettings";
import "../teamcards.css";
import "../storage.css";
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
  /** Its command output and step details were removed to save space. */
  logsCleaned?: boolean;
}

interface Props {
  project: Project | null;
  thread: OpenThread | null;
  sidebarOpen: boolean;
  /** Settings is what the card shows: the head names it and offers the way back. */
  settings?: boolean;
  onCloseSettings?(): void;
  onRemoveProject(): void;
  /** Starts a fork of the open thread. */
  onFork?(): void;
  /** Opens the project's home, where a new thread starts. */
  onNew?(): void;
  /** Opens another thread: the one that asked for this one. */
  onOpenThread?(threadId: string): void;
  /** Opens Settings at the apps every thread may use. */
  onAlwaysApps?(): void;
  /** The right pane's button (PaneButton.tsx): here while the pane is closed, and beside it on Windows where the pane's head holds the window's buttons. */
  paneButton?: ReactNode;
}

/** What the open thread is doing, when there is something to say: the dot on its mark, and words in its menu. */
function stateOf(status: Status, withRuddy?: boolean): { tone: "good" | "need" | "bad"; dot: string; words: string; tip?: string } | null {
  if (status === "waiting" && withRuddy)
    return { tone: "good", dot: "dot good live", words: "with Ruddy", tip: "Ruddy may allow or deny this. You can answer first." };
  if (status === "working") return { tone: "good", dot: "dot good live", words: "working" };
  if (status === "waiting") return { tone: "need", dot: "dot bad live", words: "waiting on you" };
  if (status === "failed") return { tone: "bad", dot: "dot bad failed", words: "stopped with an error" };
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
        <div className="proj-menu" role="menu" aria-label={project.name} data-tauri-drag-region="false">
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
        <div className="apps-pop" role="dialog" aria-label="Apps this thread may use" data-tauri-drag-region="false">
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
            Allowed apps
            <span className="grow" />
            <Icon name="right" small />
          </button>
        </div>
      )}
    </div>
  );
}

/** The open thread's menu (candidate A of the New thread and Fork mocks): Fork thread, and New thread, by name only; what each does is its tooltip. */
/** The agent's mark, with the thread's state as a dot on it. */
function Mark({ thread, state }: { thread: OpenThread; state?: ReturnType<typeof stateOf> }) {
  return (
    <span className="head-mark">
      {thread.ruddy ? <Logo cell={1} /> : <AgentLogo agent={thread.agent} size={13} />}
      {state && <span className={state.dot} aria-hidden="true" />}
    </span>
  );
}

/**
 * The open thread's title, led by its agent's mark (the thread's state is a dot on it). The title
 * opens the thread's menu: the agent and model it runs on, its state, Fork thread and New thread.
 * A fork still being written has neither state nor menu.
 */
function ThreadTitle({
  thread,
  title,
  project,
  onFork,
  onNew,
}: {
  thread: OpenThread;
  title: string;
  project: Project | null;
  onFork?(): void;
  onNew?(): void;
}) {
  const [open, setOpen] = useState(false);
  const button = useRef<HTMLButtonElement>(null);
  useEffect(() => setOpen(false), [thread.id]);

  const state = thread.draft ? null : stateOf(thread.status, thread.withRuddy);
  const agent = thread.ruddy ? "Ruddy" : (AGENT_NAMES[thread.agent] ?? thread.agent);
  const about = [agent, thread.modelName, state?.words].filter(Boolean).join(" · ");
  const name = title === thread.title ? title : `${title} · ${thread.title}`;
  const menu = project && !thread.draft && onFork && onNew ? { project, onFork, onNew } : null;

  if (!menu)
    return (
      <div className="head-name">
        <h1 className="head-title">
          <span className="title-btn" title={`${name}\n${about}`}>
            <Mark thread={thread} state={state} />
            <span className="txt">{title}</span>
          </span>
        </h1>
      </div>
    );
  return (
    <div className="head-name">
      <h1 className="head-title">
        <button
          ref={button}
          type="button"
          className="title-btn"
          aria-haspopup="menu"
          aria-expanded={open}
          aria-label={`${title}. ${about}`}
          title={`${name}\n${about}`}
          onClick={() => setOpen((was) => !was)}
        >
          <Mark thread={thread} state={state} />
          <span className="txt">{title}</span>
          <svg className="caret" viewBox="0 0 24 24" aria-hidden="true">
            <path d="m7 10 5 5 5-5" />
          </svg>
        </button>
      </h1>
      {open && (
        <PickerFloat
          id={thread.id}
          anchor={() => button.current}
          className="proj-menu thread-menu title-menu"
          label={thread.title}
          onClose={(refocus) => {
            setOpen(false);
            if (refocus) button.current?.focus();
          }}
        >
          <div className="about" aria-hidden="true" data-tauri-drag-region="false">
            <span className="who">
              <Mark thread={thread} />
              <span className="agent">{agent}</span>
              {thread.modelName && <span className="model"> · {thread.modelName}</span>}
            </span>
            {state && (
              <span className={`state ${state.tone}`} title={state.tip}>
                <span className={state.dot} />
                {state.words}
              </span>
            )}
          </div>
          <button
            type="button"
            role="menuitem"
            data-item=""
            title={
              isBusy(thread)
                ? "Takes everything up to the last finished turn. The turn under way stays here."
                : "A new thread with this conversation. This one stays as it is."
            }
            onClick={() => {
              setOpen(false);
              menu.onFork();
            }}
          >
            <Icon name="fork" small />
            <span className="what">Fork thread</span>
          </button>
          <button
            type="button"
            role="menuitem"
            data-item=""
            title={`In ${menu.project.name}, without this conversation`}
            onClick={() => {
              setOpen(false);
              menu.onNew();
            }}
          >
            <Icon name="compose" small />
            <span className="what">New thread</span>
            <kbd>{keys("⌘N")}</kbd>
          </button>
        </PickerFloat>
      )}
    </div>
  );
}

/**
 * The head of the card (top bar C): the open thread's title, which opens its menu, led by its
 * agent's mark with the thread's state as a dot; then the right pane's button. On a project's home
 * it holds the project's menu. Stop is in the box, beside Send. Dragging the head moves the window.
 * With the projects hidden it starts after the window buttons and the sidebar button, which App.tsx
 * keeps in the same place either way.
 */
export function CardHead({ project, thread, sidebarOpen, settings, paneButton, ...props }: Props) {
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
          <ProjectFolder name={project.name} />
          {!thread && <span className="name">{project.name}</span>}
        </span>
      )}
      {thread && (
        <>
          {/* A thread Ruddy asked for leads back to the thread that asked, as a breadcrumb, and goes by the name it has there. */}
          {asker && (
            <>
              <button
                type="button"
                className="head-crumb"
                aria-label={`Back to ${asker.title}`}
                title={asker.title}
                onClick={() => props.onOpenThread?.(asker.id)}
              >
                <Logo cell={1} />
                <span className="name">{asker.title}</span>
              </button>
              <span className="head-sep" aria-hidden="true">
                ›
              </span>
            </>
          )}
          <ThreadTitle
            thread={thread}
            title={asked?.name ?? thread.title}
            project={project}
            onFork={props.onFork}
            onNew={props.onNew}
          />
          {thread.logsCleaned && !thread.draft && (
            <span className="sto-head-tag" title="Command output and step details were removed to save space. The chat stays.">
              <Broom small />
              Logs cleaned
            </span>
          )}
        </>
      )}
      <span className="grow" />
      {thread && !thread.draft && <AppsButton thread={thread} onAlwaysApps={props.onAlwaysApps} />}
      {project && !thread && <ProjectMenu project={project} onRemove={props.onRemoveProject} />}
      {project && paneButton}
    </header>
  );
}
