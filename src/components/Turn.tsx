import { Fragment, useContext, useEffect, useLayoutEffect, useRef, useState } from "react";
import type { KeyboardEvent as ReactKeyboardEvent, MouseEvent as ReactMouseEvent, ReactNode, RefObject } from "react";
import { openOutside } from "../lib/links";
import { carriedItem, openLightbox } from "../lib/lightbox";
import { publishedIn, sameTarget, showPage, sourceOf, targetOfPage, useShowing } from "../lib/pages";
import type { PreviewTarget } from "../lib/pages";
import { addsToPick } from "../lib/platform";
import { previewKind } from "../lib/preview";
import { shotsOf } from "../lib/pictures";
import { answerStep, browserStep, clock, duringOf, elapsed, groupClosing, isResume, partsOf, stepLabel, takesScreenshots } from "../lib/turns";
import type { ApprovalItem, AskingItem, NoticeItem, TextItem, ToolItem, Turn, UserItem, WorkPart } from "../lib/turns";
import type { Answer, AttachmentRef, Halt, Item, Project, ThreadSummary } from "../lib/types";
import "../phone.css";
import "../runcard.css";
import "../notes.css";
import "../quote.css";
import "../stopresume.css";
import { LOADING_ICONS, LOADING_VIEWBOX } from "../lib/loadingIcons";
import { StepOutputContext, ending, hasCard, took } from "../lib/outputs";
import { StepDetailContext } from "../lib/details";
import { DetailCard, LogsCleaned, LogsCleanedContext, StepMarks, ThoughtLine } from "./StepDetail";
import { liveMusing, musingKindForWork } from "../lib/musings";
import type { MusingKind } from "../lib/musings";
import { copiedMessage, keptOf } from "../lib/kept";
import { splitLeadingQuotes } from "../lib/quotes";
import { CommandIcon, Sent } from "./CommandMenu";
import { CopyButton } from "./CopyButton";
import { ForkMark } from "./ForkMark";
import { SentText } from "./PasteCard";
import { AppTile } from "./AppTile";
import { AskCard } from "./AskCard";
import { AsyncAskCard } from "./AsyncAskCard";
import { ChecklistRow, DocCards } from "./Checklist";
import { Icon } from "./Icon";
import type { IconName } from "./Icon";
import { Markdown } from "./Markdown";
import { WithMedia } from "./Media";
import { Said, shownBefore } from "./Said";
import { Tiles } from "./Pictures";
import { AskedCard, AskedCards, ByRuddy, TeamChange, TeamReport, TurnNotes, WithRuddy } from "./TeamCards";
import { BackgroundCard, BackgroundCards } from "./BackgroundCard";

interface Props {
  turn: Turn;
  project: Project;
  /** The agent is running on this turn right now, not waiting on an answer. */
  working: boolean;
  /** Since when the agent has been compacting the conversation, while it does. */
  compacting?: number | null;
  /** Which phrases the live line draws from: the thread's kind of work. Left out, the old crafts. */
  musingKind?: MusingKind;
  /** The thread the turn is in: its live line's phrases take turns across the thread's turns. */
  musingThread?: string;
  /** The thread stopped with an error on this turn. */
  failed: boolean;
  onAnswer(approvalId: string, answer: Answer): void;
  /** Answers an agent's questions: one answer per question, in order. */
  onAnswerQuestions?(approvalId: string, answers: string[]): Promise<void>;
  /** The questions asked in passing that are still open, by item id, and what sends the answer as your message. */
  openAsks?: ReadonlySet<string>;
  onAnswerAsk?(text: string): Promise<boolean>;
  /** In a thread Ruddy asked for: the requests Ruddy answered, the one that is with it now, and whether open async questions are with it. */
  answeredByRuddy?: string[];
  withRuddy?: string | null;
  asyncWithRuddy?: boolean;
  /** Forks that were cut before this turn's message. */
  forks?: ThreadSummary[];
  /** Starts a fork cut before this turn's message, where one can be. */
  onFork?(): void;
  onOpenFork?(threadId: string): void;
  /** Stops something the agent left running in the background, by the agent's id for it. */
  onStopBackground?(task: string): Promise<void>;
  /** The phone is asked along with Ruddy in this thread (`phone.rs`). */
  alsoOnPhone?: boolean;
  /** Buttons that answer the question the turn's reply ends on. */
  answers?: ReactNode;
  /** A plan's answer is over the box (Antigravity's, Grok Build's): its card in the turn is short, with no buttons. */
  planOverBox?: boolean;
  /** The turn's checklist is over the box while the turn is under way. */
  checklistOverBox?: boolean;
  /** Stop was pressed, and the agent is ending the turn. */
  stopping?: boolean;
  /** What the thread's last turn ends on in place of its last notice: the way on from there. */
  ending?: ReactNode;
}

const OUTCOMES = {
  allowed: "Allowed once",
  alwaysAllowed: "Always allowed here",
  denied: "Denied",
  expired: "Not answered",
  elsewhere: "Answered on your phone",
} as const;

/** An app is allowed for the thread, or for every thread: never just once. */
const APP_OUTCOMES = {
  allowed: "Allowed in this thread",
  alwaysAllowed: "Always allowed",
  denied: "Denied",
  expired: "Not answered",
  elsewhere: "Answered on your phone",
} as const;

const PLAN_OUTCOMES = {
  allowed: "Approved",
  alwaysAllowed: "Approved",
  denied: "Not approved",
  expired: "Not answered",
  elsewhere: "Answered on your phone",
} as const;

const TOOL_ICONS: Record<string, IconName> = {
  Read: "file",
  Edit: "pencil",
  MultiEdit: "pencil",
  Write: "pencil",
  NotebookEdit: "pencil",
  Bash: "terminal",
  Grep: "search",
  Glob: "search",
  WebFetch: "globe",
  WebSearch: "globe",
  Task: "helper",
  Agent: "helper",
  TodoWrite: "list",
  ExitPlanMode: "list",
  AskUserQuestion: "ask",
  Artifact: "window",
  ToolSearch: "search",
  App: "pointer",
};

