import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { ReactNode } from "react";
import { INSTALL, stateOf, stateWords } from "../lib/agents";
import { api, openExternal } from "../lib/api";
import { useAlwaysApps, useCodexComputerUse } from "../lib/apps";
import { useBrowserStatus } from "../lib/browser";
import { useBrowsers } from "../lib/browsers";
import { ago } from "../lib/format";
import type { Motion } from "../lib/motion";
import { closePiProviders, openPiProviders, usePi } from "../lib/pi";
import { cancelSignIn, dismissSignIn, replySignIn, startSignIn, useSignIns } from "../lib/signin";
import type { SignIn } from "../lib/signin";
import type { Theme } from "../lib/theme";
import { resetWords } from "../lib/report";
import { SETTINGS_PAGES, onFindSetting } from "../lib/settingsPages";
import type { SettingsPage } from "../lib/settingsPages";
import type { AgentOptions, AgentStatus, AgyQuota, BrowserSwitches, CliUpdate, Team, TeamWords } from "../lib/types";
import {
  canRunCliUpdate,
  cancelCliUpdate,
  checkCliUpdates,
  dismissCliUpdate,
  outdated,
  runCliUpdate,
  updateAllCli,
  useCliUpdates,
} from "../lib/updates";
import type { CliRun } from "../lib/updates";
import "../settings.css";
import { AgentLogo } from "./AgentLogo";
import { AppTile } from "./AppTile";
import { BrowsersSettings, BrowsersSum } from "./Browsers";
import { CopyButton, copy } from "./CopyButton";
import { Icon } from "./Icon";
import { PhoneSettings } from "./PhoneSettings";
import { PiProviders } from "./PiProviders";
import { StorageSettings } from "./StorageSettings";
import { SystemPromptsStudio } from "./SystemPromptsStudio";
import { UpdateSettings } from "./Updates";
import { VoiceSettings } from "./VoiceSettings";
import { WhoDoesWhat } from "./WhoDoesWhat";
import { THIS_COMPUTER } from "../lib/platform";
import { cliDefault } from "../lib/options";

interface Props {
  agents: AgentStatus[] | null;
  /** When the agents were last asked who is signed in. Null before the first answer. */
  checkedAt: number | null;
  checking: boolean;
  /** Agents switched off: they stay out of the model picker. */
  off: string[];
  /** How many threads are running on each agent now; a sign-out stops them. */
  running: Record<string, number>;
  /** The models each agent has listed, by name. An agent has no entry until it has listed them. */
  models?: Record<string, string[]>;
  /** The user's own theme, or null while Ruddy follows the system. */
  theme: Theme | null;
  /** The user's own motion, or null while Ruddy follows the system, and what the system asks for now. */
  motion: Motion | null;
  systemMotion: Motion;
  /** The usual team: who Ruddy may ask, and for what. Null until it has loaded. */
  team?: Team | null;
  /** Keeps a change to the usual team. */
  onTeam?(team: Team): void;
  /** What each agent has listed, for the model and reasoning it is given on the team. */
  offered?: Record<string, AgentOptions | null | undefined>;
  /** Ruddy's own words: what each prompt is until the user writes one. Null until they have loaded. */
  teamWords?: TeamWords | null;
  /** The agents whose models are on their way, and the way to ask one again. */
  loadingOptions?: Record<string, boolean>;
  onRetryOptions?(agent: string): void;
  /** The project open behind Settings, and its own usual team where it has one. */
  project?: { id: string; name: string } | null;
  projectTeam?: Team | null;
  /** Keeps the project's own usual team, or (null) takes it away. */
  onProjectTeam?(team: Team | null): void;
  onToggle(agentId: string): void;
  onTheme(choice: Theme | null): void;
  onMotion(choice: Motion | null): void;
  /** Asks the agents again; `fresh` asks the login shell for its PATH again too. */
  onCheck(fresh?: boolean): void;
  /** The page on show: one at a time, picked from the list in the sidebar. */
  page: SettingsPage;
  onPage(page: SettingsPage): void;
  /** With the sidebar hidden, the pages are tabs at the top of the card. */
  tabs?: boolean;
}

function message(error: unknown): string {
  if (typeof error === "string") return error;
  if (error instanceof Error) return error.message;
  return "Something went wrong.";
}

/** The apps on the computer every thread may use without asking. Removing one has its next step ask again. */
function AlwaysApps() {
  const apps = useAlwaysApps();
  const computer = useCodexComputerUse();
  return (
    <section className="set-sec" aria-labelledby="set-apps">
      <h2 id="set-apps" title="Apps on the computer every thread may use without asking">
        Allowed apps
      </h2>
      {computer && (
        <div className="set-box">
          <div className="set-row">
            <span className="set-logo" aria-hidden="true">
              <AgentLogo agent="codex" size={20} />
            </span>
            <div className="set-names">
              <div className="set-name">
                <h3>Codex computer use</h3>
              </div>
              <span className="set-sub">{computer.detail}</span>
            </div>
            <span className="set-pill">
              <span className={computer.ready ? "dot good" : "dot off"} aria-hidden="true" />
              {computer.label}
            </span>
          </div>
        </div>
      )}
      <div className="set-box">
        {apps.length === 0 && <p className="set-apps-none">None yet</p>}
        {apps.map((app) => (
          <div key={app.id} className="set-app">
            <AppTile name={app.name} size={30} />
            <div className="set-names">
              <span className="app-name">{app.name}</span>
              {app.id !== app.name && <span className="app-id">{app.id}</span>}
            </div>
            <button type="button" className="set-btn quiet bad" aria-label={`Remove ${app.name}`} onClick={() => void api.forgetApp(null, app.id)}>
              Remove
            </button>
          </div>
        ))}
      </div>
    </section>
  );
}

/** Three dots that bob while Ruddy waits on something outside the window. */
function Dots() {
  return (
    <span className="set-dots" aria-hidden="true">
      <i />
      <i />
      <i />
    </span>
  );
}

/** The two switches of the Browser page, and whether the last try to turn one was refused. */
function useBrowserSwitches() {
  const [now, setNow] = useState<BrowserSwitches | null>(null);
  const [error, setError] = useState<string | null>(null);
  // A press is newer than whatever was asked before it.
  const presses = useRef(0);
  useEffect(() => {
    let live = true;
    const check = () => {
      const asked = presses.current;
      void api.browserSwitches().then((next) => live && asked === presses.current && setNow(next));
    };
    check();
    // The extension is added in Chrome, so it is looked for again when the user comes back from there.
    window.addEventListener("focus", check);
    return () => {
      live = false;
      window.removeEventListener("focus", check);
    };
  }, []);
  const set = (which: "hidden" | "chrome", on: boolean) => {
    const press = ++presses.current;
    setError(null);
    setNow((was) => was && { ...was, [which]: on });
    api.browserSwitch(which, on).then(
      (next) => press === presses.current && setNow(next),
      (why) => {
        if (press !== presses.current) return;
        setError(String(why));
        setNow((was) => was && { ...was, [which]: !on });
      },
    );
  };
  return { now, error, set };
}

