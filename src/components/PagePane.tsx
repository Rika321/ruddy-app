import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import type { ReactNode } from "react";
import { api, inApp, openExternal } from "../lib/api";
import { editStamp, isNative, isPreview, keyOf, nameOf, sameTarget } from "../lib/pages";
import type { PageTarget, Rect } from "../lib/pages";
import { REVIEW } from "../lib/panels";
import { previewKind } from "../lib/preview";
import type { Project, Thread } from "../lib/types";
import { CopyButton } from "./CopyButton";
import { PreviewBody, PreviewNote, PreviewTools, usePreview } from "./FilePreview";
import { Icon } from "./Icon";
import { Markdown } from "./Markdown";
import type { IconName } from "./Icon";
import { ResizeHandle } from "./ResizeHandle";
import type { Showing } from "./ResizeHandle";
import "../pane.css";
import { FILES } from "../lib/platform";

interface Props {
  project: Project;
  thread: Thread | null;
  /** What the picker lists: the files opened in the thread, then the pages it made or links to. */
  pages: PageTarget[];
  /** The page to show, or null when none is open. */
  target: PageTarget | null;
  /** Bumped to read the page again, when the agent has published it once more. */
  reloadKey: number;
  /** The tabs this pane shares the right side with. */
  lead: ReactNode;
  /** Ends the pane's head: the right pane's button, in place of a close button. */
  tail?: ReactNode;
  /** The page covers the conversation too. */
  wide: boolean;
  onWide(wide: boolean): void;
  /** Lets a drag of the pane's edge take it away, and close it. */
  showing?: Showing;
  onPick(target: PageTarget): void;
  onClose(): void;
  onError(message: string): void;
}

const ICONS: Record<PageTarget["kind"], IconName> = {
  artifact: "window",
  file: "file",
  address: "globe",
  doc: "file",
  preview: "file",
  attachment: "paperclip",
};
const KIND_ICONS: Partial<Record<string, IconName>> = { image: "image", video: "play", audio: "sound", text: "code" };

function iconOf(target: PageTarget): IconName {
  return (target.kind === "preview" && KIND_ICONS[previewKind(target.path) ?? ""]) || ICONS[target.kind];
}
/** Tauri does not report a page that failed to load, so a page still loading after this long is called failed. */
const GIVE_UP_MS = 25_000;
/** Things of Ruddy's that may open over the page. The page is a separate view on top of the window, so it steps aside for them. */
const OVERLAYS = '[role="menu"], [role="dialog"], [role="listbox"]';

function rectOf(element: Element): Rect {
  const box = element.getBoundingClientRect();
  return { x: Math.round(box.left), y: Math.round(box.top), width: Math.round(box.width), height: Math.round(box.height) };
}

function sameRect(a: Rect | null, b: Rect): boolean {
  return a !== null && a.x === b.x && a.y === b.y && a.width === b.width && a.height === b.height;
}

function overlaps(a: DOMRect, b: DOMRect): boolean {
  return a.width > 0 && a.height > 0 && a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom;
}

function folderOf(path: string): string {
  return path.slice(0, path.lastIndexOf("/") + 1);
}

/** The whole of a target's address, to read and to copy. `at` is where a local server's page is now. */
function addressOf(target: PageTarget | null, at: string): string | null {
  if (!target || target.kind === "attachment") return null;
  if (target.kind === "artifact") return target.url;
  return (target.kind === "address" ? at || target.url : target.path) || null;
}

/**
 * The Page tab: a toolbar of Ruddy's, and under it the place where the backend lays the page (pane.rs).
 * A document the agent wrote is no page of the backend's: the tab shows it from the thread. Nor is
 * a file opened from a link or a message, which the tab draws itself (FilePreview.tsx).
 */
