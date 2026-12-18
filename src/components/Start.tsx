import { useCallback, useEffect, useRef, useState } from "react";
import type { KeyboardEvent, ReactNode } from "react";
import { api } from "../lib/api";
import { useDismiss } from "../lib/dismiss";
import { hash } from "../lib/format";
import { keys } from "../lib/platform";
import type { Attachment, How, RecentFolder } from "../lib/types";
import { Composer } from "./Composer";
import { Icon } from "./Icon";
import { Logo } from "./Logo";
import "../start.css";

interface Props {
  /** False until an agent is installed, signed in and switched on. */
  ready: boolean;
  /** What to do first, when not ready: "Sign in to Claude Code to start". */
  blocked?: string;
  error: ReactNode;
  /** The model, thinking and mode pickers for the composer. */
  controls: ReactNode;
  teamSetup?: import("../lib/team").TeamSetup | null;
  /** Adds the folder as a project and starts its first thread with the message. */
  onStart(path: string, text: string, attachments: Attachment[], how?: How): Promise<boolean>;
  agentName?: string;
}

/** As the projects column colours a project's square, so a folder keeps its colour once added. */
const Square = ({ name }: { name: string }) => (
  <span className={`side-sq st-sq c${hash(name) % 5}`} aria-hidden="true">
    {name.slice(0, 1).toUpperCase()}
  </span>
);

const shortPath = (path: string) => path.replace(/^\/(Users|home)\/[^/]+/, "~");

/**
 * Before there is a project (candidate D of the start mocks, after the Claude, ChatGPT and Codex apps):
 * the box comes first, and the folder it works in is a chip in its row. Sending with no folder asks for one.
 */
export function Start({ ready, blocked, error, controls, teamSetup, onStart, agentName }: Props) {
  const [folder, setFolder] = useState<RecentFolder | null>(null);
  const [recent, setRecent] = useState<RecentFolder[]>([]);
  const [open, setOpen] = useState(false);
  const wrap = useRef<HTMLDivElement>(null);
  const button = useRef<HTMLButtonElement>(null);
  const close = useCallback(() => setOpen(false), []);
  useDismiss(wrap, open, close);

  useEffect(() => {
    let live = true;
    api.recentFolders().then((found) => live && setRecent(found), () => {});
    return () => {
      live = false;
    };
  }, []);

  useEffect(() => {
    if (open) wrap.current?.querySelector<HTMLElement>('[role="menu"] button')?.focus();
  }, [open]);

  /** The system's folder dialog. Resolves to the folder, or null if cancelled. */
  const choose = useCallback(async (): Promise<RecentFolder | null> => {
    setOpen(false);
    const path = await api.chooseFolder();
    if (!path) return null;
    const picked = { path, name: path.split(/[\\/]/).filter(Boolean).pop() ?? path, at: Date.now() };
    setFolder(picked);
    return picked;
  }, []);

  // ⌘O chooses a folder, as Open does in other Mac apps.
  useEffect(() => {
    const onKey = (event: globalThis.KeyboardEvent) => {
      if (event.key.toLowerCase() !== "o" || !(event.metaKey || event.ctrlKey) || event.shiftKey || event.altKey) return;
      event.preventDefault();
      void choose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [choose]);

  function onMenuKey(event: KeyboardEvent<HTMLElement>) {
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      setOpen(false);
      button.current?.focus();
      return;
    }
    if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
    event.preventDefault();
    const items = [...(wrap.current?.querySelectorAll<HTMLElement>('[role="menu"] button') ?? [])];
    const at = items.indexOf(event.target as HTMLElement);
    items[(at + (event.key === "ArrowDown" ? 1 : -1) + items.length) % items.length]?.focus();
  }

  const chip = (
    <div className="mode-wrap st-fold-wrap" ref={wrap}>
      <button
        ref={button}
        type="button"
        className={folder ? "st-fold set" : "st-fold"}
        aria-haspopup="menu"
        aria-expanded={open}
        aria-label={folder ? `Folder: ${folder.name}` : "Choose a folder"}
        title={folder ? folder.path : undefined}
        onClick={() => setOpen(!open)}
      >
        {folder ? <Square name={folder.name} /> : <Icon name="folder" small />}
        {folder ? (
          <span className="st-fold-name">{folder.name}</span>
        ) : (
          <span className="st-fold-name">
            <span className="st-fold-long">Choose folder</span>
            <span className="st-fold-short">Folder</span>
          </span>
        )}
        <Icon name={open ? "down" : "up"} small />
      </button>
      {open && (
        <div className="mode-menu st-menu" role="menu" aria-label="Folder" onKeyDown={onMenuKey}>
          {recent.map((f) => (
            <button
              key={f.path}
              type="button"
              role="menuitemradio"
              aria-checked={folder?.path === f.path}
              className="st-item"
              title={f.path}
              onClick={() => {
                setFolder(f);
                setOpen(false);
                button.current?.focus();
              }}
            >
              <Square name={f.name} />
              <span className="st-words">
                <span className="st-name">{f.name}</span>
                <span className="st-path">{shortPath(f.path)}</span>
              </span>
              {folder?.path === f.path && <Icon name="check" small />}
            </button>
          ))}
          {recent.length > 0 && <hr />}
          <button type="button" role="menuitem" className="st-item st-other" onClick={() => void choose()}>
            <Icon name="folder" small />
            <span className="st-words st-name">Other folder…</span>
            <kbd>{keys("⌘O")}</kbd>
          </button>
        </div>
      )}
    </div>
  );

  const quick = recent.filter((f) => f.path !== folder?.path).slice(0, 4);

  return (
    <main className="col main home start">
      <div className="scroll">
        <div className="home-lane">
          <div className="greet">
            <Logo />
            <h1>What should we work on?</h1>
          </div>
          {error}
          <Composer
            draftKey="new:start"
            label={ready ? "Ask for work…" : (blocked ?? "Sign in to Claude Code to start")}
            disabled={!ready}
            controls={
              <>
                {chip}
                {controls}
              </>
            }
            teamSetup={teamSetup}
            projectPath={folder?.path ?? ""}
            onSend={async (text, attachments, _inFork, how) => {
              const where = folder ?? (await choose());
              return where ? onStart(where.path, text, attachments, how) : false;
            }}
            agentName={agentName}
          />
          {quick.length > 0 && (
            <div className="st-quick" aria-label="Recent folders">
              {quick.map((f) => (
                <button key={f.path} type="button" className="st-chip" title={f.path} onClick={() => setFolder(f)}>
                  <Square name={f.name} />
                  {f.name}
                </button>
              ))}
            </div>
          )}
        </div>
      </div>
    </main>
  );
}
