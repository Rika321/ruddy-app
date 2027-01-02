import { Fragment, createContext, useCallback, useContext, useEffect, useId, useLayoutEffect, useMemo, useRef, useState } from "react";
import { api } from "../lib/api";
import { useDismiss } from "../lib/dismiss";
import { AGENT_NAMES } from "../lib/format";
import { PictureAccessContext } from "../lib/pictures";
import type { PictureAccess, Shot } from "../lib/pictures";
import { needsYou, withRuddy } from "../lib/team";
import { SCOPE_LABEL, chipSaid, readNote, readWhole } from "../lib/teamNote";
import type { NoteGroup, WholeNote } from "../lib/teamNote";
import { askReply, clock, elapsed, stepLabel, stoppedAt, wasClosed } from "../lib/turns";
import type { AskedItem, ToolItem, UserItem } from "../lib/turns";
import type { Answer, Answered, Ask, Picture, TeamShown, ThreadSummary, Wants } from "../lib/types";
import { AgentLogo } from "./AgentLogo";
import { AppTile } from "./AppTile";
import { answerOf, noPicks, Questions } from "./AskCard";
import type { Pick } from "./AskCard";
import { CapIcon } from "./CapIcon";
import { Icon } from "./Icon";
import type { IconName } from "./Icon";
import { Logo } from "./Logo";
import { PictureViewer } from "./Pictures";
import "../teamcards.css";
import "../stopresume.css";

/**
 * What a thread Ruddy leads needs of the threads it asked: each one's summary as it is now,
 * and the ways to open, stop and answer one. Given by the thread view.
 */
export interface TeamAccess {
  /**
   * The thread these cards are in. Only the thread that asked an agent stops it and answers it:
   * a fork shows the cards it copied as they stand, and leaves them to the thread they work for.
   * None in a fork not yet sent.
   */
  owner: string | null;
  /** Every thread's summary, by id. */
  threads: Record<string, ThreadSummary>;
  /** What the open thread's own items call the threads it asked, for one that is no longer there. */
  named: Record<string, { name: string; agent: string }>;
  /** A readable name for a model, as an agent reported it. */
  modelLabel(agent: string, model: string): string | null;
  open(threadId: string): void;
  stop(threadId: string): void;
  /** Lets one that was stopped go on: by itself, unless `how` takes along the agents it asked. */
  resume(threadId: string, how?: "resume" | "resume-manager"): void;
  answer(threadId: string, approvalId: string, answer: Answer): void;
  /** Answers the questions one waits on, one for each. False when it could not. */
  answerQuestions(threadId: string, approvalId: string, answers: string[]): Promise<boolean>;
  /** Sends one a message: the answer to what it asked in passing. False when it could not be sent. */
  sendTo(threadId: string, text: string): Promise<boolean>;
}

export const TeamContext = createContext<TeamAccess | null>(null);

/** Where a thread Ruddy asked stands, as its card and its row say it. */
export type AskedState = "working" | "waiting" | "done" | "stopped" | "closed" | "failed";

export function askedState(thread: ThreadSummary): AskedState {
  // Being stopped, it waits on nobody any more.
  if (thread.stopping) return "working";
  if (thread.status === "working" || thread.status === "waiting" || thread.status === "failed") return thread.status;
  // Its step was stopped to start again on the options the user moved it to: it is still at work.
  if (thread.asked?.restarting) return "working";
  if (wasClosed(thread)) return "closed";
  return stoppedAt(thread) ? "stopped" : "done";
}

/** The threads a thread asked, in the order it asked them. */
export function askedBy(threads: Record<string, ThreadSummary>, threadId: string): ThreadSummary[] {
  return Object.values(threads)
    .filter((thread) => thread.asked?.by === threadId)
    .sort((a, b) => a.createdAt - b.createdAt);
}

const agentName = (agent: string) => AGENT_NAMES[agent] ?? agent;

/** Three dots that bob while an agent works. Its state is also said in words beside them. */
function Dots() {
  return (
    <span className="team-dots" aria-hidden="true">
      <i />
      <i />
      <i />
    </span>
  );
}

/** How long ago something began, counted on by itself so the thread does not redraw each second. */
function Since({ at }: { at: number }) {
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    const tick = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(tick);
  }, []);
  return <>{elapsed(now - at)}</>;
}

/** How long a thread has been at it, or that it is being stopped. */
function AtIt({ thread, spoken }: { thread: ThreadSummary; spoken?: boolean }) {
  return (
    <span className="team-state">
      <Dots />
      {thread.stopping ? (
        "Stopping"
      ) : thread.since ? (
        <>
          {spoken && <span className="sr-only">Working </span>}
          <Since at={thread.since} />
        </>
      ) : (
        "Working"
      )}
    </span>
  );
}

/** Stop, for a thread at work. Pressed once, it asks; the next press ends it at once. */
function StopIt({ thread, name }: { thread: ThreadSummary; name: string }) {
  const team = useContext(TeamContext);
  const word = thread.stopping ? "Force stop" : "Stop";
  return (
    <button type="button" className="team-stop" aria-label={`${word} ${name}`} title={word} onClick={() => team?.stop(thread.id)}>
      <Icon name="stop" small />
    </button>
  );
}

/** Resume, for a thread that was stopped: beside Open, which stays the way to say more. */
function ResumeIt({ thread, name, how }: { thread: ThreadSummary; name: string; how?: "resume-manager" }) {
  const team = useContext(TeamContext);
  return (
    <button type="button" className="sr-icon" aria-label={`Resume ${name}`} title="Resume" onClick={() => team?.resume(thread.id, how)}>
      <Icon name="play" small />
    </button>
  );
}

/** What a stopped thread was on, for the tooltip of its state. */
function stoppedOn(thread: ThreadSummary): string | undefined {
  const during = stoppedAt(thread)?.during;
  return during && `During ${during}`;
}

