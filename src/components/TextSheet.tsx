import { useEffect, useMemo, useRef, useState } from "react";
import type { CSSProperties } from "react";
import { createPortal } from "react-dom";
import { lines, textSize } from "../lib/attachments";
import { copy } from "./CopyButton";
import { Icon } from "./Icon";
import "../paste.css";

interface Props {
  /** "Pasted text", or a text file's name. */
  title: string;
  /** The text, or null while it is read. */
  text: string | null;
  /** Why it cannot be shown, when it cannot. */
  error?: string | null;
  /** Where it stands: "sent with your message at 9:32 PM", "not sent yet". */
  note: string;
  /** Before sending: the text can still be changed, moved into the box as words, or removed. */
  editing?: {
    onChange(text: string): void;
    onMove(): void;
    onRemove(): void;
  };
  onClose(): void;
}

/** Lines drawn together; ones out of sight are laid out only when scrolled to. */
const CHUNK = 200;

/**
 * A paste or text file opened over the window: the whole of it, to read and copy, and
 * before it is sent, to change. Esc closes it; ⌘C with nothing selected copies all of it.
 */
export function TextSheet({ title, text, error, note, editing, onClose }: Props) {
  const card = useRef<HTMLDivElement>(null);
  const body = useRef<HTMLDivElement>(null);
  const area = useRef<HTMLTextAreaElement>(null);
  const gutter = useRef<HTMLPreElement>(null);
  const [copied, setCopied] = useState(false);
  const timer = useRef<number | undefined>(undefined);
  const latest = useRef({ text, onClose, copyAll });
  latest.current = { text, onClose, copyAll };

  const rows = useMemo(() => (text ?? "").replace(/\n$/, "").split("\n"), [text]);
  const chunks = useMemo(() => {
    const out: { from: number; lines: string[] }[] = [];
    for (let from = 0; from < rows.length; from += CHUNK) out.push({ from, lines: rows.slice(from, from + CHUNK) });
    return out;
  }, [rows]);
  const digits = { "--digits": String(rows.length).length } as CSSProperties;

  async function copyAll() {
    if (latest.current.text === null || !(await copy(latest.current.text))) return;
    setCopied(true);
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => setCopied(false), 1200);
  }

  useEffect(() => {
    const opener = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    // A selection left behind the sheet would be what ⌘C copies.
    window.getSelection()?.removeAllRanges();
    (area.current ?? card.current)?.focus();

    function nothingSelected(): boolean {
      const field = area.current;
      if (field && document.activeElement === field) return field.selectionStart === field.selectionEnd;
      return window.getSelection()?.isCollapsed ?? true;
    }

    function onKey(event: KeyboardEvent) {
      const mod = event.metaKey || event.ctrlKey;
      if (event.key === "Escape") {
        latest.current.onClose();
      } else if (mod && event.key.toLowerCase() === "c" && nothingSelected()) {
        void latest.current.copyAll();
      } else if (mod && event.key.toLowerCase() === "a" && !area.current && body.current) {
        // Select all takes the text, not the window behind it.
        const range = document.createRange();
        range.selectNodeContents(body.current);
        window.getSelection()?.removeAllRanges();
        window.getSelection()?.addRange(range);
      } else if (event.key === "Tab" && !mod) {
        // Tab stays inside the sheet while it is open.
        const stops = [...(card.current?.querySelectorAll<HTMLElement>("button:not(:disabled), textarea") ?? [])];
        if (stops.length === 0) return;
        const here = stops.indexOf(document.activeElement as HTMLElement);
        const next = event.shiftKey ? (here <= 0 ? stops.length - 1 : here - 1) : (here + 1) % stops.length;
        stops[next].focus();
      } else {
        return;
      }
      // Nothing behind the sheet acts on the same key.
      event.preventDefault();
      event.stopPropagation();
    }

    window.addEventListener("keydown", onKey, true);
    return () => {
      window.removeEventListener("keydown", onKey, true);
      window.clearTimeout(timer.current);
      if (opener?.isConnected) opener.focus();
    };
  }, []);

  const what = text === null ? (error ?? "Reading…") : null;
  return createPortal(
    <div className="sheet" role="dialog" aria-modal="true" aria-label={title}>
      <button type="button" className="sheet-scrim" aria-label={`Close ${title}`} tabIndex={-1} onClick={onClose} />
      <div className="sheet-card" ref={card} tabIndex={-1}>
        <div className="sheet-head">
          <Icon name="file" />
          <div className="sheet-title">
            <h2>{title}</h2>
            <span>{text === null ? note : `${lines(text)} · ${textSize(text)} · ${note}`}</span>
          </div>
          <button type="button" className="sheet-act" disabled={text === null} onClick={() => void copyAll()}>
            <Icon name={copied ? "check" : "copy"} small />
            {copied ? "Copied" : "Copy"}
            <span className="sr-only" role="status">
              {copied ? "Copied" : ""}
            </span>
          </button>
          <button type="button" className="mini" aria-label="Close" title="Close  Esc" onClick={onClose}>
            <Icon name="close" small />
          </button>
        </div>

        {what !== null ? (
          <p className="sheet-gone">{what}</p>
        ) : editing ? (
          <div className="sheet-edit" style={digits}>
            <pre className="sheet-gutter" ref={gutter} aria-hidden="true">
              {rows.map((_, index) => index + 1).join("\n")}
            </pre>
            <textarea
              ref={area}
              className="sheet-area"
              aria-label={`${title}, not sent yet`}
              wrap="off"
              spellCheck={false}
              value={text ?? ""}
              onChange={(event) => editing.onChange(event.target.value)}
              onScroll={(event) => {
                if (gutter.current) gutter.current.scrollTop = event.currentTarget.scrollTop;
              }}
            />
          </div>
        ) : (
          <div className="sheet-body" ref={body} style={digits}>
            {chunks.map((chunk) => (
              <div key={chunk.from} className="sheet-chunk">
                {chunk.lines.map((line, index) => (
                  <div key={index} className="sheet-line">
                    <span className="sheet-num">{chunk.from + index + 1}</span>
                    <span className="sheet-text">{line || " "}</span>
                  </div>
                ))}
              </div>
            ))}
          </div>
        )}

        {editing && (
          <div className="sheet-foot">
            <button type="button" className="sheet-act" onClick={editing.onMove}>
              <Icon name="list" small />
              Move into the box as text
            </button>
            <span className="sheet-foot-note">Changes are kept as you type.</span>
            <button type="button" className="sheet-act danger" onClick={editing.onRemove}>
              <Icon name="remove" small />
              Remove
            </button>
          </div>
        )}
      </div>
    </div>,
    document.body,
  );
}