/** The browser's steps that act on the page or run something in it. Its other steps look, or go somewhere. */
const BROWSER_ICONS: Record<string, IconName> = {
  click: "pointer",
  type: "pointer",
  fill_form: "pointer",
  press_key: "pointer",
  hover: "pointer",
  select_option: "pointer",
  drag: "pointer",
  drop: "pointer",
  file_upload: "pointer",
  console_messages: "terminal",
  evaluate: "terminal",
  run_code_unsafe: "terminal",
};

function iconFor(name: string): IconName {
  if (TOOL_ICONS[name]) return TOOL_ICONS[name];
  if (takesScreenshots(name)) return "screenshot";
  const step = browserStep(name);
  return step ? (BROWSER_ICONS[step] ?? "globe") : "tool";
}

/** Where a message the agent has not read stands, in a word. What that means is said when it is pointed at. */
const FOLLOW_UPS = { queued: "Sent", held: "Queued", notSent: "Not sent" } as const;
const FOLLOW_UP_TIPS = {
  queued: "The agent has not read it yet",
  held: "Sent when this turn ends",
  notSent: "The turn ended before the agent read it",
} as const;

/** A user message taller than this is clipped until asked for. Matches `.bubble.clipped` in quote.css. */
const CLIP_PX = 176;

function Stamp({ at }: { at: number }) {
  const date = new Date(at);
  return (
    <time dateTime={date.toISOString()} title={date.toLocaleString()}>
      {clock(at)}
    </time>
  );
}

/**
 * A picture, a PDF or a file sent with a message. A picture opens over the window, with the message's
 * others beside it; the rest in the Page tab; one Ruddy cannot draw, in its app.
 */
function SentFile({ messageId, index, files }: { messageId: string; index: number; files: AttachmentRef[] }) {
  const [gone, setGone] = useState(false);
  const file = files[index];
  const targetAt = (at: number) => ({ kind: "attachment", messageId, index: at, name: files[at].name, type: files[at].kind }) satisfies PreviewTarget;
  const target = targetAt(index);
  const shows = file.kind !== "file" || previewKind(file.name) !== null;
  function onOpen(event: ReactMouseEvent<HTMLElement>) {
    if (file.kind === "image" && !addsToPick(event)) {
      const pictures = files.flatMap((each, at) => (each.kind === "image" ? [at] : []));
      return openLightbox(pictures.map((at) => carriedItem(targetAt(at))), pictures.indexOf(index), event.currentTarget);
    }
    if (shows && !addsToPick(event)) return showPage(target);
    openOutside(sourceOf(target)).then(
      () => setGone(false),
      () => setGone(true),
    );
  }
  const title = gone ? "No longer there" : file.kind === "image" ? file.name : file.detail || file.name;
  return file.kind === "image" && file.thumb ? (
    <button type="button" className="sent-open" aria-label={`Open ${file.name}`} title={title} onClick={onOpen}>
      <img className="sent-image" src={file.thumb} alt="" />
    </button>
  ) : (
    <button type="button" className={gone ? "sent-file gone" : "sent-file"} title={title} onClick={onOpen}>
      <Icon name="paperclip" small />
      {file.name}
    </button>
  );
}

interface MessageProps {
  item: UserItem;
  forks?: ThreadSummary[];
  onFork?(): void;
  onOpenFork?(threadId: string): void;
}

export function UserMessage({ item, forks, onFork, onOpenFork }: MessageProps) {
  const body = useRef<HTMLDivElement>(null);
  const [tall, setTall] = useState(false);
  const [full, setFull] = useState(false);

  useLayoutEffect(() => {
    const el = body.current;
    // A little slack, so a message is never clipped to hide a single line.
    if (el) setTall(el.scrollHeight > CLIP_PX + 32);
  }, [item.text]);

  const look = [
    "bubble",
    item.followUp && "held",
    item.followUp === "notSent" && "unsent",
    tall && !full && "clipped",
  ]
    .filter(Boolean)
    .join(" ");
  const attached = item.attachments ?? [];
  // Passages quoted from the thread stand apart from the words said about them.
  const { quotes, rest } = splitLeadingQuotes(item.text);
  // What the thread's loop sent again is no new message of yours: a line marks where it went.
  if (item.by === "loop") {
    return (
      <div className="by-loop" title={item.text}>
        <span className="by-loop-rule" aria-hidden="true" />
        <span className="by-loop-words">
          <CommandIcon name="loop" />
          Sent again by the loop · <Stamp at={item.at} />
        </span>
        <span className="by-loop-rule" aria-hidden="true" />
      </div>
    );
  }
  // The reports of agents Ruddy asked are for Ruddy to read: a line says which came, and when.
  if (item.by === "team") return <TeamReport item={item} />;
  return (
    <div className="mine" data-msg={item.id}>
      {/* The brief Ruddy wrote the agent it asked: on your side of the thread, under its name. */}
      {item.by === "ruddy" && <ByRuddy />}
      {attached.length > 0 && (
        <div className="sent-files" aria-label="Attached">
          {attached.map((file, index) =>
            file.kind === "text" ? (
              <SentText key={index} messageId={item.id} index={index} file={file} />
            ) : (
              <SentFile key={index} messageId={item.id} index={index} files={attached} />
            ),
          )}
        </div>
      )}
      {/* Claude Code says what a message from the phone says a moment after it begins on it. */}
      {!item.text && item.by === "phone" && attached.length === 0 && (
        <div className={`${look} waiting-words`}>
          <p>…</p>
        </div>
      )}
      {item.text && (
        <div className={look}>
          <div ref={body} className="bubble-body">
            {quotes.map((quote, index) => (
              <blockquote key={index} className="bubble-quote">
                {quote}
              </blockquote>
            ))}
            {(rest || item.lead) && (
              <p>
                {item.lead && (
                  <>
                    <span className="cmd-word">{item.lead}</span>{" "}
                  </>
                )}
                <Sent text={rest} />
              </p>
            )}
          </div>
        </div>
      )}
      {tall && (
        <button type="button" className="more" aria-expanded={full} onClick={() => setFull(!full)}>
          {full ? "Show less" : "Show full message"}
        </button>
      )}
      {item.teamNote && <TurnNotes notes={item.teamNote} shown={item.teamShown} />}
      <div className="mine-foot">
        {forks && forks.length > 0 && onOpenFork && <ForkMark forks={forks} onOpen={onOpenFork} />}
        {item.by === "phone" && (
          <span className="from-phone" title={`Sent from ${item.device ?? "your phone"}`}>
            <Icon name="phone" small />
            {item.device ?? "Phone"}
          </span>
        )}
        <span className="meta">
          <Stamp at={item.at} />
          <CopyButton
            text={
              attached.some((file) => file.kind === "text")
                ? () => keptOf(item.id).then((kept) => copiedMessage(item.text, kept), () => item.text)
                : item.text
            }
            label="Copy message"
          />
          {onFork && (
            <button
              type="button"
              className="mini"
              aria-label="Fork from here"
              title="Fork from here: a new thread from this point, with this message in the box. This thread stays as it is."
              onClick={onFork}
            >
              <Icon name="fork" small />
            </button>
          )}
        </span>
        {item.followUp && (
          <span className="follow-note" title={FOLLOW_UP_TIPS[item.followUp]}>
            {item.followUp !== "notSent" && <span className="spinner small" aria-hidden="true" />}
            {FOLLOW_UPS[item.followUp]}
          </span>
        )}
      </div>
    </div>
  );
}