/** The icon a step goes by, from how its line begins: the summary is all a card knows of it. */
const STEP_ICONS: Record<string, IconName> = {
  Edited: "pencil",
  Wrote: "pencil",
  Read: "file",
  Ran: "terminal",
  "Searched for": "search",
  "Searched the web for": "globe",
  Fetched: "globe",
  Opened: "globe",
  "Opened a tab": "globe",
  "Took a screenshot": "screenshot",
  "Took a screenshot of": "screenshot",
  "Started a helper": "helper",
  Published: "window",
};

/** The step an agent is on, worded as its own thread words it. */
function Now({ summary }: { summary: string }) {
  const { verb, detail, code, after } = stepLabel(summary);
  return (
    <div className="team-now" title={summary}>
      <Icon name={STEP_ICONS[verb] ?? "tool"} small />
      <span className="what">
        <span className="shine">{verb}</span>
        {detail && " "}
        {detail && (code ? <code>{detail}</code> : detail)}
        {after && ` ${after}`}
      </span>
    </div>
  );
}

const pictures = (n: number) => `${n} ${n === 1 ? "picture" : "pictures"}`;

/** The pictures of an agent's last turn, each opening over the window, and how many there are. */
function Shots({ threadId, name, agent, list }: { threadId: string; name: string; agent: string; list: Picture[] }) {
  const [viewing, setViewing] = useState<number | null>(null);
  const [gone, setGone] = useState<Record<string, boolean>>({});
  // The pictures are kept with the thread that made them, not with the one on screen.
  const access = useMemo<PictureAccess>(() => ({ url: (picture) => api.pictureUrl(threadId, picture), open: () => {} }), [threadId]);
  const shots = useMemo<Shot[]>(() => {
    // A summary carries the pictures without their steps: for the viewer they come from the agent, by its name.
    const tool: ToolItem = { kind: "tool", id: `${threadId}-shots`, at: 0, name: "", summary: name, state: "ok", pictures: list };
    return list.map((picture, index) => ({ key: `${index}/${picture.file}`, picture, tool, n: index + 1, of: list.length }));
  }, [threadId, name, list]);

  return (
    <div className="team-shots">
      {shots.map((shot, index) =>
        gone[shot.key] ? (
          <span key={shot.key} className="tile gone" role="img" aria-label="This picture is no longer kept" title="This picture is no longer kept" />
        ) : (
          <button
            key={shot.key}
            type="button"
            className="tile"
            aria-label={`Picture ${shot.n} of ${shot.of} from ${name}`}
            title={shot.picture.file}
            onClick={() => setViewing(index)}
          >
            <img
              src={access.url(shot.picture)}
              alt=""
              loading="lazy"
              decoding="async"
              draggable={false}
              onError={() => setGone((was) => ({ ...was, [shot.key]: true }))}
            />
          </button>
        ),
      )}
      <span className="team-count">{pictures(list.length)}</span>
      {viewing !== null && shots[viewing] && (
        <PictureAccessContext.Provider value={access}>
          <PictureViewer
            shots={shots}
            at={viewing}
            head={
              <span className="team-shot-head">
                <AgentLogo agent={agent} size={14} />
                <strong>{name}</strong>
                <span className="file">{shots[viewing].picture.file}</span>
              </span>
            }
            onStep={(by) => setViewing((viewing + by + shots.length) % shots.length)}
            onClose={() => setViewing(null)}
          />
        </PictureAccessContext.Provider>
      )}
    </div>
  );
}

/** What an agent asks to do, without its own name in front: the card already says whose it is. */
function requestWords(wants: Wants, agent: string): string {
  const lead = `${agentName(agent)} wants to `;
  if (!wants.title.startsWith(lead) || wants.title.length === lead.length) return wants.title;
  const rest = wants.title.slice(lead.length);
  return rest.charAt(0).toUpperCase() + rest.slice(1);
}

/** That an agent waits on you, or how many do. */
function NeedsYou({ count }: { count?: number }) {
  return (
    <span className="team-badge">
      <span className="dot bad live" aria-hidden="true" />
      {count ? `${count} ${count === 1 ? "needs" : "need"} you` : "Needs you"}
    </span>
  );
}

/** On a request Ruddy has, in place of "Needs you": it may answer, and so may you. */
export function WithRuddy({ count }: { count?: number }) {
  return (
    <span className="team-with" title="Ruddy may answer this. You can answer first.">
      <Logo cell={0.7} />
      {count ? `${count} with Ruddy` : "With Ruddy"}
    </span>
  );
}

/** How an agent's last request was answered, while the turn it was asked in goes on. */
function Trace({ last }: { last: Answered }) {
  const [yes, no] = last.question ? ["Answered", "Skipped"] : ["Allowed", "Denied"];
  return (
    <>
      <div className="team-trace" data-allowed={last.allowed}>
        <Icon name={last.allowed ? "check" : "close"} small />
        <span className="words">
          {last.allowed ? yes : no} by {last.by === "ruddy" ? "Ruddy" : "you"}
        </span>
        <code title={last.what}>{last.what}</code>
      </div>
      {last.why && (
        <p className="team-why" title={last.why}>
          {last.why}
        </p>
      )}
    </>
  );
}

/** What is picked and typed for an agent's questions, by their id: a card is drawn anew once its thread's turn is over. */
const kept = new Map<string, Pick[]>();

/**
 * The questions of an asked agent, answered from here for its own thread. One question with one
 * answer to pick goes at the click, anything else with Send. Those it asked in passing are
 * answered by a message, which says which question it is for: the agent may have others open.
 */
