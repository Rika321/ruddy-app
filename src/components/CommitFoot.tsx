import { useEffect, useMemo, useRef, useState } from "react";
import type { ReactNode } from "react";
import { api, openExternal } from "../lib/api";
import { prefs } from "../lib/prefs";
import type { ChangedFile } from "../lib/diff";
import type { PackageFolder, PullRequest, Review } from "../lib/types";
import { AgentLogo } from "./AgentLogo";
import { Icon } from "./Icon";
import { Logo } from "./Logo";
import { BADGES, Counts, STATUS_WORDS, folderOf, message, nameOf, plural } from "./reviewBits";
import "../commit.css";

/** Who does the git: the thread's agent (or its team's manager), or Ruddy, here. Kept as last used. */
const BY = "ruddy:commit-by";
type By = "agent" | "here";
/** How far a commit goes. */
type Then = "commit" | "push" | "pr";

/** Where a message from the card goes. */
export interface SendTarget {
  /** The thread's title, or "New thread". */
  name: string;
  /** Its agent, for the logo. */
  agent: string;
  /** Ruddy leads it: the duck stands for it. */
  lead: boolean;
  /** It is not the thread on screen, so a link goes there once it is sent. */
  away: boolean;
}

export interface ToastAct {
  name: string;
  run(): void;
}

interface Props {
  projectId: string;
  review: Review;
  /** The project's own changed files, as the review lists them. */
  files: ChangedFile[];
  packages: PackageFolder[];
  /** The threads whose files count as this one's: the open thread, or its whole team. */
  ours: string[];
  /** What their files are called in the card: "This thread", "This team". Null from a project's home. */
  oursName: string | null;
  target: SendTarget;
  /** Words to name a new branch and the commit after: the open thread's title. */
  about: string | null;
  onSend(text: string): Promise<boolean>;
  /** Opens the thread a message went to. */
  onView?(): void;
  onRefresh(): void;
  onToast(words: string, act?: ToastAct): void;
}

/** A branch name from a thread's title: `router-rules`. */
function slug(words: string | null): string {
  const made = (words ?? "")
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-+|-+$/g, "")
    .slice(0, 40)
    .replace(/-+$/, "");
  return made || "changes";
}

/** The paths git needs for a file: both sides of a rename. */
function pathsOf(file: ChangedFile): string[] {
  return file.status === "renamed" && file.oldPath ? [file.path, file.oldPath] : [file.path];
}

