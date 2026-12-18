import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { browsersWords, CLOSE_AFTER, closeAfterWords, heldTogether, memory, standing, useBrowsers } from "../lib/browsers";
import type { Browsers, ListedBrowser } from "../lib/browsers";
import { AgentLogo } from "./AgentLogo";
import { Icon } from "./Icon";
import "../browsers.css";

/** One hidden browser: whose it is, the page it is on, what it holds in memory, and Close. */
function BrowserRow({ one, now, onClose }: { one: ListedBrowser; now: number; onClose(): void }) {
  // Closing one that waits for a yes takes the page the user is asked about away: it asks first.
  const [asking, setAsking] = useState(false);
  const waits = one.doing === "waiting" && !one.closing;
  useEffect(() => {
    if (!waits) setAsking(false);
  }, [waits]);
  const face = (
    <span className="face" aria-hidden="true">
      <AgentLogo agent={one.agent} size={14} />
    </span>
  );

  if (one.gone)
    return (
      <li className="hb-row gone">
        {face}
        <span className="hb-names">
          <b>{one.name}</b>
          <span className="hb-sub">Closed</span>
        </span>
        {one.mb !== null && <span className="hb-mem">{memory(one.mb)} freed</span>}
      </li>
    );
  if (asking)
    return (
      <li className="hb-row">
        {face}
        <span className="hb-names">
          <b>{one.name}</b>
          <span className="hb-sub">It asks you about this page</span>
        </span>
        <button type="button" className="hb-close quiet" autoFocus onClick={() => setAsking(false)}>
          Keep
        </button>
        <button type="button" className="hb-close sure" onClick={onClose}>
          Close anyway
        </button>
      </li>
    );
  const { words, tone } = standing(one, now);
  return (
    <li className="hb-row">
      {face}
      <span className="hb-names">
        <b>{one.name}</b>
        <span className="hb-sub" title={one.address ?? undefined}>
          {one.address && <span className="at">{one.address}</span>}
          <span className={tone ? `how ${tone}` : "how"}>{words}</span>
        </span>
      </span>
      {one.mb !== null && <span className="hb-mem">{memory(one.mb)}</span>}
      <button
        type="button"
        className="hb-close"
        disabled={one.closing}
        aria-label={`Close the browser of ${one.name}`}
        title="Opens again if the agent needs it"
        onClick={() => (waits ? setAsking(true) : onClose())}
      >
        {one.closing ? "Closing" : "Close"}
      </button>
    </li>
  );
}

function Rows({ browsers }: { browsers: Browsers }) {
  // "Not used for 3 min" counts on while it shows.
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    const timer = window.setInterval(() => setNow(Date.now()), 5000);
    return () => window.clearInterval(timer);
  }, []);
  return (
    <ul className="hb-list">
      {browsers.listed.map((one) => (
        <BrowserRow key={one.id} one={one} now={Math.max(now, one.used)} onClose={() => browsers.close(one.id)} />
      ))}
    </ul>
  );
}

/**
 * The line over the projects' foot while hidden browsers are open: how many, and what they hold
 * in memory. It opens the list of them, where each can be closed.
 */
export function BrowsersLine() {
  const browsers = useBrowsers();
  const [open, setOpen] = useState(false);
  const line = useRef<HTMLButtonElement>(null);
  const none = !browsers?.listed.length;
  // With the last one gone there is nothing to list.
  useEffect(() => {
    if (none) setOpen(false);
  }, [none]);
  if (!browsers || none) return null;
  const held = heldTogether(browsers.open);
  return (
    <>
      <button
        ref={line}
        type="button"
        className="hb-line"
        aria-haspopup="dialog"
        aria-expanded={open}
        title="Hidden browsers the agents have open"
        onClick={() => setOpen(!open)}
      >
        <Icon name="globe" small />
        <span className="words">{browsers.open.length ? browsersWords(browsers.open.length) : "Browsers closed"}</span>
        {held && <span className="mem">{held}</span>}
      </button>
      {open && <BrowsersList browsers={browsers} line={line.current} onClose={() => setOpen(false)} />}
    </>
  );
}

/** The list the line opens, drawn over the window: it is wider than the column. */
function BrowsersList({ browsers, line, onClose }: { browsers: Browsers; line: HTMLElement | null; onClose(): void }) {
  const box = useRef<HTMLDivElement>(null);
  const [place, setPlace] = useState<{ left: number; bottom: number; maxHeight: number } | null>(null);

  useLayoutEffect(() => {
    const put = () => {
      const at = line?.getBoundingClientRect();
      if (at) setPlace({ left: Math.round(at.left), bottom: Math.round(window.innerHeight - at.top + 6), maxHeight: Math.round(at.top - 14) });
    };
    put();
    window.addEventListener("resize", put);
    return () => window.removeEventListener("resize", put);
  }, [line]);

  useEffect(() => {
    const away = (event: PointerEvent) => {
      const to = event.target as Node;
      // The line closes the list itself, on its click.
      if (!box.current?.contains(to) && !line?.contains(to)) onClose();
    };
    const key = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      // Escape closes the list, not Settings behind it.
      event.preventDefault();
      event.stopPropagation();
      onClose();
      line?.focus();
    };
    window.addEventListener("pointerdown", away, true);
    window.addEventListener("keydown", key, true);
    return () => {
      window.removeEventListener("pointerdown", away, true);
      window.removeEventListener("keydown", key, true);
    };
  }, [line, onClose]);

  return createPortal(
    <div ref={box} className="hb-pop" role="dialog" aria-label="Hidden browsers" style={place ?? { visibility: "hidden" }}>
      <div className="hb-head">Hidden browsers</div>
      <Rows browsers={browsers} />
      <div className="hb-foot">
        {browsers.error ? (
          <span className="bad" role="alert">
            {browsers.error}
          </span>
        ) : (
          <span>Unused ones close after {closeAfterWords(browsers.closeAfter)}</span>
        )}
        {browsers.unused.length > 0 && (
          <button type="button" className="hb-close" onClick={browsers.closeUnused}>
            Close {browsers.unused.length} unused
          </button>
        )}
      </div>
    </div>,
    document.body,
  );
}

/** The line under the browser's name in Settings: "2 browsers open · 529 MB". */
export function BrowsersSum({ browsers }: { browsers: Browsers }) {
  const held = heldTogether(browsers.open);
  const words = browsers.open.length ? `${browsersWords(browsers.open.length)} open` : "None open";
  return <span className="set-sub hb-total">{held ? `${words} · ${held}` : words}</span>;
}

/** What Settings has of the hidden browsers: after how long an unused one closes, and those open now. */
export function BrowsersSettings({ browsers }: { browsers: Browsers }) {
  return (
    <>
      <div className="set-row slim" data-find="browser-after">
        <span className="set-label" id="set-browsers-after">
          Close when not used for
        </span>
        <div className="set-seg" role="radiogroup" aria-labelledby="set-browsers-after">
          {CLOSE_AFTER.map(({ seconds, words }) => (
            <button
              key={seconds}
              type="button"
              role="radio"
              aria-checked={browsers.closeAfter === seconds}
              onClick={() => browsers.setCloseAfter(seconds)}
            >
              {words}
            </button>
          ))}
        </div>
      </div>
      {browsers.error && (
        <div className="set-row slim hb-error" role="alert">
          {browsers.error}
        </div>
      )}
      {browsers.listed.length > 0 && (
        <div className="hb-set">
          <Rows browsers={browsers} />
        </div>
      )}
    </>
  );
}
