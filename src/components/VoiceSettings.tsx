import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import type { FormEvent, KeyboardEvent, ReactNode } from "react";
import { createPortal } from "react-dom";
import { api, openExternal } from "../lib/api";
import { DICTATION_LANGUAGES, LEVEL_SAMPLES, refreshVoice, useDictation } from "../lib/dictation";
import { useDismiss } from "../lib/dismiss";
import { floatStyle, useFloatPlace } from "../lib/floatMenu";
import { SYSTEM_SETTINGS, THIS_COMPUTER, isMac } from "../lib/platform";
import { findSetting, onFindSetting } from "../lib/settingsPages";
import type { DictationLocale, VoiceProvider, VoiceRefusal, VoiceView } from "../lib/types";
import "../voice.css";
import { Icon } from "./Icon";
import { LangMark } from "./LangMark";

const SYSTEM = "system";
const CUSTOM = "custom";
const SYSTEM_NAME = isMac ? "Apple On-Device" : "Windows Voice Typing";
/** Where the keys are kept. */
const STORE = isMac ? "Keychain" : "Credential Manager";
/** The letters on each provider's tile. */
const LETTERS: Record<string, string> = { openai: "O", groq: "Gq", gemini: "Ge", siliconflow: "S" };
const PICTURE = [0.1, 0.3, 0.7, 0.5, 0.9, 0.6, 0.3, 0.8, 1, 0.5, 0.4, 0.7, 0.3, 0.15];

type FieldName = "key" | "url" | "model";

/** The key or the server being typed. */
interface Edit {
  id: string;
  key: string;
  url: string;
  model: string;
  busy: boolean;
  error: VoiceRefusal | null;
}

/** What the last test came to. */
type Result =
  | { ok: true; text: string; took: string | null }
  | { ok: false; title: string; words: string; fix: "microphone" | "edit" | null };

function message(error: unknown): string {
  if (typeof error === "string") return error;
  if (error instanceof Error) return error.message;
  return "Something went wrong.";
}

function refusalOf(error: unknown): VoiceRefusal {
  const said = error as Partial<VoiceRefusal> | null;
  if (said && typeof said === "object" && said.field && said.message) return { field: said.field, message: said.message };
  return { field: "key", message: message(error) };
}

function hostOf(url: string): string {
  try {
    return new URL(url).host;
  } catch {
    return url;
  }
}