/** A step's words that one line cuts short open at a click, and close at the next. */
interface Opening {
  open: boolean;
  /** Whether a click does anything: the line hides some of the words, or shows them whole. */
  opens: boolean;
  onToggle: () => void;
  wordsRef: RefObject<HTMLSpanElement | null>;
}

/** The props that make a step's words open, once there is more of them to see. */
function opening(at: Opening | undefined, summary: string) {
  if (!at) return { className: "what", title: summary };
  const press = (event: { detail: number }) => {
    // A click that ends a selection, or the second of a double-click, is someone picking out the text.
    if (event.detail > 1 || !window.getSelection()?.isCollapsed) return;
    at.onToggle();
  };
  return {
    ref: at.wordsRef,
    className: at.opens ? "what opens" : "what",
    title: at.open ? undefined : summary,
    ...(at.opens && {
      role: "button",
      tabIndex: 0,
      "aria-expanded": at.open,
      onClick: press,
      onKeyDown: (event: ReactKeyboardEvent) => {
        if (event.key !== "Enter" && event.key !== " ") return;
        event.preventDefault();
        at.onToggle();
      },
    }),
  };
}

function StepText({ summary, shine, at }: { summary: string; shine?: boolean; at?: Opening }) {
  const { verb, detail, code, after } = stepLabel(summary);
  return (
    <span {...opening(at, summary)}>
      <span className={shine ? "shine" : undefined}>{verb}</span>
      {detail && " "}
      {detail && (code ? <code>{detail}</code> : <span className="detail">{detail}</span>)}
      {after && ` ${after}`}
    </span>
  );
}

/** Whether one line hides some of an element's text. Asked again as its width or the fonts change. */
function useCutShort(ref: RefObject<HTMLElement | null>, text: string): boolean {
  const [cut, setCut] = useState(false);
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const measure = () => setCut(el.scrollWidth > el.clientWidth + 1);
    measure();
    const watch = new ResizeObserver(measure);
    watch.observe(el);
    let live = true;
    document.fonts?.ready.then(() => live && measure());
    return () => {
      live = false;
      watch.disconnect();
    };
  }, [ref, text]);
  return cut;
}

/**
 * A card opened under a step low in a scrolling list of steps is brought into sight, in that list
 * only: the list moves just far enough, and never so far that the step's own line leaves it.
 * It follows the card as its content lands, for a moment, and lets go once the list is scrolled by hand.
 */
function useCardInSight(under: RefObject<HTMLElement | null>, shown: boolean) {
  useLayoutEffect(() => {
    const card = under.current;
    const line = card?.previousElementSibling;
    const list = card?.closest<HTMLElement>(".note-list.all");
    if (!shown || !line || !card || !list) return;
    const reveal = () => {
      const frame = list.getBoundingClientRect();
      const below = card.getBoundingClientRect().bottom - frame.bottom;
      const room = line.getBoundingClientRect().top - frame.top;
      if (below > 0 && room > 0) list.scrollTop += Math.min(below + 6, room);
    };
    reveal();
    const watch = new ResizeObserver(reveal);
    watch.observe(card);
    const done = () => watch.disconnect();
    const later = window.setTimeout(done, 1500);
    list.addEventListener("wheel", done, { passive: true });
    list.addEventListener("pointerdown", done);
    return () => {
      done();
      window.clearTimeout(later);
      list.removeEventListener("wheel", done);
      list.removeEventListener("pointerdown", done);
    };
  }, [under, shown]);
}

/** A step's icon: the app's tile, for a step taken in an app on the computer. */
function StepIcon({ tool }: { tool: ToolItem }) {
  return tool.app ? <AppTile name={tool.app} /> : <Icon name={iconFor(tool.name)} small />;
}

