import { useEffect, useRef, useState } from "react";
import { Icon } from "./Icon";
import type { IconName } from "./Icon";

export async function copy(text: string): Promise<boolean> {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    // Some web views refuse the clipboard API; the older command still works there.
    const back = document.activeElement;
    const box = document.createElement("textarea");
    box.value = text;
    box.setAttribute("readonly", "");
    box.style.position = "fixed";
    box.style.opacity = "0";
    document.body.appendChild(box);
    box.select();
    const done = document.execCommand("copy");
    box.remove();
    // The keyboard goes back to the button that was pressed.
    if (back instanceof HTMLElement) back.focus({ preventScroll: true });
    return done;
  }
}

/**
 * Copies text that has to be read first. The clipboard is asked straight away, with the
 * text to follow: WebKit lets a click write to it only while the click is fresh.
 */
async function copyLater(get: () => Promise<string>): Promise<boolean> {
  if (typeof ClipboardItem !== "undefined" && navigator.clipboard?.write) {
    try {
      const blob = get().then((text) => new Blob([text], { type: "text/plain" }));
      await navigator.clipboard.write([new ClipboardItem({ "text/plain": blob })]);
      return true;
    } catch {
      // Tried the plain way below.
    }
  }
  return copy(await get());
}

/** A small icon button that copies `text`, or what `text` reads, and shows a check for a moment. */
export function CopyButton({ text, label, icon = "copy" }: { text: string | (() => Promise<string>); label: string; icon?: IconName }) {
  const [copied, setCopied] = useState(false);
  const timer = useRef<number | undefined>(undefined);

  useEffect(() => () => window.clearTimeout(timer.current), []);

  async function onClick() {
    const done = typeof text === "string" ? await copy(text) : await copyLater(text);
    if (!done) return;
    setCopied(true);
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => setCopied(false), 1200);
  }

  return (
    <button type="button" className="mini" aria-label={label} title={copied ? "Copied" : label} onClick={() => void onClick()}>
      <Icon name={copied ? "check" : icon} small />
      <span className="sr-only" role="status">
        {copied ? "Copied" : ""}
      </span>
    </button>
  );
}
