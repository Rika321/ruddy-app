import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { KeyboardEvent, ReactNode } from "react";
import { useEdges } from "../lib/scrollEdges";
import { REVIEW } from "../lib/panels";
import { answering } from "../lib/side";
import type { SideExchange } from "../lib/side";
import { CopyButton } from "./CopyButton";
import { Icon } from "./Icon";
import { Markdown } from "./Markdown";
import { ResizeHandle } from "./ResizeHandle";
import type { Showing } from "./ResizeHandle";
import "../side.css";
import { keys } from "../lib/platform";

interface Props {
  /** The tabs the pane shares with Review and Page. */
  lead: ReactNode;
  /** Ends the pane's head: the right pane's button, which puts the side chat away. Null for none, where the card's head has it. */
  tail?: ReactNode;
  thread: { id: string; title: string };
  agentName: string;
  agent: string;
  exchanges: SideExchange[];
  /** Changes when the pane is opened on purpose: the box takes the keys. */
  focusKey: number;
  showing?: Showing;
  onAsk(question: string): void;
  onClear(): void;
  onOpenAsThread(): void;
  onClose(): void;
}

/** What a side question is, as the Side chat tab's tooltip says it. */
export function sideTip(agent: string, agentName: string): string {
  return agent === "codex"
    ? "Not added to the thread. Codex answers in a copy of it that only reads."
    : `Not added to the thread. ${agentName} answers from what the thread knows, with no tools.`;
}

/** What is typed in each thread's side box and not asked yet, while Ruddy runs. */
const typed = new Map<string, string>();

/**
 * The open thread's side chat, in the right pane beside the thread (candidate A of the side
 * chat mocks): questions on the side and their answers, none of which join the thread. It
 * belongs to the thread, so it is still here after a visit to another one, and an answer
 * that lands meanwhile waits in it.
 */
export function SidePane(props: Props) {
  const { thread, exchanges } = props;
  const [text, setText] = useState(() => typed.get(thread.id) ?? "");
  const box = useRef<HTMLTextAreaElement>(null);
  const log = useRef<HTMLDivElement>(null);
  // Answers stream in at the foot, so only the top edge fades.
  const logEdges = useEdges(log, { foot: false });
  const waiting = exchanges.some(answering);
  const answered = exchanges.some((exchange) => exchange.answer);

  // Each thread keeps what was typed in its box.
  useEffect(() => setText(typed.get(thread.id) ?? ""), [thread.id]);
  function type(value: string) {
    setText(value);
    if (value) typed.set(thread.id, value);
    else typed.delete(thread.id);
  }

  useEffect(() => {
    if (props.focusKey) box.current?.focus();
  }, [props.focusKey]);

  // The newest exchange in sight, as a chat keeps it.
  const last = exchanges[exchanges.length - 1];
  useLayoutEffect(() => {
    const element = log.current;
    if (element) element.scrollTop = element.scrollHeight;
  }, [thread.id, exchanges.length, last?.answer, last?.error]);

  // The box grows with what is typed, up to a few lines.
  useLayoutEffect(() => {
    const element = box.current;
    if (!element) return;
    element.style.height = "auto";
    element.style.height = `${Math.min(element.scrollHeight, 132)}px`;
  }, [text]);

  function ask() {
    const question = text.trim().replace(/^\/(btw|side|aside)\s+/i, "");
    if (!question || waiting) return;
    props.onAsk(question);
    type("");
  }

  // Esc puts the side chat away from anywhere in it, as in Claude and Claude Code's /btw, unless
  // something in it has a use for the key first (a drag of its edge, a word being composed).
  function onKey(event: KeyboardEvent<HTMLElement>) {
    if (event.key !== "Escape" || event.repeat || event.defaultPrevented || event.nativeEvent.isComposing) return;
    event.preventDefault();
    event.stopPropagation();
    props.onClose();
  }

  return (
    <aside className={exchanges.length ? "col review side-pane" : "col review side-pane sp-none"} aria-label="Side chat" onKeyDown={onKey}>
      <ResizeHandle panel={REVIEW} edge="left" label="Resize the side chat" showing={props.showing} />
      <div className="rv-head" data-tauri-drag-region="deep">
        {props.lead}
        <span className="sp-tools">
          <button
            type="button"
            className="mini"
            aria-label="Open as a thread"
            title="Open as a thread"
            disabled={!answered}
            onClick={props.onOpenAsThread}
          >
            <Icon name="external" small />
          </button>
          <button type="button" className="mini" aria-label="Clear the side chat" title="Clear" disabled={!exchanges.length} onClick={props.onClear}>
            <Icon name="remove" small />
          </button>
        </span>
        {props.tail === undefined ? (
          <button
            type="button"
            className="mini rv-close"
            aria-label="Close side chat"
            aria-keyshortcuts="Escape Meta+;"
            title={`Close  ${keys("⌘;")}`}
            onClick={props.onClose}
          >
            <Icon name="close" small />
          </button>
        ) : (
          props.tail
        )}
      </div>
      <div className="sp-log" ref={logEdges} role="log" aria-live="polite" aria-label="Side answers">
        {exchanges.map((exchange) => (
          <div className="sp-ex" key={exchange.id}>
            <p className="sp-q">{exchange.question}</p>
            {answering(exchange) ? (
              <div className="sp-wait" role="status" aria-label="Answering">
                <span />
                <span />
                <span />
              </div>
            ) : exchange.error ? (
              <p className="sp-error">{exchange.error}</p>
            ) : (
              <div className="sp-a">
                <Markdown text={exchange.answer ?? ""} />
                <span className="sp-acts">
                  <CopyButton text={exchange.answer ?? ""} label="Copy the answer" />
                </span>
              </div>
            )}
          </div>
        ))}
      </div>
      <form
        className="sp-box"
        onSubmit={(event) => {
          event.preventDefault();
          ask();
        }}
      >
        <label className="sr-only" htmlFor="side-box">
          Side question
        </label>
        <textarea
          id="side-box"
          ref={box}
          rows={1}
          value={text}
          placeholder={exchanges.length ? "Follow up" : "Ask on the side"}
          onChange={(event) => type(event.target.value)}
          onKeyDown={(event) => {
            if (event.key === "Enter" && !event.shiftKey && !event.nativeEvent.isComposing) {
              event.preventDefault();
              ask();
            }
          }}
        />
        <button type="submit" className="sp-send" aria-label="Ask on the side" title={waiting ? "Answering…" : "Ask  ↩"} disabled={!text.trim() || waiting}>
          <Icon name="send" small />
        </button>
      </form>
    </aside>
  );
}
