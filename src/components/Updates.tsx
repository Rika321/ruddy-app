import { version } from "../../package.json";
import { inApp } from "../lib/api";
import { ago } from "../lib/format";
import { checkForUpdate, openArrivalNotes, outdated, restartToUpdate, setAutoUpdate, useCliUpdates, useUpdates } from "../lib/updates";
import type { Updates } from "../lib/updates";
import { Icon } from "./Icon";
import { Logo } from "./Logo";
import "../updates.css";

function waitTitle(busy: number): string {
  return busy === 1 ? "Waits for the running thread" : `Waits for ${busy} running threads`;
}

/**
 * The one place an update shows in the window, at the foot of the projects:
 * Update once a release is downloaded, Restarting while it goes in, and What's
 * new on the first launch after one. Nothing otherwise, and never a failure.
 */
export function UpdatePill() {
  const updates = useUpdates();
  if (!updates.restarting && !updates.readyVersion && !updates.arrived) return null;
  return (
    <div className="up-row">
      <Pill updates={updates} />
    </div>
  );
}

function Pill({ updates }: { updates: Updates }) {
  if (updates.restarting) {
    return (
      <span className="up-pill" role="status">
        <span className="up-spin" aria-hidden="true" />
        Restarting
      </span>
    );
  }
  if (updates.readyVersion) {
    const title = updates.busy > 0 ? waitTitle(updates.busy) : `Restart into ruddy ${updates.readyVersion}`;
    return (
      <button type="button" className="up-pill ready" title={title} aria-label={`Update to ${updates.readyVersion}. ${title}`} disabled={updates.busy > 0} onClick={() => void restartToUpdate()}>
        <Icon name="refresh" />
        Update
      </button>
    );
  }
  if (updates.arrived) {
    return (
      <button type="button" className="up-pill" title={`What's new in ${updates.arrived}`} onClick={openArrivalNotes}>
        What's new
      </button>
    );
  }
  return null;
}

/** With the projects hidden, a dot on their button says an update is ready. */
export function UpdateDot() {
  const { readyVersion } = useUpdates();
  return readyVersion ? <span className="up-dot" aria-label="Update ready" /> : null;
}

/**
 * On the Settings button: a small dot while an agent's command has a newer version Ruddy can
 * install. Settings › Agents has the rest.
 */
export function CliUpdateDot() {
  const count = outdated(useCliUpdates()).length;
  if (count === 0) return null;
  return (
    <>
      <span className="up-dot cli" aria-hidden="true" />
      <span className="sr-only">{count === 1 ? ", an agent update is available" : `, ${count} agent updates are available`}</span>
    </>
  );
}

/** Settings › General, Updates: scheduled checks on or off, and a check now. */
export function UpdateSettings() {
  const updates = useUpdates();
  const ready = updates.readyVersion;
  const status = updates.checking
    ? "Checking"
    : ready
      ? `ruddy ${ready} is ready`
      : updates.checkedAt
        ? `Newest · checked ${ago(updates.checkedAt)}`
        : null;
  return (
    <section className="set-sec" aria-labelledby="set-updates">
      <h2 id="set-updates">Updates</h2>
      <div className="set-box">
        <div className="set-row" data-find="version">
          <span className="set-logo" aria-hidden="true">
            <Logo cell={1} />
          </span>
          <div className="set-two">
            <strong>ruddy {version}</strong>
            {status && <span className="up-status">{status}</span>}
          </div>
          {ready ? (
            <button
              type="button"
              className="set-btn primary"
              disabled={updates.busy > 0 || updates.restarting}
              title={updates.busy > 0 ? waitTitle(updates.busy) : undefined}
              onClick={() => void restartToUpdate()}
            >
              {updates.restarting ? "Restarting" : "Restart to update"}
            </button>
          ) : (
            <button
              type="button"
              className="set-btn"
              disabled={!inApp || updates.checking}
              title={inApp ? undefined : "Only in the installed app"}
              onClick={() => void checkForUpdate(true)}
            >
              Check now
            </button>
          )}
        </div>
        <div className="set-row slim" data-find="auto-update">
          <span className="set-label" id="up-auto" title="Checks GitHub at start and every 6 hours, downloads quietly, and installs at Update or quit">
            Automatic updates
          </span>
          <button
            type="button"
            role="switch"
            className="set-switch"
            aria-checked={updates.auto}
            aria-labelledby="up-auto"
            onClick={() => setAutoUpdate(!updates.auto)}
          />
        </div>
      </div>
    </section>
  );
}
