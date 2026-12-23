import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { KeyboardEvent as ReactKeyboardEvent } from "react";
import { createPortal } from "react-dom";
import { stoppedAt } from "../lib/turns";
import type { ThreadSummary } from "../lib/types";
import { Icon } from "./Icon";
import type { IconName } from "./Icon";
import "../rowmenu.css";

/** What the menu on a thread in the column can do. */
export type RowAction =
  | "stop"
  | "resume"
  | "resume-all"
  | "resume-manager"
  | "summary"
  | "rename"
  | "pin"
  | "unpin"
  | "fork"
  | "unread"
  | "read"
  | "terminal"
  | "copy-id"
  | "export"
  | "archive"
  | "unarchive"
  | "delete";

interface Entry<A extends string = RowAction> {
  action: A;
  label: string;
  icon: IconName;
  danger?: boolean;
}

/** An item, or the line between two groups. */
export type Line<A extends string = RowAction> = Entry<A> | "sep";

const STOP: Entry = { action: "stop", label: "Stop", icon: "stop" };
const FORCE: Entry = { action: "stop", label: "Force stop", icon: "stop", danger: true };
const RESUME: Entry = { action: "resume", label: "Resume", icon: "play" };
const RESUME_ALL: Entry = { action: "resume-all", label: "Resume all", icon: "play" };
const RESUME_MANAGER: Entry = { action: "resume-manager", label: "Resume manager only", icon: "play" };
const SUMMARY: Entry = { action: "summary", label: "Continue with a summary", icon: "wand" };
const RENAME: Entry = { action: "rename", label: "Rename", icon: "pencil" };
const PIN: Entry = { action: "pin", label: "Pin", icon: "pin" };
const UNPIN: Entry = { action: "unpin", label: "Unpin", icon: "unpin" };
const FORK: Entry = { action: "fork", label: "Fork", icon: "fork" };
const UNREAD: Entry = { action: "unread", label: "Mark as Unread", icon: "unread" };
const READ: Entry = { action: "read", label: "Mark as Read", icon: "unread" };
const TERMINAL: Entry = { action: "terminal", label: "Open in Terminal", icon: "terminal" };
const COPY_ID: Entry = { action: "copy-id", label: "Copy Session ID", icon: "copy" };
const EXPORT: Entry = { action: "export", label: "Export…", icon: "export" };
const ARCHIVE: Entry = { action: "archive", label: "Archive", icon: "archive" };
const UNARCHIVE: Entry = { action: "unarchive", label: "Unarchive", icon: "unarchive" };
const DELETE: Entry = { action: "delete", label: "Delete…", icon: "remove", danger: true };

const busy = (thread: ThreadSummary) => thread.status === "working" || thread.status === "waiting";

/** What a thread's state calls for, first in its menu: to stop it, to force that, or to go on from it. */
function turnLines(thread: ThreadSummary, paused: boolean): Line[] {
  if (busy(thread)) return [thread.stopping ? FORCE : STOP];
  if (thread.sessionLost) return [SUMMARY];
  if (!stoppedAt(thread)) return [];
  return paused ? [RESUME_ALL, RESUME_MANAGER] : [RESUME];
}

/**
 * The menu for one thread, or for several picked with ⌘- or ⇧-click (candidate C of the
 * right-click mocks, after Apple's guidelines): three groups at most, the most used first,
 * and what cannot be done left out rather than greyed. Its keys are in the menu bar's
 * Thread menu, not here. `paused`: agents it asked were stopped with it, which Resume all takes along.
 */
export function rowMenuLines(threads: ThreadSummary[], paused = false): Line[] {
  if (threads.length > 1) {
    return [
      threads.every((t) => t.pinned) ? UNPIN : PIN,
      threads.every((t) => t.unread) ? READ : UNREAD,
      "sep",
      threads.every((t) => t.archived) ? UNARCHIVE : ARCHIVE,
      DELETE,
    ];
  }
  const [thread] = threads;
  const first = turnLines(thread, paused);
  first.push(RENAME, thread.pinned ? UNPIN : PIN, FORK);
  // A thread at work is in front of you anyway; marking it unread would not hold.
  if (!busy(thread)) first.push(thread.unread ? READ : UNREAD);
  const second: Line[] = [];
  // Two programs on one session at once would trip each other up.
  if (thread.terminal && !busy(thread)) second.push(TERMINAL);
  if (thread.session) second.push(COPY_ID);
  second.push(EXPORT);
  return [...first, "sep", ...second, "sep", thread.archived ? UNARCHIVE : ARCHIVE, DELETE];
}

interface Props<A extends string> {
  lines: Line<A>[];
  /** Over several threads: how many. */
  title?: string;
  /** What the menu is about, for screen readers. */
  label: string;
  /** Where it opens, in the window: its top left corner, moved in if it would leave the window. */
  at: { x: number; y: number };
  /** Opened from a row or its ⋯ rather than at the pointer: where its foot goes when it does not fit below. */
  flip?: number;
  /** Opened from the keyboard: the first item takes the focus at once. */
  keyboard: boolean;
  onPick(action: A): void;
  /** `refocus`: give the focus back to where the menu was opened from. */
  onClose(refocus: boolean): void;
}

