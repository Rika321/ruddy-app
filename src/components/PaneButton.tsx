import { Icon } from "./Icon";

interface Props {
  /** The right pane shows: the button puts it away. */
  open: boolean;
  /** Changed files in the project, shown on the button while the pane is closed. */
  changes: number;
  /** An answer in the side chat not seen yet. */
  fresh: boolean;
  onClick(): void;
}

/**
 * The right pane's one button: at the window's top right, as the sidebar's is at its
 * top left. With the pane closed it ends the card's head and carries the count of changed files;
 * with the pane open it ends the pane's head, after its tabs, and puts the pane away.
 */
export function PaneButton({ open, changes, fresh, onClick }: Props) {
  const count = open ? 0 : changes;
  const dot = !open && fresh;
  const label = open
    ? "Hide the right pane"
    : `Show the right pane${count ? `, ${count.toLocaleString()} changed ${count === 1 ? "file" : "files"}` : ""}${dot ? ", a new side answer" : ""}`;
  return (
    <button
      type="button"
      className="pane-btn"
      aria-pressed={open}
      aria-label={label}
      title={open ? "Hide" : "Review, Page, Side chat"}
      onClick={onClick}
    >
      <Icon name="panel" />
      {/* Past 99 it says 99+: the Review tab and the label give the whole count. */}
      {count > 0 && (
        <span className="count" aria-hidden="true">
          {count > 99 ? "99+" : count}
        </span>
      )}
      {dot && <span className="new" aria-hidden="true" />}
    </button>
  );
}
