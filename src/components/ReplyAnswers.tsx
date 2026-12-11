import { useEffect, useState } from "react";
import { asksUser } from "../lib/answers";
import { api } from "../lib/api";
import type { TextItem, Turn } from "../lib/turns";
import "../answers.css";

/** Answers had, and those being asked for, by reply: each reply is asked about once. */
const known = new Map<string, string[]>();
const asking = new Map<string, Promise<string[]>>();

function answersFor(threadId: string, itemId: string): Promise<string[]> {
  const had = known.get(itemId);
  if (had) return Promise.resolve(had);
  let ask = asking.get(itemId);
  if (!ask) {
    ask = api
      .replyAnswers(threadId, itemId)
      .then((answers) => {
        known.set(itemId, answers);
        return answers;
      })
      .finally(() => asking.delete(itemId));
    asking.set(itemId, ask);
  }
  return ask;
}

/** The text a finished turn ends on, when its last line asks the user something. */
export function askingReply(turn: Turn | undefined): TextItem | null {
  if (!turn || turn.live || turn.plan || turn.tail.length > 0) return null;
  const last = turn.closing[turn.closing.length - 1];
  return last?.kind === "text" && asksUser(last.text) ? last : null;
}

interface Props {
  threadId: string;
  itemId: string;
  /** Sends the words as the user's message. False when it could not be sent. */
  onSend(text: string): Promise<boolean>;
}

/** Buttons under a reply that ends on a question, as in Claude's app: each sends its words as the answer. */
export function ReplyAnswers({ threadId, itemId, onSend }: Props) {
  const [answers, setAnswers] = useState<string[]>(() => known.get(itemId) ?? []);
  const [sending, setSending] = useState<string | null>(null);

  useEffect(() => {
    let stale = false;
    setAnswers(known.get(itemId) ?? []);
    setSending(null);
    answersFor(threadId, itemId).then(
      (got) => {
        if (!stale) setAnswers(got);
      },
      // No answers to offer: the reply stands as it is.
      () => {},
    );
    return () => {
      stale = true;
    };
  }, [threadId, itemId]);

  if (answers.length === 0) return null;
  return (
    <div className="reply-answers" role="group" aria-label="Answers">
      {answers.map((answer) => (
        <button
          key={answer}
          type="button"
          className="reply-answer"
          aria-pressed={sending === answer}
          disabled={sending !== null}
          title={`Sends “${answer}”`}
          onClick={async () => {
            setSending(answer);
            if (!(await onSend(answer))) setSending(null);
          }}
        >
          {answer}
        </button>
      ))}
    </div>
  );
}
