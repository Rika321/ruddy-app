import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { KeyboardEvent, ReactNode } from "react";
import { createPortal } from "react-dom";
import type { Editor } from "../lib/textFiles";
import "../teamtexts.css";

/** One of the team's texts, as the large editor lists it. */
export interface SheetText {
  key: string;
  /** Whose text: "Ruddy", "Claude Code". */
  group: string;
  icon: ReactNode;
  label: string;
  text: string;
  /** Changed from Ruddy's own words: Reset is offered. */
  own: boolean;
  set(value: string | null): void;
}

interface Props {
  texts: SheetText[];
  at: string;
  onPick(key: string): void;
  onClose(): void;
  editor: Editor | null;
  linked(key: string): boolean;
  onOpenFile(key: string): void;
}

const OUT = "M14 4h6v6M20 4l-9 9M18 14v4a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h4";

/**
 * The team's texts made large, over the window (candidate C of the editor mocks): every text in a
 * rail, the one picked with its lines numbered, and Open in the code editor in the head.
 */
export function TeamTexts({ texts, at, onPick, onClose, editor, linked, onOpenFile }: Props) {
  const text = texts.find((t) => t.key === at) ?? texts[0];
  const box = useRef<HTMLTextAreaElement>(null);
  const mirror = useRef<HTMLDivElement>(null);
  const gutter = useRef<HTMLDivElement>(null);
  const [heights, setHeights] = useState<number[]>([]);
  const [width, setWidth] = useState(0);
  const lines = text ? text.text.split("\n") : [];

  // The keyboard goes to the text; it comes back to where it was when the sheet closes.
  useEffect(() => {
    const from = document.activeElement as HTMLElement | null;
    return () => from?.focus?.();
  }, []);
  useEffect(() => {
    const area = box.current;
    if (!area) return;
    area.focus();
    area.setSelectionRange(area.value.length, area.value.length);
    area.scrollTop = 0;
  }, [at]);

  // A long line wraps: its number stands as tall as it does, measured on a copy of the text.
  useEffect(() => {
    const area = box.current;
    if (!area) return;
    const observer = new ResizeObserver(() => setWidth(area.clientWidth));
    observer.observe(area);
    return () => observer.disconnect();
  }, []);
  useLayoutEffect(() => {
    const rows = mirror.current?.children;
    if (!rows) return;
    setHeights([...rows].map((row) => (row as HTMLElement).offsetHeight));
  }, [text?.text, width]);

  if (!text) return null;
  const chars = text.text.length;
  const groups = [...new Set(texts.map((t) => t.group))];

  function onKeyDown(event: KeyboardEvent<HTMLDivElement>) {
    // Nothing typed here is the composer's or the picker's.
    event.stopPropagation();
    if (event.key === "Escape" && !event.nativeEvent.isComposing) {
      event.preventDefault();
      onClose();
    }
  }

  const fileWords = editor ? `Open in ${editor.short}` : "Open in editor";
  return createPortal(
    <div
      className="ts-scrim"
      data-picker=""
      onMouseDown={(event) => {
        if (event.target === event.currentTarget) onClose();
      }}
    >
      <div className="ts" role="dialog" aria-modal="true" aria-label={`${text.group}: ${text.label}`} onKeyDown={onKeyDown}>
        <div className="ts-head">
          {text.icon}
          <span className="ts-crumb">{text.group}</span>
          <span className="ts-sep" aria-hidden="true">
            /
          </span>
          <strong className="ts-crumb">{text.label}</strong>
          <span className="ts-fill" />
          <button
            type="button"
            className="ts-btn"
            title={editor ? `Open in ${editor.name}. Saving there changes it here.` : "Open in your editor. Saving there changes it here."}
            onClick={() => onOpenFile(text.key)}
          >
            {linked(text.key) ? (
              <span className="ts-live" aria-hidden="true" />
            ) : (
              <svg className="ts-icon" viewBox="0 0 24 24" aria-hidden="true">
                <path d={OUT} />
              </svg>
            )}
            {fileWords}
          </button>
          {text.own && (
            <button type="button" className="ts-btn" title="Back to Ruddy’s own words" onClick={() => text.set(null)}>
              Reset
            </button>
          )}
          <button type="button" className="ts-btn ts-done" onClick={onClose}>
            Done
            <kbd className="ts-key">Esc</kbd>
          </button>
        </div>
        <div className="ts-body">
          <nav className="ts-rail" aria-label="Texts">
            {groups.map((group) => {
              const mine = texts.filter((t) => t.group === group);
              return (
                <div className="ts-group" key={group}>
                  <div className="ts-group-head">
                    {mine[0].icon}
                    <span>{group}</span>
                  </div>
                  {mine.map((t) => (
                    <button
                      type="button"
                      key={t.key}
                      className="ts-item"
                      aria-current={t.key === text.key ? "true" : undefined}
                      onClick={() => onPick(t.key)}
                    >
                      <span className="ts-item-name">{t.label}</span>
                      {t.own && <span className="team-dot" title="Changed" />}
                    </button>
                  ))}
                </div>
              );
            })}
          </nav>
          <div className="ts-editor">
            <div className="ts-gutter" ref={gutter} aria-hidden="true">
              <div className="ts-numbers">
                {lines.map((_, i) => (
                  <span key={i} style={heights[i] ? { height: heights[i] } : undefined}>
                    {i + 1}
                  </span>
                ))}
              </div>
            </div>
            <textarea
              ref={box}
              className="ts-area"
              value={text.text}
              spellCheck={false}
              aria-label={`${text.group}: ${text.label}`}
              onChange={(event) => text.set(event.target.value)}
              onScroll={(event) => {
                const numbers = gutter.current?.firstElementChild as HTMLElement | null;
                if (numbers) numbers.style.transform = `translateY(${-event.currentTarget.scrollTop}px)`;
              }}
            />
            <div className="ts-mirror" ref={mirror} aria-hidden="true" style={width ? { width } : undefined}>
              {lines.map((line, i) => (
                <div key={i}>{line || "​"}</div>
              ))}
            </div>
          </div>
        </div>
        <div className="ts-foot">
          <span className="ts-fill" />
          <span>
            {lines.length} {lines.length === 1 ? "line" : "lines"} · {chars} {chars === 1 ? "character" : "characters"}
          </span>
        </div>
      </div>
    </div>,
    document.body,
  );
}
