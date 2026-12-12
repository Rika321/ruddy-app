import { api } from "../lib/api";
import type { Saved } from "../lib/types";
import { Icon } from "./Icon";
import "../saved.css";
import { FILES } from "../lib/platform";

interface Props {
  saved: Saved;
  onDismiss(): void;
  /** The file could not be opened or shown. */
  onFail(error: unknown): void;
}

/** `~/a/b/Good.md` as its folder `~/a/b`, which may be cut short, and `/Good.md`, which is not. */
export function splitPath(shown: string): [string, string] {
  const cut = shown.lastIndexOf("/");
  // A file in the home folder, or at the top, has no folder worth cutting.
  return cut <= 1 ? ["", shown] : [shown.slice(0, cut), shown.slice(cut)];
}

/**
 * The line after an export: "Saved as" and the file, which opens in the app macOS opens it with.
 * The folder button shows it in Finder. It stays until it is dismissed, a message is sent or
 * another thread is opened.
 */
export function SavedLine({ saved, onDismiss, onFail }: Props) {
  const [folder, tail] = splitPath(saved.shown);
  const name = tail.replace(/^\//, "");
  return (
    <div className="alert said saved" role="status">
      <span className="saved-words">
        Saved as{" "}
        <button
          type="button"
          className="saved-path"
          aria-label={saved.shown}
          title={saved.app ? `Open in ${saved.app}` : "Open"}
          onClick={() => api.openExport(saved.path).catch(onFail)}
        >
          {folder && <span className="saved-folder">{folder}</span>}
          <span className="saved-name">{tail}</span>
        </button>
      </span>
      <button
        type="button"
        className="round plain"
        aria-label={`Show in ${FILES}`}
        title={`Show in ${FILES}`}
        onClick={() => api.revealFile(saved.path).catch(() => onFail(`${name} is no longer there.`))}
      >
        <Icon name="folder" />
      </button>
      <button type="button" className="round plain" aria-label="Dismiss" onClick={onDismiss}>
        <Icon name="close" />
      </button>
    </div>
  );
}
