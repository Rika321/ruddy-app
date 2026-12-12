import { getCurrentWindow } from "@tauri-apps/api/window";
import { useEffect, useState } from "react";
import { Logo } from "./Logo";

/**
 * Windows: Ruddy's own title strip in place of the system's, as ChatGPT and Claude have
 * there. src-tauri/tauri.windows.conf.json turns the system's off (its window entry
 * replaces tauri.conf.json's whole, so a change to one belongs in both). The strip is
 * what you drag; a double-click on it maximizes, as on any Windows title bar. The
 * sidebar button stays App's own, at the strip's left end.
 */
export function TitleBar({ sideShown }: { sideShown: boolean }) {
  return (
    <div className="titlebar" data-tauri-drag-region="deep">
      {sideShown && (
        <span className="side-brand">
          <Logo />
          <span className="word">ruddy</span>
        </span>
      )}
      <WindowButtons />
    </div>
  );
}

/** Minimize, Maximize (Restore while maximized) and Close, drawn as Windows draws them. */
function WindowButtons() {
  const [maximized, setMaximized] = useState(false);

  useEffect(() => {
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

  const act = (what: "minimize" | "toggleMaximize" | "close") => {
    getCurrentWindow()[what]().catch(() => {});
  };

  return (
    <div className="winbtns">
      <button type="button" className="winbtn" aria-label="Minimize" title="Minimize" onClick={() => act("minimize")}>
        <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true" shapeRendering="crispEdges">
          <path d="M0 5.5h10" stroke="currentColor" />
        </svg>
      </button>
      <button
        type="button"
        className="winbtn"
        aria-label={maximized ? "Restore" : "Maximize"}
        title={maximized ? "Restore" : "Maximize"}
        onClick={() => act("toggleMaximize")}
      >
        {maximized ? (
          <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true" shapeRendering="crispEdges">
            <path d="M2.5 2.5V0.5h7v7h-2" fill="none" stroke="currentColor" />
            <rect x="0.5" y="2.5" width="7" height="7" fill="none" stroke="currentColor" />
          </svg>
        ) : (
          <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true" shapeRendering="crispEdges">
            <rect x="0.5" y="0.5" width="9" height="9" fill="none" stroke="currentColor" />
          </svg>
        )}
      </button>
      <button type="button" className="winbtn close" aria-label="Close" title="Close" onClick={() => act("close")}>
        <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true">
          <path d="M0.5 0.5l9 9M9.5 0.5l-9 9" stroke="currentColor" />
        </svg>
      </button>
    </div>
  );
}