export function CommitFoot(props: Props) {
  const { review, files, projectId, target } = props;
  const state = review.state ?? { ahead: 0 };
  const branch = review.branch ?? null;
  const main = state.main ?? "main";
  const onMain = branch === main;
  const remote = !!state.remote;

  const owners = review.owners ?? {};
  const isOurs = (file: ChangedFile) => (owners[file.path] ?? []).some((id) => props.ours.includes(id));
  const ours = props.oursName ? files.filter(isOurs) : [];
  const rest = props.oursName ? files.filter((f) => !isOurs(f)) : files;

  const [open, setOpen] = useState<null | "menu" | "card">(null);
  const [by, setByState] = useState<By>(() => (prefs.getItem(BY) === "here" ? "here" : "agent"));
  /** Files ticked by hand. The rest follow the default: in a thread, only its own, so other
      threads' work is never swept in unasked; from a project's home, all of them. */
  const [ticks, setTicks] = useState<Record<string, boolean>>({});
  const [msg, setMsg] = useState<string | null>(null);
  const [ask, setAsk] = useState<string | null>(null);
  const [then, setThen] = useState<Then>("commit");
  const [onNew, setOnNew] = useState(false);
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [pr, setPr] = useState<PullRequest | null>(null);
  /** The commit this card made last: the only one it offers to undo. */
  const [made, setMade] = useState<string | null>(null);
  const box = useRef<HTMLDivElement>(null);

  const ticked = (file: ChangedFile) => ticks[file.path] ?? (props.oursName ? isOurs(file) : true);
  const chosen = files.filter(ticked);
  const n = chosen.length;

  // The branch's pull request, once it has been pushed somewhere other than main.
  const pushedBranch = !onMain && branch && state.upstream ? branch : null;
  useEffect(() => {
    setPr(null);
    if (!pushedBranch) return;
    let live = true;
    api.gitPr(projectId).then((found) => live && setPr(found), () => {});
    return () => {
      live = false;
    };
  }, [projectId, pushedBranch]);
  const openPr = pr && pr.state === "OPEN" ? pr : null;

  // Ticks are for the files as they are now: one committed or undone drops its tick.
  const paths = useMemo(() => files.map((f) => f.path).join("\n"), [files]);
  useEffect(() => {
    const now = new Set(paths.split("\n"));
    setTicks((was) => Object.fromEntries(Object.entries(was).filter(([path]) => now.has(path))));
  }, [paths]);

  // A click outside the menu or the card puts it away, and so does Escape.
  useEffect(() => {
    if (!open) return;
    const onDown = (event: MouseEvent) => {
      if (box.current && !box.current.contains(event.target as Node)) setOpen(null);
    };
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") setOpen(null);
    };
    // Heard on the way down: a press on the head drags the window, and goes no further than that.
    window.addEventListener("mousedown", onDown, true);
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("mousedown", onDown, true);
      window.removeEventListener("keydown", onKey);
    };
  }, [open]);

  /** Send or run here: the next card opens on whichever was used last. */
  function used(how: By) {
    prefs.setItem(BY, how);
  }

  // How far it can go: no remote, no push; a pull request needs a branch of its own.
  const stops: [Then, string][] = !remote
    ? [["commit", "Commit"]]
    : openPr
      ? [["commit", "Commit"], ["push", "Push"]]
      : [["commit", "Commit"], ["push", "Push"], ["pr", "PR"]];
  const goes: Then = stops.some(([id]) => id === then) ? then : "commit";
  const reach = stops.findIndex(([id]) => id === goes);
  const toNew = onMain && (onNew || goes === "pr");
  const newBranch = slug(props.about);
  const draft = props.about?.trim() || (n === 1 ? `Update ${nameOf(chosen[0].path)}` : `Update ${plural(n, "file")}`);
  const text = msg ?? draft;

  function askText(): string {
    if (ask !== null) return ask;
    const what = n === 1 ? "this file" : `these ${n} files`;
    const where = toNew ? ` on a new branch, ${newBranch}` : "";
    const far = goes === "pr" ? ", push and open a pull request" : goes === "push" ? " and push" : "";
    return `Commit ${what}${where}${far}.`;
  }

  async function step<T>(words: string, run: () => Promise<T>): Promise<T> {
    setBusy(words);
    try {
      return await run();
    } finally {
      setBusy(null);
    }
  }

  /** Runs git here: commit, then as far as the trail goes. */
  async function runHere() {
    const message = text.trim();
    const picked = chosen.flatMap(pathsOf);
    used("here");
    setOpen(null);
    setError(null);
    try {
      const hash = await step("Committing", () => api.gitCommit(projectId, picked, message, toNew ? newBranch : null));
      setMade(hash);
      setMsg(null);
      setTicks({});
      props.onRefresh();
      if (goes !== "commit") await step("Pushing", () => api.gitPush(projectId));
      if (goes === "pr") {
        const url = await step("Opening PR", () => api.gitCreatePr(projectId));
        setPr(await api.gitPr(projectId).catch(() => null));
        props.onToast("Opened a pull request", { name: "View", run: () => openExternal(url) });
      } else if (goes === "push") {
        props.onToast(`Committed ${plural(n, "file")} and pushed`);
      } else {
        props.onToast(`Committed ${plural(n, "file")}`, { name: "Undo", run: () => void undo(hash) });
      }
    } catch (err) {
      setError(message_(err));
    } finally {
      props.onRefresh();
    }
  }

  async function sendToAgent() {
    const words = askText().trim();
    const left = files.length - n;
    const list = chosen.map((f) => `- ${f.path}${f.status === "renamed" && f.oldPath ? ` (was ${f.oldPath})` : ""}`).join("\n");
    const out = left > 0 ? `\n\nLeave the other ${plural(left, "changed file")} out of it.` : "";
    used("agent");
    setOpen(null);
    setError(null);
    const sent = await props.onSend(`${words}\n\n${list}${out}`);
    if (!sent) return;
    setAsk(null);
    if (target.away) props.onToast(`Sent to ${target.name}`, props.onView ? { name: "View", run: props.onView } : undefined);
  }

  async function push(andPr: boolean) {
    setOpen(null);
    setError(null);
    try {
      await step("Pushing", () => api.gitPush(projectId));
      if (andPr) {
        const url = await step("Opening PR", () => api.gitCreatePr(projectId));
        setPr(await api.gitPr(projectId).catch(() => null));
        props.onToast("Opened a pull request", { name: "View", run: () => openExternal(url) });
      } else props.onToast("Pushed");
    } catch (err) {
      setError(message_(err));
    } finally {
      props.onRefresh();
    }
  }

  async function createPr() {
    setOpen(null);
    setError(null);
    try {
      const url = await step("Opening PR", () => api.gitCreatePr(projectId));
      setPr(await api.gitPr(projectId).catch(() => null));
      props.onToast("Opened a pull request", { name: "View", run: () => openExternal(url) });
    } catch (err) {
      setError(message_(err));
    }
  }

  async function undo(hash: string) {
    setOpen(null);
    setError(null);
    try {
      const was = await step("Undoing", () => api.gitUndoCommit(projectId, hash));
      setMade(null);
      setMsg(was);
      props.onToast("Commit undone");
    } catch (err) {
      setError(message_(err));
    } finally {
      props.onRefresh();
    }
  }

  // The foot's one button: the next step.
  let main_: { name: string; run(): void } | null = null;
  if (files.length) main_ = { name: openPr ? "Commit and push" : "Commit", run: () => openCard() };
  else if (state.ahead > 0 && remote) {
    const andPr = !onMain && !openPr;
    main_ = { name: andPr ? "Push and open PR" : "Push", run: () => void push(andPr) };
  } else if (openPr) main_ = { name: "View PR", run: () => openExternal(openPr.url) };
  else if (pushedBranch && !pr) main_ = { name: "Create PR", run: () => void createPr() };
  /** The card's own last commit, while it can still be taken back. */
  const undoable = made && state.last && made.startsWith(state.last.hash) ? made : null;

  function openCard() {
    setError(null);
    setAsk(null);
    if (openPr) setThen("push");
    setOpen("card");
  }

  const canPush = state.ahead > 0 && remote;
  const canPr = !!pushedBranch && !pr && state.ahead === 0;
  const menu = (
    <div className="rv-pop cf-menu" role="menu">
      <button type="button" role="menuitem" disabled={!files.length} onClick={openCard}>
        Commit…
      </button>
      <button type="button" role="menuitem" disabled={!canPush} onClick={() => void push(false)}>
        Push
        {canPush && <small>{state.ahead}</small>}
      </button>
      <button type="button" role="menuitem" disabled={!canPr} onClick={() => void createPr()}>
        Create PR
      </button>
      {openPr && (
        <>
          <hr />
          <button type="button" role="menuitem" onClick={() => openExternal(openPr.url)}>
            View #{openPr.number}
            <small>
              <Icon name="external" small />
            </small>
          </button>
        </>
      )}
      {undoable && state.last && (
        <>
          <hr />
          <button type="button" role="menuitem" title={state.last.subject} onClick={() => void undo(undoable)}>
            Undo commit
            <small>{state.last.hash}</small>
          </button>
        </>
      )}
    </div>
  );

  const mark: ReactNode = target.lead ? <Logo cell={1} /> : <AgentLogo agent={target.agent} size={16} />;
  const agent = by === "agent";
  const ready = n > 0 && (agent ? askText().trim() : text.trim()) && !busy;

  function tick(file: ChangedFile, on: boolean) {
    setTicks((was) => ({ ...was, [file.path]: on }));
  }

  const row = (file: ChangedFile) => {
    const on = ticked(file);
    const folder = folderOf(file.path);
    return (
      <label key={file.path} className={on ? "cf-row" : "cf-row off"}>
        <input type="checkbox" className="cf-check" checked={on} onChange={(e) => tick(file, e.target.checked)} />
        <span className={`rv-badge ${file.status}`} role="img" aria-label={STATUS_WORDS[file.status]}>
          <Icon name={BADGES[file.status]} small />
        </span>
        <span className="name" title={file.path}>
          {nameOf(file.path)}
        </span>
        <span className="dir">{folder ? `${folder}/` : ""}</span>
        {!file.binary && <Counts added={file.added} removed={file.removed} />}
      </label>
    );
  };

  const section = (name: string, list: ChangedFile[]) => {
    if (!list.length) return null;
    const all = list.every(ticked);
    const some = !all && list.some(ticked);
    return (
      <div className="mp-sec" key={name}>
        <label className="mp-sec-head cf-sec">
          <input
            type="checkbox"
            className="cf-check"
            checked={all}
            ref={(el) => {
              if (el) el.indeterminate = some;
            }}
            onChange={(e) => setTicks((was) => ({ ...was, ...Object.fromEntries(list.map((f) => [f.path, e.target.checked])) }))}
          />
          {name}
          <span className="n">{list.length}</span>
        </label>
        {list.map(row)}
      </div>
    );
  };

  const go = agent ? (
    <>
      {mark}Send
    </>
  ) : (
    { commit: "Commit", push: "Commit and push", pr: "Commit and open PR" }[goes]
  );

  const card = (
    <div className="cf-card" role="dialog" aria-label="Commit">
      <div className="cf-body">
        <nav className="mp-rail" aria-label="Who does it">
          <button
            type="button"
            className="mp-agent"
            aria-pressed={agent}
            aria-label={`Send to ${target.name}`}
            title={`Send to ${target.name}`}
            onClick={() => setByState("agent")}
          >
            {mark}
          </button>
          <button
            type="button"
            className="mp-agent"
            aria-pressed={!agent}
            aria-label="Run git here"
            title="Run git here"
            onClick={() => setByState("here")}
          >
            <Icon name="terminal" />
          </button>
        </nav>
        <div className="cf-main">
          {agent ? (
            <div className="cf-say to">
              <span className="cf-to" title={`Goes to ${target.name}`}>
                {mark}
                <b>{target.name}</b>
              </span>
              <div className="cf-ask">
                <span className="cf-caret" aria-hidden="true">
                  &gt;
                </span>
                <textarea aria-label={`Message to ${target.name}`} value={askText()} onChange={(e) => setAsk(e.target.value)} />
              </div>
            </div>
          ) : (
            <div className="cf-say">
              <textarea aria-label="Commit message" placeholder="Message" value={text} onChange={(e) => setMsg(e.target.value)} />
            </div>
          )}
          <div className="cf-list">
            {props.oursName ? (
              <>
                {section(props.oursName, ours)}
                {section(ours.length ? "Other changes" : "Changes", rest)}
              </>
            ) : (
              section("Changes", files)
            )}
            {props.packages.map((folder) => (
              <div key={folder.path} className="cf-row off still" title="Installed packages are never committed from here">
                <span className="cf-nobox" />
                <span className="rv-badge packages" role="img" aria-label="Packages">
                  <Icon name="box" small />
                </span>
                <span className="name">{folder.path}</span>
                <span className="dir">left out</span>
              </div>
            ))}
          </div>
        </div>
      </div>
      <div className="cf-trail" role="group" aria-label="How far">
        <button
          type="button"
          className={toNew ? "cf-branch new" : "cf-branch"}
          disabled={!onMain || goes === "pr"}
          title={toNew ? "On a new branch" : onMain ? "Commit on a new branch instead" : "The branch checked out"}
          onClick={() => setOnNew((was) => !was)}
        >
          <Icon name="branch" small />
          <span>{toNew ? newBranch : (branch ?? "no branch")}</span>
        </button>
        {stops.map(([id, name], i) => (
          <span key={id} className="cf-stop-at">
            <span className={i <= reach ? "cf-link" : "cf-link off"} />
            <button type="button" className={i <= reach ? "cf-stop on" : "cf-stop"} aria-pressed={i <= reach} onClick={() => setThen(id)}>
              {name}
            </button>
          </span>
        ))}
        {openPr && (
          <span className="cf-stop-at">
            <span className="cf-link" />
            <span className="cf-stop done">#{openPr.number}</span>
          </span>
        )}
      </div>
      <div className="cf-foot">
        <span className="cf-n">{plural(n, "file")}</span>
        <button
          type="button"
          className="pill primary"
          disabled={!ready}
          onClick={() => void (agent ? sendToAgent() : runHere())}
        >
          {go}
        </button>
      </div>
    </div>
  );

  let words: ReactNode = null;
  if (busy)
    words = (
      <>
        <span className="cf-spin" />
        <span className="words">{busy}…</span>
      </>
    );
  else if (error)
    words = (
      <span className="words cf-error" title={error} role="alert">
        {error}
      </span>
    );
  else if (files.length) words = <span className="words">{`${n} of ${plural(files.length, "file")}`}</span>;
  else if (openPr)
    words = (
      <span className="words" title={openPr.url}>
        <b>#{openPr.number}</b> open
      </span>
    );
  else if (state.ahead > 0 && remote) words = <span className="words">{state.ahead} to push</span>;
  else if (state.upstream) words = <span className="words">Pushed</span>;

  return (
    <div className="cf" ref={box}>
      {open === "menu" && menu}
      {open === "card" && card}
      <div className="rv-foot cf-bar">
        <span className="rv-branch" title={branch ? `On ${branch}` : undefined}>
          {branch && (
            <>
              <Icon name="branch" small />
              <span>{branch}</span>
            </>
          )}
        </span>
        <span className="cf-state">{words}</span>
        {main_ && (
          <span className="cf-split">
            <button type="button" className="pill primary cf-go" disabled={!!busy} onClick={main_.run}>
              {main_.name}
            </button>
            <button
              type="button"
              className="pill primary cf-caret"
              aria-haspopup="menu"
              aria-expanded={open === "menu"}
              aria-label="More git steps"
              disabled={!!busy}
              onClick={() => setOpen(open === "menu" ? null : "menu")}
            >
              <Icon name="down" small />
            </button>
          </span>
        )}
      </div>
    </div>
  );
}

/** What went wrong, short enough for the foot: git's first line that is not a hint. */
function message_(err: unknown): string {
  const lines = message(err)
    .split("\n")
    .map((line) => line.trim())
    .filter((line) => line && !line.startsWith("hint:"));
  return lines[0] ?? message(err);
}