/** What a step did. A step in an app says it whole: "Pressed a key in Preview". */
function StepWords({ tool, shine, at }: { tool: ToolItem; shine?: boolean; at?: Opening }) {
  if (!tool.app) return <StepText summary={tool.summary} shine={shine} at={at} />;
  return (
    <span {...opening(at, tool.summary)}>
      <span className={shine ? "shine" : undefined}>{tool.summary}</span>
    </span>
  );
}

/** A step as the thread words it: its icon and what it did. */
export function StepLine({ tool }: { tool: ToolItem }) {
  return (
    <div className="step">
      <StepIcon tool={tool} />
      <StepWords tool={tool} />
    </div>
  );
}

/** A step in which Ruddy answered an agent's question, worded by the app as `answerStep`'s are: the agent, and what was answered. */
const QUESTION_ANSWERED = /^(Answered) (\S+): (.+)$/;

/** `startOpen`: the step was cut short on the row of its run when that row was opened, so it opens whole if it is cut here too. */
function Step({ tool, startOpen = false }: { tool: ToolItem; startOpen?: boolean }) {
  const [open, setOpen] = useState(false);
  const words = useRef<HTMLSpanElement>(null);
  const cut = useCutShort(words, tool.summary);
  // A command that is over opens a card under it, with what it printed. Its row stays one line.
  const read = useContext(StepOutputContext);
  const card = hasCard(tool) && read !== null;
  const [carded, setCarded] = useState(false);
  // Any other step of Claude Code's opens to what it read, changed or returned (details.rs).
  // A command keeps its own card; a helper opens while it works, to show its steps so far.
  const detailed = useContext(StepDetailContext) !== null && !tool.run && (tool.state !== "running" || tool.marks?.steps !== undefined);
  // Opened once, as soon as the step is known to be cut short, before anything is painted.
  const toOpen = useRef(startOpen);
  useLayoutEffect(() => {
    if (!toOpen.current || !cut || card || detailed) return;
    toOpen.current = false;
    setOpen(true);
  }, [cut, card, detailed]);
  // What is opened under the step sits in one box, so its height can be followed as it is read.
  const under = useRef<HTMLDivElement>(null);
  const shown = (card && carded) || (detailed && open);
  useCardInSight(under, shown);
  // Where Ruddy answered an agent's request or its question, the step says the answer, not the command.
  const answer = answerStep(tool) ?? (tool.name === "Bash" ? QUESTION_ANSWERED.exec(tool.summary) : null);
  if (answer) {
    const allowed = answer[1] !== "Denied";
    return (
      <div className="step team-answer" data-allowed={allowed}>
        <Icon name={allowed ? "check" : "close"} small />
        <span className="what" title={tool.summary}>
          <span>{answer[1]}</span> <strong>{answer[2]}</strong> <code>{answer[3]}</code>
        </span>
      </div>
    );
  }
  const failed = tool.state === "error";
  const shots = shotsOf([tool]);
  // A command, path or address one line cuts short is shown whole at a click on it.
  const look = ["step", open && "whole", failed && "bad", shots.length > 0 && "seen"].filter(Boolean).join(" ");
  const at: Opening = card
    ? { open: carded, opens: true, onToggle: () => setCarded(!carded), wordsRef: words }
    : detailed
      ? { open, opens: true, onToggle: () => setOpen(!open), wordsRef: words }
      : { open, opens: open || cut, onToggle: () => setOpen(!open), wordsRef: words };
  return (
    <>
      <div className={look}>
        <StepIcon tool={tool} />
        <StepWords tool={tool} shine={tool.state === "running"} at={at} />
        <StepMarks marks={tool.marks} />
        {failed && <span className="minus">{tool.run?.code ? `exit ${tool.run.code}` : "did not finish"}</span>}
        <Tiles shots={shots} />
        <OpenPage tool={tool} />
      </div>
      {shown && (
        <div ref={under} className="step-under">
          {card && carded && <RunCard tool={tool} />}
          {detailed && open && <DetailCard tool={tool} step={(inner) => <Step tool={inner} />} />}
        </div>
      )}
    </>
  );
}

/** Whether an element shows fewer lines than its text has. Not asked while it is shown whole. */
function useClamped(ref: RefObject<HTMLElement | null>, text: string): boolean {
  const [clamped, setClamped] = useState(false);
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const measure = () => {
      if (!el.classList.contains("whole")) setClamped(el.scrollHeight > el.clientHeight + 1);
    };
    measure();
    const watch = new ResizeObserver(measure);
    watch.observe(el);
    let live = true;
    document.fonts?.ready.then(() => live && measure());
    return () => {
      live = false;
      watch.disconnect();
    };
  }, [ref, text]);
  return clamped;
}

/**
 * Under a command's step: the command in two lines (a click shows it whole), what it printed,
 * opened at its end as a terminal would have left it, and how it ended.
 */
