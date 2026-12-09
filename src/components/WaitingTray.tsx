import type { UserItem } from "../lib/turns";
import { Icon } from "./Icon";
import "../waiting.css";

interface Props {
  /** The messages that wait, oldest first: queued for the end of the turn, or never sent. */
  items: UserItem[];
  /** The agent is at work, or waits on an answer. */
  busy: boolean;
  /** The agent takes a message while it works. One that takes none can only be left one. */
  takesNow: boolean;
  /** A command the agent takes only between turns: while it works, it can only be queued. */
  afterTurn(item: UserItem): boolean;
  /** The message that is in the box to be changed. */
  editing: string | null;
  /** The message a row's button is at work on. */
  pending: string | null;
  /** What went wrong with the last thing a row was asked to do. */
  problem: string | null;
  /** A queued command the agent can be made to run now, by ending its turn for it: its button's words, and what they mean. */
  cut(item: UserItem): { label: string; title: string } | null;
  /** Sends it after all: now if the agent is at work, or as the next turn. */
  onSend(item: UserItem): void;
  /** Has the agent end the turn it is on, to run the command now. */
  onCut(item: UserItem): void;
  /** Puts it in the box to be changed. */
  onEdit(item: UserItem): void;
  onRemove(item: UserItem): void;
}

/** A message in a word or two, for the names of its row's buttons. */
function short(item: UserItem): string {
  const words = item.text.trim() || (item.attachments ?? []).map((file) => file.name).join(", ");
  return words.length > 40 ? `${words.slice(0, 40)}…` : words;
}

function Row(props: { item: UserItem; send: string | null; cut?: { label: string; title: string } | null } & Pick<Props, "editing" | "pending" | "onSend" | "onCut" | "onEdit" | "onRemove">) {
  const { item, send, cut, editing, pending } = props;
  const files = item.attachments ?? [];
  const off = pending !== null;
  const text = item.text.trim() || files.map((file) => file.name).join(", ");
  return (
    <li className={editing === item.id ? "waiting-row editing" : "waiting-row"}>
      <span className="waiting-text" title={text}>
        {item.lead && <span className="cmd-word">{item.lead} </span>}
        {text}
      </span>
      {files.length > 0 && item.text.trim() && (
        <span className="waiting-files" title={files.map((file) => file.name).join(", ")}>
          <Icon name="paperclip" small />
          {files.length}
        </span>
      )}
      {editing === item.id ? (
        <span className="waiting-state">In the box</span>
      ) : (
        <>
          {send && (
            <button type="button" className="run-act tap" aria-label={`${send}: ${short(item)}`} disabled={off} onClick={() => props.onSend(item)}>
              {send}
            </button>
          )}
          {cut && (
            <button type="button" className="run-act tap" title={cut.title} aria-label={`${cut.label}: ${short(item)}`} disabled={off} onClick={() => props.onCut(item)}>
              {cut.label}
            </button>
          )}
          <button type="button" className="mini" aria-label={`Edit in the box: ${short(item)}`} title="Edit in the box" disabled={off} onClick={() => props.onEdit(item)}>
            <Icon name="pencil" small />
          </button>
          <button type="button" className="mini" aria-label={`Remove: ${short(item)}`} title="Remove" disabled={off} onClick={() => props.onRemove(item)}>
            <Icon name="close" small />
          </button>
        </>
      )}
    </li>
  );
}

/**
 * What waits over the composer. Queued messages are not in the thread yet: the oldest is sent
 * when the turn ends, and the next when that one's turn ends. Messages that were never sent,
 * because the turn was stopped or failed, stay here until they are sent or taken out.
 */
export function WaitingTray(props: Props) {
  const { items, busy, editing } = props;
  // Sent now, a command the agent takes only between turns would reach it as plain words.
  const now = (item: UserItem) => props.takesNow && !props.afterTurn(item);
  // One that is in the box to be changed is held back meanwhile. It keeps its row in the queue.
  const queued = items.filter((item) => item.followUp === "held" || (busy && item.id === editing));
  const unsent = items.filter((item) => !queued.includes(item));
  const rows = { editing, pending: props.pending, onSend: props.onSend, onCut: props.onCut, onEdit: props.onEdit, onRemove: props.onRemove };
  return (
    <div className="waiting-all">
      {queued.length > 0 && (
        <div className="waiting" role="group" aria-label="Queued messages">
          <div className="waiting-head" title={queued.length === 1 ? "Sent when this turn ends" : "Sent one at a time, as each turn ends"}>
            <Icon name="list" small />
            <strong>{queued.length} queued</strong>
          </div>
          <ul>
            {queued.map((item) => (
              <Row key={item.id} item={item} send={now(item) ? "Send now" : null} cut={now(item) ? null : props.cut(item)} {...rows} />
            ))}
          </ul>
        </div>
      )}
      {unsent.length > 0 && (
        <div className="waiting" role="group" aria-label="Messages that were not sent">
          <div className="waiting-head" title="The turn ended before the agent read them">
            <Icon name="stop" small />
            <strong>{unsent.length} not sent</strong>
          </div>
          <ul>
            {unsent.map((item) => (
              <Row key={item.id} item={item} send={!busy ? "Send" : now(item) ? "Send now" : "Queue"} {...rows} />
            ))}
          </ul>
        </div>
      )}
      {props.problem && (
        <p className="waiting-problem" role="alert">
          {props.problem}
        </p>
      )}
    </div>
  );
}
