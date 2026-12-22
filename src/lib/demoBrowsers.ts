// Sample hidden browsers for the preview, which behave as the app's do: one that is not used
// closes by itself, and one in the middle of a step closes after it (src-tauri/src/browser/open.rs).

import type { Api } from "./api";
import type { OpenBrowser, OpenBrowsers } from "./types";

const now = Date.now();
const one = (id: string, name: string, agent: string, address: string, mb: number, idle: number, doing: OpenBrowser["doing"]): OpenBrowser => ({
  id,
  threadId: id,
  name,
  agent,
  address,
  mb,
  doing,
  closing: false,
  used: now - idle * 1000,
  held: null,
});

let closeAfter = 14_400;
let browsers = [
  one("t-away-frame/1", "frame", "codex", "localhost:5173", 351, 228, "unused"),
  one("t-notes/2", "Tidy the changelog", "codex", "localhost:4321/changelog", 178, 74, "unused"),
  one("t-resume/3", "Per-project resume window", "claude", "localhost:1420/settings", 236, 400, "waiting"),
  one("t-away-scores/4", "scores", "claude", "localhost:5173/scores", 214, 0, "step"),
];
const handlers = new Set<(next: OpenBrowsers) => void>();
const list = (): OpenBrowsers => ({ browsers: structuredClone(browsers), closeAfter });
const tell = () => handlers.forEach((handler) => handler(list()));

function gone(id: string) {
  browsers = browsers.filter((browser) => browser.id !== id);
  tell();
}

function close(browser: OpenBrowser) {
  browser.closing = true;
  tell();
  window.setTimeout(() => gone(browser.id), browser.doing === "step" ? 1800 : 350);
}

function closeUnused() {
  // Never: they stay until the user closes them.
  if (closeAfter === 0) return;
  for (const browser of browsers)
    if (browser.doing === "unused" && !browser.closing && Date.now() - browser.used >= closeAfter * 1000) close(browser);
}

export const demoBrowsersApi: Pick<Api, "openBrowsers" | "closeBrowser" | "closeBrowsersAfter" | "onBrowsers"> = {
  openBrowsers: async () => list(),
  async closeBrowser(id) {
    const browser = browsers.find((browser) => browser.id === id);
    if (browser && !browser.closing) close(browser);
  },
  async closeBrowsersAfter(seconds) {
    closeAfter = seconds;
    tell();
    closeUnused();
  },
  onBrowsers(handler) {
    handlers.add(handler);
    const timer = window.setInterval(closeUnused, 2000);
    return () => {
      handlers.delete(handler);
      window.clearInterval(timer);
    };
  },
};