function Asks({ thread, wants, ask }: { thread: ThreadSummary; wants: Wants; ask: Ask }) {
  const team = useContext(TeamContext);
  const { questions } = ask;
  const [picks, setPicks] = useState<Pick[]>(() => {
    const saved = kept.get(wants.id);
    return saved && saved.length === questions.length ? saved : noPicks(questions);
  });
  const [sending, setSending] = useState(false);

  const one = questions.length === 1 ? questions[0] : null;
  const atOnce = one !== null && one.options.length > 0 && !one.multiSelect && !one.options.some((o) => o.preview);
  const answers = picks.map(answerOf);

  async function send(given: string[]) {
    if (sending || !team) return;
    setSending(true);
    // Sent, it stays as it is until the thread says it has moved on.
    const went = wants.asyncAsk ? team.sendTo(thread.id, askReply(questions, given, true)) : team.answerQuestions(thread.id, wants.id, given);
    if (await went) kept.delete(wants.id);
    else setSending(false);
  }

  function skip() {
    setSending(true);
    team?.answer(thread.id, wants.id, "deny");
  }

  const sends = !atOnce || picks[0].other.trim().length > 0;
  return (
    <div className="team-request team-ask">
      <Questions
        questions={questions}
        picks={picks}
        disabled={sending}
        blank="Your answer"
        onPicks={(next, label) => {
          kept.set(wants.id, next);
          setPicks(next);
          if (atOnce && label) void send([label]);
        }}
        onEnter={() => void send(answers)}
      />
      {(sends || !wants.asyncAsk) && (
        <span className="team-answers">
          {sends && (
            <button
              type="button"
              className={wants.with === "ruddy" ? "team-btn tap" : "team-btn primary tap"}
              disabled={sending || !answers.every(Boolean)}
              onClick={() => void send(answers)}
            >
              Send
            </button>
          )}
          {!wants.asyncAsk && (
            <button type="button" className="team-btn tap" disabled={sending} onClick={skip}>
              Skip
            </button>
          )}
        </span>
      )}
    </div>
  );
}

/** What an asked agent wants, answered from here for its own thread: a step allowed, or its questions. */
function Request({ thread, wants }: { thread: ThreadSummary; wants: Wants }) {
  return wants.ask ? <Asks key={`${wants.id}:${wants.ask.questions.length}`} thread={thread} wants={wants} ask={wants.ask} /> : <Permission thread={thread} wants={wants} />;
}

/** The approval an asked agent waits on, answered from here for its own thread. */
function Permission({ thread, wants }: { thread: ThreadSummary; wants: Wants }) {
  const team = useContext(TeamContext);
  /** The answer that was given, until the thread says it has moved on. */
  const [sent, setSent] = useState<string | null>(null);
  const answered = sent === wants.id;
  const answer = (choice: Answer) => {
    setSent(wants.id);
    team?.answer(thread.id, wants.id, choice);
  };
  const detail = wants.detail.split("\n").find((line) => line.trim()) ?? "";
  // An app on the computer is allowed for the asked thread, or for every thread: not once.
  const app = wants.app;
  const who = thread.asked?.name;
  return (
    <div className="team-request">
      <span className="team-wants" title={`${wants.title}\n${wants.detail}`}>
        {app && <AppTile name={app} />}
        <span className="words">{requestWords(wants, thread.agent)}</span>
        {detail && (app ? <span className="team-step">{detail}</span> : <code>{detail}</code>)}
      </span>
      <span className="team-answers">
        {/* While Ruddy has it, none of your answers is the one put forward. */}
        <button
          type="button"
          className={wants.with === "ruddy" ? "team-btn tap" : "team-btn primary tap"}
          title={app ? "For this thread" : undefined}
          disabled={answered}
          onClick={() => answer("once")}
        >
          {app ? (who ? `Allow for ${who}` : "Allow") : "Allow once"}
        </button>
        {wants.canAlways && (
          <button type="button" className="team-btn tap" title={app ? `Always allow ${app}` : "Always allow"} disabled={answered} onClick={() => answer("always")}>
            Always
          </button>
        )}
        <button type="button" className="team-btn tap" disabled={answered} onClick={() => answer("deny")}>
          Deny
        </button>
      </span>
    </div>
  );
}

/**
 * Where Ruddy asked an agent for a part of the work (candidate A of the Team mocks): a card
 * that says who was asked, for what, and where that stands now, read live from the asked
 * thread's summary. It stops that thread, answers what it waits on, and opens it.
 */
