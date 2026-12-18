import { Fragment, useState } from "react";
import { stateOf } from "../lib/agents";
import { useBrowsers } from "../lib/browsers";
import { closePiProviders } from "../lib/pi";
import { SETTINGS_FIND, SETTINGS_PAGES, findSetting } from "../lib/settingsPages";
import type { SettingsHit, SettingsPage } from "../lib/settingsPages";
import type { AgentStatus } from "../lib/types";
import "../settings.css";
import { Icon } from "./Icon";

interface Props {
  page: SettingsPage;
  agents: AgentStatus[] | null;
  /** Agents switched off: they are not counted as waiting for a sign-in. */
  off: string[];
  onPage(page: SettingsPage): void;
  /** Back to the threads: Settings closes. */
  onClose(): void;
}

/** The part of a name the search matched, marked. */
function Marked({ text, query }: { text: string; query: string }) {
  const at = text.toLowerCase().indexOf(query);
  if (at < 0) return <>{text}</>;
  return (
    <>
      {text.slice(0, at)}
      <mark>{text.slice(at, at + query.length)}</mark>
      {text.slice(at + query.length)}
    </>
  );
}

/**
 * Settings in the sidebar (candidate A of the Settings mocks): while Settings is open, the
 * projects give way to its pages, with a way back and a search over every row.
 */
export function SettingsNav({ page, agents, off, onPage, onClose }: Props) {
  const [query, setQuery] = useState("");
  const browsers = useBrowsers();
  const q = query.trim().toLowerCase();

  const signedOut = (agents ?? []).filter((a) => a.supported && !off.includes(a.id) && stateOf(a) === "out").length;
  const open = browsers?.open.length ?? 0;

  const everything: SettingsHit[] = [
    ...(agents ?? []).map((a) => ({ page: "agents" as const, find: a.id, name: a.name, words: "agent sign in" })),
    ...SETTINGS_FIND,
  ];
  const hits = q ? everything.filter((hit) => `${hit.name} ${hit.words}`.toLowerCase().includes(q)) : [];

  function go(to: SettingsPage, find?: string | null) {
    closePiProviders();
    onPage(to);
    // The page is drawn first; then the row is found on it.
    if (find) window.setTimeout(() => findSetting(find), 40);
  }

  return (
    <>
      <div className="side-new">
        <button type="button" className="new-thread set-back" aria-keyshortcuts="Escape" onClick={onClose}>
          <Icon name="back" small />
          <span className="word">Back to threads</span>
          <kbd>esc</kbd>
        </button>
      </div>
      <nav className="side-body set-nav" aria-label="Settings pages">
        <div className="side-head">
          <h2 className="label">Settings</h2>
        </div>
        <label className="set-find">
          <Icon name="search" small />
          <input
            type="search"
            value={query}
            placeholder="Search settings"
            aria-label="Search settings"
            autoComplete="off"
            spellCheck={false}
            onChange={(event) => setQuery(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === "Enter" && hits[0]) {
                go(hits[0].page, hits[0].find);
                setQuery("");
              }
              if (event.key === "Escape") {
                event.preventDefault();
                if (query) setQuery("");
                else onClose();
              }
            }}
          />
        </label>
        {q ? (
          hits.length ? (
            hits.map((hit) => (
              <button
                key={`${hit.page}:${hit.find ?? hit.name}`}
                type="button"
                className="set-hit"
                onClick={() => {
                  go(hit.page, hit.find);
                  setQuery("");
                }}
              >
                <b>
                  <Marked text={hit.name} query={q} />
                </b>
                <span>{SETTINGS_PAGES.find((p) => p.id === hit.page)?.name}</span>
              </button>
            ))
          ) : (
            <p className="set-none">Nothing in Settings matches</p>
          )
        ) : (
          SETTINGS_PAGES.map((p, index) => (
            <Fragment key={p.id}>
              {index > 0 && SETTINGS_PAGES[index - 1].group !== p.group && <span className="set-sep" aria-hidden="true" />}
              <button type="button" className="set-item" aria-current={p.id === page ? "page" : undefined} onClick={() => go(p.id)}>
                <Icon name={p.icon} small />
                <span className="word">{p.name}</span>
                {p.id === "agents" && signedOut > 0 && (
                  <span className="tail bad" title={`${signedOut} not signed in`}>
                    {signedOut}
                  </span>
                )}
                {p.id === "browser" && open > 0 && (
                  <span className="tail" title={`${open} open`}>
                    {open}
                  </span>
                )}
              </button>
            </Fragment>
          ))
        )}
      </nav>
    </>
  );
}