/** How Claude's extension stands, where it keeps Claude Code from the user's Chrome. */
const EXTENSION = {
  missing: { words: "Extension not found", tip: "Add Claude in Chrome from claude.ai/chrome. Until then Claude Code runs without your Chrome." },
  unknown: { words: "Could not check extension", tip: "macOS did not let Ruddy look for Claude in Chrome, so Claude Code runs without your Chrome." },
};

function Switch({ on, label, disabled, tip, onChange }: { on: boolean; label: string; disabled?: boolean; tip?: string; onChange(): void }) {
  return <button type="button" role="switch" className="set-switch" aria-checked={on} aria-label={label} title={tip} disabled={disabled} onClick={onChange} />;
}

/** A row under an open agent: what it is about on the left, what you can do on the right. */
function Detail({ title, children, action, tip }: { title: string; children: ReactNode; action?: ReactNode; tip?: string }) {
  return (
    <div className="set-detail" title={tip}>
      <div className="set-two">
        <strong>{title}</strong>
        <span>{children}</span>
      </div>
      {action}
    </div>
  );
}

/** The agent's own words during a sign-in: what was run and what it printed. Closed until asked for. */
function SaidToggle({ agent, signIn, open, onToggle }: { agent: AgentStatus; signIn: SignIn; open: boolean; onToggle: () => void }) {
  return (
    <button type="button" className="set-said-toggle" aria-expanded={open} onClick={onToggle}>
      <Icon name={open ? "down" : "right"} small />
      What {agent.name} {signIn.running ? "says" : "said"}
    </button>
  );
}

function SaidLog({ agent, signIn }: { agent: AgentStatus; signIn: SignIn }) {
  return (
    <div className="set-said" role="log" aria-label={`What ${agent.name} ${signIn.running ? "says" : "said"}`}>
      {signIn.command && (
        <div className="cmd">
          <span aria-hidden="true">% </span>
          {signIn.command}
        </div>
      )}
      {signIn.lines.map((line, index) => (
        <div key={index}>{line}</div>
      ))}
      {signIn.running && signIn.prompt && <div className="quiet">{signIn.prompt}</div>}
      {!signIn.command && signIn.lines.length === 0 && <div className="quiet">Nothing yet.</div>}
    </div>
  );
}

function Said({ agent, signIn }: { agent: AgentStatus; signIn: SignIn }) {
  const [open, setOpen] = useState(false);
  return (
    <>
      <SaidToggle agent={agent} signIn={signIn} open={open} onToggle={() => setOpen(!open)} />
      {open && <SaidLog agent={agent} signIn={signIn} />}
    </>
  );
}

/** "claude.com" from a page's address. */
function siteOf(url: string): string | null {
  try {
    return new URL(url).hostname.replace(/^www\./, "") || null;
  } catch {
    return null;
  }
}

/**
 * A sign-in under way. The page the agent opened comes back to it by itself, so there is
 * nothing to type; it can be opened again or copied. A page that shows a code instead
 * (Claude Code's other address) has its code pasted here.
 */
function Waiting({ agent, signIn }: { agent: AgentStatus; signIn: SignIn }) {
  const [pasting, setPasting] = useState(false);
  const [saidOpen, setSaidOpen] = useState(false);
  const [typed, setTyped] = useState("");
  const [sending, setSending] = useState(false);
  const [trouble, setTrouble] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);
  const timer = useRef<number | undefined>(undefined);
  useEffect(() => () => window.clearTimeout(timer.current), []);

  // The page that comes back by itself; failing that, the address the agent printed.
  const url = signIn.page ?? signIn.link;
  const site = signIn.page ? siteOf(signIn.page) : null;
  // Only an agent waiting on a line can take a code.
  const asks = signIn.running && Boolean(signIn.prompt);
  const field = `sign-in-code-${agent.id}`;

  async function send() {
    const text = typed.trim();
    if (!text || sending) return;
    setSending(true);
    const why = await replySignIn(agent.id, text);
    setSending(false);
    setTrouble(why);
    if (!why) setTyped("");
  }

  async function copyLink() {
    if (!url || !(await copy(url))) return;
    setCopied(true);
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => setCopied(false), 1200);
  }

  const said = <SaidToggle agent={agent} signIn={signIn} open={saidOpen} onToggle={() => setSaidOpen(!saidOpen)} />;
  return (
    <div className="set-signin">
      <div className="set-wait" role="status">
        <Dots />
        <div className="set-two">
          <strong>Finish signing in in your browser</strong>
          <span>{site ? `Ruddy opened ${site}. This updates by itself.` : "This updates by itself when you are done."}</span>
        </div>
        <div className="set-wait-acts">
          <button type="button" className="set-btn" disabled={!url} onClick={() => url && openExternal(url)}>
            <Icon name="external" small />
            Open again
          </button>
          <button type="button" className="set-btn" disabled={!url} onClick={() => void copyLink()}>
            <Icon name={copied ? "check" : "copy"} small />
            {copied ? "Copied" : "Copy link"}
            <span className="sr-only" role="status">
              {copied ? "Link copied" : ""}
            </span>
          </button>
        </div>
      </div>
      {asks && pasting ? (
        <div className="set-code">
          <div className="set-cmd-field">
            <label className="sr-only" htmlFor={field}>
              Code from the page
            </label>
            <input
              id={field}
              type="text"
              value={typed}
              placeholder="Paste the code from the page"
              autoComplete="off"
              spellCheck={false}
              autoFocus
              aria-invalid={trouble ? true : undefined}
              onChange={(event) => {
                setTyped(event.target.value);
                setTrouble(null);
              }}
              onKeyDown={(event) => {
                if (event.key === "Enter") void send();
                if (event.key === "Escape") setPasting(false);
              }}
            />
            <button type="button" className="set-btn primary" disabled={!typed.trim() || sending} onClick={() => void send()}>
              Sign in
            </button>
          </div>
          <p className={trouble ? "set-cmd-hint bad" : "set-cmd-hint"} role={trouble ? "alert" : undefined}>
            {trouble ?? "Only needed when the page can’t come back to Ruddy."}
          </p>
          <div className="set-sign-foot">
            <button type="button" className="set-said-toggle" onClick={() => setPasting(false)}>
              Hide
            </button>
            {said}
          </div>
        </div>
      ) : (
        <div className="set-sign-foot">
          {asks && (
            <button type="button" className="set-link small" aria-expanded={false} onClick={() => setPasting(true)}>
              Page showed a code?
            </button>
          )}
          {said}
        </div>
      )}
      {saidOpen && <SaidLog agent={agent} signIn={signIn} />}
    </div>
  );
}

