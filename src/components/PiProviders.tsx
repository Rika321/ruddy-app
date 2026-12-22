import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { ReactNode } from "react";
import { api, openExternal } from "../lib/api";
import { answerPi, cancelPiSignIn, dismissPiSignIn, loadPiProviders, pickPiProvider, signOutPi, startPiSignIn, usePi } from "../lib/pi";
import type { PiSignIn } from "../lib/pi";
import type { PiListed, PiPrompt, PiProvider } from "../lib/piTypes";
import "../pi.css";
import { CopyButton } from "./CopyButton";
import { Icon } from "./Icon";
import { THIS_COMPUTER } from "../lib/platform";

/** What the list calls the place where a local or custom endpoint is explained. */
const CUSTOM = "+custom";

/** One or two letters to stand for a provider: its marks are not Ruddy's to draw. */
function letters(name: string): string {
  const words = name.split(/[\s.-]+/).filter(Boolean);
  if (words.length > 1) return (words[0][0] + words[1][0]).toUpperCase();
  return name.slice(0, 1);
}

function Tile({ name, big }: { name: string; big?: boolean }) {
  return (
    <span className={big ? "pip-tile big" : "pip-tile"} aria-hidden="true">
      {letters(name)}
    </span>
  );
}

function Dots() {
  return (
    <span className="set-dots" aria-hidden="true">
      <i />
      <i />
      <i />
    </span>
  );
}

/** An environment variable, by the look of its name. */
function isVariable(source: string | null): source is string {
  return Boolean(source && /^[A-Z][A-Z0-9_]+$/.test(source));
}

/** How a provider is connected, in a few words. */
function howWords(provider: PiProvider): string {
  if (!provider.connected) return "Not connected";
  if (provider.custom) return "Connected · an endpoint you added";
  if (provider.how === "oauth") return "Connected · signed in with an account";
  if (isVariable(provider.source)) return `Connected · key from ${provider.source}`;
  if (provider.source === "configured API key") return "Connected · set in Pi’s models.json";
  return provider.stored ? "Connected · API key kept by Pi" : "Connected";
}

/** "500k" for 500000. */
function size(tokens: number | null): string {
  if (!tokens) return "";
  return tokens >= 1_000_000 ? `${Math.round(tokens / 100_000) / 10}M` : `${Math.round(tokens / 1000)}k`;
}

/** Pi's question as a label: without the "Enter" a terminal would need, or a colon at the end. */
function label(message: string): string {
  const bare = message.trim().replace(/:$/, "").replace(/^Enter /, "");
  return bare.charAt(0).toUpperCase() + bare.slice(1);
}

function host(url: string): string {
  try {
    const parsed = new URL(url);
    return parsed.host + (parsed.pathname.length > 1 ? parsed.pathname : "");
  } catch {
    return "the page";
  }
}

function Row({ title, children, action }: { title: string; children: ReactNode; action?: ReactNode }) {
  return (
    <div className="pip-row">
      <div className="set-two">
        <strong>{title}</strong>
        <span>{children}</span>
      </div>
      {action}
    </div>
  );
}

/** One thing Pi asks during a sign-in, as a field or as choices. */
function Asked({ provider, prompt, home }: { provider: PiProvider; prompt: PiPrompt; home: string }) {
  const [typed, setTyped] = useState("");
  const [trouble, setTrouble] = useState<string | null>(null);
  const id = `pip-${provider.id}-${prompt.id}`;
  const send = async (value: string) => setTrouble(await answerPi(provider.id, prompt.id, value));

  if (prompt.kind === "select") {
    return (
      <div className="pip-ask" role="group" aria-label={label(prompt.message)}>
        <strong>{label(prompt.message)}</strong>
        <div className="pip-choices">
          {(prompt.options ?? []).map((option) => (
            <button key={option.id} type="button" className="set-btn" onClick={() => void send(option.id)}>
              {option.label}
            </button>
          ))}
        </div>
        {trouble && <span className="pip-bad">{trouble}</span>}
      </div>
    );
  }
  const secret = prompt.kind === "secret";
  // A plain question may be left blank ("blank for github.com"). A key or a code may not.
  const blankOk = prompt.kind === "text";
  return (
    <form
      className="pip-ask"
      onSubmit={(event) => {
        event.preventDefault();
        if (typed.trim() || blankOk) void send(typed.trim());
      }}
    >
      <label htmlFor={id}>{label(prompt.message)}</label>
      <div className="pip-field">
        <input
          id={id}
          type={secret ? "password" : "text"}
          value={typed}
          placeholder={prompt.placeholder ?? (secret ? "paste it here" : "")}
          autoComplete="off"
          autoCapitalize="off"
          spellCheck={false}
          autoFocus
          onChange={(event) => setTyped(event.target.value)}
        />
        <button type="submit" className="set-btn primary" disabled={!typed.trim() && !blankOk}>
          {secret ? "Save" : "Send"}
        </button>
      </div>
      {secret && (
        <span className="pip-note">
          Ruddy hands it to Pi and keeps nothing. Pi stores it in <code>{home}/auth.json</code>, where Pi in your terminal finds it too.
        </span>
      )}
      {trouble && <span className="pip-bad">{trouble}</span>}
    </form>
  );
}

