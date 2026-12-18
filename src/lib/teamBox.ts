import { createContext } from "react";
import type { ForWorker, TeamSetup } from "./team";
import type { Team } from "./types";

/**
 * Ruddy's manager and workers, as the box holds them for the next message: the model picker's Ruddy
 * tab shows and changes them (candidate A of the manager mocks). Null where a message can take no
 * team, as in a fork being written.
 */
export interface TeamBox {
  setup: TeamSetup;
  /** The team as it was changed here. Null while it is the one in force. */
  draft: Team | null;
  /** What was changed is for the next message only. */
  once: boolean;
  /** The words in the box, which Assemble reads. */
  message?: string;
  onDraft(team: Team | null): void;
  onOnce(once: boolean): void;
  /** While Ruddy works: puts what was changed in force now, and the box is back to the team in force. */
  onApply?(workers: ForWorker[]): Promise<boolean>;
}

export const TeamBoxContext = createContext<TeamBox | null>(null);
