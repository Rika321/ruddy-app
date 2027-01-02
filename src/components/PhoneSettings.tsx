import { useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { api, openExternal } from "../lib/api";
import { ago } from "../lib/format";
import { isMac } from "../lib/platform";
import { agyWords, codexWords, countdown, grokWords, usePhone } from "../lib/phone";
import type { AgyPairing, Pairing, PhoneView } from "../lib/types";
import "../phone.css";
import { AgentLogo } from "./AgentLogo";
import { CopyButton } from "./CopyButton";
import { Icon } from "./Icon";

/** Why Ruddy let another Codex keep the phone link, and how to have it here. */
const TAKEN = isMac
  ? "One Codex on a Mac holds the phone link. Turn off “Control this Mac from your phone” in the ChatGPT app, or quit it, then Try again."
  : "One Codex on a PC holds the phone link. Turn off phone control in the ChatGPT app, or quit it, then Try again.";

function message(error: unknown): string {
  if (typeof error === "string") return error;
  if (error instanceof Error) return error.message;
  return "Something went wrong.";
}

function Switch({ on, label, disabled, onChange }: { on: boolean; label: string; disabled?: boolean; onChange(): void }) {
  return <button type="button" role="switch" className="set-switch" aria-checked={on} aria-label={label} disabled={disabled} onClick={onChange} />;
}

/** A phone's name as people know it: "iPhone", from Codex's "iOS 26.6.2 iPhone". */
function phoneName(device: PhoneView["devices"][number]): string {
  return device.model || device.name || "Phone";
}

/**
 * Pairs a phone: the code to type in the ChatGPT app, how long it lasts, and a wait for the
 * phone to take it. Codex says when it has. Esc or a click outside closes it, and Tab stays in it,
 * as in ThreadConfirmDialog.
 */
function PairDialog({ onClose }: { onClose(): void }) {
  const [pairing, setPairing] = useState<Pairing | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [now, setNow] = useState(Date.now());
  const box = useRef<HTMLDivElement>(null);
  const latest = useRef({ onClose });
  latest.current = { onClose };

  function fresh() {
    setPairing(null);
    setError(null);
    api.phonePair().then(setPairing, (why) => setError(message(why)));
  }
  useEffect(fresh, []);
  useEffect(() => {
    const timer = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, []);
  // The keys are the dialog's wherever the focus is: Esc would close Settings behind it otherwise.
  useEffect(() => {
    const opener = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    box.current?.focus();
    function onKey(event: KeyboardEvent) {
      if (event.key === "Escape") latest.current.onClose();
      else if (event.key === "Tab") {
        const stops = [...(box.current?.querySelectorAll<HTMLElement>("button:not(:disabled)") ?? [])];
        if (stops.length === 0) return;
        const here = stops.indexOf(document.activeElement as HTMLElement);
        const next = event.shiftKey ? (here <= 0 ? stops.length - 1 : here - 1) : (here + 1) % stops.length;
        stops[next].focus();
      } else return;
      event.preventDefault();
      event.stopPropagation();
    }
    window.addEventListener("keydown", onKey, true);
    return () => {
      window.removeEventListener("keydown", onKey, true);
      if (opener?.isConnected) opener.focus();
    };
  }, []);
  // Every two seconds: has the phone taken the code?
  useEffect(() => {
    if (!pairing) return;
    let live = true;
    const timer = window.setInterval(() => {
      api.phonePaired(pairing.code).then((taken) => live && taken && onClose(), () => {});
    }, 2000);
    return () => {
      live = false;
      window.clearInterval(timer);
    };
  }, [pairing, onClose]);

  const over = !!pairing?.expiresAt && pairing.expiresAt <= now;
  return createPortal(
    <div
      className="phone-veil"
      onMouseDown={(event) => {
        if (event.target !== event.currentTarget) return;
        // The press would take the focus off the button it goes back to.
        event.preventDefault();
        onClose();
      }}
    >
      <div ref={box} className="phone-pair" role="dialog" aria-modal="true" aria-labelledby="phone-pair-title" tabIndex={-1}>
        <h3 id="phone-pair-title">Add a phone</h3>
        <p className="set-sub">Enter this code in the ChatGPT app on your phone</p>
        {error ? (
          <p className="phone-error" role="alert">
            {error}
          </p>
        ) : (
          <output className="phone-code" aria-live="polite">
            {pairing?.code ?? "····-····"}
          </output>
        )}
        <p className="set-sub phone-left">
          {pairing?.expiresAt && !over ? `Expires in ${countdown(pairing.expiresAt, now)}` : over ? "Expired" : ""}
        </p>
        {pairing && !over && (
          <p className="phone-wait">
            <span className="spinner small" aria-hidden="true" />
            Waiting for your phone
          </p>
        )}
        <div className="phone-actions">
          <button type="button" className="set-btn" onClick={fresh}>
            New code
          </button>
          <button type="button" className="set-btn quiet" onClick={onClose}>
            Cancel
          </button>
        </div>
      </div>
    </div>,
    document.body,
  );
}

/** The turns made on a phone, brought in on a press. What goes wrong is said by the section it is in. */
function PhoneTurns({ agent, sync, onError }: { agent: string; sync(): Promise<number>; onError(why: string | null): void }) {
  const [syncing, setSyncing] = useState(false);
  const [synced, setSynced] = useState<string | null>(null);

  async function bring() {
    setSyncing(true);
    setSynced(null);
    onError(null);
    try {
      const threads = await sync();
      setSynced(threads === 0 ? "Up to date" : threads === 1 ? "1 thread updated" : `${threads} threads updated`);
    } catch (why) {
      onError(message(why));
    } finally {
      setSyncing(false);
    }
  }

  return (
    <div className="set-row slim" data-find={`phone-${agent}-sync`}>
      <div className="set-two phone-grow">
        <strong id={`phone-${agent}-turns`}>Phone turns</strong>
        <span role="status">{synced}</span>
      </div>
      <button type="button" className="set-btn" aria-describedby={`phone-${agent}-turns`} disabled={syncing} onClick={() => void bring()}>
        {syncing ? "Syncing" : "Sync"}
      </button>
    </div>
  );
}

/**
 * Antigravity's remote control while it is on: the link that opens this computer on a phone, the
 * turns made there, and what becomes of it when Ruddy quits. What goes wrong is said here, by the
 * button that was pressed.
 */
function AgyRemote({ phone, onKeepGoing }: { phone: PhoneView; onKeepGoing(keep: boolean): void }) {
  const [pairing, setPairing] = useState<AgyPairing | null>(null);
  const [asking, setAsking] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const connected = phone.agyState === "connected";
  const url = pairing?.url ?? phone.agyUrl;
  // A link made with a code goes with the connection it was made on.
  useEffect(() => {
    if (!connected) setPairing(null);
  }, [connected]);

  async function newLink() {
    setAsking(true);
    setError(null);
    try {
      const made = await api.phoneAgyPair();
      // One made with a code is for one phone, so it is only here. The computer's own is in the view.
      setPairing(made.pairingRequired ? made : null);
    } catch (why) {
      setError(message(why));
    } finally {
      setAsking(false);
    }
  }

  return (
    <section className="set-sec" aria-labelledby="set-agy">
      <h2 id="set-agy">Antigravity Remote Control</h2>
      <div className="set-box">
        <div className="set-row slim" data-find="phone-agy-link">
          <div className="set-two phone-grow">
            <strong>Link</strong>
            {url && (
              <span className="phone-link" title={url}>
                {url.replace(/^https:\/\//, "")}
              </span>
            )}
          </div>
          {url && <CopyButton text={url} label="Copy link" />}
          {url && (
            <button type="button" className="set-btn" onClick={() => openExternal(url)}>
              Open
            </button>
          )}
          <button
            type="button"
            className="set-btn quiet"
            disabled={!connected || asking}
            title={connected ? undefined : "Once Antigravity is connected"}
            onClick={() => void newLink()}
          >
            {asking ? "Asking" : url ? "Refresh" : "Get link"}
          </button>
        </div>
        {pairing?.code && (
          <div className="set-row slim">
            <span className="set-label" id="phone-agy-code">
              Code
            </span>
            <output className="phone-code slim" aria-labelledby="phone-agy-code">
              {pairing.code}
            </output>
            <CopyButton text={pairing.code} label="Copy code" />
          </div>
        )}
        <PhoneTurns agent="agy" sync={() => api.phoneAgySync()} onError={setError} />
        <div className="set-row slim" data-find="phone-agy-quits">
          <span className="set-label" id="phone-agy-quit">
            When Ruddy quits
          </span>
          <div className="set-seg" role="radiogroup" aria-labelledby="phone-agy-quit">
            <button
              type="button"
              role="radio"
              aria-checked={phone.agyKeepGoing}
              title="Turns that are running go on, and your phone can still reach Antigravity"
              onClick={() => onKeepGoing(true)}
            >
              Keeps going
            </button>
            <button
              type="button"
              role="radio"
              aria-checked={!phone.agyKeepGoing}
              title="Turns from your phone stop, and it can no longer reach Antigravity until Ruddy opens again"
              onClick={() => onKeepGoing(false)}
            >
              Stops
            </button>
          </div>
        </div>
      </div>
      {error && (
        <p className="phone-error" role="alert">
          {error}
        </p>
      )}
    </section>
  );
}

/**
 * Grok Build's remote control while it is on: the phones that ask to pair, to let in or turn away,
 * the ones that are paired, and the turns made there.
 */
function GrokRemote({ phone, onAct }: { phone: PhoneView; onAct(work: Promise<PhoneView>): void }) {
  const [error, setError] = useState<string | null>(null);
  return (
    <section className="set-sec" aria-labelledby="set-grok">
      <h2 id="set-grok">Grok Build Remote Control</h2>
      <div className="set-box">
        {phone.grokApprovals.map((approval) => (
          <div key={approval.challengeId} className="set-row">
            <span className="set-logo" aria-hidden="true">
              <Icon name="phone" />
            </span>
            <div className="set-two phone-grow">
              <strong id={`phone-grok-${approval.challengeId}`}>{approval.label || "Phone"}</strong>
              <span>Asking to pair</span>
            </div>
            <span className="phone-confirm">
              <output className="phone-code slim" aria-label="Code">
                {approval.code}
              </output>
              <button
                type="button"
                className="set-btn primary"
                aria-describedby={`phone-grok-${approval.challengeId}`}
                onClick={() => onAct(api.phoneGrokAnswer(approval.challengeId, approval.code, true))}
              >
                Approve
              </button>
              <button
                type="button"
                className="set-btn quiet bad"
                aria-describedby={`phone-grok-${approval.challengeId}`}
                onClick={() => onAct(api.phoneGrokAnswer(approval.challengeId, approval.code, false))}
              >
                Reject
              </button>
            </span>
          </div>
        ))}
        {phone.grokDevices.map((device) => (
          <div key={device.thumbprint} className="set-row">
            <span className="set-logo" aria-hidden="true">
              <Icon name="phone" />
            </span>
            <div className="set-two phone-grow">
              <strong>{device.label || "Phone"}</strong>
              {device.lastSeen && <span>Seen {ago(device.lastSeen)}</span>}
            </div>
            <button type="button" className="set-btn quiet bad" onClick={() => onAct(api.phoneGrokUnpair(device.thumbprint))}>
              Revoke
            </button>
          </div>
        ))}
        {phone.grokState === "connected" && phone.grokDevices.length === 0 && phone.grokApprovals.length === 0 && (
          <div className="set-row slim">
            <div className="set-two phone-grow">
              <strong>No phone yet</strong>
              <span>Open Grok Build on your phone and select {phone.grokName ?? "this computer"} to pair</span>
            </div>
          </div>
        )}
        <PhoneTurns agent="grok" sync={() => api.phoneGrokSync()} onError={setError} />
      </div>
      {error && (
        <p className="phone-error" role="alert">
          {error}
        </p>
      )}
    </section>
  );
}

/**
 * Settings › Phone: Codex threads carried on from the ChatGPT app, Claude Code threads from the
 * Claude app, Antigravity and Grok Build threads from their own, through each agent's own remote
 * (`phone.rs`).
 */
export function PhoneSettings() {
  const view = usePhone();
  const [shown, setShown] = useState<PhoneView | null>(null);
  const [pairing, setPairing] = useState(false);
  const [confirmUpdate, setConfirmUpdate] = useState(false);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    if (view) setShown(view);
  }, [view]);
  const phone = shown ?? view;
  if (!phone)
    return (
      <section className="set-sec">
        <h2>Phone</h2>
      </section>
    );

  function act(work: Promise<PhoneView>) {
    setError(null);
    work.then(setShown, (why) => setError(message(why)));
  }

  const codex = codexWords(phone);
  const behind = !!phone.serverVersion && !!phone.cliVersion && phone.serverVersion !== phone.cliVersion;
  const claudeWords = phone.claudeError ? "Can’t connect" : phone.claudeThreads > 0 ? `${phone.claudeThreads} reachable` : "On";
  const agy = agyWords(phone);
  const agyShows = [phone.agyInstance && `Shows as ${phone.agyInstance}`, phone.agyAccount].filter(Boolean).join(" · ");
  const grok = grokWords(phone);
  const grokShows =
    phone.grokError ??
    (phone.grokState === "elsewhere"
      ? "Remote Control is open in another Grok window"
      : phone.grokState === "otherAccount"
        ? "Enrolled under another account"
        : phone.grokName && `Shows as ${phone.grokName}`);

  return (
    <>
      <section className="set-sec" aria-labelledby="set-phone">
        <h2 id="set-phone" title="Carry on threads from your phone, in the agents’ own apps">
          Phone
        </h2>
        <div className="set-box">
          <div className="set-row" data-find="phone-codex">
            <span className="set-logo" aria-hidden="true">
              <AgentLogo agent="codex" size={20} />
            </span>
            <div className="set-names">
              <div className="set-name">
                <h3>Codex in the ChatGPT app</h3>
              </div>
              {phone.codex && (phone.codexError || phone.serverName) && (
                <span className="set-sub" title={phone.codexState === "elsewhere" ? TAKEN : phone.codexError ?? undefined}>
                  {phone.codexError ?? `Shows as ${phone.serverName}`}
                </span>
              )}
            </div>
            {phone.codex && (
              <span className="set-pill" title={phone.codexError ?? undefined}>
                <span className={codex.good ? "dot good" : phone.codexState === "connecting" || phone.codexState === "starting" ? "dot busy" : "dot off"} aria-hidden="true" />
                {codex.words}
              </span>
            )}
            {phone.codex && (phone.codexState === "elsewhere" || phone.codexState === "errored") && (
              <button type="button" className="set-btn quiet" title={phone.codexState === "elsewhere" ? TAKEN : undefined} onClick={() => act(api.phoneSet("codex", true))}>
                Try again
              </button>
            )}
            <Switch on={phone.codex} label="Codex in the ChatGPT app" onChange={() => act(api.phoneSet("codex", !phone.codex))} />
          </div>

          <div className="set-row" data-find="phone-claude">
            <span className="set-logo" aria-hidden="true">
              <AgentLogo agent="claude" size={20} />
            </span>
            <div className="set-names">
              <div className="set-name">
                <h3>Claude Code in the Claude app</h3>
              </div>
              {phone.claude && phone.claudeError && (
                <span className="set-sub" title={phone.claudeError}>
                  {phone.claudeError}
                </span>
              )}
            </div>
            {phone.claude && (
              <span
                className="set-pill"
                title={phone.claudeError ?? "Threads whose Claude Code is open now. A thread is reached again once it runs."}
              >
                <span className={phone.claudeError ? "dot off" : phone.claudeThreads > 0 ? "dot good" : "dot off"} aria-hidden="true" />
                {claudeWords}
              </span>
            )}
            <Switch on={phone.claude} label="Claude Code in the Claude app" onChange={() => act(api.phoneSet("claude", !phone.claude))} />
          </div>

          <div className="set-row" data-find="phone-agy">
            <span className="set-logo" aria-hidden="true">
              <AgentLogo agent="agy" size={20} />
            </span>
            <div className="set-names">
              <div className="set-name">
                <h3>Antigravity in its mobile app</h3>
              </div>
              {phone.agy && (phone.agyError || agyShows) && (
                <span className="set-sub" title={phone.agyError ?? undefined}>
                  {phone.agyError ?? agyShows}
                </span>
              )}
            </div>
            {phone.agy && (
              <span className="set-pill" title={phone.agyError ?? (phone.agyVersion ? `Antigravity ${phone.agyVersion}` : undefined)}>
                <span className={agy.good ? "dot good" : phone.agyState === "starting" ? "dot busy" : "dot off"} aria-hidden="true" />
                {agy.words}
              </span>
            )}
            {phone.agy && phone.agyState === "errored" && (
              <button type="button" className="set-btn quiet" onClick={() => act(api.phoneSet("agy", true))}>
                Try again
              </button>
            )}
            <Switch on={phone.agy} label="Antigravity in its mobile app" onChange={() => act(api.phoneSet("agy", !phone.agy))} />
          </div>

          <div className="set-row phone-stack" data-find="phone-grok">
            <span className="set-logo" aria-hidden="true">
              <AgentLogo agent="grok" size={20} />
            </span>
            <div className="set-names">
              <div className="set-name">
                <h3>Grok Build in its mobile app</h3>
              </div>
              {phone.grok && grokShows && (
                <span className="set-sub" title={phone.grokError ?? undefined}>
                  {grokShows}
                </span>
              )}
            </div>
            {phone.grok && (
              <span className="set-pill" title={phone.grokError ?? undefined}>
                <span className={grok.good ? "dot good" : phone.grokState === "starting" ? "dot busy" : "dot off"} aria-hidden="true" />
                {grok.words}
              </span>
            )}
            {phone.grok && (phone.grokState === "elsewhere" || phone.grokState === "otherAccount") && (
              <button
                type="button"
                className="set-btn quiet"
                title={phone.grokTakeOverAs ? `As ${phone.grokTakeOverAs}` : undefined}
                onClick={() => act(api.phoneGrokTakeOver(phone.grokState === "otherAccount"))}
              >
                Take over
              </button>
            )}
            {phone.grok && phone.grokState === "errored" && (
              <button type="button" className="set-btn quiet" onClick={() => act(api.phoneSet("grok", true))}>
                Try again
              </button>
            )}
            <Switch on={phone.grok} label="Grok Build in its mobile app" onChange={() => act(api.phoneSet("grok", !phone.grok))} />
          </div>
        </div>
        {error && (
          <p className="phone-error" role="alert">
            {error}
          </p>
        )}
        {pairing && <PairDialog onClose={() => setPairing(false)} />}
      </section>

      {phone.codex && (
        <section className="set-sec" aria-labelledby="set-phones">
          <h2 id="set-phones">Phones with Codex</h2>
          <div className="set-box">
            {phone.devices.map((device) => (
              <div key={device.id} className="set-row">
                <span className="set-logo" aria-hidden="true">
                  <Icon name="phone" />
                </span>
                <div className="set-two phone-grow">
                  <strong title={device.name}>{phoneName(device)}</strong>
                  {device.lastSeen && <span>Seen {ago(device.lastSeen)}</span>}
                </div>
                <button type="button" className="set-btn quiet bad" onClick={() => act(api.phoneRevoke(device.id))}>
                  Revoke
                </button>
              </div>
            ))}
            <button
              type="button"
              className="set-row set-add"
              data-find="phone-add"
              disabled={phone.codexState !== "connected"}
              title={phone.codexState !== "connected" ? "Once Codex is connected" : undefined}
              onClick={() => setPairing(true)}
            >
              <span className="set-logo" aria-hidden="true">
                <Icon name="plus" />
              </span>
              <span className="set-two">
                <strong>Add a phone</strong>
                {phone.devices.length === 0 && <span>No phone yet</span>}
              </span>
            </button>
          </div>
        </section>
      )}

      {phone.codex && (
        <section className="set-sec" aria-labelledby="set-server">
          <h2 id="set-server">Codex background server</h2>
          <div className="set-box">
            {phone.serverVersion && (
              <div className="set-row slim">
                <div className="set-two phone-grow">
                  <strong>Version</strong>
                  <span>
                    {phone.serverVersion}
                    {behind && ` · Codex CLI is ${phone.cliVersion}`}
                  </span>
                </div>
                {behind && !confirmUpdate && (
                  <button type="button" className="set-btn" disabled={phone.updating} onClick={() => setConfirmUpdate(true)}>
                    {phone.updating ? "Updating" : `Update to ${phone.cliVersion}`}
                  </button>
                )}
                {behind && confirmUpdate && (
                  <span className="phone-confirm">
                    <span className="set-sub">What runs there stops</span>
                    <button
                      type="button"
                      className="set-btn primary"
                      onClick={() => {
                        setConfirmUpdate(false);
                        act(api.phoneUpdateServer());
                      }}
                    >
                      Update
                    </button>
                    <button type="button" className="set-btn quiet" onClick={() => setConfirmUpdate(false)}>
                      Cancel
                    </button>
                  </span>
                )}
              </div>
            )}
            <div className="set-row slim" data-find="phone-quits">
              <span className="set-label" id="phone-quit">
                When Ruddy quits
              </span>
              <div className="set-seg" role="radiogroup" aria-labelledby="phone-quit">
                <button
                  type="button"
                  role="radio"
                  aria-checked={phone.keepGoing}
                  title="Turns that are running go on, and your phone can still reach Codex"
                  onClick={() => act(api.phoneKeepGoing(true))}
                >
                  Codex keeps going
                </button>
                <button
                  type="button"
                  role="radio"
                  aria-checked={!phone.keepGoing}
                  title="Running turns stop, and your phone can no longer reach Codex until Ruddy opens again"
                  onClick={() => act(api.phoneKeepGoing(false))}
                >
                  Codex stops
                </button>
              </div>
            </div>
          </div>
        </section>
      )}

      {phone.agy && <AgyRemote phone={phone} onKeepGoing={(keep) => act(api.phoneAgyKeepGoing(keep))} />}
      {phone.grok && <GrokRemote phone={phone} onAct={act} />}
    </>
  );
}
