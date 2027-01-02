import { Activity, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { UIEvent } from "react";
import { CardHead } from "./components/CardHead";
import { PaneButton } from "./components/PaneButton";
import type { OpenThread } from "./components/CardHead";
import { Home } from "./components/Home";
import { Start } from "./components/Start";
import { Icon } from "./components/Icon";
import { MediaLightboxHost } from "./components/MediaLightbox";
import { ModelPicker } from "./components/ModelPicker";
import { ModeButton } from "./components/ModeButton";
import { PagePane } from "./components/PagePane";
import { ReviewPanel } from "./components/ReviewPanel";
import type { CommitTo } from "./components/ReviewPanel";
import type { RowAction } from "./components/RowMenu";
import { NEW_FILES_AT_ONCE } from "./lib/diff";
import { spanCounts, spanPicked, spanShown } from "./lib/gallery";
import { pausedBy, stoppedAt, toTurns } from "./lib/turns";
import { ReportCard } from "./components/RunStrip";
import { ContextCard, ContextRing, autoWindowOf } from "./components/ContextMeter";
import type { ReportAsked } from "./components/RunStrip";
import { copy } from "./components/CopyButton";
import { Settings } from "./components/Settings";
import type { SettingsPage } from "./lib/settingsPages";
import { EdgeStrip } from "./components/ResizeHandle";
import type { Showing } from "./components/ResizeHandle";
import { SavedLine } from "./components/SavedLine";
import { SidePane, sideTip } from "./components/SidePane";
import { Sidebar } from "./components/Sidebar";
import { TitleBar } from "./components/TitleBar";
import type { SideMark } from "./components/Sidebar";
import { ThreadView } from "./components/ThreadView";
import { storeOff, storedOff } from "./lib/agents";
import { buildCommands, commandWords, withProjectCommands } from "./lib/commands";
import { ownStatus } from "./lib/report";
import { canCompact, contextOf, tokensShort } from "./lib/context";
import { discardDraft, flushDrafts, getDraft, loadDrafts, restoreDraft, threadDraft } from "./lib/drafts";
import { api, inApp, onAgentChanged, openLink } from "./lib/api";
import { showSidebarInMenu } from "./lib/chrome";
import { AGENT_NAMES, isBusy } from "./lib/format";
import { askedPicksMended, keepLevel, levelFor, markAskedPicksMended, storeHomePicks, storeThreadPicks, storedHomePicks, storedThreadPicks, threadOptions } from "./lib/keep";
import type { Kept } from "./lib/keep";
import {
  NOTHING_PICKED,
  fit,
  forgetListed,
  keepListed,
  listedBefore,
  lists,
  modelName,
  storeAgent,
  storeOptions,
  storeRuddy,
  storedAgent,
  storedOptions,
  storedRuddy,
} from "./lib/options";
import { useMotion } from "./lib/motion";
import { isNative, isPreview, newestPublished, onShowPage, pagesOf, setShowing, showPage, withPreview } from "./lib/pages";
import type { PageTarget } from "./lib/pages";
import { NARROW, REVIEW as REVIEW_PANEL, SIDEBAR as SIDEBAR_PANEL } from "./lib/panels";
import { usePhone } from "./lib/phone";
import { onPiChanged, openPiProviders } from "./lib/pi";
import { onSignInDone } from "./lib/signin";
import { answering, asMessage, canAnswerAside, unseen, useSideChats, useSideSeen } from "./lib/side";
import { asProjectTeam, askable, atWorkFor, ownTeam, resolvedTeam, withRuddy } from "./lib/team";
import type { TeamSetup } from "./lib/team";
import { useTheme } from "./lib/theme";
import { onCliUpdateDone, setCliBusy, setUpdateBusy, startCliUpdateChecks, startUpdateChecks } from "./lib/updates";
import { UpdateDot } from "./components/Updates";
import { UsagePopover, useUsage } from "./components/UsageLine";
import type { How } from "./lib/types";
import type {
  AgentOptions,
  AgentStatus,
  Answer,
  Attachment,
  CommandOption,
  Project,
  ReportKind,
  Review,
  RunOptions,
  Saved,
  Team,
  TeamWords,
  Thread,
  ThreadSummary,
} from "./lib/types";
import { isMac, keys, menuKeyOf } from "./lib/platform";
import { prefs } from "./lib/prefs";
import { kindAt, knowUsual, setKindAt } from "./lib/assemble";
import "./seam.css";
import "./edges.css";
import { ThreadConfirmDialog, expandWithAsked } from "./components/ThreadConfirmDialog";
import type { ThreadConfirm } from "./components/ThreadConfirmDialog";
import { keepTeamDraft, teamDrafts } from "./lib/teamDrafts";

const LAST_PROJECT = "ruddy:last-project";
const SIDEBAR = "ruddy:sidebar";
const REVIEW = "ruddy:review";

/** How Ruddy sets where a thread's agent compacts by itself: Codex, Pi, Grok Build, or Antigravity. */
function setPointOf(agent: string | null) {
  if (agent === "codex") return api.setCodexAutoCompact;
  if (agent === "pi") return api.setPiAutoCompact;
  return agent === "grok" ? api.setGrokAutoCompact : api.setAgyAutoCompact;
}

function remembered(): string | null {
  try {
    return prefs.getItem(LAST_PROJECT);
  } catch {
    return null;
  }
}

/** A remembered on/off switch, or `fallback` if there is none. */
function rememberedSwitch(key: string, fallback: boolean): boolean {
  try {
    const saved = prefs.getItem(key);
    return saved === null ? fallback : saved === "on";
  } catch {
    return fallback;
  }
}

function rememberSwitch(key: string, on: boolean) {
  try {
    prefs.setItem(key, on ? "on" : "off");
  } catch {
    // Remembering is a nicety; the switch still works for this run.
  }
}

/** A screen you can go back or forward to: a project's home, or one of its threads. */
interface Place {
  projectId: string;
  threadId: string | null;
}

interface History {
  places: Place[];
  at: number;
}

function message(error: unknown): string {
  if (typeof error === "string") return error;
  if (error instanceof Error) return error.message;
  return "Something went wrong.";
}

function byId(threads: ThreadSummary[]): Record<string, ThreadSummary> {
  return Object.fromEntries(threads.map((t) => [t.id, t]));
}

/** Every agent Ruddy knows, in the order it lists them. */
const AGENT_IDS = Object.keys(AGENT_NAMES);

/** The agents with what one of them said now, in their order. The same list where it said nothing new. */
function withStatus(agents: AgentStatus[] | null, status: AgentStatus): AgentStatus[] {
  const before = agents?.find((a) => a.id === status.id);
  if (agents && JSON.stringify(before) === JSON.stringify(status)) return agents;
  const place = (a: AgentStatus) => (AGENT_IDS.includes(a.id) ? AGENT_IDS.indexOf(a.id) : AGENT_IDS.length);
  return [...(agents ?? []).filter((a) => a !== before), status].sort((a, b) => place(a) - place(b));
}

/** Takes one agent's entry out of what is kept by agent. */
function without<T>(agent: string): (all: Record<string, T>) => Record<string, T> {
  return (all) => {
    if (!(agent in all)) return all;
    const { [agent]: _gone, ...left } = all;
    return left;
  };
}

export default function App() {
  /** Windows, where Ruddy draws the window's buttons itself (TitleBar.tsx). chrome.ts marks it before the first render. */
  const ownTitlebar = document.documentElement.dataset.titlebar === "own";
  const [projects, setProjects] = useState<Project[]>([]);
  const [summaries, setSummaries] = useState<Record<string, ThreadSummary>>({});
  const [agents, setAgents] = useState<AgentStatus[] | null>(null);
  /**
   * When the agents last said who is signed in, and whether they are being asked now, as they are from
   * the start. Until the first check is done, `agents` has only those that have answered it.
   */
  const [checkedAt, setCheckedAt] = useState<number | null>(null);
  const [checking, setChecking] = useState(true);
  /** Agents switched off in Settings: they stay out of the model picker. */
  const [agentsOff, setAgentsOff] = useState<string[]>(storedOff);
  /** Settings takes the card, in place of the project's home or a thread. */
  const [settingsOpen, setSettingsOpen] = useState(false);
  /** The page of Settings on show. It stays as it was left, unless Settings is opened at a page. */
  const [settingsPage, setSettingsPage] = useState<SettingsPage>("agents");
  /**
   * What the pickers can offer for each agent: what it listed last, from before this launch until it
   * has listed it again. Null for one that did not answer.
   */
  const [offered, setOffered] = useState<Record<string, AgentOptions | null>>(() =>
    Object.fromEntries(Object.entries(listedBefore()).map(([agent, last]) => [agent, last.options])),
  );
  /** The agents that have listed it since this launch, and those that are asked for it now. */
  const [answered, setAnswered] = useState<Record<string, boolean>>({});
  const [loadingOptions, setLoadingOptions] = useState<Record<string, boolean>>({});
  /** The commands each agent has in each project, by `agent project`, for the ones that were on screen. */
  const [projectCommands, setProjectCommands] = useState<Record<string, CommandOption[]>>({});
  /** Each agent's model, thinking level and mode for the next message, in any project. */
  const [picks, setPicks] = useState<Record<string, RunOptions>>(() =>
    Object.fromEntries(
      AGENT_IDS.map((agent) => {
        const last = storedOptions(agent);
        const theirs = offered[agent];
        // Where the list from before this launch lacks the model, the agent may still offer it: it says so soon.
        return [agent, lists(theirs, last.model) ? fit(last, theirs) : last];
      }),
    ),
  );
  /** The agent whose model was picked last. A new thread starts on it. */
  const [agentPicked, setAgentPicked] = useState<string>(storedAgent);
  /** Whether that model was picked for Ruddy to lead with. A new thread starts the same way. */
  const [ruddyPicked, setRuddyPicked] = useState<boolean>(storedRuddy);
  /** Each thread's own model, level, speed and mode, by thread id: a thread keeps what it was given. */
  const [threadPicks, setThreadPicks] = useState<Record<string, Kept>>(storedThreadPicks);
  /** Where a pick was made at a project's home since its newest thread began: that thread's id, by project. */
  const [homePicked, setHomePicked] = useState<Record<string, string>>(storedHomePicks);
  /** The usual team, as Settings has it, and Ruddy's usual words. Null until they have loaded. */
  const [team, setTeam] = useState<Team | null>(null);
  /** The projects with a usual team of their own, by project id. */
  const [projectTeams, setProjectTeams] = useState<Record<string, Team>>({});
  /** The team a new thread in a project starts from, its newest thread's own, as the app last said. */
  const [carried, setCarried] = useState<{ project: string; team: Team | null } | null>(null);
  const [teamWords, setTeamWords] = useState<TeamWords | null>(null);
  /** A model picked to start a separate thread, on another agent or as a lead from a worker thread. */
  const [elsewhere, setElsewhere] = useState<{ threadId: string; agent: string; ruddy: boolean } | null>(null);
  /** A fork that is being written: what it would start with, shown in its thread's place until it is sent. */
  const [forkDraft, setForkDraft] = useState<{
    parentId: string;
    at: string | null;
    thread: Thread;
    text: string;
    attachments: Attachment[];
  } | null>(null);
  const [theme, toggleTheme, themeChoice, chooseTheme] = useTheme();
  const [, motionChoice, chooseMotion, systemMotion] = useMotion();
  const [loaded, setLoaded] = useState(false);
  const [projectId, setProjectId] = useState<string | null>(null);
  /** The open thread, or null for the project's home. */
  const [threadId, setThreadId] = useState<string | null>(null);
  const [thread, setThread] = useState<Thread | null>(null);
  const [review, setReview] = useState<Review | null>(null);
  // On a narrow window the review covers the conversation, so it starts closed there.
  const [reviewOpen, setReviewOpen] = useState(
    () => !window.matchMedia(NARROW).matches && rememberedSwitch(REVIEW, true),
  );
  /** The window is narrow: the right pane lies over the conversation instead of beside it. */
  const [narrow, setNarrow] = useState(() => window.matchMedia(NARROW).matches);
  useEffect(() => {
    const query = window.matchMedia(NARROW);
    const update = () => setNarrow(query.matches);
    update();
    query.addEventListener("change", update);
    return () => query.removeEventListener("change", update);
  }, []);
  /** While a drag takes the right pane away or brings it back: whether it shows. Null otherwise. */
  const [reviewDrag, setReviewDrag] = useState<boolean | null>(null);
  const [sidebarOpen, setSidebarOpen] = useState(() => rememberedSwitch(SIDEBAR, true));
  /** While a drag takes the sidebar away or brings it back: whether it shows. Null otherwise. */
  const [sidebarDrag, setSidebarDrag] = useState<boolean | null>(null);
  /**
   * The sidebar button takes the keys with it where it moves between the sidebar and the card (Windows).
   * After a click it does not: the focus would hold its tooltip open.
   */
  const sideToggleHeld = useRef(false);
  const sideToggleRef = useCallback((button: HTMLButtonElement | null) => {
    if (sideToggleHeld.current) button?.focus();
    return () => {
      sideToggleHeld.current = button !== null && button.matches(":focus-visible");
    };
  }, []);
  /** The review covers the whole card, with the files beside the changes. */
  const [reviewWide, setReviewWide] = useState(false);
  /** Where Page is selected. Elsewhere the pane shows Review (or the thread's side chat). */
  const [pageAt, setPageAt] = useState<Place | null>(null);
  /**
   * The threads whose side chat the right pane shows, in place of the tab above, as mock A has
   * it: the side chat goes with its thread, and comes back with it. It opens the pane by itself,
   * so other threads keep the pane as it was; closing it closes the pane.
   */
  const [sideOn, setSideOn] = useState<ReadonlySet<string>>(() => new Set());
  /** What had the keys before the side chat opened, to give them back when it closes. */
  const sideBack = useRef<Element | null>(null);
  /** Every thread's side chat (side.rs), and when each was last on screen. */
  const [sideChats, putSide] = useSideChats();
  const [sideSeen, markSideSeen] = useSideSeen();
  /** Bumped when the side chat is opened on purpose, so its box takes the keys. */
  const [sideFocus, setSideFocus] = useState(0);
  const [page, setPage] = useState<PageTarget | null>(null);
  /** The files opened in the Page tab, by thread, newest first. They stay in its picker while Ruddy runs. */
  const [opened, setOpened] = useState<Record<string, PageTarget[]>>({});
  /** The project whose review waits, as it was left, behind Page or the side chat. */
  const [reviewKept, setReviewKept] = useState<string | null>(null);
  /** Bumped to read the page again, when the agent publishes it once more. */
  const [pageReload, setPageReload] = useState(0);
  const [pageWide, setPageWide] = useState(false);
  const [history, setHistory] = useState<History>({ places: [], at: -1 });
  const [error, setError] = useState<string | null>(null);
  /**
   * Something that was done and is worth a line: "Copied the last reply." goes by itself. What an
   * export saved stays, since the file opens from it, until it is dismissed or a message is sent.
   */
  const [said, setSaid] = useState<string | Saved | null>(null);
  /** A line about what was just done to threads in the column, with Undo when it can be undone. */
  const [undo, setUndo] = useState<{ text: string; run?: () => void } | null>(null);
  /** Delete, or Archive of threads at work, waiting on the user's word (ThreadConfirmDialog). */
  const [confirming, setConfirming] = useState<ThreadConfirm | null>(null);
  /** A thread to fork once it is open: Fork on a thread in the column that is not on screen. */
  const forkWhenOpen = useRef<string | null>(null);
  /** Threads stopped from the column: their turn ending is the user's doing, not news. */
  const stoppedHere = useRef(new Set<string>());
  /** When Stop was last pressed on each thread, in ms. */
  const stopPressed = useRef(new Map<string, number>());
  /** The Status or Usage card over the composer. It is the view's own: no thread keeps it. */
  const [card, setCard] = useState<ReportAsked | null>(null);

  // Event handlers are registered once, so they read the current selection from refs.
  const projectIdRef = useRef(projectId);
  projectIdRef.current = projectId;
  const threadIdRef = useRef(threadId);
  /** What a choice in the menu does, for the keys the window reads on Windows. */
  const menuChoice = useRef<(id: string) => void>(() => {});
  threadIdRef.current = threadId;
  const summariesRef = useRef(summaries);
  summariesRef.current = summaries;
  /** The latest `forget`, for listeners set up once. */
  const forgetRef = useRef<(gone: string[]) => void>(() => {});
  const reviewTimer = useRef<number | undefined>(undefined);
  /** How many of the project's own new files Review lists; its "Show 500 more" raises it. */
  const reviewLimit = useRef(NEW_FILES_AT_ONCE);
  /** The card never scrolls: its parts scroll inside it. Hiding its overflow doesn't stop a
   * scrollIntoView inside it from moving it, which slid everything up, so a slide is undone. */
  const cardRef = useRef<HTMLDivElement>(null);
  const pinCard = useCallback((event: UIEvent<HTMLDivElement>) => {
    const box = event.currentTarget;
    if (box.scrollTop || box.scrollLeft) box.scrollTo(0, 0);
  }, []);
  useEffect(() => {
    cardRef.current?.scrollTo(0, 0);
  }, []);

  const fail = useCallback((err: unknown) => setError(message(err)), []);

  /** The checks of the agents: the last one's number, how many are under way, and whether the window was left since the last began. */
  const checks = useRef({ last: 0, running: 0, left: false });
  /**
   * What each agent said last, and in which check; one from before that says nothing of it now. After
   * a sign-in, a sign-out or another command that is the next check's to say, and `status` is null.
   */
  const heard = useRef(new Map<string, { check: number; status: AgentStatus | null }>());

  const askingOptions = useRef(new Map<string, Promise<AgentOptions>>());
  /** What each agent has listed since this launch, as `offered` has it. */
  const listedNow = useRef(new Map<string, AgentOptions>());
  /** The agents whose list was let go of: Ruddy may hold the old one a while yet, so they are asked themselves. */
  const askAnew = useRef(new Set<string>());
  const refreshOptions = useCallback(async (agent: string, fresh = false) => {
    if (!fresh && askingOptions.current.has(agent)) return;
    const command = heard.current.get(agent)?.status?.path;
    const request = api.agentOptions(agent, fresh || askAnew.current.has(agent));
    askingOptions.current.set(agent, request);
    setLoadingOptions((was) => ({ ...was, [agent]: true }));
    const next = await request.catch(() => null);
    // An answer from before Check again or a server switch must not replace the new models.
    if (askingOptions.current.get(agent) !== request) return;
    askingOptions.current.delete(agent);
    setLoadingOptions((was) => ({ ...was, [agent]: false }));
    // Without an answer, what it listed before stays. No models are no answer.
    const listed = next?.models.length ? next : null;
    setOffered((was) => (listed || !was[agent] ? { ...was, [agent]: listed } : was));
    if (!listed) return;
    askAnew.current.delete(agent);
    listedNow.current.set(agent, listed);
    setAnswered((was) => ({ ...was, [agent]: true }));
    setPicks((was) => ({ ...was, [agent]: fit(was[agent] ?? NOTHING_PICKED, listed) }));
    // Kept for the next launch, unless it may be signed out by now: `hear` keeps it once a check says it is not.
    const now = heard.current.get(agent);
    if (!now || (now.status && now.status.signedIn !== false)) keepListed(agent, listed, command ?? now?.status?.path ?? null);
  }, []);
  const retryOptions = useCallback((agent: string) => void refreshOptions(agent, true), [refreshOptions]);

  /** Lets go of what an agent listed, here and for the next launch. With `asking`, also of the answer it is still to give. */
  const forgetOptions = useCallback((agent: string, asking: boolean) => {
    forgetListed(agent);
    listedNow.current.delete(agent);
    askAnew.current.add(agent);
    setOffered(without(agent));
    setAnswered(without(agent));
    if (!asking) return;
    askingOptions.current.delete(agent);
    setLoadingOptions(without(agent));
  }, []);

  /** Takes in what one agent said in a check: by itself, as soon as it has answered, and once more with all the others. */
  const hear = useCallback((status: AgentStatus, check: number) => {
    const agent = status.id;
    const before = heard.current.get(agent);
    if (check < (before?.check ?? 0)) return;
    heard.current.set(agent, { check, status });
    setAgents((was) => withStatus(was, status));
    const { path } = status;
    const listed = listedNow.current.get(agent);
    const command = listedBefore()[agent]?.command;
    if (status.signedIn === false) forgetOptions(agent, true);
    else if (path && command && command !== path) {
      // Another copy of the agent is found now. One that is being asked already is this one.
      forgetOptions(agent, false);
      void refreshOptions(agent);
    } else if (listed) {
      if (path && !command) keepListed(agent, listed, path);
    } else if (before?.status === null && status.installed && status.supported) {
      // Signed in or given another command just now: asked, also where it had listed nothing before.
      void refreshOptions(agent);
    }
  }, [forgetOptions, refreshOptions]);

  /** Asks the agents again. `fresh` (Check again) asks the login shell for its PATH again too. */
  const refreshAgents = useCallback((fresh = false) => {
    const check = ++checks.current.last;
    checks.current.running += 1;
    checks.current.left = false;
    setChecking(true);
    api
      .agentsStatus(fresh, check)
      .then((all) => {
        for (const status of all) hear(status, check);
        setCheckedAt(Date.now());
      })
      .catch(fail)
      .finally(() => {
        checks.current.running -= 1;
        if (checks.current.running) return;
        setChecking(false);
        // The window was left and looked at again meanwhile, which asked nothing: what was done elsewhere shows now.
        if (checks.current.left && document.hasFocus()) refreshAgents();
      });
  }, [fail, hear]);

  /** How much of each agent's plan is used, for the Usage line and its popover (⌘L), and whether that is open. */
  const usage = useUsage(agents, agentsOff, checkedAt);
  const { startOver: forgetUsage, turnEnded: usageAfterTurn } = usage;
  const [usageOpen, setUsageOpen] = useState(false);
  const closeUsage = useCallback(() => setUsageOpen(false), []);

  /** An agent was signed in or out, or given another command: what it says and lists from now on is what counts. */
  const startOver = useCallback((agent: string) => {
    heard.current.set(agent, { check: checks.current.last + 1, status: null });
    forgetOptions(agent, true);
    forgetUsage(agent);
  }, [forgetOptions, forgetUsage]);
  useEffect(() => onAgentChanged(startOver), [startOver]);

  // Before the effect that asks them first, so that none is missed.
  useEffect(() => api.onAgentStatus?.((status, check) => hear(status, check ?? checks.current.last)), [hear]);

  const refreshReview = useCallback(() => {
    const id = projectIdRef.current;
    if (!id) return;
    api
      .review(id, reviewLimit.current)
      .then((next) => {
        if (projectIdRef.current === id) setReview(next);
      })
      .catch(fail);
  }, [fail]);

  const showMoreFiles = useCallback(() => {
    reviewLimit.current += NEW_FILES_AT_ONCE;
    refreshReview();
  }, [refreshReview]);

  useEffect(() => {
    api
      .load()
      .then((data) => {
        setProjects(data.projects);
        setSummaries(byId(data.threads));
        setTeam(data.team);
        setProjectTeams(data.projectTeams ?? {});
        setTeamWords(data.teamWords);
        const last = remembered();
        const first = data.projects.find((p) => p.id === last)?.id ?? data.projects[0]?.id ?? null;
        setProjectId(first);
        if (first) setHistory({ places: [{ projectId: first, threadId: null }], at: 0 });
        setLoaded(true);
      })
      .catch(fail);
    refreshAgents();
    // Claude Code is asked at once, as is the agent in use (`unheard`, below). Any other agent is asked
    // once it is known to be signed in.
    refreshOptions("claude");
  }, [fail, refreshAgents, refreshOptions]);

  useEffect(() => {
    // Agents change files as they go, and so do people and other apps; refresh the review, at
    // most about once a second.
    const soon = () => {
      if (reviewTimer.current !== undefined) return;
      reviewTimer.current = window.setTimeout(() => {
        reviewTimer.current = undefined;
        refreshReview();
      }, 900);
    };
    const offFiles = api.onFiles((id) => {
      if (id === projectIdRef.current) soon();
    });
    const offThread = api.onThread(({ summary, thread: next }) => {
      const before = summariesRef.current[summary.id];
      const settled = (status: string | undefined) => status === "idle" || status === "failed";
      const ended = !!before && !settled(before.status) && settled(summary.status);
      const ownDoing = ended && (stoppedHere.current.delete(summary.id) || !!summary.archived);
      setSummaries((prev) => ({ ...prev, [summary.id]: summary }));
      // After the thread's new state is kept, so the mark is not written over by it.
      // A thread Ruddy asked for that ends while the thread that asked is on screen was seen to end, on its card there.
      const seen = summary.id === threadIdRef.current || (!!summary.asked && summary.asked.by === threadIdRef.current);
      if (ended && !ownDoing && !seen && !summary.unread) api.markUnread([summary.id], true).catch(() => {});
      if (next.id === threadIdRef.current) setThread(next);
      if (summary.projectId === projectIdRef.current) soon();
      if (ended) usageAfterTurn(summary.agent);
    });
    // Ruddy's Auto-delete removed threads at a tidy: the window lets go of them as if deleted here.
    const offDeleted = api.onThreadsDeleted((ids) => forgetRef.current(ids.filter((id) => id in summariesRef.current)));
    const onFocus = () => {
      // One look at a time: a slow agent would otherwise be asked again before it has answered.
      if (!checks.current.running) refreshAgents();
      refreshReview();
    };
    const onBlur = () => void (checks.current.left = true);
    window.addEventListener("focus", onFocus);
    window.addEventListener("blur", onBlur);
    return () => {
      offFiles();
      offThread();
      offDeleted();
      window.removeEventListener("focus", onFocus);
      window.removeEventListener("blur", onBlur);
      window.clearTimeout(reviewTimer.current);
      reviewTimer.current = undefined;
    };
  }, [refreshAgents, refreshReview, usageAfterTurn]);

  useEffect(() => {
    setReview(null);
    setReviewWide(false);
    reviewLimit.current = NEW_FILES_AT_ONCE;
    // Review follows this project's folder: a file saved there by anyone reads it again.
    void api.watchProject(projectId);
    if (!projectId) return;
    try {
      prefs.setItem(LAST_PROJECT, projectId);
    } catch {
      // Remembering the last project is a nicety; carry on without it.
    }
    refreshReview();
  }, [projectId, refreshReview]);

  useEffect(() => {
    setThread(null);
    // A thread's pages belong to it: moving on puts the page away.
    setPage(null);
    setPageWide(false);
    setPageAt(null);
    if (!threadId) return;
    let stale = false;
    api
      .getThread(threadId)
      .then((loadedThread) => {
        if (stale) return;
        // An event may already have delivered a newer copy.
        setThread((current) =>
          current?.id === loadedThread.id && current.items.length >= loadedThread.items.length
            ? current
            : loadedThread,
        );
      })
      .catch((err) => {
        if (stale) return;
        fail(err);
        setThreadId(null);
      });
    return () => {
      stale = true;
    };
  }, [projectId, threadId, fail]);

  // A thread whose side chat was showing when you left it shows it again, but not over the
  // conversation of a narrow window: there the pane covers it, and moving on put it away.
  // Before paint, so it never flashes up.
  useLayoutEffect(() => {
    if (threadId && window.matchMedia(NARROW).matches) showSideIn(threadId, false);
  }, [threadId]);

  // A link, a step's Open or a card asks for a page: show it in the Page tab.
  useEffect(
    () =>
      onShowPage((target, reload) => {
        if (!projectIdRef.current) return;
        setPage(target);
        if (isPreview(target)) {
          const at = threadIdRef.current ?? projectIdRef.current;
          setOpened((was) => ({ ...was, [at]: withPreview(was[at] ?? [], target) }));
        }
        if (reload) setPageReload((count) => count + 1);
        setPageAt({ projectId: projectIdRef.current, threadId: threadIdRef.current });
        showSideIn(threadIdRef.current, false);
        setReviewOpen(true);
        setError(null);
      }),
    [],
  );

  // Native link actions can arrive even while the Page tab is closed.
  useEffect(() => api.onLink(openLink), []);

  // An artifact the agent publishes while its thread is on screen opens by itself.
  // Ones that were already there when the thread was opened wait for a click.
  const published = useRef<{ thread: string | null; step: string | null }>({ thread: null, step: null });
  useEffect(() => {
    if (!thread) return;
    const newest = newestPublished(thread);
    if (published.current.thread !== thread.id) {
      published.current = { thread: thread.id, step: newest?.id ?? null };
    } else if (newest && newest.id !== published.current.step) {
      published.current.step = newest.id;
      showPage(newest.target, true);
    }
  }, [thread]);

  // With pages living in the window, ⌘. reaches Ruddy as a menu choice, not a key press.
  // Settings… (⌘,) is a menu choice too, in the app's own menu, and so is View › Hide
  // Sidebar (⌘B), which then works while a page in the Page tab has the keys.
  useEffect(
    () =>
      api.onMenu((menuChoice.current = (id) => {
        const open = threadIdRef.current;
        const status = open ? summariesRef.current[open]?.status : undefined;
        if (id === "stop" && open && (status === "working" || status === "waiting")) actions.current.askStop(open).catch(fail);
        if (id === "settings") setSettingsOpen(true);
        if (id === "sidebar") toggleSidebar();
        // View › Usage (⌘L): on a project's home and in Settings too.
        if (id === "usage") setUsageOpen((was) => !was);
        // View › Side Chat (⌘;): the open thread's side chat.
        if (id === "side-chat") actions.current.toggleSide();
        // Thread › New Thread (⌘N) and Fork Thread.
        if (id === "new-thread") actions.current.newThread();
        if (id === "fork-thread" && open) void actions.current.startFork(null);
        const summary = open ? summariesRef.current[open] : undefined;
        if (!open || !summary) return;
        const act = (action: RowAction) => void actions.current.rowAction(action, [open]);
        if (id === "resume-thread") act(pausedBy(summariesRef.current, open).length > 0 ? "resume-all" : "resume");
        if (id === "rename-thread") actions.current.renameOpen(open);
        if (id === "pin-thread") act(summary.pinned ? "unpin" : "pin");
        if (id === "unread-thread") act(summary.unread ? "read" : "unread");
        if (id === "terminal-thread") act("terminal");
        if (id === "copy-session") act("copy-id");
        if (id === "export-thread") act("export");
        if (id === "archive-thread") act(summary.archived ? "unarchive" : "archive");
        if (id === "delete-thread") act("delete");
      })),
    [fail],
  );

  // A sign-in that ends, well or not, changes what that agent says: ask it again. What it listed
  // a moment ago, which Ruddy keeps for a while, may be another account's.
  useEffect(
    () =>
      onSignInDone((agent, ok) => {
        if (ok) startOver(agent);
        refreshAgents();
        refreshOptions(agent, true);
      }),
    [startOver, refreshAgents, refreshOptions],
  );

  // An updated command may be another version with other models: both are asked again.
  useEffect(
    () =>
      onCliUpdateDone((agent) => {
        refreshAgents();
        refreshOptions(agent, true);
      }),
    [refreshAgents, refreshOptions],
  );

  // Pi with a provider more, or one less, is ready or not and lists other models: both are asked again.
  useEffect(
    () =>
      onPiChanged(() => {
        refreshAgents();
        refreshOptions("pi", true);
      }),
    [refreshAgents, refreshOptions],
  );

  // Esc leaves Settings, unless something on the page (a menu, a field) has a use for it.
  useEffect(() => {
    if (!settingsOpen) return;
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || event.defaultPrevented) return;
      if (event.target instanceof HTMLInputElement || event.target instanceof HTMLTextAreaElement) return;
      setSettingsOpen(false);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [settingsOpen]);

  const project = projects.find((p) => p.id === projectId) ?? null;
  const allThreads = useMemo(() => Object.values(summaries), [summaries]);
  const projectThreads = useMemo(
    () => allThreads.filter((t) => t.projectId === projectId).sort((a, b) => b.lastActiveAt - a.lastActiveAt),
    [allThreads, projectId],
  );

  /**
   * Picks for one agent. Choosing a model also makes that agent the one the next message goes to.
   * `exact` keeps the reasoning given, as a starred Manager setup brings its own, where a model
   * come back to would otherwise get the level it last had.
   */
  function pick(forAgent: string, next: RunOptions, chose: boolean, exact?: boolean) {
    // Whether Ruddy leads comes with the pick; it is not one of the agent's own settings.
    const { ruddy, ...asked } = next;
    // A pick at a project's home makes what it showed, its newest thread's, the last pick first.
    if (!threadId && homeStart && projectId) {
      const { agent: startAgent, ruddy: startLed, thread: newest, ...startOptions } = homeStart;
      setPicks((all) => ({ ...all, [startAgent]: startOptions }));
      storeOptions(startOptions, startAgent);
      setAgentPicked(startAgent);
      storeAgent(startAgent);
      setRuddyPicked(Boolean(startLed));
      storeRuddy(Boolean(startLed));
      setHomePicked((all) => {
        const next = { ...all, [projectId]: newest };
        storeHomePicks(next);
        return next;
      });
    }
    // The level goes with the model: the model left keeps its level, and a model come back to gets its own.
    const was = shownPicks[forAgent] ?? NOTHING_PICKED;
    let options: RunOptions = asked;
    if (asked.model !== was.model) {
      keepLevel(forAgent, was.model, was.effort);
      const back = exact ? undefined : levelFor(forAgent, asked.model);
      const theirs = offered[forAgent];
      if (back !== undefined && theirs) options = fit({ ...asked, effort: back }, theirs);
    }
    keepLevel(forAgent, options.model, options.effort);
    // The last pick is where a new thread starts. A model on this thread's agent also belongs
    // to this thread, unless a worker thread is being used to start a separate team.
    const staysHere = forAgent === threadAgent && !(ruddy && threadAsked);
    setPicks((all) => ({ ...all, [forAgent]: options }));
    storeOptions(options, forAgent);
    const own = chose ? staysHere : forAgent === threadAgent && !picked;
    if (own && threadId) {
      const withTeam = chose ? threadLed || ruddy : led;
      keepThread(threadId, { ...options, agent: forAgent, ...(withTeam ? { ruddy: true } : {}) });
    }
    if (!chose) return;
    setAgentPicked(forAgent);
    storeAgent(forAgent);
    setRuddyPicked(Boolean(ruddy));
    storeRuddy(Boolean(ruddy));
    if (threadId) {
      const apart = Boolean(threadAgent) && !staysHere;
      setElsewhere(apart ? { threadId, agent: forAgent, ruddy: Boolean(ruddy) } : null);
    }
  }

  /** Back to the open thread's own agent, and to Ruddy if it leads the thread, for the next message and for new threads. */
  function stay() {
    setElsewhere(null);
    if (!threadAgent) return;
    setAgentPicked(threadAgent);
    storeAgent(threadAgent);
    setRuddyPicked(ledHere);
    storeRuddy(ledHere);
  }

  /** Keeps a thread's own picks, so it shows them again whenever it is opened. */
  function keepThread(id: string, kept: Kept) {
    setThreadPicks((all) => ({ ...all, [id]: kept }));
  }

  /** A message that went out leaves its thread with what it went with. */
  function keepSent(id: string) {
    const { agent: _agent, ruddy: _ruddy, ...options } = outgoing;
    keepThread(id, { ...options, agent, ...(led ? { ruddy: true } : {}) });
  }

  /** Keeps the usual team for every project: Settings changes it at once, and so does Save as usual. */
  async function saveTeam(next: Team) {
    const before = team;
    setTeam(next);
    try {
      await api.setTeam(next);
    } catch (err) {
      setTeam(before);
      throw err;
    }
  }

  /** Keeps a project's own usual team, or (null) takes it away: the project follows every project's again. */
  async function saveProjectTeam(id: string, next: Team | null) {
    const before = projectTeams;
    // One the same as every project's is not kept, nor a text that is, as the app does not keep them either.
    const own = next && team ? ownTeam(next, team) : next;
    setProjectTeams((was) => {
      const now = { ...was };
      if (own) now[id] = own;
      else delete now[id];
      return now;
    });
    try {
      await api.setTeam(own, id);
    } catch (err) {
      setProjectTeams(before);
      throw err;
    }
  }

  /** Save as usual in the Team panel: for this project, or for every project (this one included). */
  async function saveUsual(next: Team, where: "project" | "every") {
    try {
      if (where === "project" && projectId) await saveProjectTeam(projectId, team && teamWords ? asProjectTeam(next, team, teamWords) : next);
      else {
        await saveTeam(next);
        if (projectId && projectTeams[projectId]) await saveProjectTeam(projectId, null);
      }
    } catch (err) {
      fail(err);
      throw err;
    }
  }

  /** Opens a project's home or one of its threads, and adds it to the back and forward history. */
  function visit(place: Place) {
    setProjectId(place.projectId);
    setThreadId(place.threadId);
    setForkDraft(null);
    setSettingsOpen(false);
    setError(null);
    // On a narrow window the review covers the conversation; moving on closes it.
    if (window.matchMedia(NARROW).matches) setReviewOpen(false);
    setHistory((was) => {
      const here = was.places[was.at];
      if (here && here.projectId === place.projectId && here.threadId === place.threadId) return was;
      const places = [...was.places.slice(0, was.at + 1), place].slice(-50);
      return { places, at: places.length - 1 };
    });
  }

  /** The nearest place back (-1) or forward (+1) whose project is still here. */
  function neighbour(direction: -1 | 1): number | null {
    for (let at = history.at + direction; at >= 0 && at < history.places.length; at += direction) {
      if (projects.some((p) => p.id === history.places[at].projectId)) return at;
    }
    return null;
  }

  function step(direction: -1 | 1) {
    const at = neighbour(direction);
    if (at === null) return;
    const place = history.places[at];
    setHistory({ ...history, at });
    setProjectId(place.projectId);
    // A thread removed since shows its project's home instead.
    setThreadId(place.threadId && summaries[place.threadId] ? place.threadId : null);
    setForkDraft(null);
    setSettingsOpen(false);
    setError(null);
  }

  function toggleAgent(id: string) {
    setAgentsOff((was) => {
      const next = was.includes(id) ? was.filter((off) => off !== id) : [...was, id];
      storeOff(next);
      return next;
    });
  }

  function selectProject(id: string | null) {
    if (id) {
      visit({ projectId: id, threadId: null });
    } else {
      setProjectId(null);
      setThreadId(null);
      setForkDraft(null);
    }
  }

  function toggleSidebar() {
    setSidebarOpen((was) => {
      rememberSwitch(SIDEBAR, !was);
      return !was;
    });
  }

  /** A drag closed the sidebar, or brought it back from the window's edge, as in Claude. */
  function settleSidebar(open: boolean) {
    rememberSwitch(SIDEBAR, open);
    setSidebarOpen(open);
  }

  // The View menu's item says what choosing it would do: Hide Sidebar, or Show Sidebar.
  useEffect(() => showSidebarInMenu(sidebarOpen), [sidebarOpen]);

  function toggleReview() {
    // Over the side chat, Review shows the changes in its place.
    if (showSideTab) return paneTo("review");
    setReviewOpen((was) => {
      // A narrow window's overlay is not a lasting choice, so only wide ones are remembered.
      if (!window.matchMedia(NARROW).matches) rememberSwitch(REVIEW, !was);
      return !was;
    });
    setReviewWide(false);
    setPageWide(false);
  }

  /** Close the right pane or bring it back from the card's edge. */
  function settleReview(open: boolean) {
    if (!window.matchMedia(NARROW).matches) rememberSwitch(REVIEW, open);
    setReviewOpen(open);
    setReviewWide(false);
    setPageWide(false);
    // A side chat dragged away is closed, and stays closed when its thread comes back.
    if (!open) showSideIn(threadIdRef.current, false);
  }

  /** Review or Page in the right pane, in place of the side chat if it was showing. */
  function paneTo(tab: "review" | "page") {
    setPageAt(tab === "page" && projectId ? { projectId, threadId } : null);
    // Back in a thread, its page is closed: the last one comes back rather than an empty tab.
    if (tab === "page" && !page && threadPages[0]) setPage(threadPages[0]);
    showSideIn(threadIdRef.current, false);
    if (!reviewOpen && !window.matchMedia(NARROW).matches) rememberSwitch(REVIEW, true);
    setReviewOpen(true);
  }

  /** Whether the right pane shows a thread's side chat when that thread is open. */
  function showSideIn(id: string | null, on: boolean) {
    if (!id) return;
    setSideOn((was) => {
      if (was.has(id) === on) return was;
      const next = new Set(was);
      if (on) next.add(id);
      else next.delete(id);
      return next;
    });
  }

  /**
   * Shows the open thread's side chat in the right pane. It opens the pane if it was closed,
   * without making that the pane's lasting state: closing the side chat closes it again.
   */
  function openSide(focus: boolean) {
    const here = document.activeElement;
    if (!here?.closest(".side-pane")) sideBack.current = here;
    showSideIn(threadIdRef.current, true);
    setReviewWide(false);
    setPageWide(false);
    if (focus) setSideFocus((count) => count + 1);
  }

  /**
   * Puts the open thread's side chat away, as Claude's Close side chat does, and the right pane
   * with it. What is typed and asked stays for next time.
   * Keys that were in the side chat go back to where they were before it opened, else the box.
   */
  function closeSide() {
    const inside = Boolean(document.activeElement?.closest(".side-pane"));
    const back = sideBack.current;
    sideBack.current = null;
    showSideIn(threadIdRef.current, false);
    // Closing closes the pane, whatever it showed before the side chat: putting Review back
    // in its place looked as if the X had done nothing (seen 2026-12-03).
    if (reviewOpen) {
      if (!window.matchMedia(NARROW).matches) rememberSwitch(REVIEW, false);
      setReviewOpen(false);
    }
    if (!inside) return;
    window.requestAnimationFrame(() => {
      if (back instanceof HTMLElement && back !== document.body && back.isConnected && !back.closest(".side-pane")) back.focus();
      else window.dispatchEvent(new Event("ruddy:focus-box"));
    });
  }

  /** The head's Side chat button and ⌘;: shows the open thread's side chat, or puts it away. */
  function toggleSide() {
    if (!sideHere) return;
    if (!showSideTab) return openSide(true);
    closeSide();
  }

  /**
   * The right pane's button: puts the pane away, side chat and all, or brings it back on what it
   * showed last. An answer not seen yet in the side chat brings that back instead.
   */
  function togglePane() {
    // Closing the side chat sends the keys back where they were before it opened.
    if (showSideTab) return closeSide();
    const keys = document.activeElement instanceof HTMLElement && document.activeElement.classList.contains("pane-btn");
    if (reviewShown) settleReview(false);
    else if (sideHere && hereFresh) openSide(false);
    else settleReview(true);
    // The button moves between the card's head and the pane's: the keys go with it.
    if (keys) window.requestAnimationFrame(() => document.querySelector<HTMLElement>(".pane-btn")?.focus());
  }

  /** `/btw` and the side chat's box: a question for the open thread's side chat. With none, it opens. */
  function askSide(question: string) {
    const at = threadIdRef.current;
    if (!at) return;
    openSide(!question);
    if (question) api.sideAsk(at, question).then(putSide, fail);
  }

  /** A message to a thread other than the one on screen: the team's manager, from a worker. */
  async function sendTo(id: string, text: string): Promise<boolean> {
    const to = summariesRef.current[id];
    if (!to) return false;
    setError(null);
    try {
      const options = threadPicks[id] ?? { ...NOTHING_PICKED, agent: to.agent, ...(to.ruddy ? { ruddy: true } : {}) };
      const sent = await api.reply(id, text, options);
      keepSent(sent.threadId);
      return true;
    } catch (err) {
      fail(err);
      return false;
    }
  }

  /**
   * The answer to what an agent Ruddy asked wants to know, from the card in the thread that asked.
   * It goes on what the agent was started with, not on what this thread's box has picked.
   */
  async function answerAgent(id: string, text: string): Promise<boolean> {
    const to = summariesRef.current[id];
    if (!to) return false;
    setError(null);
    try {
      await api.reply(id, text, { ...NOTHING_PICKED, ...to.asked?.options, agent: to.agent });
      return true;
    } catch (err) {
      fail(err);
      return false;
    }
  }

  /** Comments from the review go to the open thread, or start a new one from a project's home. */
  function sendComments(text: string): Promise<boolean> {
    if (draft) return sendFork(text, []);
    return threadId ? reply(text, [], false) : send(text, []);
  }

  // ⌘[ and ⌘] go back and forward, as in a browser. ⌘B shows or hides the sidebar, as in
  // Claude, T3 Code and VS Code, and so does ⌃⌘S, the key Mail and Notes use for it.
  const stepRef = useRef(step);
  stepRef.current = step;
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      // On Windows the menu only shows its keys: the window reads them and does what the menu would.
      const menuItem = inApp && !isMac ? menuKeyOf(event) : null;
      if (menuItem) {
        event.preventDefault();
        // Held down, ⌘L would open and close it again and again.
        if (!(event.repeat && menuItem === "usage")) menuChoice.current(menuItem);
        return;
      }
      if (!(event.metaKey || event.ctrlKey) || event.altKey || event.shiftKey) return;
      const key = event.key.toLowerCase();
      if (event.metaKey && event.ctrlKey) {
        if (key !== "s") return;
        toggleSidebar();
      } else if (event.key === "[") stepRef.current(-1);
      else if (event.key === "]") stepRef.current(1);
      // In the app ⌘, ⌘B and ⌘L are the menu's; these are for the browser preview.
      else if (event.key === ",") setSettingsOpen(true);
      else if (key === "b" && !inApp) toggleSidebar();
      else if (key === "n" && !inApp) actions.current.newThread();
      else if (event.key === ";" && !inApp) actions.current.toggleSide();
      else if (key === "l" && !inApp) {
        if (!event.repeat) setUsageOpen((was) => !was);
      }
      else return;
      event.preventDefault();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  /**
   * A new thread keeps the kind of work picked where it was written (`new:<project>`), also where a
   * model or agent was changed on top of it: the box lets go of it once sent (Composer), the thread has it.
   */
  function carryKind(to: string) {
    const from = teamSetup?.key;
    if (!from?.startsWith("new:") || !teamSetup?.leads) return;
    const kind = kindAt(from);
    if (kind) setKindAt(to, kind);
  }

  /** A message from a project's home starts a new thread, and the view opens it. */
  async function send(text: string, attachments: Attachment[], how?: How): Promise<boolean> {
    if (!projectId) return false;
    setError(null);
    try {
      const sent = await api.send(projectId, text, outgoing, attachments, how);
      keepSent(sent.threadId);
      carryKind(sent.threadId);
      visit({ projectId, threadId: sent.threadId });
      return true;
    } catch (err) {
      fail(err);
      return false;
    }
  }

  /** From the start screen: adds the folder as a project and starts its first thread there. */
  async function startIn(path: string, text: string, attachments: Attachment[], how?: How): Promise<boolean> {
    setError(null);
    try {
      const added = await api.addProject(path);
      setProjects((prev) => (prev.some((p) => p.id === added.id) ? prev : [...prev, added]));
      const sent = await api.send(added.id, text, outgoing, attachments, how);
      keepSent(sent.threadId);
      carryKind(sent.threadId);
      visit({ projectId: added.id, threadId: sent.threadId });
      return true;
    } catch (err) {
      fail(err);
      return false;
    }
  }

  /** A message in the open thread carries it on, or (`inFork`, ⌘⌥↩) starts a fork of all of it. */
  async function reply(text: string, attachments: Attachment[], inFork: boolean, how?: How): Promise<boolean> {
    if (!threadId) return false;
    setError(null);
    setSaid(null);
    try {
      // Starting a team from a worker requires a separate thread, including on the same agent.
      const apart = picked !== null && picked === threadAgent ? projectId : null;
      const sent = inFork
        ? await api.fork(threadId, null, text, outgoing, attachments)
        : apart
          ? await api.send(apart, text, outgoing, attachments, how)
          : await api.reply(threadId, text, outgoing, attachments, how);
      keepSent(sent.threadId);
      const was = summariesRef.current[threadId];
      if (was?.archived) api.archiveThreads([was.id], false).catch(fail);
      // Sent with another agent's model, it started a thread of its own: the view follows it there.
      if (sent.threadId !== threadId && projectId) {
        setElsewhere(null);
        visit({ projectId, threadId: sent.threadId });
      }
      return true;
    } catch (err) {
      fail(err);
      return false;
    }
  }

  /** Starts a fork of the open thread, to be sent: all of it, or what came before one message. */
  /** Starts a fork of the open thread, from a message or the end. `words` go in its box, after any already kept there. */
  async function startFork(at: string | null, words?: string) {
    const from = threadIdRef.current;
    if (!from) return;
    setError(null);
    try {
      const made = await api.forkDraft(from, at);
      // The answer is for the thread it was asked about.
      if (threadIdRef.current !== from) return;
      setSettingsOpen(false);
      const text = words ? (made.text.trim() ? `${made.text}\n\n${words}` : words) : made.text;
      setForkDraft({ parentId: from, at: made.at, thread: made.thread, text, attachments: made.attachments });
    } catch (err) {
      fail(err);
    }
  }

  /** The first message of the fork being written makes it a thread, and the view opens it. */
  async function sendFork(text: string, attachments: Attachment[]): Promise<boolean> {
    if (!draft || !projectId) return false;
    setError(null);
    try {
      const sent = await api.fork(draft.parentId, draft.at, text, outgoing, attachments);
      keepSent(sent.threadId);
      setElsewhere(null);
      visit({ projectId, threadId: sent.threadId });
      return true;
    } catch (err) {
      fail(err);
      return false;
    }
  }

  /** New thread (⌘N): the open project's home, where a thread starts, with the box ready to type in. */
  function newThread() {
    const to = projectIdRef.current;
    if (!to) return;
    visit({ projectId: to, threadId: null });
    // The box is there once the home is drawn.
    window.setTimeout(() => window.dispatchEvent(new Event("ruddy:focus-box")), 60);
  }

  /** Leaves a thread that was put away or deleted, for its project's home. */
  function leave(ids: string[]) {
    const open = threadIdRef.current;
    if (open && ids.includes(open)) visit({ projectId: summariesRef.current[open]?.projectId ?? projectIdRef.current ?? "", threadId: null });
    setForkDraft((draft) => (draft && ids.includes(draft.parentId) ? null : draft));
  }

  /** What the thread menu in the column does, and the menu bar's Thread menu for the open thread. */
  async function rowAction(action: RowAction, ids: string[]) {
    const list = ids.map((id) => summariesRef.current[id]).filter((t): t is ThreadSummary => !!t);
    const [one] = list;
    if (!one) return;
    setError(null);
    try {
      switch (action) {
        case "stop":
          for (const t of list) {
            stoppedHere.current.add(t.id);
            await askStop(t.id);
          }
          break;
        case "resume":
        case "resume-all":
        case "resume-manager":
          await resume(one.id, action);
          break;
        case "summary":
          // Its agent lost the session: it goes on in a new one, told what came before.
          setUndo({ text: "Writing a summary" });
          await api.threadResetSession(one.id, true);
          await resume(one.id, "resume");
          break;
        case "rename":
          renameOpen(one.id);
          break;
        case "pin":
        case "unpin":
          await api.pinThreads(ids, action === "pin");
          break;
        case "unread":
        case "read":
          await api.markUnread(ids, action === "unread");
          break;
        case "fork":
          // A fork starts from the thread on screen: one not on screen is opened first.
          if (one.id === threadIdRef.current) await startFork(null);
          else {
            forkWhenOpen.current = one.id;
            visit({ projectId: one.projectId, threadId: one.id });
          }
          break;
        case "terminal":
          await api.openInTerminal(one.id);
          break;
        case "copy-id":
          await api.copySessionId(one.id);
          setUndo({ text: "Session ID copied" });
          break;
        case "export": {
          const saved = await api.exportThread(one.id);
          if (saved) setSaid(saved);
          break;
        }
        case "archive": {
          const ask = confirmOf("archive", list);
          // Nothing at work: put away at once, with Undo.
          if (ask.targets.some(isBusy)) setConfirming(ask);
          else await archiveNow(ask);
          break;
        }
        case "unarchive":
          await api.archiveThreads(ids, false);
          break;
        case "delete":
          setConfirming(confirmOf("delete", list));
          break;
      }
    } catch (err) {
      fail(err);
    }
  }

  /** The threads an action on these reaches: each Manager's Workers too, and the forks that stay. */
  function confirmOf(kind: ThreadConfirm["kind"], named: ThreadSummary[]): ThreadConfirm {
    const all = Object.values(summariesRef.current);
    const targets = expandWithAsked(all, named.map((t) => t.id))
      .map((id) => summariesRef.current[id])
      // A Worker archived before is not archived again, so it is not listed.
      .filter((t): t is ThreadSummary => !!t && (kind === "delete" || !t.archived || named.includes(t)));
    const reached = new Set(targets.map((t) => t.id));
    const forks = all.filter((t) => t.parentId && reached.has(t.parentId) && !reached.has(t.id));
    return { kind, named, targets, forks };
  }

  /** Puts the threads away, Workers with them, and offers Undo for every one of them. */
  async function archiveNow(ask: ThreadConfirm) {
    const ids = ask.named.map((t) => t.id);
    const done = await api.archiveThreads(ids, true);
    if (done.length === 0) return;
    leave(done);
    const workers = done.filter((id) => !ids.includes(id)).length;
    const what = ids.length > 1 ? `Archived ${ids.length}` : "Archived";
    setUndo({
      text: workers ? `${what} and ${workers} Worker${workers === 1 ? "" : "s"}` : what,
      run: () => void api.archiveThreads(done, false, true).catch(fail),
    });
  }

  /** Lets go of what the window kept for threads that were deleted: here, or by Ruddy's Auto-delete. */
  function forget(gone: string[]) {
    if (gone.length === 0) return;
    leave(gone);
    setSummaries((was) => Object.fromEntries(Object.entries(was).filter(([id]) => !gone.includes(id))));
    const drafts = teamDrafts();
    for (const id of gone) {
      putSide({ threadId: id, exchanges: [] });
      if (drafts[id]) keepTeamDraft(id, null);
      if (kindAt(id)) setKindAt(id, null);
    }
  }
  forgetRef.current = forget;

  /** Deletes the threads, Workers with them, and lets go of what the window kept for them. */
  async function deleteNow(ask: ThreadConfirm) {
    forget(await api.deleteThreads(ask.named.map((t) => t.id)));
  }

  /** The dialog's answer: what it asked about is done now. */
  function confirmed() {
    const ask = confirming;
    setConfirming(null);
    if (!ask) return;
    setError(null);
    (ask.kind === "delete" ? deleteNow(ask) : archiveNow(ask)).catch(fail);
  }

  /** Renames the open thread in its row, showing the projects first if they are hidden. */
  function renameOpen(id: string) {
    const ask = () => window.dispatchEvent(new CustomEvent("ruddy:rename-thread", { detail: id }));
    if (sidebarOpen) ask();
    else {
      settleSidebar(true);
      window.setTimeout(ask, 120);
    }
  }

  // The menu's and the keyboard's handlers are set up once: they reach these as they are now.
  const actions = useRef({ newThread, startFork, rowAction, renameOpen, toggleSide, askStop });
  actions.current = { newThread, startFork, rowAction, renameOpen, toggleSide, askStop };

  // Fork, from the column, on a thread that was not on screen: once it is open, the fork is started.
  useEffect(() => {
    if (!threadId || forkWhenOpen.current !== threadId || !thread || thread.id !== threadId) return;
    forkWhenOpen.current = null;
    void actions.current.startFork(null);
  }, [threadId, thread]);

  // Opening a thread reads it. One marked unread while it is open stays so until it is opened again.
  useEffect(() => {
    if (threadId && summariesRef.current[threadId]?.unread) api.markUnread([threadId], false).catch(() => {});
  }, [threadId]);

  // The menu bar's Thread menu greys what cannot be done to the open thread, and names Pin, Mark as Unread and Archive.
  const inMenu = threadId && !settingsOpen ? summaries[threadId] : undefined;
  const menuState = inMenu
    ? {
        pinned: !!inMenu.pinned,
        unread: !!inMenu.unread,
        archived: !!inMenu.archived,
        busy: inMenu.status === "working" || inMenu.status === "waiting",
        stopping: !!inMenu.stopping,
        stopped: !!stoppedAt(inMenu) && !inMenu.sessionLost,
        paused: pausedBy(summaries, inMenu.id).length > 0,
        session: !!inMenu.session,
        terminal: !!inMenu.terminal,
      }
    : null;
  const menuKey = JSON.stringify(menuState);
  useEffect(() => {
    api.threadMenu(menuKey === "null" ? null : JSON.parse(menuKey)).catch(() => {});
  }, [menuKey]);

  useEffect(() => {
    if (!undo) return;
    const timer = window.setTimeout(() => setUndo(null), 6000);
    return () => window.clearTimeout(timer);
  }, [undo]);

  // What was typed in each box and not sent comes back from the last run; what is
  // waiting for a pause in typing is written as the window goes.
  useEffect(() => {
    loadDrafts().catch((err) => console.warn("ruddy: the drafts were not read", err));
    const flush = () => flushDrafts();
    const hidden = () => document.visibilityState === "hidden" && flushDrafts();
    window.addEventListener("pagehide", flush);
    document.addEventListener("visibilitychange", hidden);
    return () => {
      window.removeEventListener("pagehide", flush);
      document.removeEventListener("visibilitychange", hidden);
    };
  }, []);

  /** The × on a new thread's draft in the column. It can be put back. */
  function discardDraftAt(key: string) {
    const was = discardDraft(key);
    if (was) setUndo({ text: "Draft discarded", run: () => restoreDraft(key, was) });
  }

  /** What the strip over the composer does to the open thread's loop or goal. */
  function threadDo(action: string) {
    if (threadId) api.threadDo(threadId, action).catch(fail);
  }

  // A card is about the place it was asked in, and a line about what was just done there.
  useEffect(() => {
    setCard(null);
    setSaid(null);
  }, [projectId, threadId]);
  useEffect(() => {
    if (typeof said !== "string") return;
    const timer = window.setTimeout(() => setSaid(null), 6000);
    return () => window.clearTimeout(timer);
  }, [said]);

  function answer(approvalId: string, choice: Answer) {
    if (threadId) api.answerApproval(threadId, approvalId, choice).catch(fail);
  }

  function stop(id: string) {
    // Stopped from the card of the thread that asked for it, its ending is the user's doing too.
    if (id !== threadIdRef.current) stoppedHere.current.add(id);
    askStop(id).catch(fail);
  }

  /**
   * Stop asks the agent to end its turn, and pressed again ends it at once. A double click, or the
   * keys held down, is one press.
   */
  async function askStop(id: string) {
    const before = stopPressed.current.get(id) ?? 0;
    const now = Date.now();
    stopPressed.current.set(id, now);
    if (now - before > 400) await api.stop(id);
  }

  /**
   * Lets a thread that was stopped go on. The one on screen goes on with what its box has picked,
   * as a message sent there would; any other as it was. Says so itself when it cannot.
   */
  async function resume(id: string, how: "resume" | "resume-all" | "resume-manager") {
    const here = id === threadId && !draft && elsewhere?.threadId !== id;
    setError(null);
    if (id === threadId) setSaid(null);
    try {
      await api.threadDo(id, how, here ? outgoing : null);
      if (here) keepSent(id);
      if (summariesRef.current[id]?.archived) await api.archiveThreads([id], false);
    } catch (err) {
      fail(err);
    }
  }

  async function addProject() {
    try {
      const added = await api.pickProject();
      if (!added) return;
      setProjects((prev) => (prev.some((p) => p.id === added.id) ? prev : [...prev, added]));
      selectProject(added.id);
    } catch (err) {
      fail(err);
    }
  }

  async function removeProject() {
    if (!project) return;
    try {
      if (!(await api.removeProject(project))) return;
      const data = await api.load();
      setProjects(data.projects);
      setSummaries(byId(data.threads));
      selectProject(data.projects[0]?.id ?? null);
    } catch (err) {
      fail(err);
    }
  }

  // The bar shows the open thread as soon as it is picked, before the whole thread has loaded.
  const openSummary = threadId ? summaries[threadId] : undefined;
  const openLoaded = thread && thread.id === threadId ? thread : null;
  /** The fork being written, while its thread is the one on screen. */
  const draft = forkDraft && forkDraft.parentId === threadId && openLoaded ? forkDraft : null;
  /** The agent the open thread runs on. */
  const threadAgent = threadId ? (openSummary?.agent ?? openLoaded?.agent ?? null) : null;
  /** When the open thread's latest turn began: Review's "This turn" in a folder without git. */
  const turnAt = useMemo(() => {
    if (!openLoaded) return null;
    const turns = toTurns(openLoaded);
    for (let i = turns.length - 1; i >= 0; i--) if (turns[i].user) return turns[i].since;
    return null;
  }, [openLoaded]);
  /** Another span was picked in Review in a folder without git: the tab's count follows it. */
  const [, setSpanAgain] = useState(0);
  const threadAsked = openSummary?.asked ?? openLoaded?.asked;

  /**
   * Every agent, for what a message can go to: one that has not answered the first check yet is taken
   * to be there; the backend says so if not. Settings and the sidebar say only what is known.
   */
  const known = useMemo<AgentStatus[]>(
    () =>
      checkedAt !== null && agents
        ? agents
        : AGENT_IDS.map((id) => agents?.find((a) => a.id === id) ?? { id, name: AGENT_NAMES[id], installed: true, supported: true, signedIn: null, hint: null }),
    [agents, checkedAt],
  );
  /** Whether a message can go to this agent now. */
  const canUse = (id: string) => {
    if (agentsOff.includes(id)) return false;
    const status = known.find((a) => a.id === id);
    return Boolean(status?.supported && status.installed && status.signedIn !== false);
  };
  /**
   * What an agent lists, to fit a pick to. A list from before this launch counts only where the model
   * picked is on it: where it is not, the agent may offer it by now, and the pick stays as it is.
   */
  const listFor = (id: string, model: string | null | undefined) => {
    const theirs = offered[id];
    return answered[id] || model === undefined || lists(theirs, model) ? theirs : null;
  };
  // A project's home starts from its newest thread of its own, Ruddy's workers left out: its agent,
  // whether Ruddy leads, its model, level and mode (the user, 2026-12-18). A pick made at the home
  // since that thread began goes before it, as does a project with no thread yet.
  const newestHere = projectId
    ? allThreads.filter((t) => t.projectId === projectId && !t.asked).reduce<ThreadSummary | null>((a, t) => (!a || t.createdAt > a.createdAt ? t : a), null)
    : null;
  const newestKept = newestHere ? threadPicks[newestHere.id] : undefined;
  const newestList = newestKept ? listFor(newestKept.agent, newestKept.model) : null;
  const homeStart: (Kept & { thread: string }) | null =
    newestHere && newestKept && projectId && homePicked[projectId] !== newestHere.id && canUse(newestKept.agent)
      ? {
          ...(newestList ? fit(newestKept, newestList) : newestKept),
          agent: newestKept.agent,
          ruddy: Boolean(newestKept.ruddy || newestHere.ruddy),
          thread: newestHere.id,
        }
      : null;
  // The agent the next message goes to. In a thread it is the thread's own, unless a model of
  // another agent was picked for it. At a project's home it is the newest thread's, else the one
  // picked last, or one that is ready when that one is not.
  const homeAgent = homeStart?.agent ?? (canUse(agentPicked) ? agentPicked : (known.find((a) => canUse(a.id))?.id ?? agentPicked));
  const picked = threadId && elsewhere?.threadId === threadId ? elsewhere.agent : null;
  const agent = threadId ? (picked ?? threadAgent ?? homeAgent) : homeAgent;
  /** Ruddy leads the open thread. */
  const threadLed = threadId ? Boolean(openSummary?.ruddy ?? openLoaded?.team) : false;
  const threadPick = threadId ? threadPicks[threadId] : undefined;
  // A same-agent Ruddy pick takes effect when a message starts a run.
  const ledHere = threadLed || (!threadAsked && threadPick?.agent === threadAgent && threadPick?.ruddy === true);
  const led = threadId ? (picked ? Boolean(elsewhere?.ruddy) : ledHere) : homeStart ? Boolean(homeStart.ruddy) : ruddyPicked;
  const agentStatus = agents?.find((a) => a.id === agent);
  const agentName = agentStatus?.name ?? AGENT_NAMES[agent] ?? agent;
  const ready = canUse(agent);
  /** What the agent in use lacks, when it is not ready. */
  const lack = agentsOff.includes(agent) ? "off" : agentStatus?.installed === false ? "missing" : "out";
  /**
   * What the box shows and a message goes with. The open thread has its own picks for its own agent;
   * a model picked to start another thread shows the last pick instead.
   */
  const ownPicks =
    threadId && threadAgent && !picked
      ? threadOptions(
          threadPick,
          threadAgent,
          openSummary?.model ?? openLoaded?.model,
          picks[threadAgent] ?? NOTHING_PICKED,
          listFor(threadAgent, threadPick?.agent === threadAgent ? threadPick.model : threadAsked?.options?.model),
          threadAsked?.options,
        )
      : null;
  const homeOwn: RunOptions | null = !threadId && homeStart ? { model: homeStart.model, effort: homeStart.effort, mode: homeStart.mode, speed: homeStart.speed } : null;
  const shownPicks: Record<string, RunOptions> =
    ownPicks && threadAgent ? { ...picks, [threadAgent]: ownPicks } : homeOwn && homeStart ? { ...picks, [homeStart.agent]: homeOwn } : picks;
  /** What goes with a message: the agent in use, and what is picked for it. */
  const outgoing: RunOptions = { ...(shownPicks[agent] ?? NOTHING_PICKED), agent, ...(led ? { ruddy: true } : {}) };

  useEffect(() => storeThreadPicks(threadPicks), [threadPicks]);

  // A thread opened for the first time keeps what it shows, so picks made elsewhere later leave it as it is.
  const keepShown = threadId && threadAgent && ownPicks && !threadPicks[threadId] && answered[threadAgent] ? threadId : null;
  useEffect(() => {
    if (!keepShown || !threadAgent || !ownPicks) return;
    keepThread(keepShown, { ...ownPicks, agent: threadAgent, ...(threadLed ? { ruddy: true } : {}) });
    // Only when a thread with nothing kept comes up; what it shows is read then.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [keepShown]);

  // The picks of threads that are gone are let go, once the threads have loaded. So, once, are those
  // that threads Ruddy asked for kept from the agent's last pick: they start again from what Ruddy
  // started them with (askedPicksMended).
  const pruned = useRef(false);
  useEffect(() => {
    if (pruned.current || !Object.keys(summaries).length) return;
    pruned.current = true;
    const mend = !askedPicksMended();
    setThreadPicks((all) => {
      const gone = Object.keys(all).filter((id) => !summaries[id] || (mend && Boolean(summaries[id].asked?.options)));
      if (!gone.length) return all;
      const left = { ...all };
      for (const id of gone) delete left[id];
      return left;
    });
    if (mend) markAskedPicksMended();
  }, [summaries]);

  // Changing the phone setting, reconnecting or updating the server can change the Codex catalog.
  const phone = usePhone();
  const codexState = phone?.codex ? phone.codexState : "off";
  const codexServerVersion = phone?.codex ? phone.serverVersion : null;
  const codexReady = agents?.some((agent) => agent.id === "codex" && agent.supported && agent.signedIn === true);
  const codexListed = Boolean(answered.codex);
  const codexServer = `${codexState} ${codexServerVersion}`;
  /** How that stood when Codex was last asked for its models. */
  const codexAskedOn = useRef(codexServer);
  // This and the next one before paint, so the picker never says for a frame that an agent about to be asked did not answer.
  useLayoutEffect(() => {
    if (!codexReady) return;
    const moved = codexServer !== codexAskedOn.current;
    codexAskedOn.current = codexServer;
    if (moved || !codexListed) void refreshOptions("codex", moved);
  }, [codexReady, codexListed, codexServer, refreshOptions]);

  // An agent that is signed in and has not listed its models is asked for them. This is how an
  // agent other than Claude Code gets asked at all, and how signing in outside Ruddy (in a
  // terminal, say) brings the models back when the window is next looked at.
  // What it listed before this launch is shown meanwhile, and asked for again all the same.
  const lacking = (agents ?? [])
    .filter((a) => a.id !== "codex" && a.supported && a.signedIn === true && !answered[a.id])
    .map((a) => a.id)
    .join(" ");
  /** Those that were lacking already: one that did not answer is not asked again because another one did. */
  const lacked = useRef<string[]>([]);
  useLayoutEffect(() => {
    const now = lacking.split(" ").filter(Boolean);
    const since = now.filter((id) => !lacked.current.includes(id));
    lacked.current = now;
    for (const id of since) void refreshOptions(id);
  }, [lacking, refreshOptions]);

  // The agent in use is asked without waiting to hear that it is signed in.
  const unheard = loaded && checkedAt === null && !agentStatus && !answered[agent] && !agentsOff.includes(agent) ? agent : null;
  useEffect(() => {
    if (unheard) void refreshOptions(unheard);
  }, [unheard, refreshOptions]);

  // One that did not answer goes on lacking, which asks nothing more of it. So each agent that could
  // be used and has listed nothing yet is asked again whenever the window is looked at.
  const unlisted = (askable(agents, agentsOff) ?? [])
    .filter((a) => !answered[a.id])
    .map((a) => a.id)
    .join(" ");
  useEffect(() => {
    const ask = () => {
      for (const id of unlisted.split(" ").filter(Boolean)) refreshOptions(id);
    };
    window.addEventListener("focus", ask);
    return () => window.removeEventListener("focus", ask);
  }, [unlisted, refreshOptions]);

  // The agent in use is asked what it has in this project: as either changes, as a turn starts or
  // ends (the agent may have written a skill), when the window is looked at again, and when a run
  // was told of others. Its models are not listed again for it.
  const offersHere = Boolean(answered[agent]);
  const openAtWork = Boolean(openSummary && isBusy(openSummary));
  useEffect(() => {
    if (!projectId || !offersHere || !api.projectCommands) return;
    let asked = 0;
    let current = true;
    const ask = () => {
      const mine = ++asked;
      // Without an answer the list stays as it was.
      api.projectCommands?.(agent, projectId).then(
        (commands) => current && mine === asked && setProjectCommands((was) => ({ ...was, [`${agent} ${projectId}`]: commands })),
        () => {},
      );
    };
    ask();
    window.addEventListener("focus", ask);
    const offCommands = api.onProjectCommands?.((which) => which === agent && ask());
    return () => {
      current = false;
      window.removeEventListener("focus", ask);
      offCommands?.();
    };
  }, [agent, projectId, offersHere, openAtWork]);
  /** What an agent offers in the open project, its commands there included. */
  const offeredHere = (id: string) => withProjectCommands(id, offered[id] ?? null, projectCommands[`${id} ${projectId}`]);

  /** How many threads are running on each agent now; signing an agent out stops them. */
  const runningByAgent = useMemo(() => {
    const counts: Record<string, number> = {};
    for (const t of allThreads) if (isBusy(t)) counts[t.agent] = (counts[t.agent] ?? 0) + 1;
    return counts;
  }, [allThreads]);

  // Updates: checked on a schedule, and the restart into one waits for running threads.
  useEffect(() => startUpdateChecks(), []);
  useEffect(() => setUpdateBusy(allThreads.filter(isBusy).length), [allThreads]);
  // The agents' own commands: checked quietly, and an update waits for that agent's running threads.
  useEffect(() => startCliUpdateChecks(), []);
  useEffect(() => setCliBusy(runningByAgent), [runningByAgent]);

  /** A thread is open and the next message goes to it: not a fork being written, nor a message for another agent. */
  const inThread = Boolean(threadId) && !draft && !picked;

  // A new thread starts from the team the project's newest thread kept, also where a usual team
  // is saved: asked again each time a new thread is being written, so a thread just started counts.
  useEffect(() => {
    if (!loaded || !projectId || inThread) return;
    let current = true;
    api
      .teamCarried(projectId)
      .then((team) => current && setCarried({ project: projectId, team }))
      .catch(() => current && setCarried({ project: projectId, team: null }));
    return () => {
      current = false;
    };
  }, [loaded, projectId, inThread, team, projectTeams]);

  /** Opens the card that says what the agent and the thread are, what has been used or how its MCP servers stand, and asks the agent for its part. */
  function openReport(kind: ReportKind) {
    if (!project) return;
    const id = Date.now();
    const own =
      kind === "status"
        ? [
            ownStatus({
              thread: inThread ? (openSummary?.title ?? openLoaded?.title ?? null) : null,
              agentName,
              version: agentStatus?.version ?? null,
              offered: offered[agent] ?? null,
              picked: shownPicks[agent] ?? NOTHING_PICKED,
              ranOn: inThread ? (openLoaded?.model ?? null) : null,
              folder: project.path,
            }),
          ]
        : kind === "context"
          ? [{ title: "This thread", rows: [{ value: `${agentName} says how full the context is with its replies. This thread has no count yet.` }] }]
          : [];
    setError(null);
    setSaid(null);
    setCard({ id, kind, agentName, pending: true, own });
    // An answer for a card that was dismissed, or asked for again since, is dropped.
    const settle = (news: Partial<ReportAsked>) => setCard((was) => (was?.id === id ? { ...was, pending: false, ...news } : was));
    api.report(kind, project.id, agent, inThread ? threadId : null, outgoing.model ?? null).then(
      (report) => settle({ report }),
      (err) => settle({ error: message(err) }),
    );
  }

  function renameThread(title: string) {
    if (threadId) api.renameThread(threadId, title).catch(fail);
  }

  /**
   * Takes the open thread's last turn back. What the user wrote in it goes into the box, to be
   * changed and sent again, unless something is written there already.
   */
  async function undoTurn() {
    const id = threadId;
    if (!id) return;
    setError(null);
    try {
      const read = (thread: Thread) => thread.items.flatMap((item) => (item.kind === "user" && !item.followUp ? [item] : []));
      const before = read(await api.getThread(id));
      // Read before it goes: the files of a message are had only while its thread has the message.
      const files = new Map<string, Attachment[]>();
      // The turn's first message, as `Thread::last_turn` in model.rs finds it.
      let first = before.length - 1;
      for (; first > 0; first -= 1) {
        const [prior, item] = [before[first - 1], before[first]];
        const together = prior.turnId || item.turnId ? prior.turnId === item.turnId : !!item.after && prior.after === item.after;
        if (!item.steered && !together) break;
      }
      for (const item of before.slice(Math.max(first, 0))) {
        if (item.attachments?.length) files.set(item.id, await api.messageAttachments(item.id).catch(() => []));
      }
      await api.threadDo(id, "undo");
      const left = new Set(read(await api.getThread(id)).map((item) => item.id));
      const gone = before.filter((item) => !left.has(item.id) && (!item.by || item.by === "phone"));
      const key = threadDraft(id);
      if (gone.length === 0 || getDraft(key)) return;
      restoreDraft(key, { text: gone.map((item) => item.text).join("\n\n"), attachments: gone.flatMap((item) => files.get(item.id) ?? []), at: Date.now() });
    } catch (err) {
      fail(err);
    }
  }

  /** The same point the Context card sets, from words: where the open thread's agent compacts by itself. */
  function autoCompactAt(at: number | null) {
    if (!threadId || !threadAgent) return;
    setError(null);
    setPointOf(threadAgent)(threadId, at).then((figures) => {
      // Said only where it was asked.
      if (threadIdRef.current !== threadId) return;
      setCard((was) => (was?.kind === "context" ? { ...was, error: undefined, report: { ...(was.report ?? { sections: [] }), context: figures } } : was));
      setSaid(at === null ? `${agentName} compacts where it does by itself again.` : `${agentName} compacts at ${tokensShort(at)} tokens on this model now.`);
    }, fail);
  }

  /** Copies the open thread's last reply, as the agent wrote it. */
  function copyLastReply() {
    const last = openLoaded?.items.filter((item) => item.kind === "text").pop();
    if (last?.kind !== "text") return;
    void copy(last.text).then((done) => (done ? setSaid("Copied the last reply.") : fail("The reply could not be copied.")));
  }

  function exportThread() {
    if (!threadId) return;
    api.exportThread(threadId).then((saved) => saved && setSaid(saved), fail);
  }

  /** The words that start a command for the open thread's agent, so a sent one is shown as one. */
  // eslint-disable-next-line react-hooks/exhaustive-deps
  const sentWords = useMemo(() => commandWords(threadAgent ? offeredHere(threadAgent) : null), [offered, projectCommands, projectId, threadAgent]);

  /** The models each agent has listed, by name, for Settings. */
  const modelsByAgent = useMemo(() => {
    const names: Record<string, string[]> = {};
    for (const [id, options] of Object.entries(offered)) {
      if (options) names[id] = options.models.filter((model) => model.value !== null).map((model) => model.name);
    }
    return names;
  }, [offered]);

  // What stands between the user and sending, and the way to Settings, which puts it right.
  const alert = !ready ? (
    <div className="alert" role="status">
      <span>
        {lack === "off"
          ? `${agentName} is switched off.`
          : lack === "out"
            ? agentStatus?.providers
              ? `${agentName} has no provider yet.`
              : `${agentName} is not signed in.`
            : `Ruddy can’t find ${agentName}.`}
      </span>
      <button
        type="button"
        className="pill tap"
        onClick={() => {
          // An agent that runs on providers is put right on their page.
          if (lack === "out" && agentStatus?.providers) openPiProviders();
          setSettingsPage("agents");
          setSettingsOpen(true);
        }}
      >
        {lack === "off" ? "Open Settings" : lack === "out" ? (agentStatus?.providers ? "Add a provider" : "Sign in") : "How to install"}
      </button>
    </div>
  ) : (
    error ? (
      <div className="alert" role="alert">
        <span>{error}</span>
        <button type="button" className="round plain" aria-label="Dismiss" onClick={() => setError(null)}>
          <Icon name="close" />
        </button>
      </div>
    ) : (
      said &&
      (typeof said === "string" ? (
        <div className="alert said" role="status">
          <span>{said}</span>
          <button type="button" className="round plain" aria-label="Dismiss" onClick={() => setSaid(null)}>
            <Icon name="close" />
          </button>
        </div>
      ) : (
        <SavedLine
          saved={said}
          onDismiss={() => setSaid(null)}
          onFail={(err) => {
            setSaid(null);
            fail(err);
          }}
        />
      ))
    )
  );

  /** The agents whose models are on their way: asked for them now, or still to answer the first check, and asked then. */
  const modelsComing = {
    ...loadingOptions,
    ...(checking && checkedAt === null ? Object.fromEntries(known.filter((a) => !agents?.includes(a)).map((a) => [a.id, true])) : {}),
  };

  // An agent switched off stays out of the picker; with the agent in use off there is nothing to pick.
  // In the box's row (C of the mic-and-agents mocks): the mode and the model with its team at the left
  // after + and /, then a gap, then the ring, the mic and send at the right: who answers on one side,
  // how you talk to it on the other, so the mic never sits against the agents' faces.
  const controls = !agentsOff.includes(agent) ? (
    <>
      <ModeButton
        offered={offered[agent]}
        picked={shownPicks[agent] ?? NOTHING_PICKED}
        agentName={agentName}
        onMode={(mode) => {
          const next = { ...(shownPicks[agent] ?? NOTHING_PICKED), mode };
          const theirs = listFor(agent, next.model);
          pick(agent, theirs ? fit(next, theirs) : next, false);
        }}
      />
      <ModelPicker
        // An agent Ruddy cannot run yet has no switch; its tab stays, to say why.
        agents={known.filter((a) => !a.supported || !agentsOff.includes(a.id))}
        offered={offered}
        loadingOptions={modelsComing}
        onRetryOptions={retryOptions}
        picks={shownPicks}
        agent={agent}
        threadAgent={threadAgent}
        ruddy={led}
        threadRuddy={threadLed}
        startsNewThread={picked !== null}
        onPick={pick}
        onStay={stay}
        onSettings={() => {
          setSettingsPage("agents");
          setSettingsOpen(true);
        }}
      />
      <span className="ctl-gap" aria-hidden="true" />
    </>
  ) : null;

  const openStatus = openSummary?.status ?? openLoaded?.status;
  const openBusy = openStatus === "working" || openStatus === "waiting";
  // Codex, Antigravity and Grok Build have finished their run while they wait for their plan to be approved.
  const waitsForPlan = (threadAgent === "codex" || threadAgent === "agy" || threadAgent === "grok") && openStatus === "waiting"
    && openLoaded?.items.some((item) => item.kind === "approval" && item.plan && item.state === "pending");
  const hasActiveRun = openBusy && !waitsForPlan;

  // A message to Ruddy can change who it may ask: the thread keeps it, unless it is for that
  // message only. Save as usual keeps it for the project or for every project.
  // A fork that is being written starts from its thread's team, and carries none. The team shows in
  // the model picker's Ruddy tab also before Ruddy leads, and goes with a message only once it does.
  // While Ruddy works in the thread, a change can be put in force at once, for its next hand-offs.
  const ruddyWorks = Boolean(inThread && threadId && threadLed && hasActiveRun);
  // A kind of work keeps only the texts that are not the usual teams' own.
  knowUsual(team, (projectId && projectTeams[projectId]) || null);
  const teamSetup: TeamSetup | null =
    ready && team && teamWords && !draft
      ? {
          // The box's place: picking a model for Ruddy to lead with, here or for a thread of its
          // own, keeps what was set before it.
          key: threadId ? threadId : `new:${projectId}`,
          // A text the project's own team leaves out is every project's.
          usual: resolvedTeam(projectId ? projectTeams[projectId] : null, team),
          project: project ? { id: project.id, name: project.name } : null,
          own: inThread ? (openLoaded?.team?.own ?? null) : null,
          ...(ruddyWorks && threadId && {
            now: openLoaded?.team?.now ?? null,
            atWork: atWorkFor(allThreads, threadId),
            onApply: (t, scope, note, shown, workers) => api.teamApply(threadId, t, scope, note, shown, workers),
          }),
          carried: !inThread && carried?.project === projectId ? carried.team : null,
          words: teamWords,
          agents: askable(known, agentsOff),
          offered,
          onUsual: saveUsual,
          // Keep a newly selected team's edits for the next run while a follow-up joins the current run.
          leads: led && (!inThread || threadLed || !hasActiveRun),
        }
      : null;

  // What "/" lists in the composer: Ruddy's own actions, the picks a message goes with, and
  // what the agent in use lists for itself. An agent switched off has nothing to be asked.
  const commands =
    project && !agentsOff.includes(agent)
      ? buildCommands({
          agent,
          agentName,
          offered: listFor(agent, (shownPicks[agent] ?? NOTHING_PICKED).model) ? offeredHere(agent) : null,
          picked: shownPicks[agent] ?? NOTHING_PICKED,
          inThread,
          canCopy: Boolean(openLoaded?.items.some((item) => item.kind === "text")),
          canUndo: Boolean(openLoaded?.items.some((item) => item.kind === "user" && !item.followUp)),
          loop: (!draft && openLoaded?.repeat) || null,
          busy: Boolean(threadId) && !draft && openBusy,
          canFork: Boolean(openLoaded) && !draft && !picked,
          theme: themeChoice,
          reviewOpen,
          sidebarOpen,
          onPick: (next) => pick(agent, next, false),
          onNewThread: newThread,
          onFork: () => void startFork(null),
          onStop: () => threadId && stop(threadId),
          onUndo: () => void undoTurn(),
          onSettings: () => setSettingsOpen(true),
          onReview: toggleReview,
          onSidebar: toggleSidebar,
          onTheme: chooseTheme,
          onStatus: () => openReport("status"),
          onUsage: () => openReport("usage"),
          onMcp: () => openReport("mcp"),
          onContext: () => openReport("context"),
          onAutoCompact: autoCompactAt,
          onRename: renameThread,
          onCopy: copyLastReply,
          onExport: exportThread,
        })
      : undefined;
  // How full the open thread's context is: the ring beside the mic, the line under the box
  // close to compacting, and the card the ring and /context open.
  const counted = inThread ? contextOf(openLoaded?.tokens) : null;
  const threadAgentName = threadAgent ? (agents?.find((a) => a.id === threadAgent)?.name ?? AGENT_NAMES[threadAgent] ?? threadAgent) : agentName;
  const compactable = Boolean(threadAgent && canCompact(threadAgent));
  const threadBusy = Boolean(threadId) && !draft && (openStatus === "working" || openStatus === "waiting");
  const contextOpen = card?.kind === "context";
  // While the agent works, Compact is queued for the end of the turn: sent now it would be plain words.
  const compactQueued = Boolean(openLoaded?.items.some((item) => item.kind === "user" && item.followUp === "held" && item.text.trim() === "/compact"));
  const compactNow = () => {
    setCard(null);
    void reply("/compact", [], false, threadBusy ? { queue: true } : undefined);
  };
  // The auto-compact window, offered in the card as Claude's app offers it: Claude Code takes
  // /autocompact; Antigravity's is kept by Ruddy per model and passed to its next run.
  // Antigravity, Grok Build, Codex and Pi: Ruddy keeps the pick (or writes it into Pi's settings), and the open card shows it.
  const pickAutoCompact = (value: "auto" | number) => {
    if (!threadId || card?.kind !== "context") return;
    const id = card.id;
    setPointOf(threadAgent)(threadId, value === "auto" ? null : value)
      .then((figures) =>
        setCard((was) => (was?.id === id ? { ...was, error: undefined, report: { ...(was.report ?? { sections: [] }), context: figures } } : was)),
      )
      .catch((err) => setCard((was) => (was?.id === id ? { ...was, error: String(err) } : was)));
  };
  const autoWindow =
    card?.kind === "context" && counted && threadAgent && ["claude", "agy", "grok", "codex", "pi"].includes(threadAgent)
      ? autoWindowOf(
          card.report?.context ?? null,
          counted.used,
          threadAgent === "claude"
            ? (value) => {
                setCard(null);
                void reply(`/autocompact ${value}`, [], false);
              }
            : pickAutoCompact,
          threadAgentName,
          threadAgent,
        )
      : null;
  const reportCard =
    card &&
    (card.kind === "context" && counted ? (
      <ContextCard
        count={counted}
        agentName={threadAgentName}
        modelName={openLoaded?.model ? (modelName(openLoaded.model, threadAgent ? (offered[threadAgent] ?? null) : null) ?? openLoaded.model) : null}
        asked={{ pending: card.pending, figures: card.report?.context ?? null, error: card.error }}
        busy={threadBusy}
        queued={compactQueued}
        canCompact={compactable}
        autoWindow={autoWindow}
        onCompact={compactNow}
        onNewThread={() => {
          setCard(null);
          newThread();
        }}
        onDismiss={() => setCard(null)}
      />
    ) : (
      <ReportCard asked={card} onDismiss={() => setCard(null)} />
    ));
  // With the ring there, the Context card floats over the thread from it, as the model's panel does,
  // instead of joining the cards over the box and pushing the thread up.
  const contextPops = Boolean(contextOpen && counted && threadAgent);
  const meter =
    counted && threadAgent ? (
      <ContextRing
        count={counted}
        agentName={threadAgentName}
        named={threadAgent === "claude"}
        open={contextOpen}
        onToggle={() => (contextOpen ? setCard(null) : openReport("context"))}
        card={contextPops ? reportCard : null}
        onClose={() => setCard(null)}
        compact={compactable ? { busy: threadBusy, queued: compactQueued, onCompact: compactNow } : undefined}
      />
    ) : null;

  // A thread Ruddy asked for: what it goes by, and the thread that asked while it is still here.
  const askedOpen = openSummary?.asked ?? openLoaded?.asked ?? null;
  const asker = askedOpen ? summaries[askedOpen.by] : undefined;
  // The commit card: a message to commit goes to the open thread, in a team to its manager,
  // and from a project's home to a new thread. The files of the whole team count as its own.
  const manager = asker ?? (openSummary?.ruddy ? openSummary : undefined);
  const commitTo: CommitTo | undefined = !projectId
    ? undefined
    : manager
      ? {
          ours: [manager.id, ...Object.values(summaries).filter((t) => t.asked?.by === manager.id).map((t) => t.id)],
          oursName: "This swarm",
          target: { name: manager.title, agent: manager.agent, lead: true, away: manager.id !== threadId },
          about: manager.title,
          onSend: (text) => (manager.id === threadId ? sendComments(text) : sendTo(manager.id, text)),
          onView: () => visit({ projectId, threadId: manager.id }),
        }
      : threadId && !draft
        ? {
            ours: [threadId],
            oursName: "This thread",
            target: { name: openSummary?.title ?? openLoaded?.title ?? "This thread", agent: threadAgent ?? agent, lead: false, away: false },
            about: openSummary?.title ?? openLoaded?.title ?? null,
            onSend: sendComments,
          }
        : {
            ours: [],
            oursName: null,
            target: { name: "New thread", agent, lead: !!outgoing.ruddy, away: false },
            about: null,
            onSend: sendComments,
          };
  const openThread: OpenThread | null =
    threadId && (openLoaded || openSummary)
      ? {
          id: threadId,
          title: openSummary?.title ?? openLoaded?.title ?? "",
          agent: openSummary?.agent ?? openLoaded?.agent ?? "",
          status: openSummary?.status ?? openLoaded?.status ?? "idle",
          lastActiveAt: openSummary?.lastActiveAt ?? openLoaded?.lastActiveAt ?? 0,
          parentTitle: openSummary?.parentTitle ?? null,
          modelName: openLoaded ? modelName(openLoaded.model, offered[openLoaded.agent] ?? null) : null,
          ruddy: Boolean(openSummary?.ruddy ?? openLoaded?.team),
          asked: askedOpen ? { name: askedOpen.name, by: asker ? { id: asker.id, title: asker.title } : null } : null,
          withRuddy: openSummary ? withRuddy(openSummary) : false,
          apps: openLoaded?.apps ?? [],
          logsCleaned: Boolean(openSummary?.logsCleaned ?? openLoaded?.logsCleaned),
        }
      : null;
  // A fork that is being written is named after its thread, and is no thread yet.
  const headThread: OpenThread | null =
    openThread && draft ? { ...openThread, title: `Fork of ${openThread.title}`, status: "idle", draft: true } : openThread;

  let main;
  if (settingsOpen) {
    main = (
      <Settings
        // The swarm's page has a row for every agent there may be; the agents' own says how each one is.
        agents={settingsPage === "team" || settingsPage === "prompts" ? known : agents}
        checkedAt={checkedAt}
        checking={checking}
        off={agentsOff}
        running={runningByAgent}
        models={modelsByAgent}
        theme={themeChoice}
        motion={motionChoice}
        systemMotion={systemMotion}
        team={team}
        onTeam={(next) => void saveTeam(next).catch(fail)}
        offered={offered}
        teamWords={teamWords}
        loadingOptions={modelsComing}
        onRetryOptions={retryOptions}
        project={project ? { id: project.id, name: project.name } : null}
        projectTeam={project ? (projectTeams[project.id] ?? null) : null}
        onProjectTeam={(next) => {
          if (project) void saveProjectTeam(project.id, next).catch(fail);
        }}
        onToggle={toggleAgent}
        onTheme={chooseTheme}
        onMotion={chooseMotion}
        onCheck={(fresh) => {
          refreshAgents(fresh);
          for (const a of agents ?? []) if (a.supported && a.signedIn !== false) refreshOptions(a.id, fresh);
        }}
        page={settingsPage}
        onPage={setSettingsPage}
        tabs={!(sidebarDrag ?? sidebarOpen)}
      />
    );
  } else if (!project) {
    main = loaded ? (
      <Start
        ready={ready}
        blocked={`${lack === "off" ? "Switch on" : lack === "out" ? "Sign in to" : "Install"} ${agentName} to start`}
        error={alert}
        controls={controls}
        teamSetup={teamSetup}
        onStart={startIn}
        agentName={agentName}
      />
    ) : (
      <main className="col main" />
    );
  } else if (threadId) {
    main = thread ? (
      <ThreadView
        project={project}
        thread={draft ? draft.thread : thread}
        error={alert}
        controls={controls}
        teamSetup={teamSetup}
        elsewhere={elsewhere?.threadId === thread.id ? (led ? "Ruddy" : agentName) : null}
        parent={
          draft
            ? { id: thread.id, title: thread.title }
            : thread.parentId && summaries[thread.parentId]
              ? { id: thread.parentId, title: summaries[thread.parentId].title }
              : null
        }
        forks={projectThreads.filter((t) => t.parentId === thread.id)}
        draft={draft ? { text: draft.text, attachments: draft.attachments } : null}
        onReply={draft ? sendFork : reply}
        onAnswer={answer}
        onStop={stop}
        onResume={resume}
        onFork={(messageId) => void startFork(messageId)}
        onOpenThread={(id) => visit({ projectId: project.id, threadId: id })}
        threads={summaries}
        modelLabel={(agentId, model) => modelName(model, offered[agentId] ?? null)}
        onAnswerIn={(id, approvalId, choice) => void api.answerApproval(id, approvalId, choice).catch(fail)}
        onAnswerQuestionsIn={(id, approvalId, answers) =>
          api.answerQuestions(id, approvalId, answers).then(
            () => true,
            (err) => {
              fail(err);
              return false;
            },
          )
        }
        onSendIn={answerAgent}
        commands={commands}
        agentName={agentName}
        commandWords={sentWords}
        onDo={threadDo}
        card={card && reportCard && !contextPops ? { id: card.id, node: reportCard } : null}
        meter={meter}
        onSide={askSide}
      />
    ) : (
      <main className="col main" aria-busy="true" />
    );
  } else {
    main = (
      <Home
        project={project}
        threads={projectThreads}
        ready={ready}
        blocked={`${lack === "off" ? "Switch on" : lack === "out" ? "Sign in to" : "Install"} ${agentName} to start`}
        error={alert}
        controls={controls}
        teamSetup={teamSetup}
        onOpen={(id) => visit({ projectId: project.id, threadId: id })}
        onSend={send}
        commands={commands}
        agentName={agentName}
        card={reportCard}
      />
    );
  }

  // Settings has the card to itself. While a drag takes the right pane away or brings
  // it back, the card lays out as the drag has it, and the pane stays in the page for it.
  // The side chat is the open thread's, on an agent that can answer on the side. On another
  // thread the pane shows what it would have, and the side chat comes back with its thread.
  const sideHere = Boolean(threadId && !draft && threadAgent && canAnswerAside(threadAgent) && !settingsOpen);
  const sideWanted = Boolean(sideHere && threadId && sideOn.has(threadId));
  const paneOpen = reviewOpen || sideWanted;
  const showReview = Boolean(project && !settingsOpen && (paneOpen || reviewDrag));
  const reviewShown = Boolean(project && !settingsOpen && (reviewDrag ?? paneOpen));
  const reviewShowing: Showing = { onDrag: setReviewDrag, onEnd: settleReview };
  const showSideTab = Boolean(showReview && sideWanted);
  // Check before mounting: changing projects used to open the previous thread's
  // native page again in the new project before the thread effect cleared it.
  // The Page tab shows only once there is a page: one open, or one the thread made or linked.
  const openedHere = opened[threadId ?? projectId ?? ""];
  const threadPages = useMemo(() => [...(openedHere ?? []), ...pagesOf(openLoaded)], [openedHere, openLoaded]);
  const pageHere = Boolean(page) || threadPages.length > 0;
  const showPageTab =
    showReview && !showSideTab && pageHere && pageAt?.projectId === projectId && pageAt.threadId === threadId;
  const hereSide = threadId ? sideChats[threadId] : undefined;
  const hereFresh = threadId ? unseen(hereSide, sideSeen[threadId]) : false;
  const rightWide = showPageTab ? pageWide : showSideTab ? false : reviewWide;
  // Review keeps its place, its open files and its comments while a page or the side chat is in front of it.
  const reviewFront = showReview && !showPageTab && !showSideTab;
  useEffect(() => {
    if (!showReview) setReviewKept(null);
    else if (reviewFront) setReviewKept(projectId);
  }, [showReview, reviewFront, projectId]);
  useLayoutEffect(() => {
    if (reviewFront) return;
    for (const media of document.querySelectorAll<HTMLMediaElement>('[aria-label="Review changes"] :is(audio, video)')) media.pause();
  }, [reviewFront]);

  // A side chat on screen is seen, answers and all.
  useEffect(() => {
    if (showSideTab && threadId) markSideSeen(threadId);
  }, [showSideTab, threadId, hereSide, markSideSeen]);

  // A thread's row says when its side chat is answering, or has an answer not seen yet.
  const sideMarks = useMemo(() => {
    const marks: Record<string, SideMark> = {};
    for (const [id, exchanges] of Object.entries(sideChats)) {
      if (unseen(exchanges, sideSeen[id])) marks[id] = "new";
      else if (exchanges.some(answering)) marks[id] = "answering";
    }
    return marks;
  }, [sideChats, sideSeen]);

  // The buttons that open a page say when it is the one showing.
  useEffect(() => {
    setShowing(showPageTab ? page : null);
  }, [showPageTab, page]);

  // A native page can outlive the interface, e.g. if WebKit reloads it. Also
  // put both views away on startup, when closing a different tab, and for a file the tab draws itself.
  useLayoutEffect(() => {
    if (!showPageTab || !isNative(page)) void api.pageClose().catch(fail);
  }, [showPageTab, page, paneOpen, fail]);

  // Every changed file of the project's own, the new ones Review has not listed yet too (it lists
  // them 500 at a time). Installed packages are counted on their own rows in Review, not here.
  // In a folder without git, the count the Review chip shows for the span picked.
  const folderCount =
    review && !review.isRepo && project ? spanCounts(review.files, Date.now(), turnAt)[spanShown(spanPicked.get(project.id), turnAt)] : undefined;
  const changed = review ? (folderCount ?? review.files.length + (review.more?.count ?? 0)) : 0;
  const committed = Boolean(review?.isRepo && changed === 0 && !review.packages?.length);
  const tabs = (
    <div className="pane-tabs" role="tablist" aria-label="Right pane">
      <button
        type="button"
        role="tab"
        className="pane-tab"
        aria-selected={!showPageTab && !showSideTab}
        onClick={() => paneTo("review")}
      >
        Review
        {changed > 0 && <span className="pane-count">{changed.toLocaleString()}</span>}
        {committed && (
          <span className="pane-tick" title="All committed">
            <Icon name="check" small />
            <span className="sr-only">, all committed</span>
          </span>
        )}
      </button>
      {pageHere && (
        <button
          type="button"
          role="tab"
          className="pane-tab"
          aria-selected={showPageTab}
          onClick={() => paneTo("page")}
        >
          Page
        </button>
      )}
      {sideHere && (
        <button
          type="button"
          role="tab"
          className="pane-tab"
          aria-selected={showSideTab}
          title={threadAgent ? sideTip(threadAgent, AGENT_NAMES[threadAgent] ?? threadAgent) : undefined}
          onClick={() => openSide(false)}
        >
          {ownTitlebar ? (
            // A tight pane keeps "Side" (side.css).
            <span>
              Side<span className="pane-tab-more"> chat</span>
            </span>
          ) : (
            "Side chat"
          )}
          {hereFresh && !showSideTab && (
            <>
              <span className="pane-new" aria-hidden="true" />
              <span className="sr-only">, a new answer</span>
            </>
          )}
        </button>
      )}
    </div>
  );
  const paneButton = (
    <PaneButton open={reviewShown} changes={changed} fresh={Boolean(sideHere && hereFresh && !showSideTab)} onClick={togglePane} />
  );
  // On Windows the window's buttons lie over the pane's head, so beside the conversation the pane
  // leaves its button in the card's head, where there is room for it.
  const paneBeside = ownTitlebar && reviewShown && !rightWide && !narrow;
  const paneTail = paneBeside ? null : paneButton;

  // Layout A: the projects (with the open project's threads) beside one card holding
  // the head, the conversation and the right pane. There is no bar across the top:
  // the projects' top row and the card's head are what you drag the window by.
  // On macOS the sidebar button sits beside the window buttons, in the same place whether the
  // projects show or not (Apple puts it at the toolbar's leading edge).
  // While a drag takes the projects away or brings them back, the window follows it.
  const sidebarShown = sidebarDrag ?? sidebarOpen;
  const sidebarShowing: Showing = { onDrag: setSidebarDrag, onEnd: settleSidebar };
  const sideToggle = (
    <button
      ref={sideToggleRef}
      type="button"
      className="rb side-toggle"
      aria-label={sidebarOpen ? "Hide sidebar" : "Show sidebar"}
      aria-expanded={sidebarOpen}
      aria-controls={sidebarOpen ? "sidebar" : undefined}
      aria-keyshortcuts={isMac ? "Meta+B" : "Control+B"}
      onClick={toggleSidebar}
    >
      <Icon name="sidebar" />
      {!sidebarOpen && <UpdateDot />}
      <span className="tip" aria-hidden="true">
        {sidebarOpen ? "Hide sidebar" : "Show sidebar"}
        <kbd>{keys("⌘B")}</kbd>
      </span>
    </button>
  );
  // On Windows the button ends the projects' top row, across from the duck, and takes the
  // card's corner while they are hidden.
  const toggleInSidebar = ownTitlebar && sidebarShown;
  return (
    <div className={sidebarShown ? "app" : "app no-side"}>
      {ownTitlebar && (
        <TitleBar
          // Beside the pane's tabs alone there is nothing to part the window's buttons from.
          divider={settingsOpen || Boolean(project && (!paneBeside || showPageTab || (showSideTab && hereSide?.length)))}
        />
      )}
      {confirming && (
        <ThreadConfirmDialog
          {...confirming}
          agentName={(agent) => agents?.find((a) => a.id === agent)?.name ?? AGENT_NAMES[agent] ?? agent}
          onConfirm={confirmed}
          onCancel={() => setConfirming(null)}
        />
      )}
      <MediaLightboxHost />
      {undo && (
        <div className="undo-toast" role="status">
          <span>{undo.text}</span>
          {undo.run && (
            <button
              type="button"
              onClick={() => {
                undo.run?.();
                setUndo(null);
              }}
            >
              Undo
            </button>
          )}
        </div>
      )}
      {usageOpen && (
        <UsagePopover
          usage={usage}
          beside={sidebarOpen || Boolean(sidebarDrag)}
          onClose={closeUsage}
          onSettings={() => {
            closeUsage();
            setSettingsPage("agents");
            setSettingsOpen(true);
          }}
        />
      )}
      {!toggleInSidebar && sideToggle}
      <div className="body" data-tauri-drag-region>
        {/* With the projects hidden, the window's left edge drags them back out, as in Claude. */}
        {!sidebarOpen && (
          <EdgeStrip panel={SIDEBAR_PANEL} side="left" showing={sidebarShowing} onOpen={() => settleSidebar(true)} />
        )}
        {(sidebarOpen || sidebarDrag) && (
          <Sidebar
            projects={projects}
            threads={allThreads}
            activeId={projectId}
            threadId={threadId}
            // Until all have answered, its foot names those that are ready, and not the first one that is not.
            agents={checkedAt !== null || agents?.some((a) => a.supported && a.signedIn === true && !agentsOff.includes(a.id)) ? agents : null}
            off={agentsOff}
            theme={theme}
            settingsOpen={settingsOpen}
            settingsPage={settingsPage}
            onSettingsPage={setSettingsPage}
            onCloseSettings={() => setSettingsOpen(false)}
            forkDraft={draft ? { parentId: draft.parentId } : null}
            onNew={newThread}
            onSelect={selectProject}
            onOpen={(toProject, toThread) => visit({ projectId: toProject, threadId: toThread })}
            onAdd={addProject}
            onToggleTheme={toggleTheme}
            onSettings={() => setSettingsOpen((was) => !was)}
            onPhone={() => {
              setSettingsPage("phone");
              setSettingsOpen(true);
            }}
            onRowAction={(action, ids) => void rowAction(action, ids)}
            onRename={(id, title) => void api.renameThread(id, title).catch(fail)}
            onDiscardDraft={discardDraftAt}
            usage={usage}
            usageOpen={usageOpen}
            onUsage={() => setUsageOpen((was) => !was)}
            sideMarks={sideMarks}
            showing={sidebarShowing}
            toggleButton={toggleInSidebar ? sideToggle : undefined}
          />
        )}
        <div
          ref={cardRef}
          className={reviewShown ? (rightWide ? "card with-review review-wide" : "card with-review") : "card"}
          onScroll={pinCard}
        >
          <CardHead
            project={project}
            thread={headThread}
            sidebarOpen={sidebarShown}
            settings={settingsOpen}
            onCloseSettings={() => setSettingsOpen(false)}
            onRemoveProject={removeProject}
            onFork={() => void startFork(null)}
            onNew={newThread}
            onOpenThread={(id) => summaries[id] && visit({ projectId: summaries[id].projectId, threadId: id })}
            onAlwaysApps={() => {
              setSettingsPage("apps");
              setSettingsOpen(true);
            }}
            paneButton={reviewShown && !paneBeside ? null : paneButton}
          />
          {main}
          {/* With the right pane closed, the card's right edge drags it back out. */}
          {project && !settingsOpen && !paneOpen && (
            <EdgeStrip panel={REVIEW_PANEL} side="right" showing={reviewShowing} onOpen={() => settleReview(true)} />
          )}
          {project && showPageTab && (
            <PagePane
              key={project.id}
              project={project}
              thread={openLoaded}
              pages={threadPages}
              target={page}
              reloadKey={pageReload}
              lead={tabs}
              tail={paneTail}
              wide={pageWide}
              onWide={setPageWide}
              showing={reviewShowing}
              onPick={setPage}
              onClose={() => settleReview(false)}
              onError={setError}
            />
          )}
          {project && showSideTab && threadId && threadAgent && (
            <SidePane
              lead={tabs}
              tail={paneTail}
              thread={{ id: threadId, title: openThread?.title ?? "" }}
              agent={threadAgent}
              agentName={AGENT_NAMES[threadAgent] ?? threadAgent}
              exchanges={hereSide ?? []}
              focusKey={sideFocus}
              showing={reviewShowing}
              onAsk={askSide}
              onClear={() => {
                const at = threadId;
                api.sideClear(at).then(() => putSide({ threadId: at, exchanges: [] }), fail);
              }}
              onOpenAsThread={() => void startFork(null, asMessage(hereSide ?? []))}
              onClose={closeSide}
            />
          )}
          {project && showReview && (reviewFront || reviewKept === project.id) && (
            <Activity mode={reviewFront ? "visible" : "hidden"}>
              <ReviewPanel
                key={project.id}
                lead={reviewFront ? tabs : null}
                tail={reviewFront ? paneTail : undefined}
                review={review}
                projectId={project.id}
                projectPath={project.path}
                target={openThread?.title || null}
                wide={reviewWide}
                onWide={setReviewWide}
                showing={reviewShowing}
                onClose={() => settleReview(false)}
                onMore={showMoreFiles}
                onSendComments={sendComments}
                commit={commitTo}
                onRefresh={refreshReview}
                turnAt={turnAt}
                onSpan={() => setSpanAgain((n) => n + 1)}
              />
            </Activity>
          )}
        </div>
      </div>
    </div>
  );
}
