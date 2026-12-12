import { useContext, useRef, useState } from "react";
import type { MouseEvent as ReactMouseEvent, ReactNode } from "react";
import { api, openLink } from "../lib/api";
import { forgetLink, isPagePath, linkAppOf, linkFile, linkTitle, useLinkFile } from "../lib/links";
import type { LinkApp, LinkFile } from "../lib/links";
import { MediaLinksContext, MediaScopeContext, linkName } from "../lib/media";
import type { MediaFile } from "../lib/media";
import { showPage } from "../lib/pages";
import type { PathLook } from "../lib/paths";
import { copy } from "./CopyButton";
import { RowMenu } from "./RowMenu";
import type { Line } from "./RowMenu";
import "../links.css";
import { FILES } from "../lib/platform";

type LinkAction = "open" | "page" | "view" | "finder" | "copy";

/** The menu on a linked file: what opens it, then where it is. What cannot be done is left out. */
function menuLines(file: LinkFile, app: LinkApp | null, page: boolean, viewable: MediaFile | undefined): Line<LinkAction>[] {
  const copyPath: Line<LinkAction> = { action: "copy", label: "Copy path", icon: "copy" };
  if (file.kind === "gone") return [copyPath];
  if (file.kind === "folder") return [{ action: "open", label: `Open in ${FILES}`, icon: "folder" }, "sep", copyPath];
  const lines: Line<LinkAction>[] = [];
  if (page) lines.push({ action: "page", label: "Show in Page tab", icon: "window" });
  // Until macOS says which app, the item reads Open; it is left out if Ruddy would only show the file.
  if (!app) lines.push({ action: "open", label: "Open", icon: "external" });
  else if (app.opens && app.app) lines.push({ action: "open", label: `Open in ${app.app}`, icon: "external" });
  if (viewable) lines.push({ action: "view", label: viewable.kind === "image" ? "View in Ruddy" : "Play in Ruddy", icon: viewable.kind === "image" ? "eye" : "play" });
  lines.push({ action: "finder", label: `Show in ${FILES}`, icon: "folder" }, "sep", copyPath);
  return lines;
}

/**
 * A link in a reply to a file on this computer. A click opens it in the app macOS opens it
 * with (a folder in Finder, an HTML page of the project in the Page tab); one that would run,
 * or that no app opens, is shown in Finder. A file that is not there is greyed. Right-click
 * gives Ruddy's menu. Until the backend says what the link names, it behaves as links did.
 *
 * A path written in code or as plain text (`look`) becomes such a link only once it is found
 * to name a file or folder; until then, and if it names nothing, it stays as written (`plain`).
 */
export function FileLink({ href, look, plain, children }: { href: string; look?: PathLook; plain?: ReactNode; children?: ReactNode }) {
  const scope = useContext(MediaScopeContext);
  const media = useContext(MediaLinksContext);
  const projectId = scope?.projectId ?? null;
  const stamp = scope?.stamp ?? "";
  const [again, setAgain] = useState(0);
  const file = useLinkFile(projectId, stamp, href, again);
  const [app, setApp] = useState<{ path: string; app: LinkApp } | null>(null);
  const [menu, setMenu] = useState<{ x: number; y: number; flip: number; keyboard: boolean } | null>(null);
  const link = useRef<HTMLAnchorElement>(null);
  const name = linkName(href);
  const viewable = name ? media?.byName.get(name) : undefined;
  const known = file && app?.path === file.path ? app.app : null;
  const gone = file?.kind === "gone";

  const page = (found: LinkFile) => found.kind === "file" && found.inProject && isPagePath(found.path);

  const askApp = (found: LinkFile | null | undefined = file) => {
    if (!found || found.kind !== "file" || (app?.path === found.path)) return;
    void linkAppOf(found.path).then((answer) => {
      if (answer) setApp({ path: found.path, app: answer });
    });
  };

  // An open that failed may be a file that went: read the link again, and it greys if so.
  const failed = () => {
    forgetLink(projectId, stamp, href);
    setAgain((n) => n + 1);
  };

  const openFile = (found: LinkFile) => {
    api.linkOpen(found.path).then((opened) => {
      if (opened.how === "app" && opened.app) setApp({ path: found.path, app: { app: opened.app, opens: true } });
    }, failed);
  };

  async function onClick(event: ReactMouseEvent<HTMLAnchorElement>) {
    event.preventDefault();
    const keys = { metaKey: event.metaKey, ctrlKey: event.ctrlKey };
    const found = file === undefined ? await linkFile(projectId, stamp, href) : file;
    if (!found) {
      // The backend cannot say (an app not restarted since this was added): as links did before.
      if (viewable) media?.open(viewable);
      else openLink(href, keys);
      return;
    }
    if (found.kind === "gone") return;
    if (page(found)) showPage({ kind: "file", path: found.path });
    else openFile(found);
  }

  function onContextMenu(event: ReactMouseEvent<HTMLAnchorElement>) {
    if (!file) return;
    event.preventDefault();
    askApp();
    // From the keyboard (the menu key, ⇧F10, VoiceOver) there is no pointer: the menu goes under
    // the link, its first item focused. Chrome says so with an empty pointerType, WebKit with no place.
    const native = event.nativeEvent as MouseEvent & { pointerType?: string };
    const fromKeys = native.pointerType === "" || (event.clientX === 0 && event.clientY === 0);
    const box = event.currentTarget.getBoundingClientRect();
    // Where it does not fit below, it opens upward from the pointer (from the link's top), as macOS's
    // own menus do, rather than sliding down over the box.
    setMenu(
      fromKeys
        ? { x: box.left, y: box.bottom + 4, flip: box.top - 4, keyboard: true }
        : { x: event.clientX, y: event.clientY, flip: event.clientY, keyboard: false },
    );
  }

  function onPick(action: LinkAction) {
    setMenu(null);
    if (!file) return;
    if (action === "open") openFile(file);
    else if (action === "page") showPage({ kind: "file", path: file.path });
    else if (action === "view" && viewable) media?.open(viewable);
    else if (action === "finder") api.linkReveal(file.path).catch(failed);
    else if (action === "copy") void copy(file.path);
  }

  if (look && (!file || gone)) return <>{plain ?? children}</>;

  return (
    <>
      <a
        ref={link}
        href={href}
        className={gone ? "file-link gone" : look === "code" ? "file-link code-path" : file ? "file-link" : undefined}
        title={file ? linkTitle(file, known, page(file)) : undefined}
        aria-disabled={gone || undefined}
        onClick={(event) => void onClick(event)}
        onMouseEnter={() => askApp()}
        onFocus={() => askApp()}
        onContextMenu={onContextMenu}
      >
        {children}
      </a>
      {menu && file && (
        <RowMenu<LinkAction>
          lines={menuLines(file, known, page(file), viewable)}
          label={file.shown}
          at={menu}
          flip={menu.flip}
          keyboard={menu.keyboard}
          onPick={onPick}
          onClose={(refocus) => {
            setMenu(null);
            if (refocus) link.current?.focus();
          }}
        />
      )}
    </>
  );
}
