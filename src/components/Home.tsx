import type { ReactNode } from "react";
import type { Command } from "../lib/commands";
import { newDraft } from "../lib/drafts";
import { plain } from "../lib/format";
import { needsYou } from "../lib/team";
import type { Attachment, How, Project, ThreadSummary } from "../lib/types";
import { Composer } from "./Composer";
import { Logo } from "./Logo";

interface Props {
  project: Project;
  /** This project's threads, newest first. */
  threads: ThreadSummary[];
  /** False until an agent is installed, signed in and switched on. */
  ready: boolean;
  /** What to do first, when not ready: "Sign in to Claude Code to start". */
  blocked?: string;
  error: ReactNode;
  /** The model, thinking and mode pickers for the composer. */
  controls: ReactNode;
  /** Given when the new thread is Ruddy's to lead: the team it may ask, for the composer's Team button. */
  teamSetup?: import("../lib/team").TeamSetup | null;
  onOpen(threadId: string): void;
  /** Starts a new thread with the message. */
  onSend(text: string, attachments: Attachment[], how?: How): Promise<boolean>;
  /** What "/" lists in the composer, and the agent it names. */
  commands?: Command[];
  agentName?: string;
  /** A card to show over the composer: the status or the usage that was asked for. */
  card?: ReactNode;
}

/**
 * A project's home (layout A), where new threads start, as on Claude Code's
 * new session page: the duck asks what is next, and the threads waiting on you
 * sit underneath. Every thread is in the projects column, under the project.
 */
export function Home({ project, threads, ready, blocked, error, controls, teamSetup, onOpen, onSend, commands, agentName, card }: Props) {
  const waiting = threads.filter(needsYou);
  return (
    <main className="col main home">
      <div className="scroll">
        <div className="home-lane">
          <div className="greet">
            <Logo />
            <h1>What’s next in {project.name}?</h1>
          </div>
          {error}
          {card}
          <Composer
            // Each project's new thread has its own box, with what was typed in it and not sent.
            key={project.id}
            draftKey={newDraft(project.id)}
            label={ready ? `Ask anything in ${project.name}` : (blocked ?? "Sign in to Claude Code to start")}
            disabled={!ready}
            controls={controls}
            teamSetup={teamSetup}
            projectPath={project.path}
            onSend={(text, attachments, _inFork, how) => onSend(text, attachments, how)}
            commands={commands}
            agentName={agentName}
          />
          {waiting.length > 0 && (
            <section className="home-waiting" aria-label="Waiting on you">
              <h2 className="label">Waiting on you</h2>
              {waiting.map((thread) => (
                <button key={thread.id} type="button" className="wait-card" onClick={() => onOpen(thread.id)}>
                  <span className="dot bad live" aria-hidden="true" />
                  <span className="words">
                    <span className="title">{thread.title}</span>
                    <span className="preview">{plain(thread.preview) || "Waiting on you"}</span>
                  </span>
                  <span className="open" aria-hidden="true">
                    Open
                  </span>
                </button>
              ))}
            </section>
          )}
        </div>
      </div>
    </main>
  );
}
