import { useEffect, useLayoutEffect, useRef } from "react";
import type { KeyboardEvent, ReactNode } from "react";
import { createPortal } from "react-dom";
import { floatStyle, useFloatPlace } from "../lib/floatMenu";

interface Props {
  /** Whose menu this is; a new id places it again. */
  id: string;
  /** The chip it hangs from. */
  anchor(): HTMLElement | null | undefined;
  /** The side it prefers: under the chip in the panel's body, over it in the panel's foot. */
  prefer?: "up" | "down";
  /** It lines up with the chip's left edge, or its right. */
  align?: "left" | "right";
  className: string;
  role?: "menu" | "dialog";
  label: string;
  onClose(refocus: boolean): void;
  children: ReactNode;
}

/** Whether the last thing the user did was a key, not the pointer: a pull-down opened by keys puts them on what is picked. */
let byKeys = false;
if (typeof document !== "undefined") {
  document.addEventListener("keydown", () => (byKeys = true), true);
  document.addEventListener("pointerdown", () => (byKeys = false), true);
}

/** What is picked in a pull-down, or else its first item. */
function pickedIn(el: HTMLElement): HTMLElement | null {
  return (
    el.querySelector<HTMLElement>('[aria-checked="true"]:not([role="switch"])') ??
    el.querySelector<HTMLElement>("[data-item]:not([disabled]), [role='radio'], button:not([disabled])")
  );
}

/**
 * A pull-down of the M2 picker (mockups/agent-config/menus.html): drawn over the page beside its
 * chip, so the fixed panel never grows or cuts it, under the chip where it fits and over it where it
 * does not. The picker counts a press in it as its own (data-picker). A press elsewhere, Esc, a new
 * window size, or the chip moving under it (its rows scrolled) closes it.
 */
export function PickerFloat({ id, anchor, prefer = "down", align = "left", className, role = "menu", label, onClose, children }: Props) {
  const box = useRef<HTMLDivElement>(null);
  const place = useFloatPlace(id, anchor, box, prefer, align);
  const closeRef = useRef(onClose);
  closeRef.current = onClose;

  // Once placed: a field takes the keys; else, opened by keys, they start on what is picked. Opened by
  // the pointer, the pull-down itself holds them, with no ring, until an arrow moves onto an item.
  useEffect(() => {
    const el = box.current;
    if (!place || !el || el.contains(document.activeElement)) return;
    const field = el.querySelector<HTMLElement>("[data-autofocus]");
    if (field) field.focus();
    else if (byKeys) pickedIn(el)?.focus();
    else el.focus({ preventScroll: true });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [place === null, id]);

  // Where the chip is, as the pull-down was last placed by it: a pick in it can move the chip, and it goes along.
  const chipAt = useRef<DOMRect | undefined>(undefined);
  useLayoutEffect(() => {
    chipAt.current = anchor()?.getBoundingClientRect();
  });

  useEffect(() => {
    const onDown = (event: MouseEvent) => {
      const target = event.target as Node | null;
      if (box.current?.contains(target) || anchor()?.contains(target)) return;
      // Another of the picker's own floats (a sheet over it) is not a press elsewhere.
      if (target instanceof Element && target.closest(".ts-scrim")) return;
      closeRef.current(false);
    };
    const onScroll = (event: Event) => {
      if (box.current?.contains(event.target as Node)) return;
      const at = chipAt.current;
      const now = anchor()?.getBoundingClientRect();
      if (!at || !now || Math.abs(now.top - at.top) > 1 || Math.abs(now.left - at.left) > 1) closeRef.current(false);
    };
    const onResize = () => closeRef.current(false);
    document.addEventListener("mousedown", onDown);
    document.addEventListener("scroll", onScroll, true);
    window.addEventListener("resize", onResize);
    return () => {
      document.removeEventListener("mousedown", onDown);
      document.removeEventListener("scroll", onScroll, true);
      window.removeEventListener("resize", onResize);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [id]);

  function onKeyDown(event: KeyboardEvent<HTMLDivElement>) {
    if (event.nativeEvent.isComposing) return;
    const target = event.target as HTMLElement;
    if (event.key === "Escape") {
      // A field being renamed in keeps its own Esc.
      if (event.defaultPrevented) return;
      event.preventDefault();
      event.stopPropagation();
      closeRef.current(true);
      return;
    }
    const arrow = ["ArrowDown", "ArrowRight", "ArrowUp", "ArrowLeft"].indexOf(event.key);
    if (arrow < 0 || target.matches("input, textarea")) return;
    // From the pull-down itself (opened by the pointer), the first arrow lands on what is picked.
    if (target === box.current) {
      event.preventDefault();
      event.stopPropagation();
      pickedIn(target)?.focus();
      return;
    }
    // In a group of radio buttons the arrows pick as they go; elsewhere up and down move through the items.
    const group = target.closest<HTMLElement>('[role="radiogroup"]');
    if (group && target.matches('[role="radio"]')) {
      event.preventDefault();
      event.stopPropagation();
      const items = [...group.querySelectorAll<HTMLElement>('[role="radio"]')];
      const next = items[(items.indexOf(target) + (arrow < 2 ? 1 : -1) + items.length) % items.length];
      next?.focus();
      next?.click();
      return;
    }
    if (arrow % 2 === 1) return;
    event.preventDefault();
    event.stopPropagation();
    const items = [...(box.current?.querySelectorAll<HTMLElement>("[data-item]:not([disabled])") ?? [])];
    if (!items.length) return;
    const at = items.indexOf(target);
    const step = arrow === 0 ? 1 : -1;
    items[at < 0 ? (step > 0 ? 0 : items.length - 1) : (at + step + items.length) % items.length]?.focus();
  }

  return createPortal(
    <div ref={box} className={`m2-float ${className}`} tabIndex={-1} role={role} aria-label={label} data-picker="" style={floatStyle(place)} onKeyDown={onKeyDown}>
      {children}
    </div>,
    document.body,
  );
}