/** A sign-in under way, or one that failed. */
function SignInPanel({ provider, signIn, home }: { provider: PiProvider; signIn: PiSignIn; home: string }) {
  if (!signIn.running) {
    return (
      <div className="set-fail pip-fail" role="alert">
        <Icon name="alert" />
        <div className="set-two">
          <strong>The sign-in did not finish</strong>
          <span>{signIn.problem}</span>
        </div>
        <button type="button" className="set-btn" onClick={() => startPiSignIn(provider.id, signIn.how)}>
          Try again
        </button>
        <button type="button" className="set-btn quiet" onClick={() => dismissPiSignIn(provider.id)}>
          Dismiss
        </button>
      </div>
    );
  }
  const waitingOnPage = signIn.page && !signIn.code && !signIn.kept;
  const quiet = !signIn.code && !signIn.page && signIn.prompts.length === 0;
  return (
    <div className="pip-signin">
      {signIn.code && !signIn.kept && (
        <>
          <p className="pip-lead">Type this code on {provider.name}’s page, then come back. Pi is waiting for it.</p>
          <div className="pip-code">
            <span className="code">{signIn.code.code}</span>
            <CopyButton text={signIn.code.code} label="Copy the code" />
          </div>
          <div className="pip-line">
            <button type="button" className="set-btn primary tap" onClick={() => signIn.code && openExternal(signIn.code.url)}>
              Open {host(signIn.code.url)}
              <Icon name="external" small />
            </button>
          </div>
          <div className="pip-status" role="status">
            <Dots />
            <span>
              Waiting for {provider.name}
              {signIn.code.expires ? ` · the code is good for ${Math.max(1, Math.round(signIn.code.expires / 60))} minutes` : ""}
            </span>
          </div>
        </>
      )}
      {waitingOnPage && (
        <div className="set-wait pip-wait" role="status">
          <Dots />
          <div className="set-two">
            <strong>Finish signing in in your browser</strong>
            <span>{signIn.instructions ?? "This updates by itself when you are done."}</span>
          </div>
          <button type="button" className="set-btn" onClick={() => signIn.page && openExternal(signIn.page)}>
            Open the page again
          </button>
        </div>
      )}
      {signIn.prompts.map((prompt) => (
        <Asked key={prompt.id} provider={provider} prompt={prompt} home={home} />
      ))}
      {(signIn.kept || quiet) && (
        <div className="pip-status" role="status">
          <Dots />
          <span>{signIn.kept ? `Pi has it. Asking ${provider.name} for its models` : "Starting Pi’s sign-in"}</span>
        </div>
      )}
      {signIn.said.length > 0 && (
        <div className="pip-said" role="log" aria-label="What Pi says">
          {signIn.said.map((line, index) => (
            <div key={index}>{line}</div>
          ))}
        </div>
      )}
    </div>
  );
}