/** "1:05", as the recorder in the box has it. */
function clock(ms: number): string {
  const seconds = Math.max(0, Math.floor(ms / 1000));
  return `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, "0")}`;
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

const WinKeys = () => (
  <span className="vo-keys">
    <kbd>Win</kbd>
    <kbd>H</kbd>
  </span>
);

function Bars({ levels }: { levels: number[] }) {
  return (
    <span className="rec-bars" aria-hidden="true">
      {levels.map((level, index) => (
        <span key={index} style={{ height: `${3 + level * 15}px` }} />
      ))}
    </span>
  );
}

/** A row under an open provider: what it is about on the left, what you can do on the right. */
function Detail({ title, children, action }: { title: ReactNode; children?: ReactNode; action?: ReactNode }) {
  return (
    <div className="set-detail">
      <div className="set-two">
        <strong>{title}</strong>
        {children && <span>{children}</span>}
      </div>
      {action}
    </div>
  );
}

/** The language Apple's models listen for: the same pick as the one beside the mic. */
function LanguagePick({ locale, label, onPick }: { locale: DictationLocale; label: string; onPick(locale: DictationLocale): void }) {
  const [open, setOpen] = useState(false);
  const button = useRef<HTMLButtonElement>(null);
  const menu = useRef<HTMLDivElement>(null);
  const close = useCallback(() => setOpen(false), []);
  useDismiss(button, open, close, menu);
  const place = useFloatPlace(open ? "languages" : null, () => button.current, menu, "down");
  const placed = place !== null;

  useEffect(() => {
    if (placed) menu.current?.querySelector<HTMLElement>('[aria-checked="true"]')?.focus({ preventScroll: true });
  }, [placed]);
  // Drawn over the page, it would stay behind when the page moves under it.
  useEffect(() => {
    if (!open) return;
    const away = (event: Event) => {
      if (!(event.target instanceof Node && menu.current?.contains(event.target))) close();
    };
    window.addEventListener("resize", away);
    document.addEventListener("scroll", away, true);
    return () => {
      window.removeEventListener("resize", away);
      document.removeEventListener("scroll", away, true);
    };
  }, [open, close]);

  function onKeyDown(event: KeyboardEvent<HTMLElement>) {
    // Tab leaves it as Esc does, back on its button: drawn over the page, it is not next in line.
    if (event.key === "Escape" || event.key === "Tab") {
      event.preventDefault();
      event.stopPropagation();
      close();
      button.current?.focus();
      return;
    }
    if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
    event.preventDefault();
    const items = [...(menu.current?.querySelectorAll<HTMLElement>("button") ?? [])];
    const at = items.indexOf(event.target as HTMLElement);
    items[(at + (event.key === "ArrowDown" ? 1 : -1) + items.length) % items.length]?.focus();
  }

  return (
    <>
      <button
        ref={button}
        type="button"
        className="set-btn vo-lang"
        aria-haspopup="menu"
        aria-expanded={open}
        aria-label={`Language: ${label}`}
        onClick={() => setOpen(!open)}
      >
        <LangMark locale={locale} />
        {label}
        <Icon name="down" small />
      </button>
      {open &&
        createPortal(
          <div ref={menu} className="mode-menu lang-menu vo-menu" role="menu" aria-label="Language" style={floatStyle(place)} onKeyDown={onKeyDown}>
            {DICTATION_LANGUAGES.map((language) => (
              <button
                key={language.locale ?? ""}
                type="button"
                role="menuitemradio"
                aria-checked={language.locale === locale}
                className="mp-mode"
                onClick={() => {
                  close();
                  onPick(language.locale);
                  button.current?.focus();
                }}
              >
                <span className="lang-slot">
                  <LangMark locale={language.locale} />
                </span>
                <span className="name">{language.label}</span>
                {language.locale === locale && <Icon name="check" small />}
              </button>
            ))}
          </div>,
          document.body,
        )}
    </>
  );
}

/**
 * Settings › Voice (mockups/voice/index.html): who turns speech into text. The system's own, which
 * needs nothing, or a cloud provider with your own key, through Ruddy's recorder (`voice.rs`).
 */
export function VoiceSettings() {
  const [view, setView] = useState<VoiceView | null>(null);
  const [open, setOpen] = useState<string | null>(null);
  const [edit, setEdit] = useState<Edit | null>(null);
  const [leaving, setLeaving] = useState<string | null>(null);
  const [result, setResult] = useState<Result | null>(null);
  const [trouble, setTrouble] = useState<string | null>(null);
  const [now, setNow] = useState(() => Date.now());
  const root = useRef<HTMLDivElement>(null);
  const stoppedAt = useRef<number | null>(null);
  /** The edit on show, for an answer that comes after it was closed or changed to another. */
  const editing = useRef<Edit | null>(null);
  editing.current = edit;

  const test = useDictation({
    onDone(text) {
      const took = stoppedAt.current === null ? null : `${((Date.now() - stoppedAt.current) / 1000).toFixed(1)} s`;
      setResult(text ? { ok: true, text, took } : { ok: false, title: "No speech was heard", words: "Say something, then press Stop.", fix: null });
      focusOn("test");
    },
    onError(code, words, parts) {
      const mine = view?.active === CUSTOM && (code === "key" || code === "network" || code === "provider");
      setResult(
        code === "mic-denied"
          ? { ok: false, title: "Ruddy can’t use the microphone", words: `Allow it in ${SYSTEM_SETTINGS}, then try again.`, fix: "microphone" }
          : { ok: false, title: parts?.title ?? "The test did not finish", words: parts?.detail ?? words, fix: mine || code === "key" ? "edit" : null },
      );
      focusOn(code === "mic-denied" || mine || code === "key" ? "fix" : "test");
    },
  });

  // What gets the keyboard once the page is drawn again, by its `data-k`.
  const focusNext = useRef<string | null>(null);
  function focusOn(name: string) {
    focusNext.current = name;
  }
  useLayoutEffect(() => {
    if (!focusNext.current) return;
    const next = [...(root.current?.closest(".set-lane") ?? document).querySelectorAll<HTMLElement>("[data-k]")].find((el) => el.dataset.k === focusNext.current);
    if (!next) return;
    focusNext.current = null;
    next.focus({ preventScroll: true });
  });

  const load = useCallback(async () => {
    const next = await api.voiceView();
    setView(next);
    return next;
  }, []);

  // A row the search found before the page had its rows is looked for again once it does.
  const wanted = useRef<string | null>(null);
  const viewNow = useRef(view);
  viewNow.current = view;
  useEffect(() => {
    let live = true;
    load().then(
      (first) => {
        if (!live) return;
        setOpen(first.active);
        const find = wanted.current;
        if (find) window.requestAnimationFrame(() => findSetting(find));
      },
      (error) => live && setTrouble(message(error)),
    );
    return () => {
      live = false;
    };
  }, [load]);
  const show = useRef<(id: string | null) => void>(() => {});
  useEffect(
    () =>
      onFindSetting((find) => {
        if (!viewNow.current) wanted.current = find;
        else if (find !== "now" && (find === SYSTEM || find === CUSTOM || viewNow.current.providers.some((each) => each.id === find))) show.current(find);
      }),
    [],
  );

  // The recorder's clock.
  const listening = test.phase === "listening";
  useEffect(() => {
    if (!listening) return;
    setNow(Date.now());
    const timer = window.setInterval(() => setNow(Date.now()), 250);
    return () => window.clearInterval(timer);
  }, [listening]);

  // Esc drops the test, or puts the field away, before it leaves Settings.
  const onEscape = useRef<(event: globalThis.KeyboardEvent) => void>(() => {});
  onEscape.current = (event) => {
    if (event.key !== "Escape" || event.defaultPrevented) return;
    // The search in the sidebar has its own use for it.
    if (event.target instanceof HTMLInputElement && !event.target.closest(".vo")) return;
    if (test.active) {
      event.preventDefault();
      cancelTest();
    } else if (edit && !edit.busy && ready(edit.id)) {
      event.preventDefault();
      cancelEdit();
    }
  };
  useEffect(() => {
    const onKey = (event: globalThis.KeyboardEvent) => onEscape.current(event);
    // Before the window's own listener, which leaves Settings.
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, []);

  if (!view) {
    return (
      <section className="set-sec" aria-labelledby="set-voice">
        <h2 id="set-voice">Voice</h2>
        <div className="set-box" ref={root}>
          <div className="set-row">{trouble ? <span className="set-sub">{trouble}</span> : <Dots />}</div>
        </div>
      </section>
    );
  }

  const { active, custom } = view;
  const providerOf = (id: string) => view.providers.find((each) => each.id === id);
  const ready = (id: string) => id === SYSTEM || (id === CUSTOM ? Boolean(custom) : Boolean(providerOf(id)?.key));
  const nameOf = (id: string) => (id === SYSTEM ? SYSTEM_NAME : id === CUSTOM ? hostOf(custom?.url ?? "") : (providerOf(id)?.name ?? id));

  function startEdit(id: string) {
    setLeaving(null);
    setEdit({ id, key: "", url: custom?.url ?? "", model: custom?.model ?? "", busy: false, error: null });
  }
  show.current = (id) => {
    setOpen(id);
    setLeaving(null);
    if (id && !ready(id)) startEdit(id);
    else setEdit(null);
  };
  function openEditor(id: string) {
    setOpen(id);
    startEdit(id);
    focusOn(id === CUSTOM ? "f-url" : "f-key");
  }
  function cancelEdit() {
    if (edit) focusOn(`edit:${edit.id}`);
    setEdit(null);
  }

  function dropTest() {
    test.cancel();
    setResult(null);
  }
  function cancelTest() {
    dropTest();
    focusOn("test");
  }
  function startTest() {
    setResult(null);
    stoppedAt.current = null;
    focusOn("stop-test");
    void test.start();
  }
  function stopTest() {
    stoppedAt.current = Date.now();
    test.stop();
  }

  /** Makes a change, and shows what is so after it, also when it failed. */
  async function change(work: Promise<void>): Promise<boolean> {
    setTrouble(null);
    let done = true;
    try {
      await work;
    } catch (error) {
      done = false;
      setTrouble(message(error));
    }
    await Promise.all([load().catch(() => {}), refreshVoice()]);
    return done;
  }

  function use(id: string) {
    if (id !== active) dropTest();
    focusOn(`toggle:${id}`);
    void change(api.voiceUse(id));
  }

  async function remove(id: string) {
    if (id === active) dropTest();
    if (!(await change(api.voiceRemove(id)))) return;
    setLeaving(null);
    setOpen(null);
    focusOn(`open:${id}`);
  }

  const filled = edit ? Boolean(edit.id === CUSTOM ? edit.url.trim() && edit.model.trim() : edit.key.trim()) : false;

  async function save(event: FormEvent) {
    event.preventDefault();
    if (!edit || edit.busy || !filled) return;
    const asked = { ...edit, busy: true, error: null };
    setEdit(asked);
    // The one still on show, unless it was closed meanwhile.
    const same = () => editing.current?.id === asked.id && editing.current.busy;
    try {
      if (asked.id === CUSTOM) await api.voiceSaveCustom(asked.url, asked.model, asked.key);
      else await api.voiceSaveKey(asked.id, asked.key);
    } catch (error) {
      if (!same()) return;
      const refusal = refusalOf(error);
      setEdit({ ...asked, busy: false, error: refusal });
      focusOn(`f-${refusal.field}`);
      return;
    }
    dropTest();
    await Promise.all([load().catch(() => {}), refreshVoice()]);
    if (!same()) return;
    setEdit(null);
    focusOn("test");
  }

  const field = (name: FieldName, placeholder: string, secret = false) => (
    <input
      id={`vo-${name}`}
      data-k={`f-${name}`}
      type={secret ? "password" : "text"}
      value={edit?.[name] ?? ""}
      placeholder={placeholder}
      autoComplete="off"
      autoCapitalize="off"
      autoCorrect="off"
      spellCheck={false}
      disabled={edit?.busy}
      aria-invalid={edit?.error?.field === name || undefined}
      onChange={(event) => edit && setEdit({ ...edit, [name]: event.target.value })}
    />
  );
  const hint = (words: string) =>
    edit?.busy ? (
      <p className="set-cmd-hint" role="status">
        <Dots />
        Checking
      </p>
    ) : edit?.error ? (
      <p className="set-cmd-hint bad" role="alert">
        {edit.error.message}
      </p>
    ) : (
      <p className="set-cmd-hint">{words}</p>
    );
  const saveButton = (id: string) => (
    <button type="submit" className="set-btn primary" disabled={!filled || edit?.busy}>
      {active === id ? "Save" : "Save and use"}
    </button>
  );
  const cancelButton = (
    <button type="button" className="set-btn quiet" disabled={edit?.busy} onClick={cancelEdit}>
      Cancel
    </button>
  );

  const leave = (id: string, question: string) => (
    <Detail
      title={question}
      action={
        <span className="vo-acts">
          <button
            type="button"
            className="set-btn"
            data-k="stay"
            onClick={() => {
              setLeaving(null);
              focusOn(`leave:${id}`);
            }}
          >
            Keep it
          </button>
          <button type="button" className="set-btn danger" onClick={() => void remove(id)}>
            Remove
          </button>
        </span>
      }
    >
      {active === id ? `Voice goes back to ${SYSTEM_NAME}.` : null}
    </Detail>
  );
  const leaveButton = (id: string) => (
    <button
      type="button"
      className="set-btn quiet bad"
      data-k={`leave:${id}`}
      onClick={() => {
        setLeaving(id);
        focusOn("stay");
      }}
    >
      Remove
    </button>
  );
  const editButton = (id: string, words: string) => (
    <button type="button" className="set-btn" data-k={`edit:${id}`} onClick={() => openEditor(id)}>
      {words}
    </button>
  );

  /** The first box: what is listening now, and a way to try it. */
  function summary() {
    const system = active === SYSTEM;
    const failed = result?.ok === false;
    const model = active === CUSTOM ? custom?.model : providerOf(active)?.model;
    let words: ReactNode = system ? (isMac ? test.language.label : "Listens in its own panel") : ready(active) ? <span title={model}>{model}</span> : "No key";
    if (listening) words = "Say something";
    let right: ReactNode;
    if (system && !isMac) right = <WinKeys />;
    else if (listening) {
      right = (
        <div className="recorder" role="group" aria-label="Listening">
          <span className="rec-dot" aria-hidden="true" />
          <span className="rec-clock" role="timer">
            {clock(now - (test.since ?? now))}
          </span>
          <Bars levels={[...Array<number>(Math.max(0, LEVEL_SAMPLES - test.levels.length)).fill(0), ...test.levels]} />
          <button type="button" className="rec-cancel" aria-label="Cancel" title="Cancel  Esc" onClick={cancelTest}>
            <Icon name="close" small />
          </button>
          <button type="button" className="rec-stop" data-k="stop-test" aria-label="Stop" title="Stop" onClick={stopTest}>
            <span aria-hidden="true" />
          </button>
        </div>
      );
    } else if (test.active) {
      const { note } = test;
      right = (
        <span className="vo-wait" title={note?.message}>
          <Dots />
          {test.phase === "finishing" ? "Writing" : note ? `Loading${note.percent === null ? "" : ` ${note.percent}%`}` : "Starting"}
        </span>
      );
    } else {
      right = (
        <button type="button" className="set-btn" data-k="test" title="Say something and see what it hears" onClick={startTest}>
          <Icon name="mic" small />
          Test
        </button>
      );
    }
    return (
      <div className="set-box vo-now" data-find="now" ref={root}>
        <div className="set-agent">
          <div className="set-row">
            <span className="set-logo" aria-hidden="true">
              <Icon name="mic" />
            </span>
            <div className="set-names" role="status">
              <div className="set-name">
                <h3>{nameOf(active)}</h3>
              </div>
              <div className="set-state">
                <span className={failed ? "dot bad" : ready(active) ? "dot good" : "dot off"} aria-hidden="true" />
                <span>{words}</span>
              </div>
            </div>
            {right}
          </div>
          {result?.ok && (
            <div className="vo-heard" role="status">
              <Icon name="check" small />
              <div className="set-two">
                <strong>{result.text}</strong>
                {result.took && <span>{result.took}</span>}
              </div>
            </div>
          )}
          {result?.ok === false && (
            <div className="set-signin">
              <div className="set-fail" role="alert">
                <Icon name="alert" />
                <div className="set-two">
                  <strong>{result.title}</strong>
                  <span>{result.words}</span>
                </div>
                {result.fix === "microphone" && (
                  <button type="button" className="set-btn" data-k="fix" onClick={() => void api.openPrivacySettings("microphone")}>
                    Open {SYSTEM_SETTINGS}
                  </button>
                )}
                {result.fix === "edit" && (
                  <button type="button" className="set-btn" data-k="fix" onClick={() => openEditor(active)}>
                    {active === CUSTOM ? "Edit" : providerOf(active)?.key ? "Replace key" : "Add key"}
                  </button>
                )}
              </div>
            </div>
          )}
        </div>
      </div>
    );
  }

  function row(id: string, tile: ReactNode, name: string, words: ReactNode, inside: () => ReactNode) {
    const isOpen = open === id;
    const setUp = id === CUSTOM ? "Set up" : "Add key";
    return (
      <div className="set-agent" data-find={id} key={id}>
        <div className="set-row" data-open={isOpen}>
          <span className={id === SYSTEM || id === CUSTOM ? "set-logo" : "set-logo vo-letters"} aria-hidden="true">
            {tile}
          </span>
          <div className="set-names">
            <div className="set-name">
              <h3>{name}</h3>
              {id === SYSTEM && <span className="set-tag">Default</span>}
            </div>
            <div className="set-state">
              <span className={ready(id) ? "dot good" : "dot off"} aria-hidden="true" />
              <span>{words}</span>
            </div>
          </div>
          {active === id ? (
            <span className="set-pill">
              <span className="dot good" aria-hidden="true" />
              In use
            </span>
          ) : ready(id) ? (
            <button type="button" className="set-btn" aria-label={`Use ${name}`} onClick={() => use(id)}>
              Use
            </button>
          ) : (
            !isOpen && (
              <button
                type="button"
                className="set-btn"
                data-k={`open:${id}`}
                aria-label={id === CUSTOM ? `Set up ${name}` : `Add a key for ${name}`}
                onClick={() => openEditor(id)}
              >
                {setUp}
              </button>
            )
          )}
          <button
            type="button"
            className="rb"
            data-k={`toggle:${id}`}
            aria-expanded={isOpen}
            aria-label={`Details for ${name}`}
            onClick={() => show.current(isOpen ? null : id)}
          >
            <Icon name={isOpen ? "up" : "down"} />
          </button>
        </div>
        {isOpen && inside()}
      </div>
    );
  }

  function systemInside() {
    if (isMac) {
      return (
        <Detail
          title="Language"
          action={
            <LanguagePick
              locale={test.language.locale}
              label={test.language.label}
              onPick={(locale) => {
                // What was being heard was in the other language.
                if (active === SYSTEM) dropTest();
                test.chooseLocale(locale);
              }}
            />
          }
        />
      );
    }
    return (
      <>
        <Detail
          title={
            <>
              Press the mic, or <WinKeys />
            </>
          }
        >
          Windows types what you say into the box.
        </Detail>
        <Detail
          title="Ruddy’s own recorder"
          action={
            <div className="recorder vo-pic" aria-hidden="true">
              <span className="rec-dot" />
              <span className="rec-clock">0:04</span>
              <Bars levels={PICTURE} />
            </div>
          }
        >
          Comes with any cloud provider below.
        </Detail>
      </>
    );
  }

  function keyInside(provider: VoiceProvider) {
    const { id, name, key } = provider;
    if (edit?.id === id) {
      return (
        <form className="set-cmd" onSubmit={(event) => void save(event)}>
          <div className="set-cmd-head">
            <label htmlFor="vo-key">API key</label>
            <span className="set-gap" />
            <button type="button" className="set-link small" title={hostOf(provider.keysUrl)} onClick={() => openExternal(provider.keysUrl)}>
              Get a key
            </button>
          </div>
          <div className="set-cmd-field">
            {field("key", `Paste your ${name} key`, true)}
            {saveButton(id)}
            {key && cancelButton}
          </div>
          {hint(`Kept in ${STORE} on ${THIS_COMPUTER}.`)}
        </form>
      );
    }
    if (leaving === id) return leave(id, `Remove the ${name} key?`);
    if (key?.from === "env") {
      return (
        <Detail title="API key" action={editButton(id, "Use another key")}>
          <code>{provider.env}</code> from your environment
        </Detail>
      );
    }
    return (
      <Detail
        title="API key"
        action={
          <span className="vo-acts">
            {key && leaveButton(id)}
            {editButton(id, key ? "Replace" : "Add key")}
          </span>
        }
      >
        {key ? (
          <>
            <code>••••{key.tail}</code> in {STORE}
          </>
        ) : (
          "None"
        )}
      </Detail>
    );
  }

  function modelInside(provider: VoiceProvider) {
    const { id, models, model } = provider;
    const pick = (next: string) => {
      if (next === model) return;
      if (active === id) dropTest();
      focusOn(`model:${next}`);
      void change(api.voiceModel(id, next));
    };
    if (models.length === 1) {
      return (
        <Detail title="Model">
          <code className="vo-id">{models[0].id}</code>
        </Detail>
      );
    }
    return (
      <Detail
        title="Model"
        action={
          <div
            className="set-seg"
            role="radiogroup"
            aria-label={`${provider.name} model`}
            onKeyDown={(event) => {
              const step = { ArrowDown: 1, ArrowRight: 1, ArrowUp: -1, ArrowLeft: -1 }[event.key];
              if (!step) return;
              event.preventDefault();
              const at = models.findIndex((each) => each.id === model);
              pick(models[(at + step + models.length) % models.length].id);
            }}
          >
            {models.map((each) => (
              <button
                key={each.id}
                type="button"
                role="radio"
                aria-checked={each.id === model}
                tabIndex={each.id === model ? 0 : -1}
                data-k={`model:${each.id}`}
                onClick={() => pick(each.id)}
              >
                {each.id}
              </button>
            ))}
          </div>
        }
      >
        {models.find((each) => each.id === model)?.hint}
      </Detail>
    );
  }

  function customInside() {
    if (leaving === CUSTOM) return leave(CUSTOM, "Remove this endpoint?");
    if (edit?.id !== CUSTOM && custom) {
      return (
        <>
          <Detail
            title="Endpoint"
            action={
              <span className="vo-acts">
                {leaveButton(CUSTOM)}
                {editButton(CUSTOM, "Edit")}
              </span>
            }
          >
            <code>{custom.url}</code>
          </Detail>
          <Detail title="Model">
            <code className="vo-id">{custom.model}</code>
          </Detail>
          <Detail title="API key">
            {custom.hasKey ? (
              <>
                <code>••••{custom.tail}</code> in {STORE}
              </>
            ) : (
              "None"
            )}
          </Detail>
        </>
      );
    }
    return (
      <form className="set-cmd" onSubmit={(event) => void save(event)}>
        <div className="vo-form">
          <label htmlFor="vo-url">Base URL</label>
          <div className="set-cmd-field">{field("url", "http://localhost:8000/v1")}</div>
          <label htmlFor="vo-model">Model</label>
          <div className="set-cmd-field">{field("model", "whisper-1")}</div>
          <label htmlFor="vo-key">API key</label>
          <div className="set-cmd-field">{field("key", custom?.hasKey ? `••••${custom.tail ?? ""}` : "Optional", true)}</div>
        </div>
        <div className="vo-end">
          {hint(`The key is kept in ${STORE} on ${THIS_COMPUTER}.`)}
          {custom && cancelButton}
          {saveButton(CUSTOM)}
        </div>
      </form>
    );
  }

  return (
    <>
      <section className="set-sec" aria-labelledby="set-voice">
        <h2 id="set-voice">Voice</h2>
        {summary()}
        {trouble && (
          <p className="set-cmd-hint bad" role="alert">
            {trouble}
          </p>
        )}
      </section>
      <section className="set-sec" aria-labelledby="set-system">
        <h2 id="set-system">Built in</h2>
        <div className="set-box">
          {row(SYSTEM, <Icon name="window" />, SYSTEM_NAME, isMac ? "Free, sound stays on this Mac" : "Free, nothing to set up", systemInside)}
        </div>
      </section>
      <section className="set-sec" aria-labelledby="set-cloud">
        <h2 id="set-cloud">Cloud, with your own key</h2>
        <div className="set-box">
          {view.providers.map((provider) =>
            row(
              provider.id,
              LETTERS[provider.id] ?? provider.name.slice(0, 1),
              provider.name,
              !provider.key ? "No key" : provider.key.from === "env" ? "Key found" : "Key saved",
              () => (
                <>
                  {keyInside(provider)}
                  {modelInside(provider)}
                </>
              ),
            ),
          )}
          {row(CUSTOM, <Icon name="link" />, "OpenAI-compatible", custom ? hostOf(custom.url) : "Any server of your own", customInside)}
        </div>
      </section>
    </>
  );
}