/** "A", "A and B", "A, B and C". */
function listed(names: string[]): string {
  if (names.length < 2) return names.join("");
  return `${names.slice(0, -1).join(", ")} and ${names[names.length - 1]}`;
}

const COUNTS = ["", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine"];

/**
 * Model names said short, a family at a time: `Gemini 4 Neon, Carbon and Hydrogen · Claude Opus 5.5
 * and Sonnet 5.5 · three Orchestrators`. What the names of a family begin with is said once.
 */
export function grouped(names: string[]): string {
  const families = new Map<string, string[][]>();
  for (const name of names) {
    const words = name.split(" ");
    families.set(words[0], [...(families.get(words[0]) ?? []), words]);
  }
  return [...families.entries()]
    .map(([family, members]) => {
      if (members.length === 1) return members[0].join(" ");
      let shared = 0;
      while (members.every((words) => words.length > shared + 1 && words[shared] === members[0][shared])) shared++;
      const rest = members.map((words) => words.slice(shared).join(" "));
      // Told apart only in brackets: they are counted.
      if (rest.every((part) => part.startsWith("("))) return `${COUNTS[members.length] || members.length} ${family}s`;
      return `${members[0].slice(0, shared).join(" ")} ${listed(rest)}`;
    })
    .join(" · ");
}

/** What is left of Antigravity's plan, as `agy usage` says, asked for when the row opens. */
function AgyUsage() {
  const [quotas, setQuotas] = useState<AgyQuota[] | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  useEffect(() => {
    let live = true;
    api
      .agyUsage()
      .then((next) => live && setQuotas(next))
      .catch((error) => live && setProblem(message(error)));
    return () => {
      live = false;
    };
  }, []);
  const filled = (at: number | null) => (at ? resetWords(at) : "full");
  return (
    <Detail title="Usage" tip="What is left of your plan. Threads in the Antigravity app count too.">
      {problem ?? (!quotas && "Asking…")}
      {quotas && quotas.length > 0 && (
        <span className="agy-usages">
          {quotas.map((quota) => (
            <span
              className="agy-usage"
              key={quota.name}
              title={`This week: ${filled(quota.weekResetsAt)} · 5 h: ${filled(quota.hoursResetsAt)}`}
            >
              <span className="agy-usage-name">{quota.name}</span>
              <span className="agy-meter" aria-hidden="true">
                <span style={{ width: `${quota.week ?? 0}%` }} />
              </span>
              <span>
                {quota.week !== null && (
                  <>
                    <b>{quota.week}%</b> this week
                  </>
                )}
                {quota.week !== null && quota.hours !== null && " · "}
                {quota.hours !== null && (
                  <>
                    <b>{quota.hours}%</b> for 5 h
                  </>
                )}
              </span>
            </span>
          ))}
        </span>
      )}
    </Detail>
  );
}

/** Where an agent's command was found, in a word or two. */
function sourceTag(agent: AgentStatus): { words: string; look: "" | "custom" | "bad" } {
  if (agent.problem) return { words: "path gone", look: "bad" };
  switch (agent.source) {
    case "chosen":
      return { words: "custom", look: "custom" };
    case "ruddy":
      return { words: "Ruddy’s PATH", look: "" };
    case "shell":
      return { words: "your shell", look: "" };
    case "folder":
      return { words: "install folder", look: "" };
    case "app":
      return { words: agent.id === "codex" ? "in ChatGPT" : `in ${agent.app ?? "its app"}`, look: "" };
    default:
      return { words: "not found", look: "bad" };
  }
}

/**
 * The agent's command, after Mallard's: where Ruddy found it, or the path you chose. Return keeps
 * what is typed, an empty field goes back to finding it, and Test runs it with `--version`.
 */
function CommandField({ agent, onCheck }: { agent: AgentStatus; onCheck(): void }) {
  const kept = agent.chosen ?? "";
  const [typed, setTyped] = useState(kept);
  const [saving, setSaving] = useState(false);
  const [refused, setRefused] = useState<string | null>(null);
  const [test, setTest] = useState<{ running: boolean; version?: string; problem?: string }>({ running: false });

  // What is kept changed (saved here, or by Check again): the field and the last test start over.
  useEffect(() => {
    setTyped(kept);
    setRefused(null);
    setTest({ running: false });
  }, [kept, agent.path]);

  async function keep(path: string | null) {
    setSaving(true);
    setRefused(null);
    try {
      await api.setAgentCommand(agent.id, path);
      onCheck();
    } catch (error) {
      setRefused(message(error));
    } finally {
      setSaving(false);
    }
  }

  async function runTest() {
    setTest({ running: true });
    try {
      setTest({ running: false, version: await api.testAgentCommand(agent.id) });
    } catch (error) {
      setTest({ running: false, problem: message(error) });
    }
  }

  async function browse() {
    const picked = await api.pickCommand(agent.name, agent.chosen ?? agent.path).catch(() => null);
    if (picked) {
      setTyped(picked);
      await keep(picked);
    }
  }

  const tag = sourceTag(agent);
  const editing = typed.trim() !== kept;
  const found = agent.installed && !agent.problem;
  const shown = test.version ?? (found ? agent.version : null);
  const useAutomatic = agent.chosen && (
    <button type="button" className="set-link" disabled={saving} onClick={() => void keep(null)}>
      Use automatic
    </button>
  );
  const id = `set-cmd-${agent.id}`;

  let hint: ReactNode = null;
  if (refused) {
    hint = <p className="set-cmd-hint bad" role="alert">{refused}</p>;
  } else if (editing) {
    hint = <p className="set-cmd-hint">{typed.trim() ? "Press Return to save." : "Press Return to detect it automatically."}</p>;
  } else if (agent.problem) {
    hint = (
      <p className="set-cmd-hint bad">
        {agent.problem}
        {useAutomatic}
      </p>
    );
  } else if (test.problem) {
    hint = (
      <p className="set-cmd-hint bad" role="alert">
        Test failed: {test.problem}
        {useAutomatic}
      </p>
    );
  } else if (useAutomatic) {
    hint = <p className="set-cmd-hint">{useAutomatic}</p>;
  }

  return (
    <div className="set-cmd">
      <div className="set-cmd-head">
        <label htmlFor={id}>Command</label>
        <span className={`set-tag ${tag.look}`}>{tag.words}</span>
        {shown && !test.problem && (
          <span className="set-ok" title={test.version ? "It ran and said this version" : "Its version"}>
            <Icon name="check" small />
            {shown}
          </span>
        )}
        <span className="set-gap" />
        <button type="button" className="set-btn small" disabled={!found || test.running || editing} onClick={() => void runTest()}>
          {test.running ? "Testing" : "Test"}
        </button>
      </div>
      <div className="set-cmd-field">
        <input
          id={id}
          type="text"
          value={typed}
          placeholder={
            agent.chosen
              ? "Leave empty to detect automatically"
              : found && agent.path
                ? `Auto-detected: ${agent.path}`
                : `Not found. Type the path to ${agent.id}.`
          }
          aria-invalid={Boolean(agent.problem || refused) || undefined}
          autoComplete="off"
          autoCapitalize="off"
          spellCheck={false}
          disabled={saving}
          onChange={(event) => {
            setTyped(event.target.value);
            setRefused(null);
          }}
          onKeyDown={(event) => {
            if (event.key === "Enter" && editing) void keep(typed.trim() || null);
            if (event.key === "Escape" && editing) {
              event.stopPropagation();
              setTyped(kept);
              setRefused(null);
            }
          }}
        />
        <button type="button" className="set-btn small" disabled={saving} onClick={() => void browse()}>
          <Icon name="folder" small />
          Browse…
        </button>
      </div>
      {hint}
    </div>
  );
}

/** "Waits for the running thread", as the app's own Update says it. */
function waitWords(busy: number): string {
  return busy === 1 ? "Waits for the running thread" : `Waits for ${busy} running threads`;
}

/** What an update printed, closed until asked for. */
function UpdateLog({ run }: { run: CliRun }) {
  const [open, setOpen] = useState(false);
  if (!run.command && run.lines.length === 0) return null;
  return (
    <>
      <div className="set-sign-foot">
        <button type="button" className="set-said-toggle" aria-expanded={open} onClick={() => setOpen(!open)}>
          <Icon name={open ? "down" : "right"} small />
          {run.running ? "Output" : "What it said"}
        </button>
      </div>
      {open && (
        <div className="set-said" role="log" aria-label="Update output">
          {run.command && (
            <div className="cmd">
              <span aria-hidden="true">% </span>
              {run.command}
            </div>
          )}
          {run.lines.map((line, index) => (
            <div key={index}>{line}</div>
          ))}
          {run.lines.length === 0 && <div className="quiet">Nothing yet.</div>}
        </div>
      )}
    </>
  );
}

/**
 * The agent's version, and beside it a small pill with the newer one when one is out: mustard
 * where Ruddy can install it, muted where its app, or the user, looks after it.
 */
function VersionTag({ version, update }: { version: string; update: CliUpdate | undefined }) {
  const plain = <span className="set-version">v{version}</span>;
  if (!update?.newer || !update.latest) return plain;
  const by =
    update.kind === "app" && update.app
      ? `Updated in ${update.app}`
      : update.kind === "custom"
        ? "Your own path: Ruddy leaves it as it is"
        : update.canUpdate
          ? `${update.latest} is out`
          : `Installed by ${update.via}: Ruddy leaves it as it is`;
  return (
    <>
      {plain}
      <span className={update.canUpdate ? "up-new" : "up-new muted"} title={by}>
        <svg className="i" viewBox="0 0 24 24" aria-hidden="true">
          <path d="M12 20V4.6M5.8 10.2l5.1-5.1q1.1-1.1 2.2 0l5.1 5.1" />
        </svg>
        <span className="sr-only">newer version </span>
        {update.latest}
      </span>
    </>
  );
}

/**
 * The agent's command and its update, under the open row: Update where Ruddy can run it, the
 * app that keeps it where one does, and the command to run by hand where Ruddy leaves it alone.
 * A running update shows its output; one that failed says why.
 */
function UpdateDetail({ agent, update, run, busy }: { agent: AgentStatus; update: CliUpdate | undefined; run: CliRun | undefined; busy: number }) {
  const [trouble, setTrouble] = useState<string | null>(null);
  if (run && !run.running && !run.queued && run.problem) {
    return (
      <div className="set-signin">
        <div className="set-fail" role="alert">
          <Icon name="alert" />
          <div className="set-two">
            <strong>The update did not finish</strong>
            <span>{run.problem}</span>
          </div>
          <button type="button" className="set-btn quiet" onClick={() => dismissCliUpdate(agent.id)}>
            Dismiss
          </button>
        </div>
        <UpdateLog run={run} />
      </div>
    );
  }
  if (run && (run.running || run.queued)) {
    return (
      <div className="set-signin">
        <div className="set-wait" role="status">
          <Dots />
          <div className="set-two">
            <strong>{run.queued ? "Waiting its turn" : `Updating ${agent.name}`}</strong>
            <span>{run.queued ? "One update at a time" : (run.lines[run.lines.length - 1] ?? update?.command ?? "Starting")}</span>
          </div>
          <div className="set-wait-acts">
            <button type="button" className="set-btn" onClick={() => cancelCliUpdate(agent.id)}>
              Cancel
            </button>
          </div>
        </div>
        <UpdateLog run={run} />
      </div>
    );
  }
  if (!update?.newer || !update.latest) return null;
  const versions = `v${update.current ?? agent.version} → v${update.latest}`;

  if (update.canUpdate) {
    return (
      <Detail
        title="Update"
        tip={busy > 0 ? waitWords(busy) : undefined}
        action={
          <button
            type="button"
            className="set-btn primary"
            disabled={busy > 0}
            title={busy > 0 ? waitWords(busy) : `Runs ${update.command}`}
            onClick={() => void runCliUpdate(agent.id)}
          >
            Update
          </button>
        }
      >
        {versions} · {update.via}
        {update.command && <code className="set-upd-cmd">{update.command}</code>}
      </Detail>
    );
  }

  if (update.kind === "app" && update.app) {
    const app = update.app;
    return (
      <>
        <Detail
          title="Update"
          tip={`${agent.name} comes inside ${app}. Ruddy leaves it to ${app}, which updates it.`}
          action={
            // An agent signed in from the same app already has its button, in the row below.
            agent.app !== app && (
              <button
                type="button"
                className="set-btn"
                onClick={() => {
                  setTrouble(null);
                  api.openCliApp(agent.id).catch((error) => setTrouble(message(error)));
                }}
              >
                Open {app}
              </button>
            )
          }
        >
          {versions} · updated by {app}
          {update.command && (
            <>
              <code className="set-upd-cmd">{update.command}</code>
              <CopyButton text={update.command} label="Copy the command" />
            </>
          )}
        </Detail>
        {trouble && (
          <div className="set-fail" role="alert">
            <Icon name="alert" />
            <div className="set-two">
              <strong>{app} did not open</strong>
              <span>{trouble}</span>
            </div>
          </div>
        )}
      </>
    );
  }

  // A command chosen in Settings, or one Ruddy cannot tell the owner of: shown, never run.
  return (
    <Detail
      title="Update"
      tip={update.kind === "custom" ? "Ruddy never writes over a command you chose." : `Installed by ${update.via}. Ruddy leaves it alone.`}
    >
      {versions}
      {update.command ? (
        <>
          <code className="set-upd-cmd">{update.command}</code>
          <CopyButton text={update.command} label="Copy the command" />
        </>
      ) : (
        ` · update it with ${update.via === "Nix" ? "Nix" : "what installed it"}`
      )}
    </Detail>
  );
}

interface RowProps {
  agent: AgentStatus;
  /** Its command's newest version and how it is updated. Undefined until the servers are asked. */
  update?: CliUpdate;
  /** An update of it that is running, queued, or failed. */
  run?: CliRun;
  /** The models it has listed. Undefined until it has. */
  models: string[] | undefined;
  /** What it listed for the pickers, which names what its Default runs on. */
  offered?: AgentOptions | null;
  on: boolean;
  open: boolean;
  signIn: SignIn | undefined;
  running: number;
  onOpen(): void;
  onToggle(): void;
  /** Asks the agents again; `fresh` asks the login shell for its PATH again too. */
  onCheck(fresh?: boolean): void;
}

/**
 * One agent, as T3 Code lists a provider: its state in words, a switch, and
 * the rest under it when open. Signing in runs the agent's own command; what
 * it says is a click away. An agent that is signed in and out in an app of its
 * own (`agent.app`) gets a button that opens that app, and no sign-out here.
 */
/** The model and level an agent runs on with nothing picked, and where that comes from. Read-only: it is changed in the agent. */
function DefaultDetail({ agent, offered }: { agent: AgentStatus; offered: AgentOptions | null | undefined }) {
  const usual = cliDefault(offered);
  if (!usual?.name) return null;
  const from = offered?.defaultSource;
  const path = Boolean(from && /^[~/]/.test(from));
  return (
    <Detail title="Default" tip={`What ${agent.name} runs on when Default is picked. Change it in ${agent.name} itself.`}>
      <span className="set-default-val">
        {usual.name}
        {usual.effortName && <span className="set-default-eff"> · {usual.effortName}</span>}
      </span>
      {from && <span className="set-default-from"> · {path ? <code>{from}</code> : from}</span>}
    </Detail>
  );
}

function AgentRow({ agent, update, run, models, offered, on, open, signIn, running, onOpen, onToggle, onCheck }: RowProps) {
  const [emailShown, setEmailShown] = useState(false);
  const [asking, setAsking] = useState(false);
  const [leaving, setLeaving] = useState(false);
  const [trouble, setTrouble] = useState<string | null>(null);

  const state = stateOf(agent);
  const signing = Boolean(signIn?.running);
  const failed = Boolean(signIn && !signIn.running && signIn.problem);
  const updating = Boolean(run?.running || run?.queued);
  const updateFailed = Boolean(run && !updating && run.problem);
  // A sign-in under way, or one that failed, is shown whether or not the row was opened; so is an update that failed.
  const expanded = open || signing || failed || updateFailed;

  // A sign-out that was being asked about is forgotten once the agent is signed out.
  useEffect(() => {
    if (state !== "in") setAsking(false);
  }, [state]);

  // A sign-in that failed is put away once the agent is signed in after all. A signed-in
  // row has no place for the failure or its Dismiss, so it would hold the row open for good.
  useEffect(() => {
    if (state === "in" && failed) dismissSignIn(agent.id);
  }, [state, failed, agent.id]);

  /** Opens the app the agent is signed in from. Nothing is followed: Ruddy asks again when its window is next in front. */
  async function openApp() {
    setTrouble(null);
    try {
      await api.signIn(agent.id);
    } catch (error) {
      setTrouble(message(error));
    }
  }

  async function signOut() {
    setLeaving(true);
    setTrouble(null);
    try {
      await api.signOut(agent.id);
      setAsking(false);
    } catch (error) {
      setTrouble(message(error));
    } finally {
      setLeaving(false);
      onCheck();
    }
  }

  let action: ReactNode = null;
  if (signing) {
    action = (
      <button type="button" className="set-btn quiet" onClick={() => cancelSignIn(agent.id)}>
        Cancel
      </button>
    );
  } else if (agent.providers && state !== "missing") {
    // An agent that runs on model providers has a page for them, in place of one sign-in.
    action = (
      <button type="button" className={state === "in" ? "set-btn" : "set-btn primary tap"} onClick={() => openPiProviders()}>
        {state === "in" ? "Providers" : "Add a provider"}
        {state === "in" && <Icon name="right" small />}
      </button>
    );
  } else if ((state === "out" || state === "unknown") && agent.app) {
    action = (
      <button type="button" className="set-btn primary tap" onClick={() => void openApp()}>
        Open {agent.app}
      </button>
    );
  } else if (state === "out" || state === "unknown") {
    action = (
      <button type="button" className="set-btn primary tap" onClick={() => startSignIn(agent.id)}>
        {failed ? "Try again" : "Sign in"}
      </button>
    );
  } else if (state === "missing" && !open) {
    action = (
      <button type="button" className="set-btn" onClick={onOpen}>
        {agent.problem ? "Fix" : "How to install"}
      </button>
    );
  }

  // Update sits beside the row's other action; while one runs, the row says so and offers Cancel.
  let updateAction: ReactNode = null;
  if (updating) {
    updateAction = (
      <button type="button" className="set-btn quiet" onClick={() => cancelCliUpdate(agent.id)}>
        Cancel
      </button>
    );
  } else if (!expanded && state !== "missing" && !signing && update && canRunCliUpdate(update)) {
    // Open, the row's Update row below has the one button.
    updateAction = (
      <button
        type="button"
        className="set-btn"
        disabled={running > 0}
        title={running > 0 ? waitWords(running) : `Update to v${update.latest}`}
        onClick={() => void runCliUpdate(agent.id)}
      >
        <Icon name="refresh" small />
        Update
      </button>
    );
  }

  // Green means ready to work. An agent Ruddy cannot run yet is not, however well it is signed in.
  const dot = signing || updating ? "dot busy" : state === "in" && agent.supported ? "dot good" : "dot off";
  const where = <CommandField agent={agent} onCheck={onCheck} />;

  const notOpened = trouble && agent.app && (
    <div className="set-fail" role="alert">
      <Icon name="alert" />
      <div className="set-two">
        <strong>{agent.app} did not open</strong>
        <span>{trouble}</span>
      </div>
    </div>
  );
  /** For an agent whose models come with its account: which they are. */
  const itsModels = agent.app && (
    <Detail title="Models">
      {state !== "in"
        ? "Listed once you are signed in"
        : models?.length
          ? `${listed(models)}, as ${agent.name} lists them`
          : "Not listed yet"}
    </Detail>
  );

  let details: ReactNode = null;
  if (signing && signIn) {
    details = <Waiting agent={agent} signIn={signIn} />;
  } else if (state === "missing") {
    const command = INSTALL[agent.id];
    details = (
      <>
        {!agent.problem && command && (
          <Detail
            title="Install"
            action={
              <button type="button" className="set-btn" onClick={() => onCheck(true)}>
                Check again
              </button>
            }
          >
            <code>{command}</code>
            <CopyButton text={command} label="Copy the command" />
          </Detail>
        )}
        {where}
      </>
    );
  } else if (agent.providers) {
    details = (
      <>
        <Detail
          title="Providers"
          tip={
            state === "in"
              ? `${agent.name} runs on the model providers you connect. They are its own: ${agent.name} in your terminal uses the same ones.`
              : undefined
          }
          action={
            <button type="button" className="set-btn" onClick={() => openPiProviders()}>
              {state === "in" ? "Open" : "Add a provider"}
            </button>
          }
        >
          {state === "in"
            ? models?.length
              ? `${models.length} ${models.length === 1 ? "model" : "models"}`
              : null
            : `${agent.name} runs on model providers. Sign in to one with an account, give it a key, or point it at a model on ${THIS_COMPUTER}.`}
        </Detail>
        {state === "in" && <DefaultDetail agent={agent} offered={offered} />}
        {where}
      </>
    );
  } else if (state === "in" && agent.app) {
    details = (
      <>
        <Detail
          title="Account"
          action={
            <button type="button" className="set-btn" onClick={() => void openApp()}>
              Open {agent.app}
            </button>
          }
        >
          {agent.plan ? `Signed in: ${agent.plan}.` : "Signed in."} Signing in and out happens in the {agent.app} app, and Ruddy uses
          what you signed in there.
        </Detail>
        {notOpened}
        {agent.keySource && (
          <Detail title="An API key is set">
            <code>{agent.keySource}</code> comes from your environment, outside Ruddy.
          </Detail>
        )}
        {itsModels}
        <DefaultDetail agent={agent} offered={offered} />
        {where}
      </>
    );
  } else if (state === "in") {
    details = (
      <>
        <Detail title="Account">
          {agent.email ? (
            <>
              Signed in as {emailShown ? <b>{agent.email}</b> : <span aria-label="email hidden">••••••••••••</span>}
              <button
                type="button"
                className="mini"
                aria-pressed={emailShown}
                aria-label={emailShown ? "Hide the email" : "Show the email"}
                title={emailShown ? "Hide the email" : "Show the email"}
                onClick={() => setEmailShown(!emailShown)}
              >
                <Icon name={emailShown ? "eyeOff" : "eye"} small />
              </button>
            </>
          ) : (
            `Signed in with ${agent.plan ?? "its own sign-in"}`
          )}
        </Detail>
        {agent.supported && <DefaultDetail agent={agent} offered={offered} />}
        {trouble && (
          <div className="set-fail" role="alert">
            <Icon name="alert" />
            <div className="set-two">
              <strong>The sign-out did not finish</strong>
              <span>{trouble}</span>
            </div>
          </div>
        )}
        {agent.id === "agy" && (
          <>
            <Detail title="Models">{models?.length ? grouped(models) : "Not listed yet"}</Detail>
            <AgyUsage />
          </>
        )}
        {agent.keySource && (
          <Detail title="An API key is set too">
            <code>{agent.keySource}</code> comes from your environment, outside Ruddy. {agent.name} may use it instead of the
            sign-in above.
          </Detail>
        )}
        {!agent.supported && (
          <Detail title={`Ruddy cannot run ${agent.name} yet`}>
            No thread can run on it for now. This sign-in is ready for when {agent.name} can be used.
          </Detail>
        )}
        {where}
        {/* Signing out comes last, in red, and asks first. */}
        {asking ? (
          <Detail
            title={`Sign out of ${agent.name}?`}
            tip={
              agent.id === "agy"
                ? "This signs out the Antigravity app and agy in your terminal too: they share one sign-in."
                : "This signs it out in your terminal too, because Ruddy shares its sign-in."
            }
            action={
              <>
                <button type="button" className="set-btn" disabled={leaving} onClick={() => setAsking(false)}>
                  Stay signed in
                </button>
                <button type="button" className="set-btn danger" disabled={leaving} onClick={() => void signOut()}>
                  {leaving ? "Signing out" : "Sign out"}
                </button>
              </>
            }
          >
            {running > 0 ? `${running} running ${running === 1 ? "thread" : "threads"} will stop · also in your terminal` : "Also in your terminal"}
          </Detail>
        ) : (
          <div className="set-act">
            <button type="button" className="set-btn quiet bad" onClick={() => setAsking(true)}>
              Sign out of {agent.name}…
            </button>
          </div>
        )}
      </>
    );
  } else {
    details = (
      <>
        {failed && signIn ? (
          <div className="set-signin">
            <div className="set-fail" role="alert">
              <Icon name="alert" />
              <div className="set-two">
                <strong>The sign-in did not finish</strong>
                <span>{signIn.problem}</span>
              </div>
              <button type="button" className="set-btn quiet" onClick={() => dismissSignIn(agent.id)}>
                Dismiss
              </button>
            </div>
            {(signIn.command || signIn.lines.length > 0) && <Said agent={agent} signIn={signIn} />}
          </div>
        ) : (
          <Detail title={state === "unknown" ? "Ruddy could not read the sign-in" : `Sign in to use ${agent.name}`}>
            {agent.app
              ? `${agent.name} signs in inside its own app. Open it, ${state === "unknown" ? "look at the sign-in" : "sign in"} there and come back: Ruddy checks again when its window comes to the front.`
              : state === "unknown"
                ? "Signing in again usually settles it."
                : `Ruddy runs ${agent.name}’s own sign-in, which opens its page in your browser.`}
          </Detail>
        )}
        {notOpened}
        {itsModels}
        {where}
      </>
    );
  }

  return (
    <div className="set-agent" data-find={agent.id}>
      <div className="set-row" data-open={expanded}>
        <span className="set-logo" aria-hidden="true">
          <AgentLogo agent={agent.id} size={22} />
        </span>
        <div className="set-names">
          <div className="set-name">
            <h3>{agent.name}</h3>
            {agent.version && <VersionTag version={agent.version} update={update} />}
          </div>
          <div className="set-state">
            <span className={dot} aria-hidden="true" />
            <span>{signing ? "Signing in" : run?.queued ? "Waiting to update" : run?.running ? "Updating" : stateWords(agent)}</span>
          </div>
        </div>
        {updateAction}
        {action}
        {agent.supported ? (
          <Switch on={on && state !== "missing"} label={`Show ${agent.name} in the model picker`} disabled={state === "missing"} onChange={onToggle} />
        ) : (
          // No switch for an agent that cannot be used: the row says so instead of looking ready.
          <span className="set-pill" title={`Ruddy cannot run ${agent.name} yet. Signing in gets it ready for when it can.`}>
            Can’t run yet
          </span>
        )}
        <button
          type="button"
          className="rb"
          aria-expanded={expanded}
          aria-label={`Details for ${agent.name}`}
          disabled={signing || failed}
          onClick={onOpen}
        >
          <Icon name={expanded ? "up" : "down"} />
        </button>
      </div>
      {expanded && state !== "missing" && !signing && <UpdateDetail agent={agent} update={update} run={run} busy={running} />}
      {expanded && details}
    </div>
  );
}

const THEMES: { value: Theme | null; name: string }[] = [
  { value: null, name: "System" },
  { value: "light", name: "Light" },
  { value: "dark", name: "Dark" },
];

const MOTIONS: { value: Motion | null; name: string }[] = [
  { value: null, name: "System" },
  { value: "full", name: "Full" },
  { value: "reduced", name: "Reduced" },
];

/** What the picked motion does; System says what it comes to now. */
function motionWords(choice: Motion | null, system: Motion): string {
  if (choice === "full") return "Always plays animations, even if your system reduces motion";
  if (choice === "reduced") return "Turns off pulsing dots, bouncing icons, and live reply streaming";
  return `Matches your system setting (currently ${system === "reduced" ? "Reduced" : "Full"})`;
}

/** A small window in a theme's colours, to pick it by. System is both, split. */
function ThemePicture({ value }: { value: Theme | null }) {
  const win = (look: string) => (
    <span className={`set-win ${look}`}>
      <span className="s">
        <i />
        <i />
        <i />
      </span>
      <span className="c" />
    </span>
  );
  return (
    <span className="set-pic" aria-hidden="true">
      {value === "dark" ? win("dark") : win("light")}
      {value === null && win("dark half")}
    </span>
  );
}

/**
 * Settings (candidate A of the Settings mocks): one page at a time in the card, while
 * their list takes the projects' place in the sidebar. Each page's name is its first
 * heading; the headings after it name a group. With the sidebar hidden the list is tabs.
 */
export function Settings({
  agents,
  checkedAt,
  checking,
  off,
  running,
  models,
  theme,
  motion,
  systemMotion,
  team,
  onTeam,
  offered,
  teamWords,
  loadingOptions,
  onRetryOptions,
  project,
  projectTeam,
  onProjectTeam,
  onToggle,
  onTheme,
  onMotion,
  onCheck,
  page,
  onPage,
  tabs,
}: Props) {
  const signIns = useSignIns();
  const cliUpdates = useCliUpdates();
  const browser = useBrowserStatus();
  const browsers = useBrowsers();
  const switches = useBrowserSwitches();
  const extension = switches.now && switches.now.extension !== "found" ? EXTENSION[switches.now.extension] : null;
  const [open, setOpen] = useState<string | null>(null);
  const scroller = useRef<HTMLDivElement>(null);
  // The page of Pi's providers takes Settings' place while it is open, and is put away with Settings.
  const providersOpen = usePi().page;
  useEffect(() => closePiProviders, []);
  // "Checked 2 min ago" has to keep counting while the page is open.
  const [, tick] = useState(0);
  useEffect(() => {
    const timer = window.setInterval(() => tick((count) => count + 1), 30_000);
    return () => window.clearInterval(timer);
  }, []);

  // Opening Settings asks quietly whether the agents' commands have a newer version out.
  useEffect(() => void checkCliUpdates(), []);
  // Update all: the newer versions Ruddy can install whose agents have no running thread.
  const toUpdate = outdated(cliUpdates).filter((update) => canRunCliUpdate(update, cliUpdates));
  const readyToUpdate = toUpdate.filter((update) => !(running[update.agent] > 0));
  const nameOf = (id: string) => agents?.find((agent) => agent.id === id)?.name ?? id;

  // With the sidebar hidden, a page whose tab is out of sight brings it into the middle.
  const tabList = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const list = tabList.current;
    const tab = list?.querySelector<HTMLElement>('[aria-checked="true"]');
    if (list && tab) list.scrollLeft = tab.offsetLeft - (list.clientWidth - tab.offsetWidth) / 2;
  }, [page, tabs, providersOpen]);

  // Another page starts at its top.
  useEffect(() => {
    scroller.current?.scrollTo({ top: 0 });
  }, [page]);

  // A row the search found: an agent opens; the row comes into view and is marked a moment.
  const agentIds = (agents ?? []).map((a) => a.id).join(" ");
  useEffect(
    () =>
      onFindSetting((find) => {
        if (agentIds.split(" ").includes(find)) setOpen(find);
        window.requestAnimationFrame(() => {
          const row = scroller.current?.querySelector<HTMLElement>(`[data-find="${CSS.escape(find)}"]`);
          if (!row) return;
          row.scrollIntoView({ block: "center" });
          row.classList.remove("set-flash");
          void row.offsetWidth;
          row.classList.add("set-flash");
        });
      }),
    [agentIds],
  );

  if (providersOpen) return <PiProviders />;

  const tabBar = tabs && (
    <div className="set-tabs">
      <div className="set-seg" role="radiogroup" aria-label="Settings pages" ref={tabList}>
        {SETTINGS_PAGES.map((p) => (
          <button key={p.id} type="button" role="radio" aria-checked={p.id === page} onClick={() => onPage(p.id)}>
            {p.name}
            {p.id === "agents" && toUpdate.length > 0 && (
              <>
                <span className="set-tab-dot" aria-hidden="true" />
                <span className="sr-only">, updates available</span>
              </>
            )}
          </button>
        ))}
      </div>
    </div>
  );

  // The prompts take the whole card; every other page is a lane down its middle.
  if (page === "prompts") {
    return (
      <main className="col main settings" aria-label="Settings">
        <div className="set-wide" ref={scroller}>
          {tabBar}
          {agents && team && teamWords && onTeam ? (
            <SystemPromptsStudio
              agents={agents}
              off={off}
              words={teamWords}
              team={team}
              onTeam={onTeam}
              offered={offered ?? {}}
              loadingOptions={loadingOptions}
              onRetryOptions={onRetryOptions}
              project={project ?? null}
              projectTeam={projectTeam ?? null}
              onProjectTeam={(next) => onProjectTeam?.(next)}
            />
          ) : (
            <div className="set-row">
              <Dots />
            </div>
          )}
        </div>
      </main>
    );
  }

  return (
    <main className="col main settings" aria-label="Settings">
      <div className="scroll" ref={scroller}>
        <div className={page === "voice" ? "set-lane set-page vo" : "set-lane set-page"} data-page={page}>
          {tabBar}

          {page === "agents" && (
            <section className="set-sec" aria-labelledby="set-agents">
              <div className="set-head">
                <h2 id="set-agents">Agents</h2>
                <span className="set-checked" role="status">
                  {checking ? "Checking" : checkedAt ? `Checked ${ago(checkedAt)}` : ""}
                </span>
                {toUpdate.length > 0 && (
                  <button
                    type="button"
                    className="set-btn small"
                    disabled={readyToUpdate.length === 0}
                    title={
                      readyToUpdate.length === 0
                        ? "Waits for running threads"
                        : `Updates ${listed(readyToUpdate.map((update) => nameOf(update.agent)))}, one at a time` +
                          (readyToUpdate.length < toUpdate.length ? ". Agents with running threads wait." : "")
                    }
                    onClick={() => void updateAllCli()}
                  >
                    Update all
                  </button>
                )}
                <button
                  type="button"
                  className="rb"
                  aria-label="Check again"
                  title="Check again"
                  disabled={checking}
                  onClick={() => {
                    onCheck(true);
                    void checkCliUpdates(true);
                  }}
                >
                  <Icon name="refresh" />
                </button>
              </div>
              <div className="set-box">
                {agents === null && (
                  <div className="set-row">
                    <Dots />
                    <span className="set-sub">Asking the agents who is signed in</span>
                  </div>
                )}
                {agents?.map((agent) => (
                  <AgentRow
                    key={agent.id}
                    agent={agent}
                    update={cliUpdates.byAgent[agent.id]}
                    run={cliUpdates.runs[agent.id]}
                    models={models?.[agent.id]}
                    offered={offered?.[agent.id]}
                    on={!off.includes(agent.id)}
                    open={open === agent.id}
                    signIn={signIns[agent.id]}
                    running={running[agent.id] ?? 0}
                    onOpen={() => setOpen(open === agent.id ? null : agent.id)}
                    onToggle={() => onToggle(agent.id)}
                    onCheck={onCheck}
                  />
                ))}
              </div>
            </section>
          )}

          {page === "team" &&
            (agents && team && onTeam ? (
              <WhoDoesWhat
                agents={agents}
                off={off}
                team={team}
                onTeam={onTeam}
                offered={offered ?? {}}
                project={project ?? null}
                projectTeam={projectTeam ?? null}
                onProjectTeam={(next) => onProjectTeam?.(next)}
              />
            ) : (
              <section className="set-sec" aria-labelledby="set-team-wait">
                <h2 id="set-team-wait">Who does what</h2>
                <div className="set-box">
                  <div className="set-row slim">
                    <Dots />
                  </div>
                </div>
              </section>
            ))}

          {page === "browser" && (
            <section className="set-sec" aria-labelledby="set-tools">
              <div className="set-head">
                <h2 id="set-tools">Browser</h2>
                {browsers && browsers.unused.length > 0 && (
                  <button type="button" className="set-btn small" onClick={browsers.closeUnused}>
                    Close unused browsers
                  </button>
                )}
              </div>
              <div className="set-box">
                <div className="set-row">
                  <span className="set-logo" aria-hidden="true">
                    <Icon name="globe" />
                  </span>
                  <div className="set-names">
                    <div className="set-name" title="A hidden Chrome of its own for each run. It never touches yours.">
                      <h3>Browser for agents</h3>
                    </div>
                    {browsers && (browser?.ready || browsers.open.length > 0) && <BrowsersSum browsers={browsers} />}
                  </div>
                  {browser && switches.now?.hidden !== false && (
                    <span className="set-pill" title={browser.detail ?? undefined}>
                      <span className={browser.ready ? "dot good" : "dot off"} aria-hidden="true" />
                      {browser.ready ? "Ready" : (browser.hint ?? "Not ready")}
                    </span>
                  )}
                  {switches.now && (
                    <Switch
                      on={switches.now.hidden}
                      label="Browser for agents"
                      disabled={switches.now.hiddenHeld}
                      tip={switches.now.hiddenHeld ? "Turned off with RUDDY_BROWSER=off" : undefined}
                      onChange={() => switches.set("hidden", !switches.now?.hidden)}
                    />
                  )}
                </div>
                {browsers && (browser?.ready || browsers.open.length > 0) && <BrowsersSettings browsers={browsers} />}
              </div>
              {switches.now && (
                <div className="set-box">
                  <div className="set-row">
                    <span className="set-logo" aria-hidden="true">
                      <AgentLogo agent="claude" size={20} />
                    </span>
                    <div className="set-names">
                      <div className="set-name" title="For pages that need your sign-in, through the Claude in Chrome extension">
                        <h3>Claude Code uses my Chrome</h3>
                      </div>
                    </div>
                    {extension && (
                      <span className="set-pill" title={extension.tip}>
                        <span className="dot off" aria-hidden="true" />
                        {extension.words}
                      </span>
                    )}
                    <Switch
                      on={switches.now.chrome}
                      label="Claude Code uses my Chrome"
                      disabled={switches.now.chromeHeld}
                      tip={switches.now.chromeHeld ? "Turned off with RUDDY_CHROME=off" : undefined}
                      onChange={() => switches.set("chrome", !switches.now?.chrome)}
                    />
                  </div>
                  {switches.error && (
                    <div className="set-row slim hb-error" role="alert">
                      {switches.error}
                    </div>
                  )}
                </div>
              )}
            </section>
          )}

          {page === "apps" && <AlwaysApps />}

          {page === "phone" && <PhoneSettings />}

          {page === "voice" && <VoiceSettings />}

          {page === "general" && (
            <>
              <section className="set-sec" aria-label="General">
                <h2>General</h2>
              </section>
              <section className="set-sec" aria-labelledby="set-look">
                <h2 id="set-look">Appearance</h2>
                <div className="set-box">
                  <div className="set-themes" role="radiogroup" aria-label="Theme" data-find="theme">
                    {THEMES.map((option) => (
                      <button
                        key={option.name}
                        type="button"
                        role="radio"
                        className="set-theme"
                        aria-checked={theme === option.value}
                        onClick={() => onTheme(option.value)}
                      >
                        <ThemePicture value={option.value} />
                        {option.name}
                      </button>
                    ))}
                  </div>
                  <div className="set-row slim" data-find="motion">
                    <div className="set-two">
                      <strong id="set-motion">Motion</strong>
                      <span>{motionWords(motion, systemMotion)}</span>
                    </div>
                    <div className="set-seg" role="radiogroup" aria-labelledby="set-motion">
                      {MOTIONS.map((option) => (
                        <button
                          key={option.name}
                          type="button"
                          role="radio"
                          aria-checked={motion === option.value}
                          onClick={() => onMotion(option.value)}
                        >
                          {option.name}
                        </button>
                      ))}
                    </div>
                  </div>
                </div>
              </section>
              <StorageSettings />
              <UpdateSettings />
            </>
          )}
        </div>
      </div>
    </main>
  );
}
