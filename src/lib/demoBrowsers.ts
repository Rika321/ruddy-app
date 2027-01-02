// Sample hidden browsers for the preview, which behave as the app's do: one that is not used
// closes by itself, and one in the middle of a step closes after it (src-tauri/src/browser/open.rs).
// `?browsers=edge` has the addresses that are not plain ones, `?browsers=many` twelve browsers,
// `?browsers=fail` a page that does not open and a browser that does not close, `?browsers=one` one.

import type { Api } from "./api";
import type { OpenBrowser, OpenBrowsers, PageOpened } from "./types";

const now = Date.now();
/** As the app shows an address (`shown` in open.rs). */
const bare = (url: string) => url.replace(/^https?:\/\//, "").replace(/^[^/?#]*@/, "").replace(/\/$/, "");
const cut = (words: string) => (words.length > 200 ? `${words.slice(0, 200)}…` : words);
const opens = (url: string) => /^(https?|file):/.test(url);
const one = (id: string, name: string, agent: string, url: string | null, mb: number | null, idle: number, doing: OpenBrowser["doing"], more: Partial<OpenBrowser> = {}): OpenBrowser => ({
  id,
  threadId: id,
  name,
  agent,
  address: url && cut(bare(url)),
  url: url && opens(url) ? url : null,
  tabs: [],
  mb,
  doing,
  closing: false,
  used: now - idle * 1000,
  held: null,
  ...more,
});
const tabs = (...urls: string[]) => ({ tabs: urls.map((url) => ({ url, address: cut(bare(url)) })) });

const SAMPLES: Record<string, () => OpenBrowser[]> = {
  usual: () => [
    one("t-away-frame/1", "frame", "codex", "http://localhost:5173/", 351, 228, "unused"),
    one("t-notes/2", "Tidy the changelog", "codex", "http://localhost:4321/changelog", 178, 74, "unused"),
    one("t-resume/3", "Per-project resume window", "claude", "http://localhost:1420/settings", 236, 400, "waiting"),
    one("t-away-scores/4", "scores", "claude", "http://localhost:5173/scores", 214, 0, "step", tabs("http://localhost:5173/scores?sort=top", "https://vite.dev/config/server-options")),
  ],
  one: () => [one("t-away-scores/4", "scores", "claude", "http://localhost:5173/scores", 214, 0, "step")],
  edge: () => [
    one("e-long/1", "Rename the export dialog and check every menu that opens it in both themes", "claude", "http://localhost:3000/workspaces/acme/projects/7f3c2a91/reports/revenue?range=last-30-days&group=region&compare=previous&columns=name,owner,total,change&sort=-total&page=1&token=8b1f0c5e7d2a4960b3c8e1f7a5d9024c6b8e0f13", 402, 0, "used"),
    one("e-frame/2", "frame", "codex", "http://localhost:5173/", 351, 0, "used"),
    one("e-colours/3", "Header colours", "pi", "http://LOCALHOST:5173", 198, 540, "unused"),
    one("e-report/4", "Weekly report", "agy", "file:///Users/you/Desktop/weekly%20report/index.html", 166, 1260, "unused"),
    one("e-empty/5", "Try the empty state", "claude", "about:blank", 92, 0, "step"),
    one("e-new/6", "New run", "dsh", null, null, 0, "used"),
    one("e-chart/7", "Chart sketch", "codex", "data:text/html;base64,PGgxPkNoYXJ0PC9oMT4=", 120, 240, "unused"),
    one("e-down/8", "Sign-up form", "claude", "chrome-error://chromewebdata/", 244, 2280, "unused"),
    one("e-files/9", "Fetch the fixtures", "codex", "https://files.acme.dev/fixtures", 301, 720, "unused", { held: "download" }),
    one("e-staging/10", "Checkout on staging", "claude", "https://ada:secret@staging.acme.dev/checkout?step=payment", null, 180, "waiting", tabs("https://ada:secret@staging.acme.dev/cart")),
    one("e-gone/11", "A thread that is gone", "", "http://127.0.0.1:8973/index.html?light&v=3", 205, 5700, "unused"),
  ],
  many: () =>
    ["Header", "Sidebar", "Composer", "Settings", "Usage", "Review", "Picker", "Gallery", "Storage", "Voice", "Phone", "Updates"].map((name, at) =>
      one(`m-${name}/${at}`, `${name} worker`, ["claude", "codex", "agy", "grok", "dsh", "pi"][at % 6], `http://localhost:${5173 + at}/${name.toLowerCase()}`, 180 + ((at * 47) % 190), at < 7 ? 0 : at * 180, at < 3 ? "step" : at < 7 ? "used" : "unused"),
    ),
  fail: () => [
    one("t-away-scores/4", "scores", "claude", "http://localhost:5173/scores", 214, 0, "step"),
    one("f-old/2", "Old preview", "codex", "file:///Users/you/Desktop/old/preview.html", 187, 0, "used"),
    one("f-stuck/3", "Tidy the changelog", "codex", "http://localhost:4321/changelog", 178, 120, "unused"),
    one("t-away-frame/1", "frame", "codex", "http://localhost:5173/", 351, 360, "unused"),
  ],
};
const at = typeof location === "undefined" ? null : new URLSearchParams(location.search).get("browsers");

let closeAfter = 14_400;
let browsers = (SAMPLES[at ?? "usual"] ?? SAMPLES.usual)();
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

/** Opens one in another tab, as far as the browser lets a page open several. */
function openPage(url: string): PageOpened {
  if (url.endsWith("/old/preview.html")) return { url, how: null, error: "preview.html is no longer there." };
  if (/^https?:/.test(url)) window.open(url, "_blank", "noopener,noreferrer");
  return { url, how: url.startsWith("file:") ? "app" : "browser", error: null };
}

export const demoBrowsersApi: Pick<Api, "openBrowsers" | "closeBrowser" | "closeBrowsersAfter" | "openPages" | "onBrowsers"> = {
  openBrowsers: async () => list(),
  async closeBrowser(id) {
    if (id.startsWith("f-stuck")) throw "Could not close the browser: its server does not answer.";
    const browser = browsers.find((browser) => browser.id === id);
    if (browser && !browser.closing) close(browser);
  },
  async closeBrowsersAfter(seconds) {
    closeAfter = seconds;
    tell();
    closeUnused();
  },
  openPages: async (urls) => urls.map(openPage),
  onBrowsers(handler) {
    handlers.add(handler);
    const timer = window.setInterval(closeUnused, 2000);
    return () => {
      handlers.delete(handler);
      window.clearInterval(timer);
    };
  },
};