export function AskedCard({ item }: { item: AskedItem }) {
  const team = useContext(TeamContext);
  const thread = team?.threads[item.thread];

  // The thread was deleted: the card keeps what the conversation knows of it, and offers nothing.
  if (!team || !thread) {
    return (
      <article className="team-card" data-state="gone" aria-label={`${item.name}, ${agentName(item.agent)}, thread deleted`}>
        <div className="team-card-head">
          <AgentLogo agent={item.agent} size={16} />
          <strong>{item.name}</strong>
          <span className="who">{agentName(item.agent)}</span>
          <span className="grow" />
          <span className="team-state">Thread deleted</span>
        </div>
      </article>
    );
  }

  const state = askedState(thread);
  const name = thread.asked?.name ?? item.name;
  /** It works for this thread, not for the one this was forked from. */
  const mine = !thread.asked || thread.asked.by === team.owner;
  const model = thread.model ? (team.modelLabel(thread.agent, thread.model) ?? thread.model) : null;
  const briefed = thread.asked?.brief ?? "";
  const firstLine = briefed.split("\n").find((line) => line.trim()) ?? "";
  const shots = thread.shots ?? [];
  // What it asked in passing is open while it works on, and once it is done while it is with Ruddy.
  const passing = Boolean(thread.wants?.asyncAsk) && !thread.stopping && (state === "working" || state === "done");
  const wants = mine && (state === "waiting" || passing) ? (thread.wants ?? null) : null;
  const last = thread.asked?.last ?? null;
  // The answer to its last request stays while the turn it was asked in goes on.
  const trace = state === "working" && last && last.at >= (thread.since ?? 0) ? last : null;

  return (
    // Its count ticks each second and its step changes often: the tray over the box says what needs you.
    <article
      className="team-card"
      data-state={state}
      data-with={wants?.with}
      data-asks={(wants && passing && needsYou(thread)) || undefined}
      data-elsewhere={mine ? undefined : ""}
      aria-label={mine ? `${name}, ${agentName(thread.agent)}` : `${name}, ${agentName(thread.agent)}, works for the thread this was forked from`}
      aria-live="off"
    >
      <div className="team-card-head">
        <AgentLogo agent={thread.agent} size={16} />
        <strong>{name}</strong>
        <span className="who">
          {agentName(thread.agent)}
          {model && ` · ${model}`}
        </span>
        <span className="grow" />
        {!mine && (
          <span className="team-elsewhere" title="Works for the thread this was forked from">
            <Icon name="fork" small />
          </span>
        )}
        {wants && passing && (withRuddy(thread) ? <WithRuddy /> : <NeedsYou />)}
        {state === "working" && thread.asked?.restarting && thread.status === "idle" && <span className="team-state">Restarting</span>}
        {state === "working" && thread.status !== "idle" && <AtIt thread={thread} spoken />}
        {state === "done" && (
          <span className="team-state">
            <Icon name="check" small />
            Done{thread.took ? ` · ${elapsed(thread.took)}` : ""}
          </span>
        )}
        {state === "stopped" && (
          <span className="team-state" data-state={state} title={stoppedOn(thread)}>
            <Icon name="stop" small />
            Stopped
          </span>
        )}
        {state === "closed" && (
          <span className="team-state" data-state={state} title="Ruddy was closed while it worked">
            <Icon name="clock" small />
            Cut off
          </span>
        )}
        {state === "failed" && (
          <span className="team-state bad">
            <Icon name="alert" small />
            Failed
          </span>
        )}
        {state === "waiting" && (withRuddy(thread) ? <WithRuddy /> : <NeedsYou />)}
        {state === "working" && mine && <StopIt thread={thread} name={name} />}
        {state === "stopped" && mine && <ResumeIt thread={thread} name={name} />}
        <button type="button" className="team-open" aria-label={`Open ${name}`} onClick={() => team.open(thread.id)}>
          Open
          <Icon name="right" small />
        </button>
      </div>
      {firstLine && (
        <p className="team-brief" title={briefed}>
          {firstLine}
        </p>
      )}
      {trace && <Trace last={trace} />}
      {state === "working" && <div className="team-activity">{thread.now && <Now summary={thread.now} />}</div>}
      {state === "done" && shots.length > 0 && <Shots threadId={thread.id} name={name} agent={thread.agent} list={shots} />}
      {wants?.with === "left" && (
        <div className="team-left">
          <Logo cell={0.7} />
          Left to you
        </div>
      )}
      {wants && <Request thread={thread} wants={wants} />}
    </article>
  );
}

/** The agents Ruddy asked one after another, as a short stack of cards. */
export function AskedCards({ items }: { items: AskedItem[] }) {
  return (
    <div className="team-cards">
      {items.map((item) => (
        <AskedCard key={item.id} item={item} />
      ))}
    </div>
  );
}

const atWork = (thread: ThreadSummary) => askedState(thread) === "working" || thread.status === "waiting";

/** Whether an agent wants an answer, yours or Ruddy's. What it asked in passing is Ruddy's alone once it is done. One being stopped waits on nobody any more. */
const wantsAnswer = (thread: ThreadSummary) => !thread.stopping && (needsYou(thread) || withRuddy(thread));

/** How a finished agent stands in the strip's list, and the order its kinds come in: what went wrong first. */
const OVER: { state: AskedState; label: string; icon: IconName }[] = [
  { state: "failed", label: "Failed", icon: "alert" },
  { state: "stopped", label: "Stopped", icon: "stop" },
  { state: "closed", label: "Cut off", icon: "clock" },
  { state: "done", label: "Done", icon: "check" },
];

const firstLineOf = (text: string) => text.split("\n").find((line) => line.trim()) ?? "";

/** An agent at work, or one that wants an answer, as a row of the strip's list: where it stands, Stop and Open. */
function LiveRow({ thread, onOpen }: { thread: ThreadSummary; onOpen(): void }) {
  const team = useContext(TeamContext);
  const name = thread.asked?.name ?? thread.title;
  /** Only the thread that asked stops it and answers it. */
  const mine = thread.asked?.by === team?.owner;
  const asks = needsYou(thread) && !thread.stopping;
  /** Its turn is over, and a question of its is with Ruddy. */
  const over = !atWork(thread);
  const brief = thread.asked?.brief ?? "";
  return (
    <div className="team-row-box">
      <div className="team-row">
        <AgentLogo agent={thread.agent} size={16} />
        <strong title={name}>{name}</strong>
        {asks ? (
          <NeedsYou />
        ) : withRuddy(thread) && !thread.stopping ? (
          <WithRuddy />
        ) : thread.now ? (
          <Now summary={thread.now} />
        ) : (
          <span className="txt" title={brief}>
            {firstLineOf(brief)}
          </span>
        )}
        <span className="grow" />
        {over ? (
          <span className="team-state">
            <Icon name="check" small />
            Done
          </span>
        ) : (
          !asks && (thread.status === "idle" ? <span className="team-state">Restarting</span> : <AtIt thread={thread} />)
        )}
        {mine && !over && <StopIt thread={thread} name={name} />}
        <button type="button" className="team-open" aria-label={`Open ${name}`} onClick={onOpen}>
          <span className="word">Open</span>
          <Icon name="right" small />
        </button>
      </div>
      {asks && mine && thread.wants && <Request thread={thread} wants={thread.wants} />}
    </div>
  );
}

