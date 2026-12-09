import { useEffect, useRef, useState } from "react";
import type { ReactNode } from "react";
import { version } from "../../package.json";
import { INSTALL, stateOf, stateWords } from "../lib/agents";
import { api, openExternal } from "../lib/api";
import { useAlwaysApps } from "../lib/apps";
import { useBrowserStatus } from "../lib/browser";
import { ago } from "../lib/format";
import { closePiProviders, openPiProviders, usePi } from "../lib/pi";
import { cancelSignIn, dismissSignIn, replySignIn, startSignIn, useSignIns } from "../lib/signin";
import type { SignIn } from "../lib/signin";
import type { Theme } from "../lib/theme";
import type { AgentOptions, AgentStatus, Team } from "../lib/types";
import "../settings.css";
import { AgentLogo } from "./AgentLogo";
import { AppTile } from "./AppTile";
import { CopyButton } from "./CopyButton";
import { Icon } from "./Icon";
import { Logo } from "./Logo";
import { PhoneSettings } from "./PhoneSettings";
import { PiProviders } from "./PiProviders";
import { UpdateSettings } from "./Updates";
import { WhoDoesWhat } from "./WhoDoesWhat";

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
  /** The usual team: who Ruddy may ask, and for what. Null until it has loaded. */
  team?: Team | null;
  /** Keeps a change to the usual team. */
  onTeam?(team: Team): void;
  /** What each agent has listed, for the model and reasoning it is given on the team. */
  offered?: Record<string, AgentOptions | null | undefined>;
  /** The project open behind Settings, and its own usual team where it has one. */
  project?: { id: string; name: string } | null;
  projectTeam?: Team | null;
  /** Keeps the project's own usual team, or (null) takes it away. */
  onProjectTeam?(team: Team | null): void;
  onToggle(agentId: string): void;
  onTheme(choice: Theme | null): void;
  /** Asks the agents again. */
  onCheck(): void;
  /** Where Settings opens: at the apps every thread may use, from a thread's Apps list; at the phone, from the foot of the projects. */
  focus?: "apps" | "phone" | null;
}

function message(error: unknown): string {
  if (typeof error === "string") return error;
  if (error instanceof Error) return error.message;
  return "Something went wrong.";
}

