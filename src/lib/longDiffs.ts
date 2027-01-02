/**
 * Keeps a drag of a panel's edge as light beside a long diff as beside a short one. Two things
 * made every move of it cost by the diff's length: lines out of sight wrapped again, and WebKit
 * restyles all that is inside a container (container-type) whose width changes. So while
 * :root.resizing is on, review.css skips the files out of sight, which keep the height they had,
 * and no box around the lines is a container. The two below make up for what that leaves.
 */

/** The diff's lists under `box` that are on screen. */
function lists(box: HTMLElement): HTMLElement[] {
  return [...box.querySelectorAll<HTMLElement>(".review .rv-scroll")].filter((list) => list.clientHeight > 0);
}

/**
 * For lines that do not wrap: the folds and comments beside them take their width from the file's
 * body, as a container. They keep the width they have now, so it need not be one (`data-pinned`,
 * review.css). Returns what lets them go.
 */
export function pinAcross(box: HTMLElement): () => void {
  const pinned = lists(box).filter((list) => !list.classList.contains("wrap"));
  const across = pinned.flatMap((list) => [...list.querySelectorAll<HTMLElement>(".rv-rows:not(.split) :is(.rv-fold, .rv-comment)")]);
  // All read before any is written, or each would lay the diff out again.
  const widths = across.map((el) => el.getBoundingClientRect().width);
  across.forEach((el, index) => (el.style.width = `${widths[index]}px`));
  for (const list of pinned) list.setAttribute("data-pinned", "");
  return () => {
    for (const el of across) el.style.removeProperty("width");
    for (const list of pinned) list.removeAttribute("data-pinned");
  };
}

/** The first of `items`, in page order, that ends below `y`. */
function firstBelow(items: ArrayLike<Element>, y: number): Element | null {
  let low = 0;
  let high = items.length;
  while (low < high) {
    const mid = (low + high) >> 1;
    if (items[mid].getBoundingClientRect().bottom > y) high = mid;
    else low = mid + 1;
  }
  return items[low] ?? null;
}

/**
 * The files out of sight take their new heights when the drag ends, those above the view too.
 * Call this before that and what it returns after: the line at the top of the view stays there.
 */
export function holdPlace(box: HTMLElement): () => void {
  const held = lists(box).flatMap((list) => {
    if (list.scrollTop <= 0) return [];
    const top = list.getBoundingClientRect().top;
    const file = firstBelow(list.querySelectorAll(":scope > .rv-file"), top);
    // Under the file's own head, which stays at the top of the list.
    const head = file?.querySelector(":scope > .rv-fhead")?.getBoundingClientRect().height ?? 0;
    const rows = file?.querySelector(":scope > .rv-fbody > .rv-rows");
    const line = (rows && firstBelow(rows.children, top + head)) ?? file;
    return line ? [{ list, line, at: line.getBoundingClientRect().top - top }] : [];
  });
  return () => {
    for (const { list, line, at } of held) {
      if (!line.isConnected || list.clientHeight === 0) continue;
      const moved = line.getBoundingClientRect().top - list.getBoundingClientRect().top - at;
      if (Math.abs(moved) >= 1) list.scrollTop += moved;
    }
  };
}
