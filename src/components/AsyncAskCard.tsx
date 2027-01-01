import { useState } from "react";
import { askReply } from "../lib/turns";
import type { AskingItem } from "../lib/turns";
import { answerOf, noPicks, Questions } from "./AskCard";
import type { Pick } from "./AskCard";
import { Icon } from "./Icon";
import { WithRuddy } from "./TeamCards";
import "../ask.css";

/** What is picked and typed, by item: a card is drawn anew at the turn's close once the turn is over. */
const kept = new Map<string, Pick[]>();

interface Props {
  item: AskingItem;
  /** No message has come after it yet. */
  open: boolean;
  /** Other questions are open too: the answer says which one it is for. */
  named: boolean;
  /** Sends the words as the user's message. False when it could not be sent. Left out where they would go to another thread. */
  onSend?(text: string): Promise<boolean>;
  /** It is with Ruddy now: it may answer, and so may you. */
  withRuddy?: boolean;
}

/**
 * Questions Codex asked in passing (`request_user_input_async`). It does not wait: the answer is
 * the user's next message. One question with options goes at the click, anything else with Send.
 */
export function AsyncAskCard({ item, open, named, onSend, withRuddy }: Props) {
  if (open) return <OpenCard item={item} named={named} onSend={onSend} withRuddy={withRuddy} />;
  return item.ask.questions.map(({ question }, index) => (
    <div className="step" key={index}>
      <Icon name="ask" small />
      <span className="what" title={item.text}>
        {question}
      </span>
    </div>
  ));
}

function OpenCard({ item, named, onSend, withRuddy }: Omit<Props, "open">) {
  const { questions } = item.ask;
  const [picks, setPicks] = useState<Pick[]>(() => kept.get(item.id) ?? noPicks(questions));
  const [sending, setSending] = useState(false);

  const atOnce = questions.length === 1 && questions[0].options.length > 0;
  const answers = picks.map(answerOf);
  const disabled = sending || !onSend;

  async function send(given: string[]) {
    if (disabled) return;
    setSending(true);
    // Sent, it stays as it is until the message shows, which closes it.
    if (await onSend(askReply(questions, given, named || questions.length > 1))) kept.delete(item.id);
    else setSending(false);
  }

  return (
    <section className={withRuddy ? "approval ask-card with-ruddy" : "approval ask-card"} aria-label="Questions for you">
      <div className="head">
        <Icon name="ask" small />
        <span className="grow">Codex asks</span>
        {withRuddy && <WithRuddy />}
      </div>
      <Questions
        questions={questions}
        picks={picks}
        disabled={disabled}
        blank="Your answer"
        onPicks={(next, label) => {
          kept.set(item.id, next);
          setPicks(next);
          if (atOnce && label) void send([label]);
        }}
        onEnter={() => void send(answers)}
      />
      {(!atOnce || picks[0].other.trim()) && (
        <div className="actions">
          <button
            type="button"
            className={withRuddy ? "pill tap" : "pill primary tap"}
            disabled={disabled || !answers.every(Boolean)}
            onClick={() => void send(answers)}
          >
            Send
          </button>
        </div>
      )}
    </section>
  );
}