/** An agent whose turn is over, as one quiet line that opens its thread. One that was stopped has Resume too. */
function OverRow({ thread, onOpen }: { thread: ThreadSummary; onOpen(): void }) {
  const team = useContext(TeamContext);
  const state = askedState(thread);
  const over = OVER.find((one) => one.state === state);
  const name = thread.asked?.name ?? thread.title;
  const brief = thread.asked?.brief ?? "";
  const shots = thread.shots?.length ?? 0;
  if (state === "stopped" && thread.asked?.by === team?.owner) {
    return (
      <div className="team-row-box">
        <div className="team-row">
          <AgentLogo agent={thread.agent} size={16} />
          <strong title={name}>{name}</strong>
          <span className="txt" title={brief}>
            {firstLineOf(brief)}
          </span>
          <span className="grow" />
          <span className="team-state" data-state={state} title={stoppedOn(thread)}>
            <Icon name="stop" small />
            Stopped
          </span>
          <ResumeIt thread={thread} name={name} />
          <button type="button" className="team-open" aria-label={`Open ${name}`} onClick={onOpen}>
            <span className="word">Open</span>
            <Icon name="right" small />
          </button>
        </div>
      </div>
    );
  }
  return (
    <button type="button" className="team-row over" title={brief || undefined} onClick={onOpen}>
      <AgentLogo agent={thread.agent} size={16} />
      <strong>{name}</strong>
      <span className="txt">{firstLineOf(brief)}</span>
      {shots > 0 && <span className="shots">{pictures(shots)}</span>}
      {over && (
        <span className={state === "failed" ? "team-state bad" : "team-state"} data-state={state} title={state === "closed" ? "Ruddy was closed while it worked" : undefined}>
          <Icon name={over.icon} small />
          {over.label}
        </span>
      )}
      <Icon name="right" small />
    </button>
  );
}

/** The thread itself, at the head of the list: Stop and Resume here are its own, not its agents'. */
function ManagerRow({ thread }: { thread: ThreadSummary }) {
  const state = askedState(thread);
  const over = OVER.find((one) => one.state === state);
  return (
    <div className="team-row-box">
      <div className="team-row">
        <Logo cell={1} />
        <strong>Manager</strong>
        {state === "working" && thread.now ? (
          <Now summary={thread.now} />
        ) : (
          <span className="txt" title={thread.title}>
            {thread.title}
          </span>
        )}
        <span className="grow" />
        {state === "working" || state === "waiting" ? (
          <AtIt thread={thread} />
        ) : (
          <span className={state === "failed" ? "team-state bad" : "team-state"} data-state={state} title={stoppedOn(thread)}>
            {over && <Icon name={over.icon} small />}
            {over?.label}
          </span>
        )}
        {state === "stopped" && <ResumeIt thread={thread} name="the manager" how="resume-manager" />}
      </div>
    </div>
  );
}

/**
 * The tray over the box in a thread Ruddy leads: how many of the agents it asked are at work,
 * how many need you, and the one button that stops them all; once all are finished, how they
 * ended, until it is dismissed. Its pill opens the list of them over the chat, which stays where
 * it is (option C2 of mockups/team-strip). One of the family of strips for loops and goals (RunStrip.tsx).
 */
export function TeamStrip({ threadId }: { threadId: string }) {
  const team = useContext(TeamContext);
  const asked = team ? askedBy(team.threads, threadId) : [];
  // Each thread has its own strip, so neither its open list nor its dismissal goes along to another.
  return team && asked.length > 0 ? <Strip key={threadId} team={team} asked={asked} /> : null;
}