export function PagePane(props: Props) {
  const { project, thread, pages, target, reloadKey, wide, onError } = props;
  const native = isNative(target) ? target : null;
  const preview = usePreview(isPreview(target) ? target : null, project.id);
  const slot = useRef<HTMLDivElement>(null);
  const sent = useRef<Rect | null>(null);
  const [state, setState] = useState<"idle" | "loading" | "ready" | "failed">("idle");
  const [title, setTitle] = useState("");
  /** Where a local server's page is now, which changes as the user follows its links. */
  const [address, setAddress] = useState("");
  const [typed, setTyped] = useState<string | null>(null);
  const [menu, setMenu] = useState(false);
  const [covered, setCovered] = useState(false);
  // A drag from the card's edge brings this tab in with the pointer already down.
  const [dragging, setDragging] = useState(() => document.documentElement.classList.contains("resizing"));
  const [left, setLeft] = useState<string | null>(null);

  const key = native ? keyOf(native) : "";
  const hidden = !native || state === "failed" || covered || dragging;

  // Open the page, and read it again when asked to.
  const asked = useRef({ key: "", reloadKey });
  useEffect(() => {
    if (!native || !slot.current) return;
    const again = asked.current.key === key && asked.current.reloadKey !== reloadKey;
    asked.current = { key, reloadKey };
    const rect = rectOf(slot.current);
    sent.current = rect;
    setState("loading");
    setTyped(null);
    if (!again) {
      setTitle("");
      setAddress(native.kind === "address" ? native.url : "");
    }
    let stale = false;
    api
      .pageOpen(native, rect, again)
      .then((shown) => {
        if (stale) return;
        if (shown.address) setAddress(shown.address);
        if (shown.loaded) setState("ready");
      })
      .catch((err) => {
        if (stale) return;
        setState("failed");
        onError(typeof err === "string" ? err : "That page could not be opened.");
      });
    return () => {
      stale = true;
    };
    // `native` is read through `key`: a new object for the same page is not a new page.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key, reloadKey, onError]);

  // The other view stays loaded in the background and may still send events.
  const kind = !native ? null : native.kind === "artifact" ? "artifact" : "local";
  useEffect(() => {
    return api.onPage((event) => {
      if (!kind || (event.event !== "sent" && event.kind !== kind)) return;
      if (event.event === "loading") {
        setState("loading");
        if (event.address) setAddress(event.address);
      } else if (event.event === "loaded") {
        setState("ready");
        if (event.address) setAddress(event.address);
      } else if (event.event === "title") {
        setTitle(event.title);
      } else {
        setLeft(event.address);
      }
    });
  }, [kind]);

  useEffect(() => {
    if (state !== "loading") return;
    const timer = window.setTimeout(() => setState("failed"), GIVE_UP_MS);
    return () => window.clearTimeout(timer);
  }, [state, key, reloadKey]);

  useEffect(() => {
    if (!left) return;
    const timer = window.setTimeout(() => setLeft(null), 6000);
    return () => window.clearTimeout(timer);
  }, [left]);

  // A file the agent edits again is read again.
  const stamp = target?.kind === "file" ? editStamp(thread, folderOf(target.path)) : "";
  const lastStamp = useRef({ key, stamp });
  useEffect(() => {
    const was = lastStamp.current;
    lastStamp.current = { key, stamp };
    if (was.key === key && was.stamp !== stamp && stamp) void api.pageReload().catch(() => {});
  }, [key, stamp]);

  // Keep the page on the tab's rectangle as the layout moves under it.
  const place = useCallback(() => {
    if (!slot.current) return;
    const rect = rectOf(slot.current);
    if (sameRect(sent.current, rect) || rect.width < 2 || rect.height < 2) return;
    sent.current = rect;
    void api.pageBounds(rect).catch(() => {});
  }, []);

  useLayoutEffect(() => {
    const element = slot.current;
    if (!element) return;
    const observer = new ResizeObserver(place);
    observer.observe(element);
    // The slot can move without changing size, when the projects list is dragged or hidden.
    observer.observe(document.body);
    const card = element.closest(".card");
    if (card) observer.observe(card);
    window.addEventListener("resize", place);
    return () => {
      observer.disconnect();
      window.removeEventListener("resize", place);
    };
  }, [place]);
  useLayoutEffect(place);

  // Step aside for menus and dialogs that open over the page.
  useLayoutEffect(() => {
    const check = () => {
      const box = slot.current?.getBoundingClientRect();
      if (!box) return;
      const over = [...document.querySelectorAll(OVERLAYS)].some((element) => overlaps(element.getBoundingClientRect(), box));
      // Told to the backend straight away, ahead of the redraw: the menu is already on screen.
      if (over) void api.pageShow(false).catch(() => {});
      setCovered(over);
    };
    const isOverlay = (node: Node) => node instanceof Element && (node.matches(OVERLAYS) || node.querySelector(OVERLAYS) !== null);
    // Checked as the menu is added, not on a timer or a frame: both are held
    // back while the window is in the background, and the page would stay on top.
    const observer = new MutationObserver((changes) => {
      if (changes.some((change) => [...change.addedNodes, ...change.removedNodes].some(isOverlay))) check();
    });
    observer.observe(document.body, { childList: true, subtree: true });
    check();
    return () => observer.disconnect();
  }, []);

  // And while an edge is dragged: the pointer would otherwise be lost to the page.
  useEffect(() => {
    const down = (event: PointerEvent) => {
      if (event.target instanceof Element && event.target.closest(".resize")) setDragging(true);
    };
    const up = () => setDragging(false);
    document.addEventListener("pointerdown", down, true);
    window.addEventListener("pointerup", up, true);
    window.addEventListener("pointercancel", up, true);
    return () => {
      document.removeEventListener("pointerdown", down, true);
      window.removeEventListener("pointerup", up, true);
      window.removeEventListener("pointercancel", up, true);
    };
  }, []);

  useEffect(() => {
    void api.pageShow(!hidden).catch(() => {});
    if (!hidden) place();
  }, [hidden, place, key, reloadKey]);

  // Menus close on a click anywhere else, or on Escape; Escape also leaves the wide page.
  const pickBox = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      if (menu) setMenu(false);
      else if (wide) props.onWide(false);
    };
    const onDown = (event: PointerEvent) => {
      if (menu && event.target instanceof Node && !pickBox.current?.contains(event.target)) setMenu(false);
    };
    window.addEventListener("keydown", onKey);
    document.addEventListener("pointerdown", onDown);
    return () => {
      window.removeEventListener("keydown", onKey);
      document.removeEventListener("pointerdown", onDown);
    };
  });

  const name = target ? (target.kind === "artifact" ? target.title?.trim() || title || "Artifact" : nameOf(target, project.path)) : "";
  const version = target?.kind === "artifact" ? target.version : null;
  // claude.ai names its sign-in screens this way, whether or not the address changes.
  const signIn = target?.kind === "artifact" && /^sign in\b/i.test(title);
  const web = target?.kind === "artifact" ? target.url : target?.kind === "address" ? address || target.url : null;
  const whole = addressOf(target, address);

  function retry() {
    setState("loading");
    void api.pageReload().catch(() => setState("failed"));
  }

  // Beside an address the field already names the page: the picker is only its caret.
  const bare = target?.kind === "address";
  const picker = (
    <div className="pg-pick-box" ref={pickBox}>
      <button
        type="button"
        className={bare ? "pg-pick bare" : "pg-pick"}
        aria-haspopup="menu"
        aria-expanded={menu}
        aria-label="Pages in this thread"
        title={bare ? "Pages in this thread" : (whole ?? undefined)}
        disabled={pages.length === 0}
        onClick={() => setMenu(!menu)}
      >
        {bare ? (
          <Icon name="down" small />
        ) : (
          <>
            {target ? <Icon name={iconOf(target)} small /> : null}
            <span className={target?.kind === "file" || target?.kind === "preview" ? "pg-name code" : "pg-name"}>{target ? name : "No page open"}</span>
            {pages.length > 0 && <Icon name="down" small />}
          </>
        )}
      </button>
      {menu && (
        <div className="pg-menu" role="menu" aria-label="Pages in this thread">
          <p className="pg-menu-head">Pages in this thread</p>
          {pages.map((page) => {
            const on = sameTarget(page, target);
            return (
              <button
                key={keyOf(page)}
                type="button"
                role="menuitemradio"
                aria-checked={on}
                className="pg-item"
                title={page.kind === "preview" ? page.path : undefined}
                onClick={() => {
                  setMenu(false);
                  props.onPick(page);
                }}
              >
                <Icon name={iconOf(page)} small />
                <span className={page.kind === "artifact" || page.kind === "attachment" ? "pg-name" : "pg-name code"}>{nameOf(page, project.path)}</span>
                {page.kind === "artifact" && page.version ? <span className="pg-ver">v{page.version}</span> : null}
                {on && <Icon name="check" small />}
              </button>
            );
          })}
        </div>
      )}
    </div>
  );

  return (
    <aside className={wide ? "col review page wide" : "col review page"} aria-label="Page" aria-busy={native !== null && state === "loading"}>
      <ResizeHandle panel={REVIEW} edge="left" label="Resize the page" showing={props.showing} />
      <div className="rv-head" data-tauri-drag-region="deep">
        {wide && (
          <button type="button" className="pg-back" title="Back to the conversation  Esc" onClick={() => props.onWide(false)}>
            <Icon name="back" small />
            Conversation
          </button>
        )}
        {props.lead}
        <span className="rv-gap-fill" />
        <button
          type="button"
          className="mini"
          aria-pressed={wide}
          aria-label={wide ? "Show the conversation beside the page" : "Widen the page over the conversation"}
          title={wide ? "Narrow" : "Widen"}
          onClick={() => props.onWide(!wide)}
        >
          <Icon name={wide ? "shrink" : "expand"} small />
        </button>
        {props.tail === undefined ? (
          <button type="button" className="mini rv-close" aria-label="Close the page" title="Close" onClick={props.onClose}>
            <Icon name="close" small />
          </button>
        ) : (
          props.tail
        )}
      </div>

      <div className="pg-bar">
        {target?.kind === "address" ? (
          <form
            className="pg-address"
            onSubmit={(event) => {
              event.preventDefault();
              const next = (typed ?? "").trim();
              if (next) props.onPick({ kind: "address", url: /^https?:\/\//i.test(next) ? next : `http://${next}` });
            }}
          >
            <Icon name="globe" small />
            <input
              type="text"
              aria-label="Address on this computer"
              title={whole ?? undefined}
              spellCheck={false}
              value={typed ?? (address || target.url).replace(/^https?:\/\//, "")}
              onChange={(event) => setTyped(event.target.value)}
              onBlur={() => setTyped(null)}
            />
            {pages.length > 1 && picker}
          </form>
        ) : (
          picker
        )}
        {version ? <span className="pg-ver">v{version}</span> : null}
        {target?.kind === "file" && <span className="pg-note">Reloads when the agent edits it</span>}
        {target?.kind === "doc" && <span className="pg-note code">{target.path.slice(target.path.lastIndexOf("/") + 1)}</span>}
        <PreviewNote preview={preview} />
        <span className="rv-gap-fill" />
        <PreviewTools preview={preview} onError={onError} />
        {native && state === "loading" && <span className="spinner small" role="img" aria-label="Loading" />}
        {target?.kind === "doc" && <CopyButton text={target.text} label={`Copy ${target.title.toLowerCase()}`} />}
        {native && state !== "loading" && (
          <button type="button" className="mini" aria-label="Refresh" title="Refresh" onClick={retry}>
            <Icon name="refresh" small />
          </button>
        )}
        {target?.kind === "artifact" && (
          <button
            type="button"
            className="mini"
            aria-label="Copy link"
            title="Copy link"
            onClick={() => void navigator.clipboard.writeText(target.url).catch(() => {})}
          >
            <Icon name="link" small />
          </button>
        )}
        {whole && target && target.kind !== "artifact" && <CopyButton key={keyOf(target)} text={whole} label="Copy address" icon="link" />}
        {web && (
          <button
            type="button"
            className="mini"
            aria-label="Open in your browser"
            title="Open in your browser"
            onClick={() => openExternal(web)}
          >
            <Icon name="external" small />
          </button>
        )}
        {(target?.kind === "file" || target?.kind === "doc") && (
          <button
            type="button"
            className="mini"
            aria-label={`Show in ${FILES}`}
            title={`Show in ${FILES}`}
            onClick={() => void api.revealFile(target.path).catch(() => {})}
          >
            <Icon name="folder" small />
          </button>
        )}
      </div>

      {signIn && (
        <p className="pg-hint">
          <Icon name="lock" small />
          <span>
            Artifacts are private. Sign in to claude.ai here once and Ruddy keeps you signed in. Passkeys don't work in
            this window: if Google asks for one, choose Try another way.
          </span>
        </p>
      )}
      {left && (
        <p className="pg-hint" role="status">
          <Icon name="external" small />
          <span>Opened in your browser: {left.replace(/^https?:\/\//, "")}</span>
        </p>
      )}

      {/* The page itself is laid over this box by the backend. What is drawn here shows when the page is away. */}
      <div className="pg-slot" ref={slot}>
        {!target && (
          <div className="pg-mid">
            <p className="pg-mid-head">No page is open</p>
            <p>Files you open, and pages the agent makes, appear here.</p>
          </div>
        )}
        {target?.kind === "doc" && (
          <div className="pg-doc">
            <Markdown text={target.text} />
          </div>
        )}
        {preview.target && <PreviewBody preview={preview} project={project} onError={onError} />}
        {native && state === "failed" && (
          <div className="pg-mid">
            <p className="pg-mid-head">This page didn't load</p>
            <p>{native.kind === "artifact" ? "claude.ai did not answer. Your sign-in is kept." : "Nothing answered at that address."}</p>
            <div className="pg-row">
              <button type="button" className="pill primary tap" onClick={retry}>
                Try again
              </button>
              {web && (
                <button type="button" className="pill tap" onClick={() => openExternal(web)}>
                  Open in your browser
                </button>
              )}
            </div>
          </div>
        )}
        {native && state !== "failed" && covered && (
          <div className="pg-mid">
            <p>The page is hidden while this menu is open.</p>
          </div>
        )}
        {native && state !== "failed" && !covered && !inApp && (
          <div className="pg-mid">
            <p className="pg-mid-head">{name}</p>
            <p>The page shows here in the desktop app. This browser preview has no page under the tab.</p>
          </div>
        )}
      </div>
    </aside>
  );
}