function RunCard({ tool }: { tool: ToolItem }) {
  const run = tool.run!;
  const read = useContext(StepOutputContext);
  const kept = (run.bytes ?? 0) > 0;
  const [output, setOutput] = useState<string | null>(null);
  const [loaded, setLoaded] = useState(!kept);
  useEffect(() => {
    if (!kept || !read) return;
    let live = true;
    read(tool.id).then(
      (text) => {
        if (!live) return;
        setOutput(text);
        setLoaded(true);
      },
      () => live && setLoaded(true),
    );
    return () => {
      live = false;
    };
  }, [kept, read, tool.id]);

  const line = useRef<HTMLSpanElement>(null);
  const [whole, setWhole] = useState(false);
  const clamped = useClamped(line, run.command);
  const opens = clamped || whole;
  const press = (event: { detail: number }) => {
    // A click that ends a selection, or the second of a double-click, is someone picking out the text.
    if (event.detail > 1 || !window.getSelection()?.isCollapsed) return;
    setWhole(!whole);
  };

  // Opened at its end. Faded at the top while there is more above.
  const box = useRef<HTMLDivElement>(null);
  const [above, setAbove] = useState(false);
  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
    el.scrollTop = el.scrollHeight;
    setAbove(el.scrollTop > 0);
  }, [output]);

  const end = ending(tool);
  const printed = output && output.length > 0 ? (run.cut ? `…\n${output}` : output) : null;
  // In a thread whose logs were cleaned, what it printed is gone: a note stands where it was.
  const cleaned = useContext(LogsCleanedContext) && loaded && !printed;
  return (
    <div className="run-card">
      <div className="run-command">
        <span
          ref={line}
          className={whole ? "run-line whole" : "run-line"}
          title={opens && !whole ? run.command : undefined}
          {...(opens && {
            role: "button",
            tabIndex: 0,
            "aria-expanded": whole,
            onClick: press,
            onKeyDown: (event: ReactKeyboardEvent) => {
              if (event.key !== "Enter" && event.key !== " ") return;
              event.preventDefault();
              setWhole(!whole);
            },
          })}
        >
          <span className="run-prompt" aria-hidden="true">
            $
          </span>
          {run.command}
        </span>
        <CopyButton text={run.command} label="Copy command" />
      </div>
      {cleaned ? (
        <LogsCleaned />
      ) : (
        <div className="run-printed">
          <div
            ref={box}
            className={above ? "run-out above" : "run-out"}
            tabIndex={printed ? 0 : undefined}
            aria-label={printed ? "Output" : undefined}
            onScroll={(event) => setAbove(event.currentTarget.scrollTop > 0)}
          >
            {printed ? <pre>{printed}</pre> : <p className="run-none">{loaded ? "No output" : "\u00a0"}</p>}
          </div>
          {printed && <CopyButton text={output!} label="Copy output" />}
        </div>
      )}
      {(run.ms !== undefined || end) && (
        <div className="run-foot">
          {run.ms !== undefined && <span>{took(run.ms)}</span>}
          {end && (
            <span className={`run-end ${end.tone}`}>
              {end.tone === "good" && <Icon name="check" small />}
              {end.word}
            </span>
          )}
        </div>
      )}
    </div>
  );
}

/** A step that published or wrote a page offers it for the Page tab, once the step is done. */
function OpenPage({ tool }: { tool: ToolItem }) {
  const showing = useShowing();
  if (!tool.page || tool.state !== "ok") return null;
  const target = targetOfPage(tool.page);
  const on = sameTarget(showing, target);
  return (
    <button
      type="button"
      className="open-page"
      aria-pressed={on}
      title="Show it in the Page tab"
      onClick={() => showPage(target)}
    >
      {on ? "Showing" : "Open"}
    </button>
  );
}

/** What the turn published, each artifact once, in sight under the reply. */
function PageCards({ work }: { work: Turn["work"] }) {
  const showing = useShowing();
  const cards = publishedIn(work);
  if (cards.length === 0) return null;
  return (
    <div className="page-cards">
      {cards.map((card) => {
        const on = sameTarget(showing, card.target);
        return (
          <div key={card.target.url} className={on ? "page-card on" : "page-card"}>
            <span className="page-tile" aria-hidden="true">
              <Icon name="window" />
            </span>
            <span className="page-words">
              <span className="page-title">{card.title}</span>
              <span className="page-meta">
                {card.times > 1 ? "Updated on claude.ai" : "Published to claude.ai"}
                {card.version ? ` · Version ${card.version}` : ""}
              </span>
            </span>
            <button
              type="button"
              className="open-page"
              aria-pressed={on}
              title="Show this artifact in the Page tab"
              onClick={() => showPage(card.target)}
            >
              {on ? "Showing" : "Open"}
            </button>
          </div>
        );
      })}
    </div>
  );
}

/** A note shows the last few of its steps; the count opens the rest. */
const NOTE_STEPS = 3;

/**
 * Something the agent said along the way, with its time, and the steps it took after it, each one
 * a line that opens to its command and what it printed. `now`: the note the agent is working under.
 */
function Note({ part, now }: { part: Extract<WorkPart, { kind: "note" }>; now: boolean }) {
  const [all, setAll] = useState(false);
  const { note, tools, lines } = part;
  const many = lines.length > NOTE_STEPS;
  const folded = many && !all;
  const shown = folded ? lines.slice(-NOTE_STEPS) : lines;
  const hidden = (folded ? lines.slice(0, -NOTE_STEPS) : []).filter((line): line is ToolItem => line.kind === "tool");
  const failed = hidden.filter((tool) => tool.state === "error").length;
  const words = `${tools.length} ${tools.length === 1 ? "step" : "steps"}`;
  return (
    <div className={now ? "note now" : "note"}>
      {note && (
        <div className="note-head">
          {/* Its links work as a reply's do, without a strip of tiles. */}
          <div className="note-text">
            <WithMedia text={note.text} quiet>
              <Said id={note.id} text={note.text} />
            </WithMedia>
          </div>
          <Stamp at={note.at} />
        </div>
      )}
      {lines.length > 0 && (
        <div className={all ? "note-steps open" : "note-steps"}>
          <div className={all ? "note-list all" : "note-list"}>
            {shown.map((line) =>
              line.kind === "thought" ? <ThoughtLine key={line.id} text={line.text} ms={line.ms} redacted={line.redacted} /> : <Step key={line.id} tool={line} />,
            )}
          </div>
          {/* Thinking alone is no step to count. */}
          {(tools.length > 0 || many) && <div className="note-count">
            {/* Folded away, the hidden steps' pictures and failures stay in sight here. */}
            <Tiles shots={shotsOf(hidden)} />
            {failed > 0 && <span className="minus">{failed} did not finish</span>}
            {many ? (
              <button type="button" className="step-count" aria-expanded={all} onClick={() => setAll(!all)}>
                {words}
                <Icon name={all ? "down" : "right"} small />
              </button>
            ) : (
              // While the agent works under this note, each new step makes the count pop.
              <span key={now ? tools.length : "count"} className={now ? "step-count pop" : "step-count"}>{words}</span>
            )}
          </div>}
        </div>
      )}
    </div>
  );
}