/** One provider: how it is connected, or the ways to connect it, and its models. */
function Provider({ provider, signIn, listed }: { provider: PiProvider; signIn: PiSignIn | undefined; listed: PiListed }) {
  const [asking, setAsking] = useState(false);
  const [leaving, setLeaving] = useState(false);
  const [trouble, setTrouble] = useState<string | null>(null);
  // What was being asked about one provider is forgotten when another is opened.
  useEffect(() => {
    setAsking(false);
    setTrouble(null);
  }, [provider.id, provider.connected]);

  const home = listed.home;
  const command = `pi auth login ${provider.id}`;
  const signing = Boolean(signIn?.running);
  const byAccount = provider.how === "oauth";
  const leave = byAccount ? "Sign out" : "Remove the key";

  async function signOut() {
    setLeaving(true);
    setTrouble(await signOutPi(provider.id));
    setLeaving(false);
    setAsking(false);
  }

  let action: ReactNode = null;
  if (signing) {
    action = (
      <button type="button" className="set-btn quiet" onClick={() => cancelPiSignIn(provider.id)}>
        Cancel
      </button>
    );
  } else if (provider.connected && provider.stored && !asking) {
    action = (
      <button type="button" className="set-btn" onClick={() => setAsking(true)}>
        {leave}
      </button>
    );
  }

  const ways = (
    <>
      <p className="pip-lead">
        {provider.account && provider.key
          ? "Two ways in. Pick one: you can change it later."
          : provider.account
            ? "Pi signs in to it with an account, on its own page."
            : provider.key
              ? "Pi reaches it with a key."
              : `Pi takes this one from ${provider.outside ?? "credentials"} set up outside Pi and Ruddy.`}
      </p>
      {(provider.account || provider.key) && (
        <div className={provider.account && provider.key ? "pip-ways two" : "pip-ways"}>
          {provider.account && (
            <div className="pip-way">
              <h3>With an account</h3>
              <p>
                {provider.account.replace(/^Sign in with /, "")}. Pi opens the provider’s own page in your browser and waits.
              </p>
              <span className="grow" />
              <div>
                <button type="button" className="set-btn primary tap" onClick={() => startPiSignIn(provider.id, "oauth")}>
                  Sign in
                </button>
              </div>
            </div>
          )}
          {provider.key && (
            <div className="pip-way">
              <h3>With an API key</h3>
              <p>{provider.key}. Ruddy hands it to Pi and keeps nothing.</p>
              <span className="grow" />
              <div>
                <button type="button" className={provider.account ? "set-btn" : "set-btn primary tap"} onClick={() => startPiSignIn(provider.id, "api_key")}>
                  Enter a key
                </button>
              </div>
            </div>
          )}
        </div>
      )}
      <div className="pip-box">
        {provider.key && (
          <Row title="Already in your shell?">
            If Pi finds a key for {provider.name} in your environment, it uses it by itself, and this page says so.
          </Row>
        )}
        {(provider.account || provider.key) && (
          <Row title="In a terminal instead" action={<CopyButton text={command} label="Copy the command" />}>
            <code>{command}</code> does the same. Come back and press Check again.
          </Row>
        )}
        <Row title="Kept by Pi">
          In <code>{home}/auth.json</code>, where Pi in your terminal finds it too.
        </Row>
      </div>
    </>
  );

  const connected = (
    <>
      {asking && (
        <div className="pip-confirm" role="alertdialog" aria-label={`${leave}?`}>
          <div className="set-two">
            <strong>{byAccount ? `Sign Pi out of ${provider.name}?` : `Remove Pi’s key for ${provider.name}?`}</strong>
            <span>Pi in your terminal loses it too, and threads running on {provider.name} stop.</span>
          </div>
          <button type="button" className="set-btn danger" disabled={leaving} onClick={() => void signOut()}>
            {leaving ? "A moment" : leave}
          </button>
          <button type="button" className="set-btn" disabled={leaving} onClick={() => setAsking(false)}>
            Keep it
          </button>
        </div>
      )}
      {trouble && (
        <div className="set-fail pip-fail" role="alert">
          <Icon name="alert" />
          <div className="set-two">
            <strong>That did not finish</strong>
            <span>{trouble}</span>
          </div>
        </div>
      )}
      <div className="pip-box">
        {provider.custom ? (
          <Row
            title="From Pi’s models.json"
            action={
              <button type="button" className="set-btn" onClick={() => void api.revealFile(listed.modelsFile)}>
                Show the file
              </button>
            }
          >
            {provider.address ? <code>{provider.address}</code> : "An endpoint you added."} Changing it happens in the file.
          </Row>
        ) : byAccount ? (
          <Row
            title="Sign-in"
            action={
              provider.stored && (
                <button type="button" className="set-btn" onClick={() => startPiSignIn(provider.id, "oauth")}>
                  Sign in again
                </button>
              )
            }
          >
            An account, signed in on {provider.name}’s own page. Ruddy sees that it is there, never what it holds.
          </Row>
        ) : isVariable(provider.source) ? (
          <Row title="Sign-in">
            A key from <code>{provider.source}</code>, set in your environment, outside Ruddy and Pi. There is nothing to remove here.
          </Row>
        ) : (
          <Row
            title="Sign-in"
            action={
              provider.stored &&
              provider.key && (
                <button type="button" className="set-btn" onClick={() => startPiSignIn(provider.id, "api_key")}>
                  Replace the key
                </button>
              )
            }
          >
            {provider.stored ? "An API key, kept by Pi." : `Set up outside Ruddy${provider.source ? `: ${provider.source}` : ""}.`}
          </Row>
        )}
        {provider.stored && (
          <Row title="Kept by Pi">
            In <code>{home}/auth.json</code>. Ruddy keeps nothing.
          </Row>
        )}
      </div>
      <h3 className="pip-sub">Models · {provider.count}</h3>
      {provider.models.length > 0 ? (
        <div className="pip-box pip-models">
          {provider.models.map((model) => (
            <div className="pip-model" key={model.id}>
              <span className="name">{model.name}</span>
              <span className="grow" />
              {model.name !== model.id && <code>{model.id}</code>}
              <span className="size">{size(model.context)}</span>
            </div>
          ))}
        </div>
      ) : (
        <p className="pip-quiet">Pi has not listed them yet.</p>
      )}
      {provider.count > provider.models.length && provider.models.length > 0 && (
        <p className="pip-quiet">And {provider.count - provider.models.length} more. Search for one in the model picker.</p>
      )}
    </>
  );

  return (
    <div className="pip-main" key={provider.id}>
      <div className="pip-head">
        <Tile name={provider.name} big />
        <div className="pip-names">
          <h2>{provider.name}</h2>
          <div className="set-state">
            <span className={signing ? "dot busy" : provider.connected ? "dot good" : "dot off"} aria-hidden="true" />
            <span>{signing ? "Signing in" : howWords(provider)}</span>
          </div>
        </div>
        {action}
      </div>
      {signIn ? <SignInPanel provider={provider} signIn={signIn} home={home} /> : provider.connected ? connected : ways}
      {signIn && !signIn.running && !provider.connected && ways}
    </div>
  );
}

