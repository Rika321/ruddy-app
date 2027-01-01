import { useState } from "react";
import type { KeyboardEvent as ReactKeyboardEvent } from "react";
import type { ApprovalItem } from "../lib/turns";
import type { Answer, Ask, Question } from "../lib/types";
import { Icon } from "./Icon";
import { WithRuddy } from "./TeamCards";
import "../ask.css";

interface Props {
  item: ApprovalItem & { ask: Ask };
  onAnswer(approvalId: string, answer: Answer): void;
  onAnswerQuestions?(approvalId: string, answers: string[]): Promise<void>;
  withRuddy?: boolean;
  /** Ruddy answered it, for the thread that asked for this one. */
  byRuddy?: boolean;
  alsoOnPhone?: boolean;
}

/** Per question: the labels picked, and the user's own words. */
export interface Pick {
  labels: string[];
  other: string;
}

/** What goes back for a question: its own words if any were typed, else the labels picked. */
export function answerOf(pick: Pick): string {
  const other = pick.other.trim();
  if (other) return pick.labels.length ? [...pick.labels, other].join(", ") : other;
  return pick.labels.join(", ");
}

/** Where a card begins: nothing picked, nothing typed. */
export const noPicks = (questions: Question[]): Pick[] => questions.map(() => ({ labels: [], other: "" }));

interface QuestionsProps {
  questions: Question[];
  picks: Pick[];
  disabled: boolean;
  /** What the box says under a question that has no options. */
  blank?: string;
  /** The picks as they are now. `label`: the option that was just pressed. */
  onPicks(picks: Pick[], label?: string): void;
  onEnter(): void;
}

/** The questions of a card: each with its options, and a box for the user's own words. */
export function Questions({ questions, picks, disabled, blank = "Other", onPicks, onEnter }: QuestionsProps) {
  function choose(index: number, question: Question, label: string) {
    const was = picks[index];
    const labels = question.multiSelect
      ? was.labels.includes(label)
        ? was.labels.filter((l) => l !== label)
        : [...was.labels, label]
      : [label];
    // One answer to pick: a pick replaces anything typed.
    onPicks(picks.map((pick, i) => (i === index ? { labels, other: question.multiSelect ? pick.other : "" } : pick)), label);
  }

  function type(index: number, question: Question, other: string) {
    onPicks(picks.map((pick, i) => (i === index ? { labels: question.multiSelect ? pick.labels : [], other } : pick)));
  }

  function onKey(event: ReactKeyboardEvent<HTMLInputElement>) {
    if (event.key !== "Enter" || event.nativeEvent.isComposing || !picks.every(answerOf)) return;
    event.preventDefault();
    onEnter();
  }

  return questions.map((question, index) => {
    const pick = picks[index];
    const shown = question.options.find((o) => o.preview && pick.labels.includes(o.label));
    return (
      <div className="ask-q" key={index} role="group" aria-label={question.question}>
        <p className="ask-words">
          {question.header && <span className="tag">{question.header}</span>}
          {question.question}
        </p>
        <div className="ask-options">
          {question.options.map((option) => {
            const on = pick.labels.includes(option.label);
            return (
              <button
                key={option.label}
                type="button"
                className={on ? "ask-option on" : "ask-option"}
                aria-pressed={on}
                disabled={disabled}
                onClick={() => choose(index, question, option.label)}
              >
                <span className={question.multiSelect ? "ask-mark box" : "ask-mark"} aria-hidden="true">
                  {on && <Icon name="check" small />}
                </span>
                <span className="ask-label">
                  <strong>{option.label}</strong>
                  {option.description && <span>{option.description}</span>}
                </span>
              </button>
            );
          })}
          <label className={pick.other.trim() ? "ask-option ask-other on" : "ask-option ask-other"}>
            <span className={question.multiSelect ? "ask-mark box" : "ask-mark"} aria-hidden="true">
              {pick.other.trim() && <Icon name="check" small />}
            </span>
            <input
              value={pick.other}
              placeholder={question.options.length > 0 ? "Other" : blank}
              aria-label={`Your own answer: ${question.question}`}
              disabled={disabled}
              onChange={(event) => type(index, question, event.target.value)}
              onKeyDown={onKey}
            />
          </label>
        </div>
        {shown?.preview && (
          <pre className="ask-preview">
            <code>{shown.preview}</code>
          </pre>
        )}
      </div>
    );
  });
}

