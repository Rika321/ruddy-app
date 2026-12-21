// Settings › General, Storage (candidate B of mockups/storage): what ~/.ruddy holds, the three
// rules that keep it small, and Clean up: outputs, pictures and attachments, from archived threads
// or all of them, now. Turning Auto-delete on and cleaning ask first, in a dialog drawn like
// ThreadConfirmDialog.

import { useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { api } from "../lib/api";
import type { CleanOptions, CleanScope, RetentionPolicy, StorageStats } from "../lib/types";
import { Icon } from "./Icon";
import "../threadconfirm.css";
import "../storage.css";

/** A broom: logs that were cleaned, and cleaning them. Drawn like Icon's stickers. */
export function Broom({ small }: { small?: boolean }) {
  return (
    <svg className={small ? "i small" : "i"} viewBox="0 0 24 24" aria-hidden="true">
      <path d="M15.6 2.8 11.4 10.6" strokeWidth="2.4" />
      <path className="f" d="M6.6 11.2h9.6c1 0 1.7.7 1.9 1.6l1.2 6.1c.2 1-.5 1.9-1.5 1.9H5c-1 0-1.7-.9-1.5-1.9l1.2-6.1c.2-.9.9-1.6 1.9-1.6Z" strokeWidth="2.3" />
      <path d="M9.2 15.6v5M13.2 15.6v5" strokeWidth="2.05" />
    </svg>
  );
}

/** Bytes as Finder says them: 840 KB, 420 MB, 2.1 GB. */
export function sizeWords(bytes: number): string {
  if (bytes < 1_000_000) return `${Math.max(0, Math.round(bytes / 1000))} KB`;
  if (bytes < 1_000_000_000) return `${Math.round(bytes / 1_000_000)} MB`;
  return `${(bytes / 1_000_000_000).toFixed(1).replace(/\.0$/, "")} GB`;
}

const count = (n: number) => n.toLocaleString("en-US");
const plural = (n: number, one: string, many = `${one}s`) => `${count(n)} ${n === 1 ? one : many}`;
const days = (n: number) => `${n} days`;

/** The four parts of the bar, in order, with what each holds for its tooltip. */
const PARTS = [
  { key: "threadsBytes", name: "Threads", look: "chat", tip: "Chat text and step names" },
  { key: "outputsBytes", name: "Outputs & details", look: "logs", tip: "Command output, step details, tool logs" },
  { key: "picturesBytes", name: "Pictures", look: "pics", tip: "Pictures and video in replies" },
  { key: "attachmentsBytes", name: "Attachments", look: "files", tip: "Files you attached or pasted" },
] as const;

type Choice = { value: number | null; words: string };
const ARCHIVE: Choice[] = [
  { value: null, words: "Off" },
  { value: 14, words: "14 days" },
  { value: 30, words: "30 days" },
];
const CLEAN = ARCHIVE;
const DELETE: Choice[] = [
  { value: null, words: "Never" },
  { value: 30, words: "30 days" },
  { value: 90, words: "90 days" },
  { value: 180, words: "180 days" },
];

/** As the mockup has them, until Ruddy says otherwise. */
const DEFAULT_POLICY: RetentionPolicy = { autoArchiveDays: 30, cleanLogsDays: 30, autoDeleteDays: null };

type Asking = { kind: "clean" } | { kind: "delete"; days: number };

/** What Clean up can take, by kind, with its line in the dialog's lists. */
const KINDS = [
  { key: "outputs", bytes: "outputsBytes", name: "Outputs & details", look: "logs", gone: "Command output, step details", tip: "Command output, step details, tool logs, Terminal scripts" },
  { key: "pictures", bytes: "picturesBytes", name: "Pictures", look: "pics", gone: "Pictures in replies", tip: "Ruddy’s copies of pictures and video steps returned" },
  { key: "attachments", bytes: "attachmentsBytes", name: "Attachments", look: "files", gone: "Files sent or pasted", tip: "Files kept with sent messages, and pasted files nothing uses. Messages waiting to send keep theirs." },
] as const;
type Kind = (typeof KINDS)[number]["key"];
type Picks = Record<Kind, boolean>;

const SCOPES: { value: CleanScope; words: string }[] = [
  { value: "all", words: "All threads" },
  { value: "archived", words: "Archived only" },
];

/** What Clean up frees in `scope` with these picks. */
function freedBy(stats: StorageStats | null, scope: CleanScope, picks: Picks): number {
  const c = scope === "all" ? stats?.cleanableAll : stats?.cleanableArchived;
  return c ? KINDS.reduce((sum, k) => sum + (picks[k.key] ? c[k.bytes] : 0), 0) : 0;
}

function Seg({ label, value, choices, onPick }: { label: string; value: number | null; choices: Choice[]; onPick(value: number | null): void }) {
  return (
    <div className="set-seg" role="radiogroup" aria-label={label}>
      {choices.map((c) => (
        <button key={c.words} type="button" role="radio" aria-checked={value === c.value} onClick={() => onPick(c.value)}>
          {c.words}
        </button>
      ))}
    </div>
  );
}

/** Before cleaning or turning Auto-delete on: what goes and what stays. Esc or a click outside cancels. */
function StorageDialog({
  asking,
  stats,
  onConfirm,
  onCancel,
}: {
  asking: Asking;
  stats: StorageStats | null;
  onConfirm(options?: CleanOptions): void;
  onCancel(): void;
}) {
  const card = useRef<HTMLDivElement>(null);
  const cancel = useRef<HTMLButtonElement>(null);
  const ok = useRef<HTMLButtonElement>(null);
  const latest = useRef({ onCancel });
  latest.current = { onCancel };
  const deleting = asking.kind === "delete";
  const [scope, setScope] = useState<CleanScope>("all");
  const [picks, setPicks] = useState<Picks>({ outputs: true, pictures: false, attachments: false });

  useEffect(() => {
    const opener = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    // Deleting is not undone: the safe button takes the keys.
    (deleting ? cancel.current : ok.current)?.focus();
    function onKey(event: KeyboardEvent) {
      if (event.key === "Escape") latest.current.onCancel();
      else if (event.key === "Tab") {
        const stops = [...(card.current?.querySelectorAll<HTMLElement>("button:not(:disabled), input:not(:disabled)") ?? [])];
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
  }, [deleting]);

  const room = scope === "all" ? stats?.cleanableAll : stats?.cleanableArchived;
  // A kind with nothing to free is shown unticked, and is neither listed nor sent.
  const on = (k: Kind) => picks[k] && (room?.[KINDS.find((x) => x.key === k)!.bytes] ?? 0) > 0;
  const bytes = freedBy(stats, scope, picks);
  const freed = sizeWords(bytes);
  const title = deleting ? `Delete archived threads after ${days(asking.days)}?` : "Clean up storage?";
  const gone = deleting
    ? [`Threads archived over ${days(asking.days)}`, "Workers they led", "Outputs, pictures, drafts, side chats"]
    : KINDS.filter((k) => on(k.key)).map((k) => k.gone);
  const stay = deleting
    ? ["Pinned and active threads", "Forks that are not archived", "Sessions in the agents"]
    : [
        "Chat text and step names",
        ...KINDS.filter((k) => !on(k.key)).map((k) => k.gone),
        scope === "all" ? "Running threads" : "Open and running threads",
        "Project files",
      ];

  return createPortal(
    <div className="tcd" role="dialog" aria-modal="true" aria-labelledby="sto-title">
      <button type="button" className="tcd-scrim" aria-label="Cancel" tabIndex={-1} onClick={onCancel} />
      <div className="tcd-card" ref={card}>
        <h2 id="sto-title">{title}</h2>
        {!deleting && (
          <>
            <div className="set-seg sto-scope" role="radiogroup" aria-label="Which threads">
              {SCOPES.map((c) => (
                <button key={c.value} type="button" role="radio" aria-checked={scope === c.value} onClick={() => setScope(c.value)}>
                  {c.words}
                </button>
              ))}
            </div>
            <ul className="sto-kinds" aria-label="What to clean">
              {KINDS.map((k) => {
                const size = room?.[k.bytes] ?? 0;
                return (
                  <li key={k.key}>
                    <label title={k.tip} className={size === 0 ? "empty" : undefined}>
                      <input
                        type="checkbox"
                        checked={picks[k.key] && size > 0}
                        disabled={size === 0}
                        onChange={(e) => setPicks({ ...picks, [k.key]: e.target.checked })}
                      />
                      <i className={`sto-${k.look}`} aria-hidden="true" />
                      <span className="sto-kind-name">{k.name}</span>
                      <b>{size ? sizeWords(size) : "—"}</b>
                    </label>
                  </li>
                );
              })}
            </ul>
          </>
        )}
        <div className="tcd-split">
          <section className="tcd-gone">
            <h3>{deleting ? "Deleted in Ruddy" : "Cleaned"}</h3>
            <ul>
              {gone.length ? gone.map((line) => <li key={line}>{line}</li>) : <li className="sto-none">Nothing picked</li>}
            </ul>
          </section>
          <section className="tcd-stay">
            <h3>Stays</h3>
            <ul>
              {stay.map((line) => (
                <li key={line}>{line}</li>
              ))}
            </ul>
          </section>
        </div>
        <div className="tcd-end">
          <button type="button" className="tcd-b" ref={cancel} onClick={onCancel}>
            Cancel
          </button>
          {deleting ? (
            <button type="button" className="tcd-b danger" ref={ok} onClick={() => onConfirm()}>
              Turn on
            </button>
          ) : (
            <button
              type="button"
              className="tcd-b go"
              ref={ok}
              disabled={bytes === 0}
              title={room?.threads ? plural(room.threads, "thread") : undefined}
              onClick={() => onConfirm({ scope, outputs: on("outputs"), pictures: on("pictures"), attachments: on("attachments") })}
            >
              {bytes ? `Clean ~${freed}` : "Nothing to clean"}
            </button>
          )}
        </div>
      </div>
    </div>,
    document.body,
  );
}

/** Settings › General, Storage: one small bar with its parts, the three rules, and Clean logs. */
export function StorageSettings() {
  const [stats, setStats] = useState<StorageStats | null>(null);
  const [policy, setPolicy] = useState<RetentionPolicy>(DEFAULT_POLICY);
  const [problem, setProblem] = useState<string | null>(null);
  const [asking, setAsking] = useState<Asking | null>(null);
  const [cleaning, setCleaning] = useState(false);
  const [toast, setToast] = useState<string | null>(null);
  const toastTimer = useRef<number | undefined>(undefined);

  function measure() {
    api.storageStats().then(
      (found) => {
        setStats(found);
        setPolicy(found.policy);
        setProblem(null);
      },
      (err) => setProblem(String(err)),
    );
  }
  useEffect(measure, []);
  useEffect(() => () => window.clearTimeout(toastTimer.current), []);

  function say(text: string) {
    setToast(text);
    window.clearTimeout(toastTimer.current);
    toastTimer.current = window.setTimeout(() => setToast(null), 2800);
  }

  function save(next: RetentionPolicy, done?: string) {
    const was = policy;
    setPolicy(next);
    api.storageSetPolicy(next).then(
      () => {
        if (done) say(done);
        measure();
      },
      (err) => {
        setPolicy(was);
        setProblem(String(err));
      },
    );
  }

  function pickDelete(value: number | null) {
    // Turning it on asks first; changing how long, or turning it off, does not.
    if (value !== null && policy.autoDeleteDays === null) setAsking({ kind: "delete", days: value });
    else save({ ...policy, autoDeleteDays: value });
  }

  async function clean(options: CleanOptions) {
    setAsking(null);
    setCleaning(true);
    try {
      const done = await api.storageClean(options);
      say(
        done.threadsCleaned
          ? `Cleaned ${plural(done.threadsCleaned, "thread")} · ${sizeWords(done.bytesFreed)} freed`
          : done.bytesFreed > 0
            ? `Freed ${sizeWords(done.bytesFreed)}`
            : "Nothing left to clean",
      );
      measure();
    } catch (err) {
      setProblem(String(err));
    }
    setCleaning(false);
  }

  function confirmed(options?: CleanOptions) {
    if (!asking) return;
    if (asking.kind === "clean") {
      if (options) void clean(options);
      else setAsking(null);
    }
    else {
      setAsking(null);
      save({ ...policy, autoDeleteDays: asking.days }, `Auto-delete after ${days(asking.days)} is on`);
    }
  }

  const total = stats ? PARTS.reduce((sum, p) => sum + stats[p.key], 0) : 0;
  const parts = stats ? PARTS.map((p) => ({ ...p, bytes: stats[p.key] })) : [];
  const breakdown = parts.map((p) => `${p.name} ${sizeWords(p.bytes)}`).join(" · ");
  const threadsTip = stats ? `${plural(stats.activeThreads, "active thread")} · ${plural(stats.archivedThreads, "archived thread")}` : "";
  const all = stats?.cleanableAll;
  const reclaimable = all ? all.outputsBytes + all.picturesBytes + all.attachmentsBytes : 0;
  const next = (n: number | undefined, words: string) => (n ? ` ${plural(n, "thread")} ${words} at the next tidy.` : "");

  return (
    <section className="set-sec" aria-labelledby="set-storage">
      <h2 id="set-storage">Storage</h2>
      <div className="set-box">
        <div className="set-row sto-use" data-find="storage">
          <span className="set-logo" aria-hidden="true">
            <Icon name="box" />
          </span>
          <div className="set-two">
            <strong>
              {stats ? sizeWords(total) : "Measuring"}
              {stats && (
                <span className="sto-counts" title={threadsTip}>
                  {" "}
                  · {count(stats.activeThreads)} active · {count(stats.archivedThreads)} archived
                </span>
              )}
            </strong>
            <div className="sto-bar" role="img" aria-label={stats ? `${breakdown}. ${threadsTip}` : "Measuring"} title={stats ? `${breakdown}\n${threadsTip}` : undefined}>
              {parts.map((p) => (
                <span key={p.key} className={`sto-${p.look}`} style={{ flexGrow: p.bytes }} title={`${p.name} · ${sizeWords(p.bytes)}\n${p.tip}`} />
              ))}
            </div>
            {stats && (
              <ul className="sto-legend" aria-label="Breakdown">
                {parts.map((p) => (
                  <li key={p.key} title={p.tip}>
                    <i className={`sto-${p.look}`} aria-hidden="true" />
                    {p.name}
                    <b>{sizeWords(p.bytes)}</b>
                  </li>
                ))}
              </ul>
            )}
          </div>
          <button
            type="button"
            className="set-btn"
            data-find="clean-up"
            disabled={!stats || reclaimable === 0 || cleaning}
            title={stats ? (reclaimable ? `~${sizeWords(reclaimable)} can be freed · chat text stays` : "Nothing left to clean") : undefined}
            onClick={() => setAsking({ kind: "clean" })}
          >
            {cleaning ? (
              <>
                <span className="set-dots" aria-hidden="true">
                  <i />
                  <i />
                  <i />
                </span>
                Cleaning
              </>
            ) : (
              <>
                <Broom small />
                Clean up…
              </>
            )}
          </button>
        </div>
        <div className="set-row slim" data-find="auto-archive">
          <span
            className="set-label"
            id="sto-archive"
            title={`Threads with no message for this long move to Archived. Pinned and running threads are skipped.${next(stats?.eligibleArchive, "archived")}`}
          >
            Auto-archive inactive threads
          </span>
          <Seg label="Auto-archive inactive threads" value={policy.autoArchiveDays} choices={ARCHIVE} onPick={(v) => save({ ...policy, autoArchiveDays: v })} />
        </div>
        <div className="set-row slim" data-find="clean-logs">
          <span
            className="set-label"
            title={`After a thread has been archived this long, its command output and step details are removed. The chat stays.${next(stats?.eligibleCleanLogs, "cleaned")}`}
          >
            Clean logs of archived threads
          </span>
          <Seg label="Clean logs of archived threads" value={policy.cleanLogsDays} choices={CLEAN} onPick={(v) => save({ ...policy, cleanLogsDays: v })} />
        </div>
        <div className="set-row slim" data-find="auto-delete">
          <span className="set-label sto-label">
            <span title={`After a thread has been archived this long, Ruddy deletes it. The agents keep their own sessions.${next(stats?.eligibleDelete, "deleted")}`}>
              Auto-delete archived threads
            </span>
            {policy.autoDeleteDays !== null && <span className="set-tag bad">Can’t be undone</span>}
          </span>
          <Seg label="Auto-delete archived threads" value={policy.autoDeleteDays} choices={DELETE} onPick={pickDelete} />
        </div>
        {problem && (
          <div className="set-row slim sto-problem" role="alert">
            {problem}
          </div>
        )}
      </div>
      {asking && <StorageDialog asking={asking} stats={stats} onConfirm={confirmed} onCancel={() => setAsking(null)} />}
      {toast && (
        <div className="sto-toast" role="status">
          {toast}
        </div>
      )}
    </section>
  );
}
