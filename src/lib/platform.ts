/** What differs in the window between macOS and Windows: key names and what things are called. */

const said = typeof navigator === "undefined" ? "" : `${navigator.platform} ${navigator.userAgent}`;

/** The window runs on a Mac (or, in the preview, a browser on one). */
export const isMac = /Mac|iPhone|iPad|darwin/.test(said) || said.trim() === "";

/** What shows files in their folders. */
export const FILES = isMac ? "Finder" : "File Explorer";

/** Where the system's privacy settings are. */
export const SYSTEM_SETTINGS = isMac ? "System Settings" : "Settings";

/** This computer, as its owner calls it. */
export const THIS_COMPUTER = isMac ? "this Mac" : "this PC";

const NAMES: Record<string, string> = { "⌃": "Ctrl", "⌥": "Alt", "⇧": "Shift", "⌘": "Ctrl" };
const ORDER = ["Ctrl", "Alt", "Shift"];

/**
 * Keys as a Mac writes them ("⌘⇧V"), as this computer does: the same on a Mac, "Ctrl+Shift+V" on
 * Windows. ⌃⌘ together, which Windows has no keys for, become Ctrl+Alt.
 */
export function keys(mac: string): string {
  if (isMac) return mac;
  const held = new Set<string>();
  let key = "";
  for (const ch of mac) {
    if (ch in NAMES) {
      if (ch === "⌘" && held.has("Ctrl")) held.add("Alt");
      else if (ch === "⌃" && held.has("Ctrl")) held.add("Alt");
      else held.add(NAMES[ch]);
    } else key += ch;
  }
  key = key.trim() === "↩" ? "Enter" : key.trim().replace("↩", "Enter");
  return [...ORDER.filter((name) => held.has(name)), key.length === 1 ? key.toUpperCase() : key].join("+");
}

/** The key that, held while clicking a row, adds it to what is picked: ⌘ on a Mac, Ctrl on Windows. */
export function addsToPick(event: { metaKey: boolean; ctrlKey: boolean }): boolean {
  return isMac ? event.metaKey : event.ctrlKey;
}

/**
 * The menu item a key press stands for, as the menu's keys are on Windows (the window reads them
 * there): Ctrl+N, Ctrl+B, Ctrl+;, Ctrl+L, Ctrl+, and Ctrl+. ; Ctrl+Shift+U; Ctrl+Alt+A. Null for any other.
 */
export function menuKeyOf(event: { key: string; ctrlKey: boolean; altKey: boolean; shiftKey: boolean; metaKey: boolean }): string | null {
  if (!event.ctrlKey || event.metaKey) return null;
  const key = event.key.toLowerCase();
  if (!event.altKey && !event.shiftKey) {
    const plain: Record<string, string> = { n: "new-thread", b: "sidebar", ";": "side-chat", l: "usage", ",": "settings", ".": "stop" };
    return plain[key] ?? null;
  }
  if (event.shiftKey && !event.altKey && key === "u") return "unread-thread";
  if (event.altKey && !event.shiftKey && key === "a") return "archive-thread";
  return null;
}