function Strip({ team, asked }: { team: TeamAccess; asked: ThreadSummary[] }) {
  const [open, setOpen] = useState(false);
  /** The agents and their endings as they stood when the summary was dismissed: it is back once they differ. */
  const [dismissed, setDismissed] = useState<string | null>(null);
  const wrap = useRef<HTMLDivElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const arrow = useRef<HTMLSpanElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const listId = useId();

  const close = useCallback(() => {
    // The focus goes back to the pill rather than out with the list.
    if (list.current?.contains(document.activeElement)) trigger.current?.focus({ preventScroll: true });
    setOpen(false);
  }, []);
  useDismiss(wrap, open, close);

  const busy = asked.filter(atWork);
  const working = busy.length > 0;
  // A question one of them ended with is no part of it: it is Ruddy's, and Ruddy done with it is no news to you.
  const stands = asked.map((thread) => `${thread.id}:${askedState(thread)}`).join(" ");
  // One sent back to work may end as it did before: the summary is news again all the same.
  useEffect(() => {
    if (working) setDismissed(null);
  }, [working]);

  // The tail stands under the pill's arrow, and the list keeps inside the thread, however either moves.
  useLayoutEffect(() => {
    const [box, pop] = [wrap.current, list.current];
    if (!open || !box || !pop) return;
    const main = box.closest(".conversation");
    const place = () => {
      const at = box.getBoundingClientRect();
      const tip = arrow.current?.getBoundingClientRect();
      if (tip && at.width > 0) {
        const x = tip.left + tip.width / 2 - at.left - 2;
        pop.style.setProperty("--tail", `${Math.round(Math.min(Math.max(x, 22), at.width - 26))}px`);
      }
      // What is left over the strip, less the list's head, its lines and the gaps round it.
      if (main) pop.style.setProperty("--room", `${Math.max(96, Math.floor(at.top - main.getBoundingClientRect().top - 58))}px`);
    };
    place();
    const watch = new ResizeObserver(place);
    for (const part of [box, trigger.current, box.closest(".foot"), main]) if (part) watch.observe(part);
    return () => watch.disconnect();
  }, [open]);

  if (!working && dismissed === stands) return null;

  // Those that are done count too while a question of theirs is with Ruddy, never as needing you.
  const asking = asked.filter((thread) => wantsAnswer(thread) && needsYou(thread));
  const held = asked.filter((thread) => wantsAnswer(thread) && withRuddy(thread)).length;
  /** The rows that are more than a quiet line: at work, or wanting an answer. */
  const live = [...asking, ...asked.filter((thread) => !asking.includes(thread) && (atWork(thread) || wantsAnswer(thread)))];
  const stoppable = busy.filter((thread) => thread.asked?.by === team.owner);
  const over = OVER.map((kind) => ({ ...kind, threads: asked.filter((thread) => askedState(thread) === kind.state) })).filter((kind) => kind.threads.length > 0);
  const stopped = asked.filter((thread) => askedState(thread) === "stopped").length;
  const finished = asked.length - busy.length - stopped;
  const manager = team.owner === null ? undefined : team.threads[team.owner];
  /** All of them have been asked to end their turns: pressed again, Stop forces it. */
  const forces = stoppable.length > 0 && stoppable.every((thread) => thread.stopping);
  const openThread = (id: string) => {
    setOpen(false);
    team.open(id);
  };
  return (
    <div className={open ? "run-strips team-up open" : "run-strips team-up"} ref={wrap}>
      <div className={working ? "run-strip team-strip" : "run-strip team-strip over"} role="status">
        <svg className="cmd-i" viewBox="0 0 24 24" aria-hidden="true">
          <circle cx="9" cy="8" r="3.2" />
          <path d="M3 19c.6-3.2 3-5 6-5s5.4 1.800 6 5" />
          <path d="M16 5.200a3.200 3.200 0 0 1 0 5.600M18 14.500c1.700.7 2.700 2.300 3 4.500" />
        </svg>
        <strong>Swarm</strong>
        <span className="team-strip-sep" aria-hidden="true">
          ·
        </span>
        <button
          ref={trigger}
          type="button"
          className="team-pill"
          aria-haspopup="dialog"
          aria-expanded={open}
          aria-controls={open ? listId : undefined}
          title={open ? "Close" : "Show the agents"}
          onClick={() => (open ? close() : setOpen(true))}
        >
          {working ? (
            <>
              <span className="dot good live" aria-hidden="true" />
              <span className="words">{busy.length === asked.length ? `${busy.length} working` : `${busy.length} of ${asked.length} working`}</span>
            </>
          ) : (
            <span className="words">
              {over
                .filter((kind) => kind.state === "done")
                .concat(over.filter((kind) => kind.state !== "done"))
                .map((kind, index) => (
                  <Fragment key={kind.state}>
                    {index > 0 && " · "}
                    <span className={kind.state === "failed" ? "bad" : undefined}>
                      {kind.threads.length} {kind.label.toLowerCase()}
                    </span>
                  </Fragment>
                ))}
            </span>
          )}
          <span className="arrow" ref={arrow}>
            <Icon name={open ? "down" : "up"} small />
          </span>
        </button>
        {asking.length > 0 && <NeedsYou count={asking.length} />}
        {held > 0 && <WithRuddy count={held} />}
        <span className="grow" />
        {stoppable.length > 0 && (
          <button
            type="button"
            className="run-act tap"
            title={forces ? "Ends them at once" : stoppable.length === 1 ? "Stops the agent that is at work or waiting" : `Stops the ${stoppable.length} agents that are at work or waiting`}
            onClick={() => stoppable.forEach((thread) => team.stop(thread.id))}
          >
            {forces ? "Force stop" : stoppable.length === 1 ? "Stop" : `Stop ${stoppable.length}`}
          </button>
        )}
        {!working && (
          <button
            type="button"
            className="team-x"
            aria-label="Dismiss"
            title="Hide until an agent starts"
            onClick={() => {
              setOpen(false);
              setDismissed(stands);
            }}
          >
            <Icon name="close" small />
          </button>
        )}
      </div>
      {open && (
        // Beside the strip, not in it: the strip is read out as it changes, and the times here change each second.
        <div className="team-pop" id={listId} ref={list} role="dialog" aria-label="Agents">
          <div className="team-pop-head">
            <span>{[working && `${busy.length} active`, stopped > 0 && `${stopped} stopped`, finished > 0 && `${finished} finished`].filter(Boolean).join(" · ")}</span>
            <span className="grow" />
            <button type="button" className="team-x" aria-label="Close" title="Close (Esc)" onClick={close}>
              <Icon name="close" small />
            </button>
          </div>
          <div className="team-pop-list">
            {manager && (
              <>
                <ManagerRow thread={manager} />
                <div className="cut" />
              </>
            )}
            {live.map((thread) => (
              <LiveRow key={thread.id} thread={thread} onOpen={() => openThread(thread.id)} />
            ))}
            {live.length > 0 && asked.length > live.length && <div className="cut" />}
            {over
              .flatMap((kind) => kind.threads)
              .filter((thread) => !live.includes(thread))
              .map((thread) => (
                <OverRow key={thread.id} thread={thread} onOpen={() => openThread(thread.id)} />
              ))}
          </div>
        </div>
      )}
    </div>
  );
}

const ENDINGS: Record<AskedState, string> = {
  done: "finished",
  failed: "failed",
  stopped: "stopped",
  closed: "cut off",
  // A report comes when a turn ends; a thread at work again has been asked for more since.
  working: "finished",
  waiting: "finished",
};

/** How a report says its agent's turn ended, in its own first line: that does not change afterwards. */
function endingIn(text: string, name: string | null): string | null {
  if (!name) return null;
  const at = text.indexOf(`[Report from ${name}, on `);
  if (at < 0) return null;
  const close = text.indexOf("]", at);
  const found = /: (finished|failed|stopped|cut off)\b/.exec(close < 0 ? text.slice(at) : text.slice(at, close));
  return found ? found[1] : null;
}

/** Where the message tells Ruddy that this agent asks to be allowed a step, or asks a question. -1 where it does not. */
function asksAt(text: string, name: string | null): number {
  if (name === null) return -1;
  const at = text.indexOf(`[Request from ${name}, on `);
  return at < 0 ? text.indexOf(`[Question from ${name}, on `) : at;
}