/** Where a model on this Mac, or behind an address of the user's own, is added. */
function Custom({ listed }: { listed: PiListed }) {
  const sample = `{
  "providers": {
    "ollama": {
      "baseUrl": "http://localhost:11434/v1",
      "api": "openai-completions",
      "apiKey": "ollama",
      "models": [{ "id": "qwen2.5-coder:7b" }]
    }
  }
}`;
  return (
    <div className="pip-main">
      <div className="pip-head">
        <span className="pip-tile big" aria-hidden="true">
          <Icon name="plus" />
        </span>
        <div className="pip-names">
          <h2>Local or custom endpoint</h2>
          <div className="set-state">
            <span>Ollama, LM Studio, a proxy of your own</span>
          </div>
        </div>
      </div>
      <p className="pip-lead">
        Pi reads these from a file of its own, <code>{listed.home}/models.json</code>. Ruddy lists what it finds there. Writing it stays
        in the file for now.
      </p>
      <div className="pip-box">
        <Row
          title={listed.modelsFileThere ? "The file is there" : "The file is not there yet"}
          action={
            listed.modelsFileThere ? (
              <button type="button" className="set-btn" onClick={() => void api.revealFile(listed.modelsFile)}>
                Show the file
              </button>
            ) : undefined
          }
        >
          {listed.modelsFileThere ? "Add a provider to it, then press Check again." : "Make it with something like the lines below, then press Check again."}
        </Row>
      </div>
      <h3 className="pip-sub">For a model Ollama serves on {THIS_COMPUTER}</h3>
      <pre className="pip-sample">{sample}</pre>
      <div>
        <CopyButton text={sample} label="Copy these lines" />
      </div>
    </div>
  );
}

/**
 * Pi's model providers (candidate B of the Pi provider mocks): every provider on the
 * left, the open one on the right. Pi keeps all of it; Ruddy shows it and passes on
 * what the user does here.
 */
