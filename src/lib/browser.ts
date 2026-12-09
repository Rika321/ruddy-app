// The browser each run is given (src-tauri/src/browser.rs): its state, for the line under the agents.

import { useEffect, useState } from "react";
import { api } from "./api";
import type { BrowserStatus } from "./types";

/** The browser's state, kept current. Null until the app has said, and if it cannot say. */
export function useBrowserStatus(): BrowserStatus | null {
  const [status, setStatus] = useState<BrowserStatus | null>(null);

  useEffect(() => {
    let live = true;
    // The app reports each change. Once it has, the first answer is the older news.
    let heard = false;
    const stop = api.onBrowser((next) => {
      heard = true;
      setStatus(next);
    });
    api.browserStatus().then((now) => {
      if (live && !heard) setStatus(now);
    });
    return () => {
      live = false;
      stop();
    };
  }, []);

  return status;
}

/** "Browser" when agents have it, or what stands in the way: "Browser · needs Node.js". */
export function browserLine(status: BrowserStatus): string {
  return status.hint ? `Browser · ${status.hint}` : "Browser";
}