/** A question's number and its label, which Ruddy is given before its words: "1. [Database] ". */
const QUESTION_LABEL = /^(?:\d+\. )?(?:\[[^\]]*\] )?/;

/** What the agent asks for, from the request or the question Ruddy was sent: the first line under its heading. */
function askedFor(text: string, name: string | null): string | null {
  const at = asksAt(text, name);
  if (at < 0) return null;
  const line = text
    .slice(at)
    .split("\n")
    .slice(1)
    .find((one) => one.trim());
  if (text.startsWith("[Question", at)) return line?.replace(QUESTION_LABEL, "").trim() || null;
  return line && !line.startsWith("Answer with the command:") && !line.startsWith("[") ? line.trim() : null;
}

/**
 * What Ruddy was sent as a message about the agents it asked: the report of one that
 * finished, the request of one that asks to be allowed a step, or the question of one that has
 * one. One quiet line for each.
 * The words are Ruddy's to read; they open under the lines when asked for.
 */
export function TeamReport({ item }: { item: UserItem }) {
  const team = useContext(TeamContext);
  const [open, setOpen] = useState(false);
  const date = new Date(item.at);
  const lines = (item.about ?? []).map((id) => {
    const thread = team?.threads[id];
    const known = team?.named[id];
    const name = thread?.asked?.name ?? known?.name ?? null;
    const ended = endingIn(item.text, name);
    return {
      id,
      name,
      agent: thread?.agent ?? known?.agent ?? null,
      // A request says so. A report says how the turn ended in its own word; one from before
      // it said so goes by how the thread stands. One can come with a question left open.
      ending: asksAt(item.text, name) >= 0 ? (ended ? `${ended} and asks` : "asks") : (ended ?? (thread ? ENDINGS[askedState(thread)] : "finished")),
      what: askedFor(item.text, name),
    };
  });
  // A report that names no thread still says it came.
  if (lines.length === 0) lines.push({ id: item.id, name: null, agent: null, ending: "finished", what: null });
  const said = open ? "Hide what Ruddy was told" : "Show what Ruddy was told";
  return (
    <div className="team-report">
      {lines.map((line, index) => (
        <div key={line.id} className="team-report-line">
          {line.agent && <AgentLogo agent={line.agent} size={14} />}
          <span>
            <strong>{line.name ?? "An agent"}</strong> {line.ending}
          </span>
          {line.what && <code title={line.what}>{line.what}</code>}
          <time dateTime={date.toISOString()} title={date.toLocaleString()}>
            {clock(item.at)}
          </time>
          {index === lines.length - 1 && item.text && (
            <button type="button" className="mini team-report-more" aria-expanded={open} aria-label={said} title={said} onClick={() => setOpen(!open)}>
              <Icon name="more" small />
            </button>
          )}
        </div>
      ))}
      {open && <p className="team-report-text">{item.text}</p>}
    </div>
  );
}

/** What a pill says of an agent's change: "Opus 5.5 · Max", "Codex off", "+ writes tests". */
function changeWords(group: NoteGroup): string {
  const first = group.changes[0];
  if (first?.kind === "off") return `${group.name} off`;
  if (first?.kind === "on" && group.changes.length === 1) return `${group.name} on`;
  const model = group.changes.find((one) => one.kind === "model");
  return model ? model.text : group.changes.map((one) => one.said).join(", ");
}

/**
 * A change of the team made while Ruddy worked (`by: "change"`): one quiet line, a pill per agent
 * changed, and whether Ruddy has read it. It is in force from the start, read or not.
 */
export function TeamChange({ item }: { item: UserItem }) {
  const note = useMemo(() => readNote(item.teamNote ?? []), [item.teamNote]);
  const [open, setOpen] = useState(false);
  const said = open ? "Hide what Ruddy was told" : "Show what Ruddy was told";
  const state =
    item.followUp === "queued" || item.followUp === "held" ? "in force now · Ruddy reads it after this step" : item.followUp === "notSent" ? "in force" : "Ruddy has read it";
  return (
    <div className="team-change">
      <div className="team-change-line" role="status">
        <svg className="cmd-i" viewBox="0 0 24 24" aria-hidden="true">
          <circle cx="9" cy="8" r="3.2" />
          <path d="M3 19c.6-3.2 3-5 6-5s5.4 1.800 6 5" />
          <path d="M16 5.200a3.200 3.200 0 0 1 0 5.600M18 14.500c1.700.7 2.700 2.300 3 4.500" />
        </svg>
        <strong>You changed the swarm</strong>
        {note.groups.map((group) => (
          <span key={group.id} className="team-change-pill" title={`${group.name}: ${group.changes.map((one) => one.said).join(", ")}`}>
            <NoteMark id={group.id} />
            <span className="team-change-words">{changeWords(group)}</span>
          </span>
        ))}
        <span className="team-change-state" data-read={!item.followUp || undefined}>
          {state}
        </span>
        {item.text && (
          <button type="button" className="mini team-report-more" aria-expanded={open} aria-label={said} title={said} onClick={() => setOpen(!open)}>
            <Icon name="more" small />
          </button>
        )}
      </div>
      {open && <p className="team-report-text">{item.text}</p>}
    </div>
  );
}

/** Over a message Ruddy wrote: the brief an asked agent's thread begins with. */
export function ByRuddy() {
  return (
    <span className="by-ruddy">
      <Logo cell={1} />
      Ruddy
    </span>
  );
}

/** An agent's mark in a team note, or Ruddy's duck for its own instructions. */
function NoteMark({ id }: { id: string }) {
  return id === "ruddy" ? <Logo cell={1} /> : <AgentLogo agent={id} size={14} />;
}

/**
 * Under a message whose team was not the usual one: that team (for its turn, the thread, or always).
 * A message that keeps the whole team shows it, each change marked; an older one, its changes alone.
 * One line holds each agent's mark and an icon apiece; it opens to them in words.
 */