export function PiProviders() {
  const { listed, loading, trouble, signIns, picked } = usePi();
  const [query, setQuery] = useState("");
  const detail = useRef<HTMLDivElement>(null);

  // Asked when the page opens, and when the window comes back: a key may have been set in a terminal meanwhile.
  useEffect(() => {
    loadPiProviders();
    window.addEventListener("focus", loadPiProviders);
    return () => window.removeEventListener("focus", loadPiProviders);
  }, []);

  const all = listed?.providers ?? [];
  const q = query.trim().toLowerCase();
  const shown = q ? all.filter((p) => `${p.name} ${p.id}`.toLowerCase().includes(q)) : all;
  const groups: { title: string; providers: PiProvider[] }[] = [
    { title: "Connected", providers: shown.filter((p) => p.connected) },
    { title: "Sign in with an account", providers: shown.filter((p) => !p.connected && p.account) },
    { title: "With an API key", providers: shown.filter((p) => !p.connected && !p.account && p.key) },
    { title: "Set up outside Pi", providers: shown.filter((p) => !p.connected && !p.account && !p.key) },
  ].filter((group) => group.providers.length > 0);
  const open = picked === CUSTOM ? null : (all.find((p) => p.id === picked) ?? all.find((p) => p.connected) ?? all[0] ?? null);

  // Another provider starts at its top.
  const showing = picked === CUSTOM ? CUSTOM : open?.id;
  useLayoutEffect(() => {
    detail.current?.scrollTo({ top: 0 });
  }, [showing]);

  let main: ReactNode;
  if (!listed) {
    main = trouble ? (
      <div className="pip-main">
        <div className="set-fail pip-fail" role="alert">
          <Icon name="alert" />
          <div className="set-two">
            <strong>Ruddy could not read Pi’s providers</strong>
            <span>{trouble}</span>
          </div>
          <button type="button" className="set-btn" onClick={loadPiProviders}>
            Try again
          </button>
        </div>
        <p className="pip-quiet">
          Signing in still works in a terminal: <code>pi auth login</code> and the provider’s name. Pi’s models show in the picker once it has one.
        </p>
      </div>
    ) : (
      <div className="pip-main">
        <div className="pip-status" role="status">
          <Dots />
          <span>Asking Pi for its providers</span>
        </div>
      </div>
    );
  } else if (picked === CUSTOM) {
    main = <Custom listed={listed} />;
  } else if (open) {
    main = <Provider provider={open} signIn={signIns[open.id]} listed={listed} />;
  } else {
    main = (
      <div className="pip-main">
        <p className="pip-quiet">Pi listed no providers.</p>
      </div>
    );
  }

  return (
    <main className="col main settings pip-page" aria-label="Pi’s providers">
      <div className="pip">
        <nav className="pip-list" aria-label="Providers">
          <label className="pip-search">
            <Icon name="search" small />
            <input
              type="text"
              value={query}
              placeholder={all.length ? `Search ${all.length} providers` : "Search providers"}
              aria-label="Search providers"
              autoComplete="off"
              spellCheck={false}
              onChange={(event) => setQuery(event.target.value)}
            />
          </label>
          <div className="pip-scroll">
            {groups.map((group) => (
              <div className="pip-group" key={group.title} role="group" aria-label={group.title}>
                <h3>{group.title}</h3>
                {group.providers.map((provider) => {
                  const signing = Boolean(signIns[provider.id]?.running);
                  return (
                    <button
                      key={provider.id}
                      type="button"
                      className="pip-item"
                      aria-current={open?.id === provider.id ? "true" : undefined}
                      onClick={() => pickPiProvider(provider.id)}
                    >
                      <Tile name={provider.name} />
                      <span className="name">{provider.name}</span>
                      {signing ? (
                        <span className="dot busy" role="img" aria-label="signing in" />
                      ) : (
                        provider.connected && <span className="dot good" role="img" aria-label="connected" />
                      )}
                    </button>
                  );
                })}
              </div>
            ))}
            {listed && q && groups.length === 0 && <p className="pip-quiet pad">No provider of Pi’s is called that.</p>}
          </div>
          <div className="pip-foot">
            <button type="button" className="pip-item" aria-current={picked === CUSTOM ? "true" : undefined} onClick={() => pickPiProvider(CUSTOM)}>
              <span className="pip-tile" aria-hidden="true">
                <Icon name="plus" small />
              </span>
              <span className="name">Local or custom endpoint</span>
            </button>
            <button type="button" className="rb" aria-label="Check again" title="Check again" disabled={loading} onClick={loadPiProviders}>
              <Icon name="refresh" />
            </button>
          </div>
        </nav>
        <div className="pip-scroll main" ref={detail}>
          {main}
        </div>
      </div>
    </main>
  );
}
