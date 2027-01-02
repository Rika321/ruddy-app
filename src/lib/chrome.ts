import { invoke, isTauri } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";

/**
 * On macOS the window has no title bar of its own: its close, minimise and
 * zoom buttons sit over the page's top-left corner (`titleBarStyle: Overlay`
 * in tauri.conf.json) and the top bar is what you drag. This marks the root
 * while those buttons are showing, so the top bar keeps room for them. They
 * go away in full screen. Other platforms keep a native title bar.
 *
 * It also marks the root while the window is in the background
 * (`data-focus="off"`): macOS greys the window buttons then, and the sidebar
 * button and the duck fade with them. That follows the window, not the page,
 * since a click into the Page tab moves the focus to another webview of the
 * same window while the window stays in front. The browser preview leaves it
 * unmarked.
 */
export function setUpWindowChrome() {
  if (!isTauri()) return;
  const root = document.documentElement;
  const win = getCurrentWindow();
  const focus = (focused: boolean) => {
    root.dataset.focus = focused ? "on" : "off";
  };
  const check = () => {
    win.isFocused().then(focus).catch(() => {});
  };
  // Ask only once the listener is in place: at launch the window can become key and
  // lose it again before then, and the answer would be stale. The page's own focus
  // and blur ask the window again too, in case an event is missed.
  win
    .onFocusChanged(({ payload }) => focus(payload))
    .catch(() => {})
    .finally(check);
  window.addEventListener("focus", check);
  window.addEventListener("blur", check);

  // Windows: the system's title bar is off (tauri.windows.conf.json) and TitleBar.tsx draws
  // the window's buttons over the top right corner, which the heads make room for.
  if (/^Win/.test(navigator.platform)) root.dataset.titlebar = "own";
  if (!/^Mac/.test(navigator.platform)) return;
  const update = () =>
    win
      .isFullscreen()
      .then((full) => {
        root.dataset.lights = full ? "off" : "on";
      })
      .catch(() => {});
  root.dataset.lights = "on";
  void update();
  void win.onResized(update);
  followTitleBarDoubleClick();
}

/** Names the sidebar's item in the View menu after what it does now: Hide Sidebar or Show Sidebar. */
export function showSidebarInMenu(shown: boolean) {
  if (isTauri()) invoke("sidebar_shown", { shown }).catch(() => {});
}

// What counts as a click on a drag region: the rules of Tauri's own drag script
// (drag.js in the tauri crate), so this takes exactly the double-clicks it would.
const CLICKABLE_TAGS = new Set(["A", "BUTTON", "INPUT", "SELECT", "TEXTAREA", "LABEL", "SUMMARY"]);
const INTERACTIVE_ROLES = new Set(["button", "link", "menuitem", "tab", "checkbox", "radio", "switch", "option"]);

function clickable(el: HTMLElement): boolean {
  return (
    CLICKABLE_TAGS.has(el.tagName) ||
    (el.hasAttribute("contenteditable") && el.getAttribute("contenteditable") !== "false") ||
    (el.hasAttribute("tabindex") && el.getAttribute("tabindex") !== "-1") ||
    INTERACTIVE_ROLES.has(el.getAttribute("role") ?? "")
  );
}

/** `data-tauri-drag-region` on its own covers the element itself, "deep" everything in it, "false" nothing. */
function onDragRegion(path: EventTarget[]): boolean {
  for (const el of path) {
    if (!(el instanceof HTMLElement)) continue;
    const attr = el.getAttribute("data-tauri-drag-region");
    if (clickable(el) && attr === null) return false;
    if (attr === null) continue;
    if (attr === "false") return false;
    if (attr === "deep") return true;
    if (attr === "" || attr === "true") return el === path[0];
  }
  return false;
}

/**
 * A double-click on a part of the window you drag it by does what System Settings ›
 * Desktop & Dock says a title bar does: zoom (or fill), minimise, or nothing. Tauri's
 * drag script always zooms, on the mouse-up of a second click that has not moved; this
 * takes that same mouse-up first and asks the backend, which reads the setting
 * (titlebar.rs). If the backend cannot answer, the window zooms as before.
 */
export function followTitleBarDoubleClick() {
  let x = 0;
  let y = 0;
  window.addEventListener(
    "mousedown",
    (event) => {
      if (event.button === 0 && event.detail === 2) {
        x = event.clientX;
        y = event.clientY;
      }
    },
    true,
  );
  window.addEventListener(
    "mouseup",
    (event) => {
      if (event.button !== 0 || event.detail !== 2 || event.clientX !== x || event.clientY !== y) return;
      if (!onDragRegion(event.composedPath())) return;
      event.stopImmediatePropagation();
      invoke("title_bar_double_click").catch(() => invoke("plugin:window|internal_toggle_maximize").catch(() => {}));
    },
    true,
  );
}