/**
 * An agent's questions, each with options to pick from (Claude's AskUserQuestion). One question
 * with one answer to pick goes at the click; otherwise Send, once each question has its answer.
 */
export function AskCard({ item, onAnswer, onAnswerQuestions, withRuddy, byRuddy, alsoOnPhone }: Props) {
  const { questions } = item.ask;
  const [picks, setPicks] = useState<Pick[]>(() => noPicks(questions));
  const [sending, setSending] = useState(false);
  const [failed, setFailed] = useState<string | null>(null);

  if (item.state !== "pending") return <Answered item={item} byRuddy={byRuddy} />;

  const atOnce = questions.length === 1 && !questions[0].multiSelect && !questions[0].options.some((o) => o.preview);
  const answers = picks.map(answerOf);
  const ready = answers.every((answer) => answer.length > 0);

  function send(given: string[]) {
    if (sending || !onAnswerQuestions) return;
    setSending(true);
    setFailed(null);
    onAnswerQuestions(item.id, given).catch((err) => {
      setFailed(String(err));
      setSending(false);
    });
  }

  const typed = picks.some((pick) => pick.other.trim());

  return (
    <section className={withRuddy ? "approval ask-card with-ruddy" : "approval ask-card"} aria-label="Questions for you">
      <div className="head">
        <span className={withRuddy ? "dot off" : "dot bad live"} aria-hidden="true" />
        <span className="grow">{item.title}</span>
        {withRuddy && <WithRuddy />}
        {alsoOnPhone && !withRuddy && (
          <span className="also-phone" title="Your phone was asked too. The first answer counts.">
            <Icon name="phone" small />
            Also on your phone
          </span>
        )}
      </div>
      <Questions
        questions={questions}
        picks={picks}
        disabled={sending}
        onPicks={(next, label) => {
          setPicks(next);
          if (atOnce && label) send([label]);
        }}
        onEnter={() => send(answers)}
      />
      <div className="actions">
        {(!atOnce || typed) && (
          <button
            type="button"
            className={withRuddy ? "pill tap" : "pill primary tap"}
            disabled={!ready || sending}
            onClick={() => send(answers)}
          >
            Send
          </button>
        )}
        <button type="button" className="link" disabled={sending} onClick={() => onAnswer(item.id, "deny")}>
          Skip
        </button>
      </div>
      {failed && <p className="note bad">{failed}</p>}
    </section>
  );
}

/** Once answered: each question's answer, a row each, the question in its tooltip. */
function Answered({ item, byRuddy }: { item: Props["item"]; byRuddy?: boolean }) {
  const { questions, answers = [] } = item.ask;
  if (item.state !== "allowed" || answers.length === 0) {
    const outcome = item.state === "denied" ? (byRuddy ? "Skipped by Ruddy" : "Skipped") : item.state === "elsewhere" ? "Answered on your phone" : "Not answered";
    return (
      <div className="step">
        <Icon name={item.state === "denied" ? "close" : item.state === "elsewhere" ? "phone" : "alert"} small />
        <span className="what" title={item.detail}>
          <span>{outcome}</span> <span className="detail">{questions.map((q) => q.header || q.question).join(" · ")}</span>
        </span>
      </div>
    );
  }
  return (
    <>
      {questions.map((question, index) => (
        <div className="step ask-answered" key={index}>
          <Icon name="ask" small />
          <span className="what" title={question.question}>
            {byRuddy && <span>Answered by Ruddy </span>}
            <span className={byRuddy ? "detail" : undefined}>{question.header || question.question}</span> <strong>{answers[index]}</strong>
          </span>
        </div>
      ))}
    </>
  );
}
