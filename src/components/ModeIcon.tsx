import { Icon } from "./Icon";
import type { IconName } from "./Icon";

/**
 * A mode's icon, by the value its agent gives it, so the menu can say each mode with its icon and
 * name alone. Any mode that never asks is the open lock; one Ruddy does not know is a plain shield.
 */
export function modeIcon(mode: { value: string; risky?: boolean }): IconName {
  if (mode.risky) return "unlock";
  switch (mode.value) {
    case "default":
    case "ask":
      return "ask";
    case "acceptEdits":
      return "pencil";
    case "plan":
      return "plan";
    case "auto":
      return "shieldCheck";
    case "read-only":
    case "read":
      return "eye";
    case "workspace-write":
      return "folder";
    default:
      return "shield";
  }
}

export function ModeIcon({ mode, small }: { mode: { value: string; risky?: boolean }; small?: boolean }) {
  return <Icon name={modeIcon(mode)} small={small} />;
}
