import { isTauri } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { useEffect, useLayoutEffect, useState } from "react";
import type { ReactNode } from "react";

/**
 * Windows: the window's own buttons in place of the system's title bar, as ChatGPT and Claude
 * have there. src-tauri/tauri.windows.conf.json turns the system's off (its window entry
 * replaces tauri.conf.json's whole, so a change to one belongs in both). There is no strip for
 * them: they lie over the top right corner, level with the head under them, which keeps room for
 * them (styles.css, review.css). The heads and the projects' top row are what you drag, and a
 * double-click on one maximizes, as on any Windows title bar.
 *
 * It marks the root while the window is maximized (`data-maximized="on"`): the card then goes to
 * the screen's edges, and the buttons into its corner.
 */
export function TitleBar({ divider }: { divider: boolean }) {
  const [maximized, setMaximized] = useState(false);

  useEffect(() => {
    if (!isTauri()) return;
    const win = getCurrentWindow();
    const check = () => {
      win.isMaximized().then(setMaximized).catch(() => {});
    };
    let stop: (() => void) | undefined;
    let gone = false;
    win
      .onResized(check)
      .then((unlisten) => {
        if (gone) unlisten();
        else stop = unlisten;
      })
      .catch(() => {});
    check();
    return () => {
      gone = true;
      stop?.();
    };
  }, []);

  // Before the paint, so the buttons and the card move together.
  useLayoutEffect(() => {
    const root = document.documentElement;
    if (maximized) root.dataset.maximized = "on";
    return () => {
      delete root.dataset.maximized;
    };
  }, [maximized]);

  const act = (what: "minimize" | "toggleMaximize" | "close") => {
    if (!isTauri()) return;
    getCurrentWindow()[what]().catch(() => {});
  };

  return (
    <div className="winbtns" role="group" aria-label="Window" data-tauri-drag-region="false">
      {/* Parts them from the head's own buttons, where it has some beside them. */}
      {divider && <span className="winbtns-sep" aria-hidden="true" />}
      <button type="button" className="winbtn" aria-label="Minimize" title="Minimize" onClick={() => act("minimize")}>
        <WindowIcon>
          <path d="M2 6h8" />
        </WindowIcon>
      </button>
      <button
        type="button"
        className="winbtn"
        aria-label={maximized ? "Restore" : "Maximize"}
        title={maximized ? "Restore" : "Maximize"}
        onClick={() => act("toggleMaximize")}
      >
        <WindowIcon>
          {maximized ? (
            <>
              <path d="M3.8 3.6V2.9a1.4 1.4 0 0 1 1.4-1.4h3.9a1.4 1.4 0 0 1 1.4 1.4v3.9a1.4 1.4 0 0 1-1.4 1.4h-.7" />
              <rect x="1.5" y="3.8" width="6.7" height="6.7" rx="1.5" />
            </>
          ) : (
            <rect x="1.8" y="1.8" width="8.4" height="8.4" rx="1.8" />
          )}
        </WindowIcon>
      </button>
      <button type="button" className="winbtn close" aria-label="Close" title="Close" onClick={() => act("close")}>
        <WindowIcon>
          <path d="M2.5 2.5l7 7M9.5 2.5l-7 7" />
        </WindowIcon>
      </button>
    </div>
  );
}

/** Round ends and corners, as Ruddy's other icons have. */
function WindowIcon({ children }: { children: ReactNode }) {
  return (
    <svg
      width="12"
      height="12"
      viewBox="0 0 12 12"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.65"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      {children}
    </svg>
  );
}