/** The apps on the computer every thread may use without asking. Removing one has its next step ask again. */
function AlwaysApps({ focus }: { focus: boolean }) {
  const apps = useAlwaysApps();
  const section = useRef<HTMLElement>(null);
  useEffect(() => {
    if (focus) section.current?.scrollIntoView({ block: "start" });
  }, [focus]);
  return (
    <section ref={section} className="set-sec" aria-labelledby="set-apps">
      <h2 id="set-apps" title="Apps on the computer every thread may use without asking">
        Always-allowed apps
      </h2>
      <div className="set-box">
        {apps.length === 0 && <p className="set-apps-none">None yet</p>}
        {apps.map((app) => (
          <div key={app.id} className="set-app">
            <AppTile name={app.name} size={30} />
            <div className="set-names">
              <span className="app-name">{app.name}</span>
              {app.id !== app.name && <span className="app-id">{app.id}</span>}
            </div>
            <button type="button" className="rb" aria-label={`Remove ${app.name}`} title="Remove" onClick={() => void api.forgetApp(null, app.id)}>
              <Icon name="close" small />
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

function Switch({ on, label, disabled, onChange }: { on: boolean; label: string; disabled?: boolean; onChange(): void }) {
  return <button type="button" role="switch" className="set-switch" aria-checked={on} aria-label={label} disabled={disabled} onClick={onChange} />;
}

/** A row under an open agent: what it is about on the left, what you can do on the right. */
function Detail({ title, children, action }: { title: string; children: ReactNode; action?: ReactNode }) {
  return (
    <div className="set-detail">
      <div className="set-two">
        <strong>{title}</strong>
        <span>{children}</span>
      </div>
      {action}
    </div>
  );
}

/** The agent's own words during a sign-in, with one line to type back when it asks for something. */
function Said({ agent, signIn }: { agent: AgentStatus; signIn: SignIn }) {
  // Closed until asked for, unless the agent is asking something: then its question is the point.
  const [choice, setChoice] = useState<boolean | null>(null);
  const [typed, setTyped] = useState("");
  const [trouble, setTrouble] = useState<string | null>(null);
  const open = choice ?? Boolean(signIn.prompt);
  const verb = signIn.running ? "says" : "said";

  async function send() {
    const text = typed.trim();
    if (!text) return;
    setTyped("");
    setTrouble(await replySignIn(agent.id, text));
  }

  return (
    <>
      <button type="button" className="set-said-toggle" aria-expanded={open} onClick={() => setChoice(!open)}>
        <Icon name={open ? "down" : "right"} small />
        What {agent.name} {verb}
      </button>
      {open && (
        <div className="set-said" role="log" aria-label={`What ${agent.name} ${verb}`}>
          {signIn.command && (
            <div className="cmd">
              <span aria-hidden="true">% </span>
              {signIn.command}
            </div>
          )}
          {signIn.lines.map((line, index) => (
            <div key={index}>{line}</div>
          ))}
          {signIn.running && signIn.prompt && (
            <label className="ask">
              <span>{signIn.prompt}</span>
              <input
                type="text"
                value={typed}
                placeholder="paste it here, then ↵"
                autoComplete="off"
                spellCheck={false}
                aria-label={`Reply to ${agent.name}`}
                onChange={(event) => setTyped(event.target.value)}
                onKeyDown={(event) => {
                  if (event.key === "Enter") void send();
                }}
              />
            </label>
          )}
          {!signIn.command && signIn.lines.length === 0 && <div className="quiet">Nothing yet.</div>}
          {trouble && (
            <div className="bad" role="alert">
              {trouble}
            </div>
          )}
        </div>
      )}
    </>
  );
}

/** "A", "A and B", "A, B and C". */
function listed(names: string[]): string {
  if (names.length < 2) return names.join("");
  return `${names.slice(0, -1).join(", ")} and ${names[names.length - 1]}`;
}

interface RowProps {
  agent: AgentStatus;
  /** The models it has listed. Undefined until it has. */
  models: string[] | undefined;
  on: boolean;
  open: boolean;
  signIn: SignIn | undefined;
  running: number;
  onOpen(): void;
  onToggle(): void;
  onCheck(): void;
}

/**
 * One agent, as T3 Code lists a provider: its state in words, a switch, and
 * the rest under it when open. Signing in runs the agent's own command; what
 * it says is a click away. An agent that is signed in and out in an app of its
 * own (`agent.app`) gets a button that opens that app, and no sign-out here.
 */
function AgentRow({ agent, models, on, open, signIn, running, onOpen, onToggle, onCheck }: RowProps) {
  const [emailShown, setEmailShown] = useState(false);
  const [asking, setAsking] = useState(false);
  const [leaving, setLeaving] = useState(false);
  const [trouble, setTrouble] = useState<string | null>(null);

  const state = stateOf(agent);
  const signing = Boolean(signIn?.running);
  const failed = Boolean(signIn && !signIn.running && signIn.problem);
  // A sign-in under way, or one that failed, is shown whether or not the row was opened.
  const expanded = open || signing || failed;

  // A sign-out that was being asked about is forgotten once the agent is signed out.
  useEffect(() => {
    if (state !== "in") setAsking(false);
  }, [state]);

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
        How to install
      </button>
    );
  }

  // Green means ready to work. An agent Ruddy cannot run yet is not, however well it is signed in.
  const dot = signing ? "dot busy" : state === "in" && agent.supported ? "dot good" : "dot off";
  const where = agent.path && (
    <Detail title="Where it is">
      <code>{agent.path}</code>
    </Detail>
  );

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
    details = (
      <div className="set-signin">
        <div className="set-wait" role="status">
          <Dots />
          <div className="set-two">
            <strong>Finish signing in in your browser</strong>
            <span>This updates by itself when you are done.</span>
          </div>
          <button type="button" className="set-btn" disabled={!signIn.link} onClick={() => signIn.link && openExternal(signIn.link)}>
            Open the page again
          </button>
        </div>
        <Said agent={agent} signIn={signIn} />
      </div>
    );
  } else if (state === "missing") {
    const command = INSTALL[agent.id];
    details = (
      <Detail
        title={`${agent.name} is not on this Mac`}
        action={
          <button type="button" className="set-btn" onClick={onCheck}>
            Check again
          </button>
        }
      >
        {command && agent.app ? (
          <>
            Get the {agent.app} app, or add only its command in a terminal:
            <br />
            <code>{command}</code>
            <CopyButton text={command} label="Copy the command" />
            <br />
            Then sign in inside {agent.app}, and check again.
          </>
        ) : command ? (
          <>
            Run this in a terminal, then check again: <code>{command}</code>
            <CopyButton text={command} label="Copy the command" />
          </>
        ) : (
          "Install it, then check again. Ruddy looks where your terminal would."
        )}
      </Detail>
    );
  } else if (agent.providers) {
    details = (
      <>
        <Detail
          title="Providers"
          action={
            <button type="button" className="set-btn" onClick={() => openPiProviders()}>
              {state === "in" ? "Open" : "Add a provider"}
            </button>
          }
        >
          {state === "in"
            ? `${agent.name} runs on the model providers you connect${
                models?.length ? `, with ${models.length} ${models.length === 1 ? "model" : "models"} now` : ""
              }. They are its own: ${agent.name} in your terminal uses the same ones.`
            : `${agent.name} runs on model providers. Sign in to one with an account, give it a key, or point it at a model on this Mac.`}
        </Detail>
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
        {where}
      </>
    );
  } else if (state === "in") {
    details = (
      <>
        {asking ? (
          <Detail
            title={`Sign out of ${agent.name}?`}
            action={
              <>
                <button type="button" className="set-btn danger" disabled={leaving} onClick={() => void signOut()}>
                  {leaving ? "Signing out" : "Sign out"}
                </button>
                <button type="button" className="set-btn" disabled={leaving} onClick={() => setAsking(false)}>
                  Stay signed in
                </button>
              </>
            }
          >
            This signs it out in your terminal too, because Ruddy shares its sign-in.
            {running > 0 && ` ${running} running ${running === 1 ? "thread" : "threads"} will stop.`}
          </Detail>
        ) : (
          <Detail
            title="Account"
            action={
              <button type="button" className="set-btn" onClick={() => setAsking(true)}>
                Sign out
              </button>
            }
          >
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
        )}
        {trouble && (
          <div className="set-fail" role="alert">
            <Icon name="alert" />
            <div className="set-two">
              <strong>The sign-out did not finish</strong>
              <span>{trouble}</span>
            </div>
          </div>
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
    <div className="set-agent">
      <div className="set-row" data-open={expanded}>
        <span className="set-logo" aria-hidden="true">
          <AgentLogo agent={agent.id} size={22} />
        </span>
        <div className="set-names">
          <div className="set-name">
            <h3>{agent.name}</h3>
            {agent.version && <span className="set-version">v{agent.version}</span>}
          </div>
          <div className="set-state">
            <span className={dot} aria-hidden="true" />
            <span>{signing ? "Signing in" : stateWords(agent)}</span>
          </div>
        </div>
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
      {expanded && details}
    </div>
  );
}

const THEMES: { value: Theme | null; name: string }[] = [
  { value: null, name: "System" },
  { value: "light", name: "Light" },
  { value: "dark", name: "Dark" },
];

/**
 * Settings (candidate E of the settings mocks): a page in the card, with the
 * projects still beside it. The agents come first: which ones are on, who is
 * signed in, and a button that signs in. Then the tools, the theme, the version.
 */
export function Settings({
  agents,
  checkedAt,
  checking,
  off,
  running,
  models,
  theme,
  team,
  onTeam,
  offered,
  project,
  projectTeam,
  onProjectTeam,
  onToggle,
  onTheme,
  onCheck,
  focus,
}: Props) {
  const signIns = useSignIns();
  const browser = useBrowserStatus();
  const [open, setOpen] = useState<string | null>(null);
  // The page of Pi's providers takes Settings' place while it is open, and is put away with Settings.
  const providersOpen = usePi().page;
  useEffect(() => closePiProviders, []);
  // "Checked 2 min ago" has to keep counting while the page is open.
  const [, tick] = useState(0);
  useEffect(() => {
    const timer = window.setInterval(() => tick((count) => count + 1), 30_000);
    return () => window.clearInterval(timer);
  }, []);

  if (providersOpen) return <PiProviders />;

  return (
    <main className="col main settings" aria-label="Settings">
      <div className="scroll">
        <div className="set-lane">
          <section className="set-sec" aria-labelledby="set-agents">
            <div className="set-head">
              <h2 id="set-agents">Agents</h2>
              <span className="set-checked" role="status">
                {checking ? "Checking" : checkedAt ? `Checked ${ago(checkedAt)}` : ""}
              </span>
              <button type="button" className="rb" aria-label="Check again" title="Check again" disabled={checking} onClick={onCheck}>
                <Icon name="refresh" />
              </button>
            </div>
            <p className="set-intro">
              Switch on the agents you want in the model picker, and sign in to each. Signing in happens on the agent’s
              own page or in its own app, and Ruddy keeps no password and no key.
            </p>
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
                  models={models?.[agent.id]}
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

          {agents && team && onTeam && (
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
          )}

          <section className="set-sec" aria-labelledby="set-tools">
            <h2 id="set-tools">Tools</h2>
            <div className="set-box">
              <div className="set-row">
                <span className="set-logo" aria-hidden="true">
                  <Icon name="globe" />
                </span>
                <div className="set-names">
                  <div className="set-name">
                    <h3>Browser for agents</h3>
                  </div>
                  <span className="set-sub">A hidden Chrome of its own for each run. It never touches yours.</span>
                </div>
                {browser && (
                  <span className="set-pill" title={browser.detail ?? undefined}>
                    <span className={browser.ready ? "dot good" : "dot off"} aria-hidden="true" />
                    {browser.ready ? "Ready" : (browser.hint ?? "Not ready")}
                  </span>
                )}
              </div>
            </div>
          </section>

          <AlwaysApps focus={focus === "apps"} />

          <PhoneSettings focus={focus === "phone"} />

          <section className="set-sec" aria-labelledby="set-look">
            <h2 id="set-look">Appearance</h2>
            <div className="set-box">
              <div className="set-row slim">
                <span className="set-label" id="set-theme">
                  Theme
                </span>
                <div className="set-seg" role="radiogroup" aria-labelledby="set-theme">
                  {THEMES.map((option) => (
                    <button
                      key={option.name}
                      type="button"
                      role="radio"
                      aria-checked={theme === option.value}
                      onClick={() => onTheme(option.value)}
                    >
                      {option.name}
                    </button>
                  ))}
                </div>
              </div>
            </div>
          </section>

          <UpdateSettings />

          <section className="set-sec" aria-labelledby="set-about">
            <h2 id="set-about">About</h2>
            <div className="set-about">
              <Logo cell={1} />
              <span>ruddy v{version}</span>
            </div>
          </section>
        </div>
      </div>
    </main>
  );
}
