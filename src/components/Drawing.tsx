/** Line drawings on a 24 by 24 grid, shared by the Team panel and Settings › Who does what. */

/** A folder: one project. A grid of four: every project. */
export const FOLDER = "M3.5 6.5h6l2 2h9v10h-17z";
export const EVERY = "M4 5h7v6H4zM13 5h7v6h-7zM4 13h7v6H4zM13 13h7v6h-7z";
/** The mark of a kind of work you wrote. */
export const YOURS = "M7 4h10v16l-5-4-5 4z";
/** A kind's ⋯, and what its actions are drawn with. */
export const MORE = "M6 12h.01M12 12h.01M18 12h.01";
export const RENAME = "M4 20l4-1 11-11-3-3L5 16z";
export const COPY = "M8 8h11v11H8zM5 16V5h11";
export const BIN = "M5 7h14M10 7V5h4v2M7 7l1 13h8l1-13";
export const UNDO = "M9 14 4 9l5-5M4 9h11a5 5 0 0 1 0 10h-3";

export function Drawing({ d, size, className }: { d: string; size: number; className?: string }) {
  return (
    <svg className={className ?? "tp-mark"} viewBox="0 0 24 24" width={size} height={size} aria-hidden="true">
      <path d={d} />
    </svg>
  );
}
