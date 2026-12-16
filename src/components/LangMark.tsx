import { useCallback, useEffect, useRef, useState } from "react";
import type { KeyboardEvent, ReactNode } from "react";
import { useDismiss } from "../lib/dismiss";
import { DICTATION_LANGUAGES } from "../lib/dictation";
import type { DictationLocale } from "../lib/types";
import { Icon } from "./Icon";
import "../langmark.css";

function Mochi({ kind, children }: { kind: "zh" | "en" | "system"; children: ReactNode }) {
  return (
    <span className={`mochi ${kind}`}>
      <b>{children}</b>
    </span>
  );
}

/** A dictation language's mark: soft mochi with blush cheeks (D of the language-mark mocks). */
export function LangMark({ locale }: { locale: DictationLocale }) {
  return (
    <span className={locale === "zh-CN+en-US" ? "lmark both" : "lmark"} aria-hidden="true">
      {locale === null ? (
        <Mochi kind="system">
          <Icon name="globe" small />
        </Mochi>
      ) : locale === "en-US" ? (
        <Mochi kind="en">A</Mochi>
      ) : (
        <Mochi kind="zh">中</Mochi>
      )}
      {locale === "zh-CN+en-US" && <Mochi kind="en">A</Mochi>}
    </span>
  );
}

interface Props {
  locale: DictationLocale;
  label: string;
  disabled?: boolean;
  onPick(locale: DictationLocale): void;
}

/**
 * The language dictation listens for, in the recorder while it listens (C of the box-row mocks):
 * the row keeps only the mic, and the language shows when it matters.
 */
export function LanguageButton({ locale, label, disabled, onPick }: Props) {
  const [open, setOpen] = useState(false);
  const wrap = useRef<HTMLSpanElement>(null);
  const button = useRef<HTMLButtonElement>(null);
  const close = useCallback(() => setOpen(false), []);
  useDismiss(wrap, open, close);

  // The menu opens on what is picked, so the arrow keys go on from there.
  useEffect(() => {
    if (open) wrap.current?.querySelector<HTMLElement>('[role="menu"] [aria-checked="true"]')?.focus();
  }, [open]);

  function onKeyDown(event: KeyboardEvent<HTMLElement>) {
    // Enter here picks or opens, and must not reach the box, where it stops and sends. Esc with
    // the menu shut is the box's: it drops what was heard.
    if (event.key === "Enter" || event.key === " " || (event.key === "Escape" && open)) event.stopPropagation();
    if (!open) return;
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      setOpen(false);
      button.current?.focus();
      return;
    }
    if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
    event.preventDefault();
    const items = [...(wrap.current?.querySelectorAll<HTMLElement>('[role="menuitemradio"]') ?? [])];
    const at = items.indexOf(event.target as HTMLElement);
    const step = event.key === "ArrowDown" ? 1 : -1;
    items[(at + step + items.length) % items.length]?.focus();
  }

  return (
    <span className="rec-lang-wrap" ref={wrap} onKeyDown={onKeyDown}>
      <button
        ref={button}
        type="button"
        className="rec-lang"
        aria-haspopup="menu"
        aria-expanded={open}
        aria-label={`Dictation language: ${label}`}
        title={label}
        disabled={disabled}
        onClick={() => setOpen(!open)}
      >
        <LangMark locale={locale} />
        <Icon name={open ? "down" : "up"} small />
      </button>
      {open && (
        <div className="mode-menu lang-menu" role="menu" aria-label="Dictation language">
          {DICTATION_LANGUAGES.map((language) => (
            <button
              key={language.locale ?? ""}
              type="button"
              role="menuitemradio"
              aria-checked={language.locale === locale}
              className="mp-mode"
              onClick={() => {
                setOpen(false);
                onPick(language.locale);
                button.current?.focus();
              }}
            >
              <span className="lang-slot">
                <LangMark locale={language.locale} />
              </span>
              <span className="name">{language.label}</span>
              {language.locale === locale && <Icon name="check" small />}
            </button>
          ))}
        </div>
      )}
    </span>
  );
}