/**
 * Keeps a box of this size inside the window, 8 px from its edges. One that does not fit
 * below goes above its row (`flip`) if it fits there, else as low as the window lets it.
 */
function inside(at: { x: number; y: number }, width: number, height: number, flip?: number) {
  const room = 8;
  const x = at.x + width > window.innerWidth - room ? Math.max(room, at.x - width) : at.x;
  let y = at.y;
  if (at.y + height > window.innerHeight - room)
    y = flip !== undefined && flip - height >= room ? flip - height : Math.max(room, window.innerHeight - room - height);
  return { x, y };
}

/**
 * A menu at the pointer, drawn by Ruddy like its other menus, with the keys of the W3C's menu
 * pattern: arrows, Home and End, Return or Space, a letter to jump, Esc back to the row.
 * It closes on a click elsewhere, a scroll, or when the window loses the focus.
 */
export function RowMenu<A extends string = RowAction>({ lines, title, label, at, flip, keyboard, onPick, onClose }: Props<A>) {
  const box = useRef<HTMLDivElement>(null);
  const [place, setPlace] = useState(at);

  useLayoutEffect(() => {
    const menu = box.current;
    if (!menu) return;
    setPlace(inside(at, menu.offsetWidth, menu.offsetHeight, flip));
    const first = menu.querySelector<HTMLElement>('[role="menuitem"]');
    // From the keyboard the first item is where the keys start; from the pointer, the menu itself.
    (keyboard && first ? first : menu).focus({ preventScroll: true });
  }, [at, flip, keyboard]);

  useEffect(() => {
    const opened = performance.now();
    const away = (event: PointerEvent) => {
      // The ⋯ that opened it closes it itself, on its click.
      if ((event.target as Element).closest?.('[aria-haspopup="menu"][aria-expanded="true"]')) return;
      if (!box.current?.contains(event.target as Node)) onClose(false);
    };
    const scrolled = (event: Event) => {
      // A row partly out of view is scrolled into view by the click that opened the menu, a moment later.
      if (performance.now() - opened < 300) return;
      if (!box.current?.contains(event.target as Node)) onClose(false);
    };
    const blur = () => onClose(false);
    window.addEventListener("pointerdown", away, true);
    window.addEventListener("scroll", scrolled, true);
    window.addEventListener("blur", blur);
    window.addEventListener("resize", blur);
    return () => {
      window.removeEventListener("pointerdown", away, true);
      window.removeEventListener("scroll", scrolled, true);
      window.removeEventListener("blur", blur);
      window.removeEventListener("resize", blur);
    };
  }, [onClose]);

  const items = () => [...(box.current?.querySelectorAll<HTMLElement>('[role="menuitem"]') ?? [])];

  function onKeyDown(event: ReactKeyboardEvent) {
    const all = items();
    const at = all.indexOf(document.activeElement as HTMLElement);
    const go = (index: number) => all[(index + all.length) % all.length]?.focus();
    switch (event.key) {
      case "ArrowDown":
        go(at + 1);
        break;
      case "ArrowUp":
        go(at < 0 ? all.length - 1 : at - 1);
        break;
      case "Home":
        go(0);
        break;
      case "End":
        go(all.length - 1);
        break;
      case "Escape":
        onClose(true);
        break;
      case "Tab":
        onClose(true);
        break;
      case "Enter":
      case " ":
        if (at >= 0) all[at].click();
        break;
      default: {
        // A letter goes to the next item whose name starts with it, as menus do.
        if (event.key.length !== 1 || event.metaKey || event.ctrlKey || event.altKey) return;
        const letter = event.key.toLowerCase();
        const next = [...all.slice(at + 1), ...all.slice(0, at + 1)].find((item) =>
          item.textContent?.trim().toLowerCase().startsWith(letter),
        );
        next?.focus();
      }
    }
    event.preventDefault();
    event.stopPropagation();
  }

  return createPortal(
    <div
      ref={box}
      className="row-menu"
      role="menu"
      aria-label={title ?? label}
      tabIndex={-1}
      style={{ left: place.x, top: place.y }}
      onKeyDown={onKeyDown}
      onContextMenu={(event) => event.preventDefault()}
    >
      {title && (
        <div className="row-menu-title" aria-hidden="true">
          {title}
        </div>
      )}
      {lines.map((line, index) =>
        line === "sep" ? (
          <div key={`sep-${index}`} className="row-menu-sep" role="separator" />
        ) : (
          <button
            key={line.action}
            type="button"
            role="menuitem"
            tabIndex={-1}
            className={line.danger ? "danger" : undefined}
            onClick={() => onPick(line.action)}
            onPointerMove={(event) => event.currentTarget.focus({ preventScroll: true })}
          >
            <Icon name={line.icon} small />
            <span className="what">{line.label}</span>
          </button>
        ),
      )}
    </div>,
    document.body,
  );
}