function PlanCard({ item, onAnswer, quiet }: { item: ApprovalItem; onAnswer: Props["onAnswer"]; quiet?: boolean }) {
  // Answered over the box, the plan is shown short, and opens whole.
  const long = quiet || item.detail.length > 900 || item.detail.split("\n").length > 20;
  const [full, setFull] = useState(false);
  const pending = item.state === "pending";

  return (
    <section className={pending ? "plan pending" : "plan"} aria-label={pending ? "Plan to approve" : "Plan"}>
      <div className="plan-head">
        <span className="tag">Plan</span>
        <span className="title">{pending ? item.title : PLAN_OUTCOMES[item.state as keyof typeof PLAN_OUTCOMES]}</span>
        <CopyButton text={item.detail} label="Copy plan" />
      </div>
      <div className={long && !full ? (quiet ? "plan-body clipped short" : "plan-body clipped") : "plan-body"}>
        <Markdown text={item.detail} />
      </div>
      {(long || (pending && !quiet)) && (
        <div className="actions">
          {pending && !quiet && (
            <>
              <button type="button" className="pill primary tap" onClick={() => onAnswer(item.id, "once")}>
                Approve plan
              </button>
              <button type="button" className="link" onClick={() => onAnswer(item.id, "deny")}>
                Not yet
              </button>
            </>
          )}
          {long && (
            <button type="button" className="link push" aria-expanded={full} onClick={() => setFull(!full)}>
              {full ? "Collapse plan" : "Expand plan"}
            </button>
          )}
        </div>
      )}
      {pending && !quiet && item.note && <p className="note">{withCode(item.note)}</p>}
    </section>
  );
}

/** Words between backticks are set as code. */
function withCode(text: string): ReactNode[] {
  return text.split("`").map((part, index) => (index % 2 === 1 ? <code key={index}>{part}</code> : part));
}

interface ApprovalProps {
  item: ApprovalItem;
  project: Project;
  onAnswer: Props["onAnswer"];
  /** Ruddy answered it, for the thread that asked for this one. */
  byRuddy?: boolean;
  /** It is with Ruddy now: it may answer, and so may you. */
  withRuddy?: boolean;
  /** The phone was asked as well: the first answer counts. */
  alsoOnPhone?: boolean;
  /** A plan's answer is over the box. */
  quiet?: boolean;
  onAnswerQuestions?: Props["onAnswerQuestions"];
}

function Approval({ item, project, onAnswer, byRuddy, withRuddy, alsoOnPhone, quiet, onAnswerQuestions }: ApprovalProps) {
  if (item.plan) return <PlanCard item={item} onAnswer={onAnswer} quiet={quiet} />;
  if (item.ask) {
    return (
      <AskCard
        item={{ ...item, ask: item.ask }}
        onAnswer={onAnswer}
        onAnswerQuestions={onAnswerQuestions}
        withRuddy={withRuddy}
        byRuddy={byRuddy}
        alsoOnPhone={alsoOnPhone}
      />
    );
  }
  if (item.app) return <AppAsk item={item} app={item.app} onAnswer={onAnswer} byRuddy={byRuddy} withRuddy={withRuddy} />;

  if (item.state !== "pending") {
    // An "always" the agent keeps for itself is not kept here, in the project.
    const own = item.state === "alwaysAllowed" && item.alwaysLabel ? "Always allowed" : OUTCOMES[item.state];
    const outcome = byRuddy && item.state === "allowed" ? "Allowed by Ruddy" : byRuddy && item.state === "denied" ? "Denied by Ruddy" : own;
    return (
      <div className="step">
        <Icon name={item.state === "denied" ? "close" : item.state === "expired" ? "alert" : item.state === "elsewhere" ? "phone" : "check"} small />
        <span className="what" title={item.detail}>
          <span>{outcome}</span> <code>{item.detail}</code>
        </span>
      </div>
    );
  }

  return (
    <section className={withRuddy ? "approval with-ruddy" : "approval"} aria-label={withRuddy ? "Approval, with Ruddy" : "Approval needed"}>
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
      <pre>
        <code>{item.detail}</code>
      </pre>
      <div className="actions">
        <button type="button" className={withRuddy ? "pill tap" : "pill primary tap"} onClick={() => onAnswer(item.id, "once")}>
          Allow once
        </button>
        {item.canAlways && (
          <button type="button" className="pill tap" title={item.alwaysLabel} onClick={() => onAnswer(item.id, "always")}>
            {item.alwaysLabel ?? `Always allow in ${project.name}`}
          </button>
        )}
        <button type="button" className="link" onClick={() => onAnswer(item.id, "deny")}>
          Deny
        </button>
      </div>
      {item.canAlways && item.alwaysNote && <p className="note">{withCode(item.alwaysNote)}</p>}
      {item.note && <p className="note">{withCode(item.note)}</p>}
    </section>
  );
}

/**
 * An agent asks to use an app on the computer. Yes lets it use the app for the thread, or for
 * every thread, and Ruddy answers the app's later steps itself (apps.rs).
 */
