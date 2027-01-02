import { convertFileSrc, invoke, isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { homeDir } from "@tauri-apps/api/path";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { ask, open } from "@tauri-apps/plugin-dialog";
import { openUrl, revealItemInDir } from "@tauri-apps/plugin-opener";
import { demoApi } from "./demo";
import type { MediaFile } from "./media";
import type { Detail } from "./details";
import type { LinkApp, LinkFile, Opened } from "./links";
import { nativePages, showPage, targetOfLink } from "./pages";
import type { NativeTarget, PageEvent, PageShown, PreviewSource, Rect } from "./pages";
import type { PiHow, PiListed, PiSignInEvent } from "./piTypes";
import { assembleSystemFor } from "./assemble";
import type { AssembleAsk, Assembled } from "./assemble";
import type { SideChat } from "./side";
import type {
  AgentOptions,
  AgentStatus,
  AgyPairing,
  AgyQuota,
  Answer,
  AppData,
  Attachment,
  BrowserStatus,
  BrowserSwitches,
  CommandOption,
  OpenBrowsers,
  PageOpened,
  CodexComputerUseStatus,
  ComputerApp,
  DictationEvent,
  DraftAsk,
  Drafted,
  DictationLocale,
  VoiceActive,
  VoiceView,
  Pairing,
  PhoneView,
  ForkDraft,
  Picture,
  PackageFiles,
  PullRequest,
  Project,
  Report,
  ReportKind,
  ContextFigures,
  Review,
  RunOptions,
  Saved,
  Sent,
  SignInEvent,
  CliUpdate,
  CliUpdateEvent,
  OpenThreadMenu,
  RetentionPolicy,
  StorageStats,
  CleanOptions,
  CleanResult,
  Thread,
  ThreadEvent,
  UsageView,
} from "./types";

/** A box's words and cards as they were kept: `key` is `thread:<id>`, or `new:<project id>` for a project's new thread. */
export interface KeptDraft {
  key: string;
  text: string;
  attachments: Attachment[];
  at: number;
}

/** A file as the Page tab draws it (src-tauri/src/preview.rs). */
export interface PreviewFile {
  /** The whole path, links followed. */
  path: string;
  name: string;
  /** `none`: nothing the window can draw, and `refused` says why. */
  kind: "image" | "video" | "audio" | "pdf" | "text" | "none";
  mediaType: string | null;
  bytes: number;
  /** When it was last written, in milliseconds. */
  modified: number;
  /** A text's words. */
  text: string | null;
  refused: "tooBig" | "binary" | null;
}

export interface Api {
  load(): Promise<AppData>;
  /**
   * Saves the usual team: who Ruddy may ask, what for, on which model, and its words. With a
   * project, that project's own; null for a project takes its own away.
   */
  setTeam(team: import("./types").Team | null, project?: string | null): Promise<void>;
  /** The team a new thread in the project starts from: its newest thread's own. */
  teamCarried(project: string): Promise<import("./types").Team | null>;
  /** Puts a team in force for the turn under way in a thread Ruddy leads, and tells Ruddy (`team.rs` `team_apply`). False where that turn had ended: nothing was changed. */
  teamApply(threadId: string, team: import("./types").Team, scope: string, note: string[], shown: import("./types").TeamShown[], workers: { thread: string; to: string }[]): Promise<boolean>;
  /**
   * Every agent and where its command is. `fresh` asks the login shell for its PATH again. It takes as
   * long as the slowest agent does; `onAgentStatus` has each one before that, with this `check`'s number.
   */
  agentsStatus(fresh?: boolean, check?: number): Promise<AgentStatus[]>;
  /** One agent has answered a check: its status, and the number `agentsStatus` was given for the check. */
  onAgentStatus?(handler: (status: AgentStatus, check?: number) => void): () => void;
  /** Keeps the command chosen for an agent, or (null) goes back to finding it. Refuses a path it cannot run. */
  setAgentCommand(agent: string, path: string | null): Promise<void>;
  /** Runs the agent's command with `--version`: the version it says. Rejects with why it said none. */
  testAgentCommand(agent: string): Promise<string>;
  /** Asks for a command in a file panel, opened at `near`. Null when nothing was picked. */
  pickCommand(name: string, near?: string | null): Promise<string | null>;
  /** Starts the agent's own sign-in. What it prints and how it ends arrive through `onSignIn`. */
  signIn(agent: string): Promise<number>;
  /** Types one line to a running sign-in: the code its page showed. */
  signInReply(agent: string, text: string): Promise<void>;
  cancelSignIn(agent: string): Promise<void>;
  /** Signs the agent out with its own command. Its running threads stop first. */
  signOut(agent: string): Promise<void>;
  onSignIn(handler: (event: SignInEvent) => void): () => void;
  /** Each installed agent's version, the newest out, and how it is updated. `fresh` asks the release servers again. */
  cliUpdates(fresh?: boolean): Promise<CliUpdate[]>;
  /** Starts the agent's update. What it prints and how it ends arrive through `onCliUpdate`. Refused while its threads run. */
  cliUpdate(agent: string): Promise<number>;
  cancelCliUpdate(agent: string): Promise<void>;
  /** Opens the app that carries the agent's command (ChatGPT, DeepSeek Harness): it updates it. */
  openCliApp(agent: string): Promise<void>;
  onCliUpdate(handler: (event: CliUpdateEvent) => void): () => void;
  /** Pi's model providers: which it has, which are ready, and how each is signed in. Takes a moment. */
  piProviders(): Promise<PiListed>;
  /** Starts signing Pi in to a provider, with an account or a key. What Pi asks and how it ends arrive through `onPiSignIn`. */
  piSignIn(provider: string, how: PiHow): Promise<number>;
  /** Answers a question of a sign-in, by its id. Null skips the question. */
  piReply(provider: string, id: number, value: string | null): Promise<void>;
  piCancel(provider: string): Promise<void>;
  /** Takes a provider's sign-in or key out of Pi. Pi's running threads on it stop first. */
  piSignOut(provider: string): Promise<void>;
  onPiSignIn(handler: (event: PiSignInEvent) => void): () => void;
  /** What is left of Antigravity's plan, by family of models. Takes a few seconds. */
  agyUsage(): Promise<AgyQuota[]>;
  /** How much of each plan is used, as it was said last. Nobody is asked. */
  usageCached(): Promise<UsageView>;
  /**
   * Asks these agents how much of their plans is used, and does not wait: `onUsage` has each as it
   * answers. One asked a moment ago is left alone unless `force`. What `forget` names is let go of
   * first: its account changed.
   */
  usageRefresh(agents: string[], force?: boolean, forget?: string[]): Promise<UsageView>;
  onUsage(handler: (view: UsageView) => void): () => void;
  /** The models, thinking levels and modes one agent offers. Claude Code's, when none is named. `fresh` asks the agent again. */
  agentOptions(agent?: string, fresh?: boolean): Promise<AgentOptions>;
  /**
   * The commands, skills and prompts one agent has in a project, read there without listing its
   * models again. Not in the preview, whose projects have no folder.
   */
  projectCommands?(agent: string, projectId: string): Promise<CommandOption[]>;
  /** A run was told of other commands than its project had: the agent whose list to read again. */
  onProjectCommands?(handler: (agent: string) => void): () => void;
  /** The browser each run is given: ready or not, and what is missing. Null if the app cannot say. */
  browserStatus(): Promise<BrowserStatus | null>;
  onBrowser(handler: (status: BrowserStatus) => void): () => void;
  /** Whether agents get the browser, and Claude Code the user's own Chrome. Null if the app cannot say. */
  browserSwitches(): Promise<BrowserSwitches | null>;
  /** Turns one of the two on or off, for the runs that start from now on. */
  browserSwitch(which: "hidden" | "chrome", on: boolean): Promise<BrowserSwitches>;
  /** The hidden browsers that are open now, and after how long an unused one closes. Null if the app cannot say. */
  openBrowsers(): Promise<OpenBrowsers | null>;
  /** Closes one: now, or after the step it is taking. The agent's next step opens it again. */
  closeBrowser(id: string): Promise<void>;
  closeBrowsersAfter(seconds: number): Promise<void>;
  /**
   * Opens pages the agents have open in the user's own browser, in turn, and says for each what came of
   * it. Only for those pages: a link from a reply goes through `openExternal`, which opens no file.
   */
  openPages(urls: string[]): Promise<PageOpened[]>;
  onBrowsers(handler: (list: OpenBrowsers) => void): () => void;
  /** The apps on the computer every thread may use without asking. */
  alwaysApps(): Promise<ComputerApp[]>;
  /** Stops letting an app be used without asking: in one thread, or (null) in every thread. */
  forgetApp(threadId: string | null, id: string): Promise<void>;
  onAlwaysApps(handler: (apps: ComputerApp[]) => void): () => void;
  /** Whether Codex can use this Mac's apps itself. Null if the app cannot say. */
  codexComputerUseStatus(): Promise<CodexComputerUseStatus | null>;
  /** The phone: what is on, how Codex's remote stands, the phones that reach it. */
  phoneStatus(): Promise<PhoneView>;
  /** Turns the phone on or off for an agent: `codex`, `claude`, `agy` or `grok`. */
  phoneSet(agent: string, on: boolean): Promise<PhoneView>;
  /** Whether Codex goes on in its server when Ruddy quits. */
  phoneKeepGoing(keep: boolean): Promise<PhoneView>;
  /** Whether Antigravity's remote control stays on when Ruddy quits. */
  phoneAgyKeepGoing(keep: boolean): Promise<PhoneView>;
  /** A link to open on a phone, asked for anew. */
  phoneAgyPair(): Promise<AgyPairing>;
  /** Brings in what was done on the phone, in one thread or in all. Answers how many had something new. */
  phoneAgySync(threadId?: string): Promise<number>;
  /** Lets a phone that asks to pair with Grok Build in, or turns it away. The code is its request’s own. */
  phoneGrokAnswer(challengeId: string, code: string, approve: boolean): Promise<PhoneView>;
  phoneGrokUnpair(thumbprint: string): Promise<PhoneView>;
  /** Takes Grok Build's remote control over: from another Grok window, or with `account` from another account. */
  phoneGrokTakeOver(account: boolean): Promise<PhoneView>;
  /** As `phoneAgySync`, for Grok Build. */
  phoneGrokSync(threadId?: string): Promise<number>;
  /** A code to type in the ChatGPT app on a phone. */
  phonePair(): Promise<Pairing>;
  /** Whether the phone took the code. */
  phonePaired(code: string): Promise<boolean>;
  phoneRevoke(device: string): Promise<PhoneView>;
  /** Puts this Codex on its background server. What runs there stops. */
  phoneUpdateServer(): Promise<PhoneView>;
  onPhone(handler: (view: PhoneView) => void): () => void;
  /** What Ruddy keeps in ~/.ruddy, measured now, and the rules that keep it small. */
  storageStats(): Promise<StorageStats>;
  /** Saves the rules; the next tidy follows them. */
  storageSetPolicy(policy: RetentionPolicy): Promise<void>;
  /** Removes the command output and step details of every archived thread. The chat stays. */
  storageCleanLogs(): Promise<CleanResult>;
  /** Clean up: removes the kinds picked from archived threads or every thread not at work. The chat stays. */
  storageClean(options: CleanOptions): Promise<CleanResult>;
  /** Whether the thread's agent no longer has its session (Claude Code clears old ones). */
  threadSessionExpired(threadId: string): Promise<boolean>;
  /** Starts the thread on a new session of its agent: plain, or from a summary of the chat. */
  threadResetSession(threadId: string, withSummary: boolean): Promise<void>;
  /** Asks for a folder and adds it. Resolves to null if the user cancels. */
  pickProject(): Promise<Project | null>;
  /** Asks for a folder without adding it. Resolves to null if the user cancels. */
  chooseFolder(): Promise<string | null>;
  /** Adds a folder as a project, or gives the one it already is. */
  addProject(path: string): Promise<Project>;
  /** Folders Claude Code has run in, newest first. */
  recentFolders(): Promise<import("./types").RecentFolder[]>;
  /** Asks first. Resolves to whether the project was removed. */
  removeProject(project: Project): Promise<boolean>;
  getThread(threadId: string): Promise<Thread>;
  /** Starts a new thread in the project with the message. */
  send(projectId: string, text: string, options: RunOptions, attachments?: Attachment[], how?: import("./types").How): Promise<Sent>;
  reply(threadId: string, text: string, options: RunOptions, attachments?: Attachment[], how?: import("./types").How): Promise<Sent>;
  /**
   * What the strip over the composer does to a thread's loop or goal: `loop-stop`, `goal-resume` and
   * the like. And Resume, for a thread that was stopped: `resume`, or in one Ruddy leads `resume-all`
   * (its stopped agents too) and `resume-manager` (not them), on `options` where some are picked.
   */
  threadDo(threadId: string, action: string, options?: RunOptions | null): Promise<void>;
  /**
   * Asks the thread's agent a question in its side chat, with the chat's earlier questions and
   * answers. Nothing joins the thread, and its work goes on. Resolves at once with the question
   * in the chat; the answer comes by `onSide`, wherever the window is by then.
   */
  sideAsk(threadId: string, question: string): Promise<SideChat>;
  /** Every thread's side chat. */
  sideChats(): Promise<SideChat[]>;
  /** Lets a thread's side chat go. */
  sideClear(threadId: string): Promise<void>;
  /** A thread's side chat changed: a question was asked or answered, or it was cleared. */
  onSide(handler: (chat: SideChat) => void): () => void;
  /** Has the manager pick the workers again, for a kind of work and the message in the box (`assemble.rs`). */
  teamAssemble(ask: AssembleAsk): Promise<Assembled>;
  /** Has the agent and model picked draft some of Ruddy's prompts (`draft_prompts.rs`). */
  draftPrompts(ask: DraftAsk): Promise<Drafted>;
  /**
   * What the agent says of itself and of a thread: its status, or what has been used. No message
   * is sent and nothing joins the thread. With no thread, the agent picked at a project's home is asked.
   */
  report(kind: ReportKind, projectId: string, agent: string, threadId: string | null, model: string | null): Promise<Report>;
  /**
   * Where Antigravity compacts on the thread's model, from its next run: tokens, or null for where
   * it compacts by itself. Kept per model; the thread's window changes at once.
   */
  setAgyAutoCompact(threadId: string, value: number | null): Promise<ContextFigures>;
  /** Where Grok Build compacts on the thread's model, kept per model: tokens, or null for Grok Build's own. */
  setGrokAutoCompact(threadId: string, value: number | null): Promise<ContextFigures>;
  /** Where Codex compacts on the thread's model, kept per model and sent when a thread is opened: tokens, or null for Codex's own. */
  setCodexAutoCompact(threadId: string, value: number | null): Promise<ContextFigures>;
  /** Where Pi compacts on the thread's model, written into Pi's own settings: tokens, or null for Pi's own. */
  setPiAutoCompact(threadId: string, value: number | null): Promise<ContextFigures>;
  /** Gives the thread another title, here and in its agent's own record of it. */
  renameThread(threadId: string, title: string): Promise<void>;
  /** Asks where to save the thread as Markdown, and writes it. Null if no place was picked. */
  exportThread(threadId: string): Promise<Saved | null>;
  /** Opens a file an export saved, in the app macOS opens it with. */
  openExport(path: string): Promise<void>;
  /** Lists threads under Pinned, above the projects, or takes them off. */
  pinThreads(threadIds: string[], pinned: boolean): Promise<void>;
  markUnread(threadIds: string[], unread: boolean): Promise<void>;
  /**
   * Puts threads out of the column, or brings them back, each Manager's Workers with it. One put
   * away while its agent works is stopped. Asks nothing: the window does (ThreadConfirmDialog).
   * Resolves to the threads that changed: only those whose mark differed. With `exact`, the
   * threads named and no Workers besides, as Undo gives back what was changed.
   */
  archiveThreads(threadIds: string[], archived: boolean, exact?: boolean): Promise<string[]>;
  /**
   * Deletes threads in Ruddy, each Manager's Workers with it (never a fork). Asks nothing: the
   * window does. Resolves to the threads deleted. The agents' own records stay.
   */
  deleteThreads(threadIds: string[]): Promise<string[]>;
  /** Puts the agent's own id for the thread's session on the clipboard. */
  copySessionId(threadId: string): Promise<void>;
  /** Opens Terminal on the thread's session, with the agent's own command, in the project's folder. */
  openInTerminal(threadId: string): Promise<void>;
  /** Greys and names the items of the menu bar's Thread menu for the open thread, or for none. */
  threadMenu(open: OpenThreadMenu | null): Promise<void>;
  /** What a fork of the thread would start with: all of it, or what came before the message `at`. Makes nothing yet. */
  forkDraft(threadId: string, at: string | null): Promise<ForkDraft>;
  /** Starts a fork of the thread with this message. The thread itself stays as it is. */
  fork(threadId: string, at: string | null, text: string, options: RunOptions, attachments?: Attachment[]): Promise<Sent>;
  /** Asks for files to attach. Each comes back read, or with why it cannot be sent. */
  chooseFiles(): Promise<Loaded[]>;
  /** Reads files dropped on the window. */
  readFiles(paths: string[]): Promise<Loaded[]>;
  /** Keeps a pasted file that cannot go inline (a song, a video), to send by its path. */
  keepFile(file: File): Promise<Attachment>;
  /** What a sent message carried, read back whole: a paste to show, copy or put back in the box. */
  messageAttachments(messageId: string): Promise<Attachment[]>;
  /** What was typed in each box and not sent, kept from the last run. Those whose thread or project is gone are let go. */
  draftsLoad(): Promise<KeptDraft[]>;
  /** Keeps a box's words, and its cards when they changed (null leaves them as they were). Nothing typed and no cards lets it go. */
  draftSave(key: string, text: string, attachments: Attachment[] | null): Promise<void>;
  draftClear(key: string): Promise<void>;
  /** Lets the user drag over an area or pick a window. Null if they pressed Escape. Rejects with a ScreenshotProblem. */
  screenshot(): Promise<Attachment | null>;
  /** Asks for files in the project to mention with @. Resolves to the picked paths. */
  chooseProjectFiles(projectPath: string): Promise<string[]>;
  /** Starts listening. Resolves to the session id its events carry. */
  startDictation(locale: DictationLocale): Promise<number>;
  /** Stops listening and keeps the words; a `done` event follows. */
  stopDictation(): Promise<void>;
  cancelDictation(): Promise<void>;
  /** Windows' own voice typing (Win+H), into the box that has the focus. */
  voiceTyping(): Promise<void>;
  onDictation(handler: (event: DictationEvent) => void): () => void;
  /** Everything Settings › Voice shows. No key is in it. */
  voiceView(): Promise<VoiceView>;
  /** Who turns speech into text now. */
  voiceActive(): Promise<VoiceActive>;
  voiceUse(id: string): Promise<void>;
  voiceModel(id: string, model: string): Promise<void>;
  /** Checks the key with the provider, then saves it and has the provider listen. Rejects with a VoiceRefusal. */
  voiceSaveKey(id: string, key: string): Promise<void>;
  /** The same for a server of the user's own. An empty key keeps the one it had. */
  voiceSaveCustom(url: string, model: string, key: string): Promise<void>;
  voiceRemove(id: string): Promise<void>;
  /** Files dragged over the window. Only the app reports these; the browser preview uses drag events. */
  onFileDrag(handler: (event: FileDrag) => void): () => void;
  openPrivacySettings(pane: "microphone" | "screen"): Promise<void>;
  answerApproval(threadId: string, approvalId: string, answer: Answer): Promise<void>;
  /** Answers an agent's questions: one answer per question, in order. */
  answerQuestions(threadId: string, approvalId: string, answers: string[]): Promise<void>;
  stop(threadId: string): Promise<void>;
  /** What changed in a project. `limit` is how many of its own new files to list (500 when left out). */
  review(projectId: string, limit?: number): Promise<Review>;
  /** Watches the project's folder (watch.rs), in place of the one watched; null stops. */
  watchProject(projectId: string | null): Promise<void>;
  /** A file was saved in the watched project's folder: the project's id. */
  onFiles(handler: (projectId: string) => void): () => void;
  /** The new files of one installed package, for its opened row in Review. */
  reviewPackage(projectId: string, folder: string, name: string): Promise<PackageFiles>;
  /** Lines `start..=end` of a changed file as it is now, for the unchanged lines a diff leaves out. */
  reviewLines(projectId: string, path: string, start: number, end: number): Promise<string[]>;
  /** A changed picture as a data URL: as it is now, or as it was at the last commit. */
  reviewImage(projectId: string, path: string, before: boolean): Promise<string>;
  /** Where a changed sound or video plays from: as it is now, or as it was at the last commit. `version` changes with the file. */
  reviewMediaUrl(projectId: string, path: string, before: boolean, version: string): string;
  /** Commits `paths` and nothing else, on a new branch first when `branch` is given. Gives the short hash. */
  gitCommit(projectId: string, paths: string[], message: string, branch?: string | null): Promise<string>;
  gitPush(projectId: string): Promise<void>;
  /** Opens a pull request for the branch with gh. Gives its address. */
  gitCreatePr(projectId: string): Promise<string>;
  /** The branch's pull request, if gh finds one. */
  gitPr(projectId: string): Promise<PullRequest | null>;
  /** Takes back the commit the card made, `hash`, while it is the last and no remote has it. Gives its message. */
  gitUndoCommit(projectId: string, hash: string): Promise<string>;
  /** Shows a file in Finder. */
  revealFile(path: string): Promise<void>;
  /** Where the window loads a picture from, one that a step in this thread returned. */
  pictureUrl(threadId: string, picture: Picture): string;
  /** What a step's command printed, as kept. Null when nothing was. */
  stepOutput(threadId: string, stepId: string): Promise<string | null>;
  /** What a Claude Code step read, changed or returned, or a helper's steps (details.rs). */
  stepDetail(threadId: string, stepId: string): Promise<Detail | null>;
  /** Which of the names a reply uses are picture, video or sound files of the project. */
  mediaFind(projectId: string, names: string[]): Promise<MediaFile[]>;
  /** Where the window loads such a file from, as it is on disk. */
  mediaUrl(projectId: string, file: MediaFile): string;
  /** The answers to offer as buttons under a reply that ends on a question (answers.rs). None when it asks nothing. */
  replyAnswers(threadId: string, itemId: string): Promise<string[]>;
  /**
   * What each link to a file names: the file or folder, or that nothing is there. Addresses are left
   * out, and with `inProjectOnly` so is all that is outside the project.
   */
  linksAbout(projectId: string | null, hrefs: string[], inProjectOnly: boolean): Promise<LinkFile[]>;
  /** Which app a click on a linked file opens it with, if Ruddy opens it at all. */
  linkApp(path: string): Promise<LinkApp>;
  /** Opens a linked file in its app, a folder in Finder; one that would run is shown in Finder instead. */
  linkOpen(path: string): Promise<Opened>;
  /** Shows a linked file or folder in Finder. */
  linkReveal(path: string): Promise<void>;
  /** What a file is, and a text's words. Only a file of a project, one a thread points at, or one a message carried by its path. */
  previewFile(source: PreviewSource): Promise<PreviewFile>;
  /** The path to open or show in Finder. What a message carried inline is put in a file first. */
  previewPath(source: PreviewSource): Promise<string>;
  /** Where the window loads a previewed picture, video, sound or PDF from. */
  previewUrl(file: PreviewFile): string;
  onThread(handler: (event: ThreadEvent) => void): () => void;
  /** Threads Ruddy deleted by itself: the Auto-delete rule of Storage, at a tidy (retention.rs). */
  onThreadsDeleted(handler: (ids: string[]) => void): () => void;
  /** Shows a page in the Page tab, over the given rectangle. `reload` reads it again if it is already there. */
  pageOpen(target: NativeTarget, rect: Rect, reload: boolean): Promise<PageShown>;
  /** Moves the page as the tab's rectangle changes. */
  pageBounds(rect: Rect): Promise<void>;
  /** Takes the page off the screen while something of Ruddy's draws over it, and puts it back. */
  pageShow(visible: boolean): Promise<void>;
  pageReload(): Promise<void>;
  /** Puts the page away. It stays loaded. */
  pageClose(): Promise<void>;
  onPage(handler: (event: PageEvent) => void): () => void;
  /** A link that the native view tried to load over the conversation. */
  onLink(handler: (url: string) => void): () => void;
  /** A choice from the menu bar, by its id. */
  onMenu(handler: (id: string) => void): () => void;
  /** Edit › Paste as Text (⌘⇧V): the clipboard's text, to go in the box as it is. */
  onPasteText(handler: (text: string) => void): () => void;
}

/** A file read for attaching, or why it could not be. */
export type Loaded = { ok: true; attachment: Attachment } | { ok: false; name: string; error: string };

export interface FileDrag {
  type: "enter" | "over" | "drop" | "leave";
  paths: string[];
}

function baseName(path: string): string {
  return path.split(/[\\/]/).pop() || path;
}

function readPaths(paths: string[]): Promise<Loaded[]> {
  return Promise.all(
    paths.map((path) =>
      invoke<Attachment>("read_attachment", { path }).then(
        (attachment): Loaded => ({ ok: true, attachment }),
        (error): Loaded => ({ ok: false, name: baseName(path), error: String(error) }),
      ),
    ),
  );
}

function subscribe<T>(name: string, handler: (payload: T) => void): () => void {
  let stop = () => {};
  let cancelled = false;
  listen<T>(name, (event) => handler(event.payload)).then((unlisten) => {
    if (cancelled) unlisten();
    else stop = unlisten;
  });
  return () => {
    cancelled = true;
    stop();
  };
}

const tauriApi: Api = {
  load: () => invoke("load"),
  setTeam: (team, project) => invoke("team_set", { team, project: project ?? null }),
  teamCarried: (project) => invoke("team_carried", { project }),
  teamApply: (threadId, team, scope, note, shown, workers) => invoke("team_apply", { threadId, team, scope, note, shown, workers }),
  agentsStatus: (fresh, check) => invoke("agents_status", { fresh: fresh ?? false, check: check ?? null }),
  onAgentStatus: (handler) =>
    subscribe<AgentStatus & { check: number | null }>("ruddy:agent-status", ({ check, ...status }) => handler(status, check ?? undefined)),
  setAgentCommand: (agent, path) => invoke("agent_command_set", { agent, path }),
  testAgentCommand: (agent) => invoke("agent_command_test", { agent }),
  async pickCommand(name, near) {
    // The panel hides folders such as ~/.nvm, so it opens where the command already is.
    const home = near?.startsWith("~/") ? await homeDir().catch(() => null) : null;
    const at = near && home ? `${home.replace(/\/$/, "")}/${near.slice(2)}` : (near ?? undefined);
    const path = await open({ multiple: false, directory: false, title: `Choose ${name}’s command`, defaultPath: at });
    return typeof path === "string" ? path : null;
  },
  signIn: (agent) => invoke("agent_sign_in", { agent }),
  signInReply: (agent, text) => invoke("agent_sign_in_reply", { agent, text }),
  cancelSignIn: (agent) => invoke("agent_sign_in_cancel", { agent }),
  signOut: (agent) => invoke("agent_sign_out", { agent }),
  onSignIn: (handler) => subscribe("ruddy:sign-in", handler),
  cliUpdates: (fresh) => invoke("cli_updates", { fresh: fresh ?? false }),
  cliUpdate: (agent) => invoke("cli_update", { agent }),
  cancelCliUpdate: (agent) => invoke("cli_update_cancel", { agent }),
  openCliApp: (agent) => invoke("cli_update_open_app", { agent }),
  onCliUpdate: (handler) => subscribe("ruddy:cli-update", handler),
  piProviders: () => invoke("pi_providers"),
  piSignIn: (provider, how) => invoke("pi_provider_sign_in", { provider, how }),
  piReply: (provider, id, value) => invoke("pi_provider_reply", { provider, id, value }),
  piCancel: (provider) => invoke("pi_provider_cancel", { provider }),
  piSignOut: (provider) => invoke("pi_provider_sign_out", { provider }),
  onPiSignIn: (handler) => subscribe("ruddy:pi-sign-in", handler),
  agyUsage: () => invoke("agy_usage"),
  usageCached: () => invoke("usage_cached"),
  usageRefresh: (agents, force, forget) => invoke("usage_refresh", { agents, force: force ?? false, forget: forget ?? [] }),
  onUsage: (handler) => subscribe("ruddy:usage", handler),
  agentOptions: (agent, fresh) => invoke("agent_options", { agent: agent ?? null, fresh: fresh ?? false }),
  projectCommands: (agent, projectId) => invoke<AgentOptions>("agent_options", { agent, projectId }).then((there) => there.commands ?? []),
  onProjectCommands: (handler) => subscribe("ruddy:commands", handler),
  browserStatus: () => invoke<BrowserStatus>("browser_status").catch(() => null),
  onBrowser: (handler) => subscribe("ruddy:browser", handler),
  browserSwitches: () => invoke<BrowserSwitches>("browser_switches").catch(() => null),
  browserSwitch: (which, on) => invoke<BrowserSwitches>("browser_switch", { which, on }),
  openBrowsers: () => invoke<OpenBrowsers>("open_browsers").catch(() => null),
  closeBrowser: (id) => invoke("close_browser", { id }),
  closeBrowsersAfter: (seconds) => invoke("close_browsers_after", { seconds }),
  openPages: (urls) => invoke<PageOpened[]>("open_pages", { urls }),
  onBrowsers: (handler) => subscribe("ruddy:browsers", handler),
  alwaysApps: () => invoke<ComputerApp[]>("always_apps").catch(() => []),
  forgetApp: (threadId, id) => invoke("forget_app", { threadId, id }),
  onAlwaysApps: (handler) => subscribe("ruddy:always-apps", handler),
  codexComputerUseStatus: () => invoke<CodexComputerUseStatus>("codex_computer_use_status").catch(() => null),
  phoneStatus: () => invoke("phone_status"),
  phoneSet: (agent, on) => invoke("phone_set", { agent, on }),
  phoneKeepGoing: (keep) => invoke("phone_keep_going", { keep }),
  phoneAgyKeepGoing: (keep) => invoke("phone_agy_keep_going", { keep }),
  phoneAgyPair: () => invoke("phone_agy_pair"),
  phoneAgySync: (threadId) => invoke("phone_agy_sync", { threadId: threadId ?? null }),
  phoneGrokAnswer: (challengeId, code, approve) => invoke("phone_grok_answer", { challengeId, code, approve }),
  phoneGrokUnpair: (thumbprint) => invoke("phone_grok_unpair", { thumbprint }),
  phoneGrokTakeOver: (account) => invoke("phone_grok_take_over", { account }),
  phoneGrokSync: (threadId) => invoke("phone_grok_sync", { threadId: threadId ?? null }),
  phonePair: () => invoke("phone_pair"),
  phonePaired: (code) => invoke("phone_paired", { code }),
  phoneRevoke: (device) => invoke("phone_revoke", { device }),
  phoneUpdateServer: () => invoke("phone_update_server"),
  onPhone: (handler) => subscribe("ruddy:phone", handler),
  storageStats: () => invoke("storage_stats"),
  storageSetPolicy: (policy) => invoke("storage_set_policy", { policy }),
  storageCleanLogs: () => invoke("storage_clean_logs"),
  storageClean: (options) => invoke("storage_clean", { options }),
  threadSessionExpired: (threadId) => invoke("thread_session_expired", { threadId }),
  threadResetSession: (threadId, withSummary) => invoke("thread_reset_session", { threadId, withSummary }),
  async pickProject() {
    const path = await tauriApi.chooseFolder();
    return path ? tauriApi.addProject(path) : null;
  },
  async chooseFolder() {
    const path = await open({ directory: true, multiple: false, title: "Choose a project folder" });
    return typeof path === "string" ? path : null;
  },
  addProject: (path) => invoke<Project>("add_project", { path }),
  recentFolders: () => invoke("recent_folders"),
  async removeProject(project) {
    const yes = await ask(
      `Ruddy will forget ${project.name} and its threads. The folder and its files stay as they are.`,
      { title: `Remove ${project.name}?`, kind: "warning", okLabel: "Remove", cancelLabel: "Keep" },
    );
    if (yes) await invoke("remove_project", { projectId: project.id });
    return yes;
  },
  getThread: (threadId) => invoke("get_thread", { threadId }),
  send: (projectId, text, options, attachments, how) =>
    invoke("send", { projectId, text, options, attachments: attachments ?? [], how: how ?? null }),
  reply: (threadId, text, options, attachments, how) =>
    invoke("reply", { threadId, text, options, attachments: attachments ?? [], how: how ?? null }),
  threadDo: (threadId, action, options) => invoke("thread_do", { threadId, action, options: options ?? null }),
  sideAsk: (threadId, question) => invoke("side_ask", { threadId, question }),
  sideChats: () => invoke("side_chats"),
  sideClear: (threadId) => invoke("side_clear", { threadId }),
  onSide: (handler) => subscribe("ruddy:side", handler),
  // A kind of work can keep its own words for the manager that picks.
  teamAssemble: (ask) => invoke("team_assemble", { ask: { ...ask, system: assembleSystemFor(ask.kind) } }),
  draftPrompts: (ask) => invoke("team_draft_prompts", { ask }),
  report: (kind, projectId, agent, threadId, model) => invoke("report", { kind, projectId, agent, threadId, model }),
  setAgyAutoCompact: (threadId, value) => invoke("set_agy_auto_compact", { threadId, value }),
  setGrokAutoCompact: (threadId, value) => invoke("set_grok_auto_compact", { threadId, value }),
  setCodexAutoCompact: (threadId, value) => invoke("set_codex_auto_compact", { threadId, value }),
  setPiAutoCompact: (threadId, value) => invoke("set_pi_auto_compact", { threadId, value }),
  renameThread: (threadId, title) => invoke("rename_thread", { threadId, title }),
  exportThread: (threadId) => invoke("export_thread", { threadId }),
  openExport: (path) => invoke("open_export", { path }),
  pinThreads: (threadIds, pinned) => invoke("pin_threads", { threadIds, pinned }),
  markUnread: (threadIds, unread) => invoke("mark_unread", { threadIds, unread }),
  archiveThreads: (threadIds, archived, exact) => invoke("archive_threads", { threadIds, archived, exact: exact ?? false }),
  deleteThreads: (threadIds) => invoke("delete_threads", { threadIds }),
  copySessionId: (threadId) => invoke("copy_session_id", { threadId }),
  openInTerminal: (threadId) => invoke("open_in_terminal", { threadId }),
  threadMenu: (open) => invoke("thread_menu", { open }),
  forkDraft: (threadId, at) => invoke("fork_draft", { threadId, at }),
  fork: (threadId, at, text, options, attachments) =>
    invoke("fork", { threadId, at, text, options, attachments: attachments ?? [] }),
  async chooseFiles() {
    const paths = await open({ multiple: true, title: "Attach files and images" });
    return paths ? readPaths(paths) : [];
  },
  readFiles: readPaths,
  async keepFile(file) {
    const bytes = new Uint8Array(await file.arrayBuffer());
    return invoke("keep_file", bytes, { headers: { "ruddy-name": encodeURIComponent(file.name || "Pasted file") } });
  },
  messageAttachments: (messageId) => invoke("message_attachments", { messageId }),
  draftsLoad: () => invoke("drafts_load"),
  draftSave: (key, text, attachments) => invoke("draft_save", { key, text, attachments }),
  draftClear: (key) => invoke("draft_clear", { key }),
  screenshot: () => invoke("take_screenshot"),
  async chooseProjectFiles(projectPath) {
    const paths = await open({ multiple: true, defaultPath: projectPath, title: "Mention files in this project" });
    return paths ?? [];
  },
  startDictation: (locale) => invoke("start_dictation", { locale }),
  stopDictation: () => invoke("stop_dictation"),
  cancelDictation: () => invoke("cancel_dictation"),
  voiceTyping: () => invoke("voice_typing"),
  onDictation: (handler) => subscribe("ruddy:dictation", handler),
  voiceView: () => invoke("voice_view"),
  voiceActive: () => invoke("voice_active"),
  voiceUse: (id) => invoke("voice_use", { id }),
  voiceModel: (id, model) => invoke("voice_model", { id, model }),
  voiceSaveKey: (id, key) => invoke("voice_save_key", { id, key }),
  voiceSaveCustom: (url, model, key) => invoke("voice_save_custom", { url, model, key }),
  voiceRemove: (id) => invoke("voice_remove", { id }),
  onFileDrag(handler) {
    let stop = () => {};
    let cancelled = false;
    getCurrentWebview()
      .onDragDropEvent((event) => {
        const payload = event.payload;
        handler({ type: payload.type, paths: "paths" in payload ? payload.paths : [] });
      })
      .then((unlisten) => {
        if (cancelled) unlisten();
        else stop = unlisten;
      });
    return () => {
      cancelled = true;
      stop();
    };
  },
  openPrivacySettings: (pane) => invoke("open_privacy_settings", { pane }),
  answerApproval: (threadId, approvalId, answer) =>
    invoke("answer_approval", { threadId, approvalId, answer }),
  answerQuestions: (threadId, approvalId, answers) => invoke("answer_questions", { threadId, approvalId, answers }),
  stop: (threadId) => invoke("stop", { threadId }),
  review: (projectId, limit) => invoke("review", { projectId, limit: limit ?? null }),
  // An app that was not restarted since this was added has no such command: Review then
  // refreshes as before, on a thread's events and on focus.
  watchProject: (projectId) => invoke<void>("watch_project", { projectId }).catch(() => {}),
  onFiles: (handler) => subscribe("ruddy:files", handler),
  reviewPackage: (projectId, folder, name) => invoke("review_package", { projectId, folder, name }),
  reviewLines: (projectId, path, start, end) => invoke("review_lines", { projectId, path, start, end }),
  reviewImage: (projectId, path, before) => invoke("review_image", { projectId, path, before }),
  // The same scheme as a reply's media (media.rs); `before` asks for the last commit's copy.
  reviewMediaUrl: (projectId, path, before, version) =>
    `${convertFileSrc(`${projectId}/${path}`, "ruddymedia")}?v=${encodeURIComponent(version)}${before ? "&before" : ""}`,
  gitCommit: (projectId, paths, message, branch) => invoke("git_commit", { projectId, paths, message, branch: branch ?? null }),
  gitPush: (projectId) => invoke("git_push", { projectId }),
  gitCreatePr: (projectId) => invoke("git_create_pr", { projectId }),
  gitPr: (projectId) => invoke("git_pr", { projectId }),
  gitUndoCommit: (projectId, hash) => invoke("git_undo_commit", { projectId, hash }),
  revealFile: (path) => revealItemInDir(path),
  // The backend serves kept pictures under a scheme of its own (pictures.rs): `<thread>~<file>`.
  pictureUrl: (threadId, picture) => convertFileSrc(`${threadId}~${picture.file}`, "ruddypic"),
  stepOutput: (threadId, stepId) => invoke<string | null>("step_output", { threadId, stepId }),
  stepDetail: (threadId, stepId) => invoke<Detail | null>("step_detail", { threadId, stepId }),
  // An app that was not restarted since this was added has no such command: nothing is found then.
  mediaFind: (projectId, names) => invoke<MediaFile[]>("media_find", { projectId, names }).catch(() => []),
  // The backend serves a project's media under a scheme of its own (media.rs): `<project>/<path>`.
  // A file made again has a new address, so the old picture is not shown for it.
  mediaUrl: (projectId, file) => `${convertFileSrc(`${projectId}/${file.path}`, "ruddymedia")}?v=${file.modified}`,
  replyAnswers: (threadId, itemId) => invoke("reply_answers", { threadId, itemId }),
  // links.rs. Only paths that `links_about` found are opened or shown.
  linksAbout: (projectId, hrefs, inProjectOnly) => invoke("links_about", { projectId, hrefs, inProjectOnly }),
  linkApp: (path) => invoke("link_app", { path }),
  linkOpen: (path) => invoke("link_open", { path }),
  linkReveal: (path) => invoke("link_reveal", { path }),
  previewFile: (source) => invoke("preview_file", { source }),
  previewPath: (source) => invoke("preview_path", { source }),
  // preview.rs serves them under a scheme of its own. A file made again has a new address.
  previewUrl: (file) => `${convertFileSrc(file.path, "ruddyfile")}?v=${file.modified}`,
  onThread: (handler) => subscribe("ruddy:thread", handler),
  onThreadsDeleted: (handler) => subscribe("ruddy:threads-deleted", handler),
  ...nativePages,
  onPage: (handler) => subscribe("ruddy:pane", handler),
  onLink: (handler) => subscribe("ruddy:link", handler),
  onMenu: (handler) => subscribe("ruddy:menu", handler),
  onPasteText: (handler) => subscribe("ruddy:paste-text", handler),
};

/** False when the page is opened in a plain browser (`npm run dev`), where sample data stands in. */
export const inApp = isTauri();

const changedHandlers = new Set<(agent: string) => void>();

/** Calls `handler` once an agent was signed out, or given another command: what it said and listed until then is no longer its own. */
export function onAgentChanged(handler: (agent: string) => void): () => void {
  changedHandlers.add(handler);
  return () => void changedHandlers.delete(handler);
}

function agentChanged(agent: string) {
  changedHandlers.forEach((handler) => handler(agent));
}

const ours: Api = inApp ? tauriApi : demoApi;

export const api: Api = {
  ...ours,
  signOut: (agent) => ours.signOut(agent).then(() => agentChanged(agent)),
  setAgentCommand: (agent, path) => ours.setAgentCommand(agent, path).then(() => agentChanged(agent)),
};

/** Opens a web or mail address in the user's browser. Anything else is ignored. */
export function openExternal(url: string): void {
  if (!/^(https?:\/\/|mailto:)/i.test(url)) return;
  if (inApp) void openUrl(url).catch(() => {});
  else window.open(url, "_blank", "noopener,noreferrer");
}

/**
 * Follows a link from a reply. A Claude artifact or an address on this computer
 * opens in the Page tab; every other link, and any link clicked with ⌘ or Ctrl
 * held, opens in the user's browser.
 */
export function openLink(url: string, click?: { metaKey: boolean; ctrlKey: boolean }): void {
  const target = click?.metaKey || click?.ctrlKey ? null : targetOfLink(url);
  if (target) showPage(target);
  else openExternal(url);
}