export function TurnNotes({ notes, shown }: { notes: string[]; shown?: TeamShown[] }) {
  const note = useMemo(() => readNote(notes), [notes]);
  const whole = useMemo(() => (shown?.length ? readWhole(shown, notes) : null), [shown, notes]);
  const [open, setOpen] = useState(false);
  const listId = useId();
  if (note.count === 0) return null;
  if (whole) return <WholeTeamNote whole={whole} open={open} onOpen={setOpen} listId={listId} />;
  const label = `Swarm changes · ${SCOPE_LABEL[note.scope]}`;
  const count = note.count === 1 ? "1 change" : `${note.count} changes`;
  const tip = note.groups.map((group) => `${group.name}: ${group.changes.map((one) => one.said).join(", ")}`).join("\n");
  return (
    <div className="turn-notes">
      <div className="turn-notes-line">
        <span className="turn-notes-scope">{label}</span>
        <button
          type="button"
          className="turn-notes-button"
          aria-expanded={open}
          aria-controls={open ? listId : undefined}
          aria-label={`${label}, ${count}`}
          title={open ? undefined : tip}
          onClick={() => setOpen(!open)}
        >
          {note.groups.map((group) => (
            <span key={group.id} className="turn-notes-agent" data-off={group.changes[0]?.kind === "off" || undefined}>
              <NoteMark id={group.id} />
              {group.changes.map((one, index) => (
                <span key={index} className="turn-tile" data-look={one.look} title={`${group.name}: ${one.said}`}>
                  <CapIcon name={one.icon} />
                </span>
              ))}
            </span>
          ))}
          <Icon name="down" small />
        </button>
      </div>
      {open && (
        <div id={listId} className="turn-notes-list" role="list" aria-label={label}>
          {note.groups.map((group) => (
            <div key={group.id} className="turn-notes-row" role="listitem" data-off={group.changes[0]?.kind === "off" || undefined}>
              <span className="turn-notes-name">
                <NoteMark id={group.id} />
                <span>{group.name}</span>
              </span>
              <span className="turn-notes-chips">
                {group.changes.map((one, index) => (
                  <span key={index} className="turn-chip" data-look={one.look} data-kind={one.kind} title={`${group.name}: ${one.said}`}>
                    <CapIcon name={one.icon} />
                    {one.kind === "add" && <span className="sr-only">Added </span>}
                    {one.kind === "drop" && <span className="sr-only">Removed </span>}
                    <span className="turn-chip-text">{one.text}</span>
                    {one.kind === "words" && <span className="sr-only"> edited</span>}
                  </span>
                ))}
              </span>
            </div>
          ))}
        </div>
      )}
    </div>
  );
}

/** What an agent was asked for, in a few words: "writes code, makes pictures", or "not asked". */
function askedWords(group: WholeNote["groups"][number]): string {
  if (!group.asked) return group.turned ? "not asked, usually asked" : "not asked";
  const now = group.chips.filter((one) => one.kind !== "drop" && one.kind !== "words").map((one) => one.text);
  return now.length ? now.join(", ") : "asked";
}

/** The whole team on a message: who was asked and for what, a faded mark for who was not, a dot on each change. */
function WholeTeamNote({ whole, open, onOpen, listId }: { whole: WholeNote; open: boolean; onOpen(open: boolean): void; listId: string }) {
  const label = SCOPE_LABEL[whole.scope];
  const count = whole.count === 1 ? "1 change" : `${whole.count} changes`;
  const agents = whole.groups.filter((group) => group.id !== "ruddy");
  const said = agents.map((group) => `${group.name}: ${askedWords(group)}`);
  return (
    <div className="turn-notes" data-whole>
      <div className="turn-notes-line">
        <span className="turn-notes-scope">{label}</span>
        <button
          type="button"
          className="turn-notes-button"
          aria-expanded={open}
          aria-controls={open ? listId : undefined}
          aria-label={`Swarm for ${label.toLowerCase()}: ${said.join("; ")}. ${count}`}
          title={open ? undefined : said.join("\n")}
          onClick={() => onOpen(!open)}
        >
          {whole.groups.map((group) => (
            <span key={group.id} className="turn-notes-agent" data-off={!group.asked || undefined}>
              <span className="turn-notes-mark">
                <NoteMark id={group.id} />
                {group.turned && <span className="turn-dot" />}
              </span>
              {/* Not asked: its mark alone. */}
              {group.asked &&
                group.chips.map((one, index) => (
                  <span key={index} className="turn-tile" data-look={one.look} title={`${group.name}: ${chipSaid(one)}`}>
                    <CapIcon name={one.icon} />
                    {one.changed && <span className="turn-dot" />}
                  </span>
                ))}
            </span>
          ))}
          <Icon name="down" small />
        </button>
      </div>
      {open && (
        <div id={listId} className="turn-notes-list" role="list" aria-label={`Swarm for ${label.toLowerCase()}`}>
          {whole.groups.map((group) => (
            <div key={group.id} className="turn-notes-row" role="listitem" data-off={!group.asked || undefined}>
              <span className="turn-notes-name">
                <NoteMark id={group.id} />
                <span>{group.name}</span>
              </span>
              <span className="turn-notes-chips">
                {group.chips.map((one, index) => (
                  <span
                    key={index}
                    className="turn-chip"
                    data-look={one.look}
                    data-kind={one.kind}
                    title={`${group.name}: ${chipSaid(one)}`}
                  >
                    <CapIcon name={one.icon} />
                    {one.kind === "drop" && <span className="sr-only">Removed </span>}
                    <span className="turn-chip-text">{one.text}</span>
                    {one.kind === "words" && <span className="sr-only"> edited</span>}
                    {one.changed && (
                      <>
                        <span className="turn-dot" />
                        <span className="sr-only">, changed</span>
                      </>
                    )}
                  </span>
                ))}
              </span>
            </div>
          ))}
        </div>
      )}
    </div>
  );
}