function AppAsk({ item, app, onAnswer, byRuddy, withRuddy }: Omit<ApprovalProps, "project"> & { app: string }) {
  if (item.state !== "pending") {
    const outcome = byRuddy && item.state === "allowed" ? "Allowed by Ruddy" : byRuddy && item.state === "denied" ? "Denied by Ruddy" : APP_OUTCOMES[item.state];
    return (
      <div className="step app-answer">
        <Icon name={item.state === "denied" ? "close" : item.state === "expired" ? "alert" : item.state === "elsewhere" ? "phone" : "check"} small />
        <span className="what" title={`${item.title}\n${item.detail}`}>
          {outcome}
        </span>
        <AppTile name={app} />
        <span className="app-name">{app}</span>
      </div>
    );
  }
  return (
    <section className={withRuddy ? "approval app-ask with-ruddy" : "approval app-ask"} aria-label={item.title}>
      <div className="head">
        <AppTile name={app} size={38} />
        <span className="grow app-words">
          <strong>{item.title}</strong>
          <span className="app-step" title={item.tool}>
            {item.detail}
          </span>
        </span>
        {withRuddy && <WithRuddy />}
      </div>
      <div className="actions">
        <button type="button" className={withRuddy ? "pill tap" : "pill primary tap"} onClick={() => onAnswer(item.id, "once")}>
          Allow for this thread
        </button>
        <button type="button" className="pill tap" title="Every thread, until you remove it in Settings" onClick={() => onAnswer(item.id, "always")}>
          Always allow {app}
        </button>
        <button type="button" className="link" onClick={() => onAnswer(item.id, "deny")}>
          Deny
        </button>
      </div>
    </section>
  );
}

function Notice({ item, bad }: { item: NoticeItem; bad?: boolean }) {
  return (
    <div className={bad ? "notice bad" : "notice"}>
      {bad ? <Icon name="alert" small /> : <span className="dot off" aria-hidden="true" />}
      <p title={item.halt?.during}>
        {item.halt ? (
          <>
            {stopWord(item.halt)}
            <During halt={item.halt} />
            {item.halt.ms > 0 && ` · ${elapsed(item.halt.ms)}`}
            {item.halt.resumed && " · resumed"}
          </>
        ) : (
          item.text
        )}
      </p>
    </div>
  );
}

const stopWord = (halt: Halt) => (halt.forced ? "Force-stopped" : "Stopped");

/** The step a stop cut off: " during `npm test`", or after a dot as the step's own line has it. */
function During({ halt }: { halt: Halt }) {
  const step = duringOf(halt);
  if (!step) return null;
  const words = step.code ? <code>{step.words}</code> : step.words;
  return step.code && !step.verb ? (
    <> during {words}</>
  ) : (
    <>
      {" · "}
      {step.verb && `${step.verb} `}
      {words}
    </>
  );
}

/**
 * The end of a stopped turn, as a checkpoint to go on from (design B of mockups/stop-resume): what
 * was cut off, and Resume. In a thread Ruddy leads it says how many of its agents were stopped
 * with it: they go on with it, or stay where they are.
 */
export function Checkpoint({ halt, paused, onFork, onResume }: { halt: Halt; paused: string[] | null; onFork?(): void; onResume(how: "resume" | "resume-all" | "resume-manager"): Promise<void> }) {
  // Until the thread says that it is at work, a second press would ask twice.
  const [asked, setAsked] = useState(false);
  const go = (how: "resume" | "resume-all" | "resume-manager") => {
    setAsked(true);
    void onResume(how).finally(() => setAsked(false));
  };
  const some = paused !== null && paused.length > 0;
  return (
    <div className="sr-check" role="status">
      <span className="flag" aria-hidden="true" />
      <span className="words" title={some ? paused.join(", ") : halt.during}>
        <b>{stopWord(halt)}</b>
        {paused ? (
          some && ` · ${paused.length} ${paused.length === 1 ? "worker" : "workers"} paused`
        ) : (
          <>
            <During halt={halt} />
            {halt.ms > 0 && <span className="t"> · {elapsed(halt.ms)}</span>}
          </>
        )}
      </span>
      <span className="sr-acts">
        {onFork && (
          <button type="button" className="sr-quiet" title="A new thread from just before this turn. This one stays as it is." onClick={onFork}>
            <Icon name="fork" small />
            Fork before stop
          </button>
        )}
        {some && (
          <button type="button" className="run-act sr-plain tap" title="The workers stay paused" disabled={asked} onClick={() => go("resume-manager")}>
            Manager only
          </button>
        )}
        <button type="button" className="run-act sr-go tap" disabled={asked} onClick={() => go(some ? "resume-all" : "resume")}>
          <Icon name="play" small />
          {some ? "Resume all" : "Resume"}
        </button>
      </span>
    </div>
  );
}

function Reply({ items, sentPaths }: { items: TextItem[]; sentPaths?: string[] }) {
  const text = items.map((item) => item.text).join("\n\n");
  // Words that were already in sight among the turn's steps stay as they are: they do not appear again.
  const [moved] = useState(() => items.every((item) => shownBefore(item.id)));
  return (
    <div className={moved ? "reply moved" : "reply"}>
      <WithMedia text={text} sentPaths={sentPaths}>
        {items.map((item) => (
          <Said key={item.id} id={item.id} text={item.text} />
        ))}
      </WithMedia>
      <div className="meta">
        <CopyButton text={text} label="Copy reply" />
        <Stamp at={items[items.length - 1].at} />
      </div>
    </div>
  );
}

/** The live line under a running turn. It ticks on its own, so the thread does not redraw each second. */
function Working({
  since,
  work,
  compacting,
  musingKind,
  musingThread,
  now: said,
}: {
  since: number;
  work: readonly Item[];
  compacting?: number | null;
  musingKind?: MusingKind;
  musingThread?: string;
  /** What is happening that is not the agent's work: it says that, and does not count. */
  now?: string | null;
}) {
  const [now, setNow] = useState(Date.now);

  useEffect(() => {
    const tick = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(tick);
  }, []);

  // The phrase and its picture go together: of what the agent is at, held a few seconds before
  // following it elsewhere, and giving way to the next every so often. The count runs on from
  // the turn's start all the while.
  const wanted = musingKindForWork(work, musingKind ?? "craft");
  const musing = liveMusing(musingThread ?? "", since, wanted, now);
  if (said) {
    return (
      <div className="working" aria-live="polite">
        <span className="musing-icon">
          <LoadingIcon name="gear" />
        </span>
        <span className="shine">{said}</span>
      </div>
    );
  }
  return (
    // The count is not read out each second; the reply is announced when it lands.
    // Keyed by the phrase: only a new phrase settles in, not each tick of the count.
    <div className="working" aria-live="off">
      <span key={`icon:${musing.text}`} className="musing-icon musing-in">
        <LoadingIcon name={musing.icon} />
      </span>
      <span key={`text:${musing.text}`} className="shine musing-in">
        {compacting ? `Compacting for ${elapsed(now - compacting)}` : `${musing.text} for ${elapsed(now - since)}`}
      </span>
    </div>
  );
}

/** The little picture beside the live line: the phrase's tool. One the drawn set lacks falls back to its first. */
function LoadingIcon({ name }: { name: string }) {
  const drawn = LOADING_ICONS[name] ?? Object.values(LOADING_ICONS)[0];
  if (!drawn) return null;
  return (
    <span className="load-icon" aria-hidden="true">
      <svg viewBox={LOADING_VIEWBOX} dangerouslySetInnerHTML={{ __html: drawn }} />
    </span>
  );
}

/** One prompt and everything the agent did about it. */
export function TurnView(props: Props) {
  const { turn, project, working } = props;
  const parts = partsOf(turn.work);
  /** Begun by Resume, not by a message. */
  const resumed = turn.user !== null && isResume(turn.user);
  const lastNote = parts.map((part) => part.kind).lastIndexOf("note");
  const closing = groupClosing(turn.closing);
  const replyIndex = closing.findIndex((row) => row.kind === "text");
  const sentPaths = turn.work.flatMap((item) => item.kind === "tool" ? (item.sentFiles ?? []) : []);
  const asking = (item: AskingItem) => (
    <AsyncAskCard
      key={item.id}
      item={item}
      open={Boolean(props.openAsks?.has(item.id))}
      named={(props.openAsks?.size ?? 0) > 1}
      onSend={props.onAnswerAsk}
      withRuddy={props.withRuddy === item.id || Boolean(props.asyncWithRuddy && props.openAsks?.has(item.id))}
    />
  );
  const chromeRunning = turn.live && turn.work.some((item) =>
    item.kind === "tool" && item.state === "running" && /^mcp__claude-in-chrome__(navigate|browser_batch)$/.test(item.name)
  );

  return (
    <section className={turn.live ? "turn live" : "turn"}>
      {turn.user && !isResume(turn.user) && <UserMessage item={turn.user} forks={props.forks} onFork={props.onFork} onOpenFork={props.onOpenFork} />}

      {/* The turn's work stays where it was when the turn ends, stops or fails: its notes whole, its steps compact. */}
      {parts.length > 0 && (
        // A finished turn's work is not read aloud again: only what a live turn adds.
        <div className="work" aria-live={turn.live ? undefined : "off"}>
          {parts.map((part, index) => {
            if (part.kind === "note") return <Note key={part.key} part={part} now={working && index === lastNote} />;
            if (part.kind === "ask") return asking(part.item);
            const item = part.item;
            const row = part;
            if (item.kind === "approval") {
              return (
                <Approval
                  key={row.key}
                  item={item}
                  project={project}
                  onAnswer={props.onAnswer}
                  byRuddy={props.answeredByRuddy?.includes(item.id)}
                  withRuddy={props.withRuddy === item.id}
                  alsoOnPhone={props.alsoOnPhone}
                  quiet={props.planOverBox}
                  onAnswerQuestions={props.onAnswerQuestions}
                />
              );
            }
            if (item.kind === "notice") return <Notice key={row.key} item={item} />;
            // While the turn is under way its checklist is over the box (ThreadView).
            if (item.kind === "checklist") return props.checklistOverBox ? null : <ChecklistRow key={row.key} steps={item.steps} />;
            if (item.kind === "asked") return <AskedCard key={row.key} item={item} />;
            if (item.kind === "background") return <BackgroundCard key={row.key} item={item} onStop={props.onStopBackground} />;
            if (item.kind === "user" && item.by === "change") return <TeamChange key={row.key} item={item} />;
            return null;
          })}
        </div>
      )}

      {chromeRunning && (
        <div className="notice" role="status">If Claude asks for site access, choose Allow in Chrome to continue.</div>
      )}

      {turn.plan && <Approval item={turn.plan} project={project} onAnswer={props.onAnswer} quiet={props.planOverBox} />}

      {closing.map((row, index) =>
        row.kind === "text" ? (
          <Reply key={row.key} items={row.items} sentPaths={index === replyIndex ? sentPaths : undefined} />
        ) : row.kind === "ask" ? (
          asking(row.items[0])
        ) : row.kind === "asked" ? (
          <AskedCards key={row.key} items={row.items} />
        ) : (
          <BackgroundCards key={row.key} items={row.items} onStop={props.onStopBackground} />
        ),
      )}

      {replyIndex === -1 && sentPaths.length > 0 && <WithMedia sentPaths={sentPaths} />}

      {props.answers}

      <PageCards work={turn.work} />

      <DocCards work={turn.plan ? [...turn.work, turn.plan] : turn.work} />

      {turn.tail.map((item, index) => {
        const last = index === turn.tail.length - 1;
        return last && props.ending ? <Fragment key={item.id}>{props.ending}</Fragment> : <Notice key={item.id} item={item} bad={props.failed && last} />;
      })}

      {working && (
        <Working
          since={turn.since}
          compacting={props.compacting}
          musingKind={props.musingKind}
          musingThread={props.musingThread}
          work={turn.work}
          now={props.stopping ? "Stopping cleanly" : resumed && turn.work.length === 0 ? "Picking up where it stopped" : null}
        />
      )}
    </section>
  );
}
