//! Runs one turn of Claude Code as a subprocess and turns its event stream
//! into thread items.
//!
//! One process per turn: the prompt goes in on stdin as a stream-json line,
//! events come back one JSON object per line, and permission requests arrive
//! as `control_request` lines that are answered on stdin. Messages sent while
//! the agent works go in on the same stdin: Claude Code reads them at its next
//! step, or answers them as a turn of their own straight after, and reports
//! when it starts on each one (`command_lifecycle`). A message that says
//! `"priority": "now"` is taken at once instead: what Claude Code is writing is
//! cut short, a step it is on finishes first, and the message starts a turn of
//! its own. Checked against Claude Code 2.1.326.
//!
//! A step can run for many minutes, and a message sent now would wait them all out. So a step
//! that still runs a moment after such a message is left running in the background
//! (`background_tasks`): the step returns at once, the agent reads the message, and Claude Code
//! tells it when the command ends, as with what the agent leaves there itself.
//!
//! A command (`/compact`) is read only where a message begins. Sent with `"priority": "now"`
//! while a step runs, it ends the turn once that step is over or left running, and is then run
//! as a command, in a turn of its own: Compact now (`lib.rs` `How::cut`).
//!
//! A turn can leave a command or a helper running in the background. Claude Code then stays
//! after its result until that ends and it has told the agent, in a turn of its own: its input
//! stays open meanwhile. The turn is over all the same: the thread is idle, each thing left
//! running has a card under the turn that can stop it (`stop_task`), and the next message goes to
//! the process that waits, which takes it at once; a new one would end that work.
//!
//! At each turn's result Claude Code is asked how full the context is (`get_context_usage`)
//! before its input is closed: it answers at no cost, and its answer names the window it
//! compacts in now, which `/autocompact` or Claude Code itself may have made smaller.
//!
//! With the phone on (`phone.rs`), each process is asked to carry its session to claude.ai
//! (`remote_control`), under the thread's remote session from before, and stays after its turn:
//! the Claude app on the phone reaches the thread while it is open. A message from the phone
//! starts a turn there that Ruddy did not ask for (`command_lifecycle`); its words are in Claude
//! Code's own record of the session. A request the phone answered first is taken back
//! (`control_cancel_request`).
//!
//! A thread on Codex runs differently (`codex.rs`), and so does one on DeepSeek
//! Harness (`dsh.rs`) or on Pi (`pi.rs`). What starts, answers and stops a run
//! here hands such a thread over, so callers need not tell them apart.

use crate::model::{now_ms, new_id, ApprovalState, Ask, Attachment, BackgroundState, Goal, GoalState, Item, Marks, Page, Question, Ran, RunOptions, Status, Thread, Todo, TodoState, Tokens, ToolState, STOPPED};
use crate::store::expire_approvals;
use crate::{agents, agy, attach, browser, chrome, codex, context, details, dsh, grok, outputs, pane, pi, pictures, retention, sent_files, update_thread, AppState};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::process::{Child, ChildStdin, ChildStdout, Stdio};
use std::sync::{mpsc, LazyLock, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager, Runtime};

/// A permission request the user has not answered yet.
struct Pending {
    input: Value,
    /// Rules the agent offered to save if the user picks "always allow".
    rules: Vec<Value>,
    plan: bool,
    /// Questions for the user, not a step to allow: answered with `answer_questions`.
    ask: bool,
}

pub struct Run {
    child: Child,
    stdin: Option<ChildStdin>,
    pending: HashMap<String, Pending>,
    /// Stop was pressed: Claude Code was asked to give its turn up, and is ended once it has.
    stopped: bool,
    /// The id Ruddy gave the session, when the run began a new one.
    new_session: Option<String>,
    /// Messages written to the agent that it has not started on yet: the id
    /// Claude Code reports each under, and the id of its item in the thread.
    unread: HashMap<String, String>,
    /// Claude Code has reported starting on a message, so `unread` can be trusted.
    reports_reads: bool,
    /// Messages written with the word to take them at once, by the id Claude Code reports each under.
    cuts: HashSet<String>,
    /// Claude Code has just given a turn up for such a message.
    gave_way: bool,
    /// What the run was started with, for follow-ups that start the next turn.
    options: RunOptions,
    /// The last entry Claude Code added to its own record of the session, by its id there.
    /// Where a turn's result finds it is where a later fork can be cut (`Thread::leaf`).
    last_entry: Option<String>,
    /// The address the run's browser is on, as the thread shows it. `None` until a step opens one.
    browser_at: Option<String>,
    /// The run's screenshot steps that have not come back yet. A browser answers one
    /// the agent gave a file name with the saved file, not the picture.
    shots: HashSet<String>,
    /// Entries Claude Code kept word for word when it shortened the conversation. It sends
    /// each once more after that, and the thread has them already.
    kept: HashSet<String>,
    /// Questions asked on the side that the run has not answered yet, and who waits for each.
    sides: HashMap<String, mpsc::Sender<Result<String, String>>>,
    /// Requests that need no model (the session's status, how full the context is) that the
    /// run has not answered yet, and who waits for each.
    asks: HashMap<String, mpsc::Sender<Result<Value, String>>>,
    /// The model the main agent's last reply came from: the turn's result names its window.
    said_model: Option<String>,
    /// The conversation was compacted and no reply has counted it since. Claude Code is asked
    /// how full it is once the run is over.
    recount: bool,
    /// How full it was before it was compacted, for the thread's notice.
    compacted_from: Option<u64>,
    /// What the agent left running in the background, by Claude Code's id for each.
    background: HashMap<String, Left>,
    /// The commands of the turn's steps, by step id: one may be left running in the background.
    commands: HashMap<String, String>,
    /// A turn's result has come, and no turn has begun since.
    between_turns: bool,
    /// What the agent waits on in the step it is on (a command, a helper), by Claude Code's id
    /// for each. It can be left running in the background for a message sent to be taken now.
    waited: HashMap<String, Left>,
    /// Messages for which the step the agent was on was asked into the background, by the id
    /// Claude Code reports each under.
    hurried: HashSet<String>,
    /// A step has gone into the background since Ruddy asked.
    stepped_aside: bool,
    /// The phone reaches the thread through claude.ai (`phone.rs`): the process stays after its
    /// turn, for the phone's messages.
    phone: bool,
    /// Claude.ai has the session now.
    reached: bool,
    /// Since when the process has waited between turns for the phone.
    idle_since: Option<Instant>,
    /// The reply as Claude Code is writing it.
    writing: Writing,
}

/// The words of a message Claude Code is writing, shown as they come: its reply and, with
/// `showThinkingSummaries`, what it thinks. Its whole message follows, one event per block, and
/// takes the place of what was shown.
#[derive(Default)]
struct Writing {
    /// The message being written, by Claude's id for it.
    message: String,
    /// Its text and thinking blocks that are being written.
    blocks: Vec<Block>,
    /// When the thread was last told of new words.
    told: Option<Instant>,
}

/// A block of the message being written.
struct Block {
    /// Its index in the message.
    index: u64,
    /// Thinking, or words of the reply.
    thinking: bool,
    /// The item it is shown as.
    item: String,
    /// The words so far.
    words: String,
    /// When it began, and when it stopped: how long the agent thought.
    began: Instant,
    ended: Option<Instant>,
}

impl Block {
    fn ms(&self, now: Instant) -> Option<u64> {
        let ms = self.ended.unwrap_or(now).duration_since(self.began).as_millis() as u64;
        (ms > 0).then_some(ms)
    }

    fn shown(&self, now: Instant) -> Option<Shown> {
        let said = self.words.trim();
        if said.is_empty() {
            return None;
        }
        Some(if self.thinking {
            Shown::Thought { item: self.item.clone(), text: said.to_string(), ms: self.ms(now) }
        } else {
            Shown::Words(self.item.clone(), said.to_string())
        })
    }
}

/// What to show of a message being written.
#[derive(Debug, PartialEq)]
enum Shown {
    /// The reply's words so far, in this item.
    Words(String, String),
    /// What the agent thought so far, in this item, and for how long.
    Thought { item: String, text: String, ms: Option<u64> },
}

/// How often at most the thread is told of new words: the window paces them out itself.
const WRITING_EVERY: Duration = Duration::from_millis(80);

impl Writing {
    /// One event of the message being written. Returns what to show, when it is time to.
    fn on(&mut self, event: &Value, now: Instant) -> Option<Shown> {
        let index = event["index"].as_u64();
        match event["type"].as_str()? {
            "message_start" => {
                self.message = event["message"]["id"].as_str().unwrap_or_default().to_string();
                self.blocks.clear();
                None
            }
            "content_block_start" => {
                let thinking = match event["content_block"]["type"].as_str()? {
                    "text" => false,
                    "thinking" => true,
                    _ => return None,
                };
                self.blocks.push(Block { index: index?, thinking, item: new_id(), words: String::new(), began: now, ended: None });
                None
            }
            "content_block_delta" => {
                let more = match event["delta"]["type"].as_str()? {
                    "text_delta" => event["delta"]["text"].as_str()?,
                    "thinking_delta" => event["delta"]["thinking"].as_str()?,
                    _ => return None,
                };
                let block = self.blocks.iter_mut().find(|block| Some(block.index) == index)?;
                block.words.push_str(more);
                let due = self.told.is_none_or(|told| now.duration_since(told) >= WRITING_EVERY);
                if !due {
                    return None;
                }
                let shown = block.shown(now)?;
                self.told = Some(now);
                Some(shown)
            }
            // The last words of a block are shown at once.
            "content_block_stop" => {
                let block = self.blocks.iter_mut().find(|block| Some(block.index) == index)?;
                block.ended = Some(now);
                let shown = block.shown(now)?;
                self.told = Some(now);
                Some(shown)
            }
            _ => None,
        }
    }

    /// The item a text or thinking block of the whole message was shown as while it was written,
    /// and how long it took. The whole blocks of each kind come in the order they were written.
    fn written(&mut self, message: &str, thinking: bool, now: Instant) -> Option<(String, Option<u64>)> {
        if message.is_empty() || message != self.message {
            return None;
        }
        let at = self.blocks.iter().position(|block| block.thinking == thinking)?;
        let block = self.blocks.remove(at);
        let ms = block.ms(now);
        Some((block.item, ms))
    }
}

/// Puts a reply's words in the thread: in the item that shows it, or a new one.
fn show_words(thread: &mut Thread, id: String, words: String) {
    let known = thread.items.iter_mut().find_map(|item| match item {
        Item::Text { id: mine, text, .. } if *mine == id => Some(text),
        _ => None,
    });
    match known {
        Some(text) => *text = words,
        None => thread.items.push(Item::Text { id, at: now_ms(), text: words, ask: None }),
    }
}

/// Puts what the agent thought in the thread: in the item that shows it, where it was, or a new one.
pub(crate) fn show_thought(thread: &mut Thread, id: String, text: String, ms: Option<u64>, redacted: bool) {
    let known = thread.items.iter_mut().find_map(|item| match item {
        Item::Thought { id: mine, text, ms, redacted, .. } if *mine == id => Some((text, ms, redacted)),
        _ => None,
    });
    match known {
        Some((was, was_ms, was_redacted)) => {
            *was = text;
            *was_ms = ms.or(*was_ms);
            *was_redacted = redacted;
        }
        None => thread.items.push(Item::Thought { id, at: now_ms(), text, ms, redacted }),
    }
}

/// How long the agent thought, when that was not timed as it streamed: from the item before to now.
pub(crate) fn thought_ms(thread: &Thread) -> Option<u64> {
    let before = thread.items.last().and_then(|item| serde_json::to_value(item).ok()).and_then(|item| item["at"].as_u64());
    before.map(|before| now_ms().saturating_sub(before)).filter(|ms| *ms > 0)
}

/// A command or helper the agent left running in the background.
#[derive(Clone, Debug, Default, PartialEq)]
struct Left {
    /// The agent's few words for it.
    what: String,
    /// The step that started it.
    step: Option<String>,
    since: u64,
}

/// The longest command a background card keeps.
const COMMAND_AT_MOST: usize = 2000;

/// Live runs, by thread id. A thread has at most one.
pub type Runs = Mutex<HashMap<String, Run>>;

/// For tests: the thread's Claude Code process, whether the Claude app reaches it, and whether it
/// waits between turns.
#[cfg(test)]
pub(crate) fn phone_run<R: Runtime>(app: &AppHandle<R>, thread_id: &str) -> Option<(u32, bool, bool)> {
    let state = app.state::<AppState>();
    let runs = state.runs.lock().unwrap();
    runs.get(thread_id).map(|run| (run.child.id(), run.reached, run.idle_since.is_some()))
}

/// One message for the agent, under the id of its item in the thread.
pub struct Message {
    pub id: String,
    pub text: String,
    /// Images, PDFs and text sent along with it.
    pub attachments: Vec<Attachment>,
}

pub struct StartArgs {
    pub thread_id: String,
    pub cwd: String,
    /// The prompt, or the follow-ups that were waiting for this turn.
    pub messages: Vec<Message>,
    /// Provider session to continue.
    pub resume: Option<String>,
    /// Continue into a copy, leaving the original session untouched.
    pub fork: bool,
    /// With `fork`: where the copy stops, as the agent names that point
    /// (`Item::User::after`). None copies everything.
    pub fork_at: Option<String>,
    pub options: RunOptions,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Answer {
    Once,
    Always,
    Deny,
}

/// A model name is passed to the agent as it is, so it must look like one.
pub(crate) fn is_model_name(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 80
        && !value.starts_with('-')
        && value.chars().all(|c| c.is_ascii_alphanumeric() || "-._:/@[]".contains(c))
}

/// An entry of Claude Code's record is named by a UUID, and is passed on as one.
fn is_entry_id(value: &str) -> bool {
    !value.is_empty() && value.len() <= 64 && value.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
}

/// The command line for one turn. `fallback_model` is used when no model was picked, and
/// `new_session` is the id a session that begins here is given.
fn cli_args(args: &StartArgs, fallback_model: Option<String>, new_session: Option<&str>) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = [
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        // The reply's words as they are written, not only each whole message (`Writing`).
        "--include-partial-messages",
        // A helper's words and thinking come through too, under its step (`parent_tool_use_id`).
        "--forward-subagent-text",
        // Ask Ruddy, over stdin/stdout, before using a tool that needs approval.
        "--permission-prompt-tool",
        "stdio",
    ]
    .map(String::from)
    .to_vec();

    if let Some(model) = args.options.model.clone().or(fallback_model) {
        if !is_model_name(&model) {
            return Err(format!("“{model}” is not a model name Ruddy can pass on."));
        }
        out.extend(["--model".into(), model]);
    }
    if let Some(effort) = &args.options.effort {
        if !agents::EFFORTS.contains(&effort.as_str()) {
            return Err(format!("“{effort}” is not a thinking level Ruddy knows."));
        }
        out.extend(["--effort".into(), effort.clone()]);
    }
    if let Some(mode) = &args.options.mode {
        if !agents::MODES.iter().any(|(value, ..)| value == mode) {
            return Err(format!("“{mode}” is not a mode Ruddy knows."));
        }
        out.extend(["--permission-mode".into(), mode.clone()]);
    }
    // What the agent thinks comes with words: a summary of it, shown as a thought.
    let mut settings = serde_json::Map::new();
    match args.options.speed.as_deref() {
        None | Some("standard") => {}
        // Claude Code only turns fast mode on for a scripted run when this setting is passed in.
        Some("fast") => {
            settings.insert("fastMode".into(), json!(true));
        }
        Some(other) => return Err(format!("“{other}” is not a speed Ruddy knows.")),
    }
    settings.insert("showThinkingSummaries".into(), json!(true));
    out.extend(["--settings".into(), Value::Object(settings).to_string()]);
    if let Some(session) = &args.resume {
        out.extend(["--resume".into(), session.clone()]);
        if args.fork {
            out.push("--fork-session".into());
            // The copy stops at this entry of the session's record. Without it, it has them all.
            if let Some(point) = &args.fork_at {
                if !is_entry_id(point) {
                    return Err("Ruddy’s note of where to fork from is not one Claude Code would know.".into());
                }
                out.extend(["--resume-session-at".into(), point.clone()]);
            }
        }
    } else if let Some(session) = new_session {
        // Claude Code takes it with stream-json input and names the session by it, in `init` too.
        // So the session is known before Claude Code has said a word, and Stop loses nothing.
        out.extend(["--session-id".into(), session.to_string()]);
    }
    Ok(out)
}

pub fn start<R: Runtime>(app: &AppHandle<R>, args: StartArgs) -> Result<(), String> {
    if codex::runs(app, &args.thread_id) {
        return codex::start(app, args);
    }
    if agy::runs(app, &args.thread_id) {
        return agy::start(app, args);
    }
    if grok::runs(app, &args.thread_id) {
        return grok::start(app, args);
    }
    if dsh::runs(app, &args.thread_id) {
        return dsh::start(app, args);
    }
    if pi::runs(app, &args.thread_id) {
        return pi::start(app, args);
    }
    // The thread's process still waits on what its last turn left in the background: it takes
    // the message itself. A new one would end that work.
    if hand_to_waiting(app, &args) {
        goal_asked(app, &args.thread_id, &args.messages, &args.options);
        return Ok(());
    }
    let bin = agents::find_bin("claude").ok_or("Claude Code is not installed.")?;
    // RUDDY_MODEL sets the model for runs that did not pick one, e.g. a cheaper one while testing.
    let fallback_model = std::env::var("RUDDY_MODEL").ok().filter(|m| !m.is_empty());
    let new_session = args.resume.is_none().then(new_id);
    // A browser of the run's own, when one is ready (`browser.rs`), and the user's own Chrome where
    // it has Claude's extension (`chrome.rs`). Settings can turn off either.
    let browsers = {
        let own = &app.state::<AppState>().browser;
        chrome::flags(own.flags(&args.thread_id), chrome::given(own.chrome_on()))
    };
    let mut cmd = crate::sys::command(bin);
    cmd.current_dir(&args.cwd)
        .args(cli_args(&args, fallback_model, new_session.as_deref())?)
        .args(browsers)
        .env("PATH", agents::child_path())
        // Claude Code leaves its Artifact tool off for scripted runs unless told otherwise,
        // and would open each published page in the browser itself. Ruddy shows them.
        .env("CLAUDE_CODE_ARTIFACT", "1")
        .env("CLAUDE_CODE_ARTIFACT_AUTO_OPEN", "0")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = cmd
        .spawn()
        .map_err(|err| format!("Could not start Claude Code: {err}"))?;
    // Without Ruddy, Claude Code would go on with the turn alone (`strays.rs`).
    crate::strays::started(&child, cmd.get_program());
    let (Some(mut stdin), Some(stdout), Some(mut stderr)) =
        (child.stdin.take(), child.stdout.take(), child.stderr.take())
    else {
        let _ = child.kill();
        return Err("Could not connect to Claude Code.".into());
    };

    // With the phone on, Claude Code carries the session to claude.ai, under the thread's remote
    // session from before, so the phone keeps one conversation for the thread. Asked first: the
    // phone has the thread while the turn runs.
    let phone = crate::phone::claude_on();
    if phone {
        let (title, before) = {
            let state = app.state::<AppState>();
            let store = state.store.lock().unwrap();
            let thread = store.data.threads.iter().find(|thread| thread.id == args.thread_id);
            (
                thread.map(|thread| first_line(&thread.title, 80)).unwrap_or_default(),
                thread.and_then(|thread| thread.phone.as_ref()).and_then(|kept| kept.session.clone()),
            )
        };
        let _ = writeln!(stdin, "{}", request(&format!("{PHONE}{}", new_id()), &remote_control(&title, before.as_deref())));
    }

    let mut unread = HashMap::new();
    for message in &args.messages {
        let (uuid, line) = user_line(message, false);
        if let Err(err) = writeln!(stdin, "{line}") {
            // Claude Code went before it read the prompt (a long one fills the pipe first): what it
            // said on its way out says why.
            drop(stdin);
            let _ = child.kill();
            let _ = child.wait();
            let (told, said) = mpsc::channel();
            thread::spawn(move || {
                let mut text = String::new();
                let _ = stderr.read_to_string(&mut text);
                let _ = told.send(text);
            });
            let said = said.recv_timeout(Duration::from_secs(2)).unwrap_or_default();
            return Err(match said.lines().map(str::trim).find(|line| !line.is_empty()) {
                Some(said) => format!("Claude Code stopped before it read the prompt: {}", first_line(said, 300)),
                None => format!("Could not send the prompt to Claude Code: {err}"),
            });
        }
        unread.insert(uuid, message.id.clone());
    }

    let pid = child.id();
    let state = app.state::<AppState>();
    let before = state.runs.lock().unwrap().insert(
        args.thread_id.clone(),
        Run {
            child,
            stdin: Some(stdin),
            pending: HashMap::new(),
            stopped: false,
            new_session: new_session.clone(),
            unread,
            reports_reads: false,
            cuts: HashSet::new(),
            gave_way: false,
            options: args.options.clone(),
            last_entry: None,
            browser_at: None,
            shots: HashSet::new(),
            kept: HashSet::new(),
            sides: HashMap::new(),
            asks: HashMap::new(),
            said_model: None,
            recount: false,
            compacted_from: None,
            background: HashMap::new(),
            commands: HashMap::new(),
            between_turns: false,
            waited: HashMap::new(),
            hurried: HashSet::new(),
            stepped_aside: false,
            phone,
            reached: false,
            idle_since: None,
            writing: Writing::default(),
        },
    );
    // The thread's last process is still there. Two would write the same session at once, and
    // the first one's end would be taken for this one's: the new one carries the thread, and the
    // old one is ended.
    if let Some(mut before) = before {
        before.stopped = true;
        end_run(&mut before);
        thread::spawn(move || {
            let _ = before.child.wait();
            crate::strays::ended(before.child.id());
        });
    }

    let errors = thread::spawn(move || {
        let mut text = String::new();
        let _ = stderr.read_to_string(&mut text);
        text
    });
    if let Some(session) = new_session {
        update_thread(app, &args.thread_id, true, |thread| thread.session_id = Some(session));
    }
    goal_asked(app, &args.thread_id, &args.messages, &args.options);
    let app = app.clone();
    thread::spawn(move || read_events(app, args.thread_id, args.cwd, pid, stdout, errors));
    Ok(())
}

/// What a turn's last line says when it was given up for a message sent now.
pub const CUT_SHORT: &str = "Cut short to take your message.";

/// What a turn says where a step was left running in the background for a message sent now.
pub const LEFT_RUNNING: &str = "Left a step running in the background to take your message.";

/// How long a message sent to be taken now waits for the step the agent is on. A step that
/// runs on after that is left running in the background.
const STEP_GRACE: Duration = Duration::from_secs(3);

/// How many times one message asks for that: a step can begin, or become something Claude
/// Code can leave running, after the first time.
const ASKED_AT_MOST: u32 = 5;

/// How long a run whose background work is over may wait for the turn that tells the agent,
/// before its input is closed. Claude Code begins that turn at once.
const QUIET_AFTER_BACKGROUND: Duration = Duration::from_secs(5);

/// The id prefix of the question put to Claude Code at each turn's end: where it compacts now.
const MARK: &str = "mark-";

/// The id prefix of the request that carries a session to claude.ai.
const PHONE: &str = "phone-";

/// How many processes may wait between turns for the phone. The one that has waited longest
/// goes first; its thread is reached again once it runs.
const KEPT_FOR_THE_PHONE: usize = 6;

/// The request that carries the session to claude.ai, named as the thread is, and kept there
/// when the process goes. `before` is the remote session it had, which it takes back.
fn remote_control(title: &str, before: Option<&str>) -> Value {
    let mut asked = json!({ "subtype": "remote_control", "enabled": true, "keep_session_on_exit": true });
    if !title.is_empty() {
        asked["name"] = json!(title);
    }
    if let Some(before) = before.filter(|before| before.starts_with("cse_")) {
        asked["reattach_session_id"] = json!(before);
    }
    asked
}

/// A message as a stream-json line, under a fresh id that Claude Code reports
/// back in its `command_lifecycle` events. `at_once` asks Claude Code to take it
/// now, not after its reply.
fn user_line(message: &Message, at_once: bool) -> (String, Value) {
    let uuid = new_id();
    let mut line = json!({
        "type": "user",
        "uuid": uuid,
        "message": { "role": "user", "content": attach::content(&message.text, &message.attachments) },
    });
    if at_once {
        line["priority"] = json!("now");
    }
    (uuid, line)
}

/// Gives the messages that start a turn to the thread's process when it is between turns and
/// still there, waiting on what it left in the background. Model, mode, thinking level and speed
/// picked since are changed in it first. False if it cannot take them: a new process is started.
fn hand_to_waiting<R: Runtime>(app: &AppHandle<R>, args: &StartArgs) -> bool {
    // A thread that goes on in a new session leaves the one that process has.
    if args.fork || args.resume.is_none() {
        return false;
    }
    let state = app.state::<AppState>();
    let mut runs = state.runs.lock().unwrap();
    let Some(run) = runs.get_mut(&args.thread_id).filter(|run| !run.stopped && run.stdin.is_some() && run.between_turns) else {
        return false;
    };
    let Some(changes) = option_changes(&run.options, &args.options) else {
        return false;
    };
    for change in &changes {
        if write_line(run, change).is_err() {
            return false;
        }
    }
    run.options = args.options.clone();
    // The turn that begins is the messages', not one the agent begins itself.
    run.between_turns = false;
    run.idle_since = None;
    for message in &args.messages {
        let (uuid, line) = user_line(message, false);
        if write_line(run, &line).is_err() {
            return false;
        }
        run.unread.insert(uuid, message.id.clone());
    }
    true
}

/// What tells a running Claude Code of options picked since it started, as requests. None if one
/// of them cannot be passed on.
fn option_changes(was: &RunOptions, now: &RunOptions) -> Option<Vec<Value>> {
    let mut asked = Vec::new();
    if now.model != was.model {
        let model = now.model.clone().unwrap_or_else(|| "default".into());
        if !is_model_name(&model) {
            return None;
        }
        asked.push(json!({ "subtype": "set_model", "model": model }));
    }
    if now.mode != was.mode {
        let mode = now.mode.clone().unwrap_or_else(|| "default".into());
        if !agents::MODES.iter().any(|(value, ..)| *value == mode) && mode != "default" {
            return None;
        }
        asked.push(json!({ "subtype": "set_permission_mode", "mode": mode }));
    }
    // The thinking level and fast output are settings of Claude Code's, as `--effort` and
    // `--settings` give them at the start.
    let mut settings = serde_json::Map::new();
    if now.effort != was.effort {
        if let Some(effort) = &now.effort {
            if !agents::EFFORTS.contains(&effort.as_str()) {
                return None;
            }
            settings.insert("effortLevel".into(), json!(effort));
        }
    }
    if now.speed != was.speed {
        settings.insert("fastMode".into(), json!(now.speed.as_deref() == Some("fast")));
    }
    if !settings.is_empty() {
        asked.push(json!({ "subtype": "apply_flag_settings", "settings": settings }));
    }
    Some(asked.iter().map(|asked| request(&format!("{MARK}{}", new_id()), asked)).collect())
}

/// Whether the thread has a Claude Code process that can be moved onto other options (`switch`).
pub fn can_switch<R: Runtime>(app: &AppHandle<R>, thread_id: &str) -> bool {
    app.state::<AppState>().runs.lock().unwrap().get(thread_id).is_some_and(|run| !run.stopped && run.stdin.is_some())
}

/// Moves the thread's running Claude Code onto other options in the middle of its turn, with no
/// stop: the requests `option_changes` makes, which it uses from its next request. False if it
/// cannot take them: no process, or one that is ending.
pub fn switch<R: Runtime>(app: &AppHandle<R>, thread_id: &str, options: &RunOptions) -> bool {
    let state = app.state::<AppState>();
    let mut runs = state.runs.lock().unwrap();
    let Some(run) = runs.get_mut(thread_id).filter(|run| !run.stopped && run.stdin.is_some()) else {
        return false;
    };
    let Some(changes) = option_changes(&run.options, options) else {
        return false;
    };
    for change in &changes {
        if write_line(run, change).is_err() {
            return false;
        }
    }
    run.options = options.clone();
    true
}

/// For tests: carries the thread's run on `child`, as if it were Claude Code, on `options`.
#[cfg(test)]
pub(crate) fn stand_in_run<R: Runtime>(app: &AppHandle<R>, thread_id: &str, mut child: Child, options: RunOptions) {
    let stdin = child.stdin.take();
    app.state::<AppState>().runs.lock().unwrap().insert(
        thread_id.to_string(),
        Run {
            child,
            stdin,
            pending: HashMap::new(),
            stopped: false,
            new_session: None,
            unread: HashMap::new(),
            reports_reads: false,
            cuts: HashSet::new(),
            gave_way: false,
            options,
            last_entry: None,
            browser_at: None,
            shots: HashSet::new(),
            kept: HashSet::new(),
            sides: HashMap::new(),
            asks: HashMap::new(),
            said_model: None,
            recount: false,
            compacted_from: None,
            background: HashMap::new(),
            commands: HashMap::new(),
            between_turns: false,
            waited: HashMap::new(),
            hurried: HashSet::new(),
            stepped_aside: false,
            phone: false,
            reached: false,
            idle_since: None,
            writing: Writing::default(),
        },
    );
}

/// Hands a message to the thread's running agent, which reads it after the step
/// it is on. With `writing` the agent is on no step: Claude Code is then asked to
/// take the message at once, and cuts its reply short for it. With `now` the
/// message was sent to be taken now: a step that outlasts `STEP_GRACE` is left
/// running in the background, so the agent reads it. False if the run cannot take
/// the message any more: it is ending, and the message waits to start the next turn.
pub fn follow_up<R: Runtime>(app: &AppHandle<R>, thread_id: &str, message: &Message, writing: bool, now: bool) -> bool {
    if let Some(taken) = codex::follow_up(thread_id, message) {
        return taken;
    }
    // Antigravity takes a message in the middle of a turn, and steers the turn by it.
    if let Some(taken) = agy::follow_up(thread_id, message) {
        return taken;
    }
    // So does Grok Build.
    if let Some(taken) = grok::follow_up(thread_id, message) {
        return taken;
    }
    // DeepSeek Harness takes nothing in the middle of an ordinary turn: the message waits in the
    // thread for the turn to end. A run that works towards a goal, or plans, is handed it.
    if let Some(taken) = dsh::follow_up(thread_id, message) {
        return taken;
    }
    // Pi takes a message for the turn under way, and hands it to the agent after the step it is on.
    if let Some(taken) = pi::follow_up(thread_id, message) {
        return taken;
    }
    let state = app.state::<AppState>();
    let mut runs = state.runs.lock().unwrap();
    let Some(run) = runs.get_mut(thread_id).filter(|run| !run.stopped) else {
        return false;
    };
    let (uuid, line) = user_line(message, writing);
    if write_line(run, &line).is_err() {
        return false;
    }
    if writing {
        run.cuts.insert(uuid.clone());
    }
    run.unread.insert(uuid.clone(), message.id.clone());
    // Also when it was thought to be writing: it may have begun a step that very moment.
    if now {
        leave_step_running(app, thread_id, run.child.id(), uuid);
    }
    true
}

/// Leaves what the agent waits on running in the background, if the message is still unread
/// once `STEP_GRACE` is over. Claude Code reads a message only between steps, and a command can
/// run for many minutes. Nothing is cut off: the command goes on, its step returns at once, and
/// Claude Code tells the agent when it ends. Asked again for a step that begins later, while
/// the message is unread.
fn leave_step_running<R: Runtime>(app: &AppHandle<R>, thread_id: &str, pid: u32, uuid: String) {
    let app = app.clone();
    let thread_id = thread_id.to_string();
    thread::spawn(move || {
        thread::sleep(STEP_GRACE);
        let mut asked = 0;
        while asked < ASKED_AT_MOST {
            {
                let state = app.state::<AppState>();
                let mut runs = state.runs.lock().unwrap();
                // Read meanwhile, or the run is over or stopped: nothing waits on a step.
                let Some(run) = runs.get_mut(&thread_id).filter(|run| run.child.id() == pid && !run.stopped && run.unread.contains_key(&uuid)) else {
                    return;
                };
                if !run.waited.is_empty() {
                    // Each by its step, so that what a helper itself waits on is left to the helper.
                    let steps: Vec<Option<String>> = run.waited.values().map(|work| work.step.clone()).collect();
                    for step in steps {
                        let mut ask = json!({ "subtype": "background_tasks" });
                        if let Some(step) = step {
                            ask["tool_use_id"] = json!(step);
                        }
                        if write_line(run, &request(&format!("{MARK}{}", new_id()), &ask)).is_err() {
                            return;
                        }
                    }
                    run.hurried.insert(uuid.clone());
                    asked += 1;
                }
            }
            thread::sleep(Duration::from_secs(1));
        }
    });
}

fn read_events<R: Runtime>(
    app: AppHandle<R>,
    thread_id: String,
    cwd: String,
    pid: u32,
    stdout: ChildStdout,
    errors: JoinHandle<String>,
) {
    let state = app.state::<AppState>();
    // Another process carries the thread now (`start`): what this one says is not the thread's any more.
    let replaced = || state.runs.lock().unwrap().get(&thread_id).is_some_and(|run| run.child.id() != pid);
    let mut finished = false;
    for line in BufReader::new(stdout).lines() {
        let Ok(line) = line else { break };
        let Ok(event) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if replaced() {
            break;
        }
        finished |= handle_event(&app, &thread_id, &cwd, &event);
    }

    // The process has closed its output: the turn is over, one way or another.
    let between = Between::new(&thread_id);
    let run = {
        let mut runs = state.runs.lock().unwrap();
        if runs.get(&thread_id).is_some_and(|run| run.child.id() != pid) { None } else { Some(runs.remove(&thread_id)) }
    };
    // Taken over: the process that carries the thread now says how it ends.
    let Some(run) = run else {
        let _ = errors.join();
        return;
    };
    let (stopped, options, recount, new_session) = run.map_or((false, RunOptions::default(), None, None), |mut run| {
        let _ = run.child.wait();
        crate::strays::ended(run.child.id());
        (run.stopped, run.options, run.recount.then_some(run.compacted_from), run.new_session)
    });
    // Ended before Claude Code wrote a word of the new session down, the session never was: there
    // is nothing to carry on by its id.
    let never_was = new_session.filter(|session| (stopped || !finished) && context::claude_record(session).is_none());
    let errors = errors.join().unwrap_or_default();
    let errors: String = errors.trim().chars().take(600).collect();
    // The run's browser went with it. What it wrote for the agent can go too.
    state.browser.forget(&thread_id);

    let session = state.store.lock().unwrap().data.threads.iter().find(|thread| thread.id == thread_id).and_then(|thread| thread.session_id.clone());
    let goal_seen = goal_seen(&app, &thread_id, session.as_deref(), false);

    // Follow-ups that never reached the agent, and the session they continue.
    let mut next = None;
    update_thread(&app, &thread_id, true, |thread| {
        // Pressed while the end was being written down.
        let stopped = stopped || between.stopped();
        if never_was.is_some() && thread.session_id == never_was {
            thread.session_id = None;
        }
        expire_approvals(thread);
        for item in &mut thread.items {
            if let Item::Tool { state, .. } = item {
                if *state == ToolState::Running {
                    *state = ToolState::Error;
                }
            }
        }
        thread.background_gone(now_ms());
        thread.compacting = None;
        if stopped {
            thread.status = Status::Idle;
            thread.notice(STOPPED);
        } else if !finished {
            thread.status = Status::Failed;
            thread.notice(if errors.is_empty() {
                "Claude Code stopped before it replied.".to_string()
            } else {
                errors
            });
        } else if thread.status != Status::Failed {
            thread.status = Status::Idle;
        }
        // A goal still at work when the process goes was cut off with it. One that was met may be
        // said to be only now, with the record written to its end.
        let end = if stopped { GoalEnd::Stopped } else if thread.status == Status::Failed { GoalEnd::Failed } else { GoalEnd::Clean };
        goal_settled(thread, Some(goal_seen.unwrap_or_default()), end);
        // A message sent just as the run was ending never reached the agent.
        // After a turn that went well it starts the next one; otherwise it is
        // kept, marked as not sent. What waited as Stop was pressed was put aside then (`stop`),
        // so a message found here after a stop was sent since, and says how to go on.
        let waiting = thread.settle_follow_ups(thread.status == Status::Idle);
        if !waiting.is_empty() {
            if stopped {
                thread.stop_over();
                thread.goes_on();
                let now = now_ms();
                if let Some(lead) = thread.team.as_mut() {
                    lead.held = false;
                }
                if let Some(asked) = thread.asked.as_mut() {
                    (asked.since, asked.stopped) = (now, None);
                }
            }
            thread.status = Status::Working;
            next = Some((waiting, thread.session_id.clone()));
        }
        thread.last_active_at = now_ms();
    });

    // Held on to only while the next turn is being started.
    let between = next.is_some().then(|| between);

    // Compacted, and no reply has counted it since: Claude Code says how full it is now.
    if let Some(before) = recount {
        recount_after_compacting(&app, &thread_id, &cwd, before);
    }

    if let Some((waiting, resume)) = next {
        let messages = waiting
            .into_iter()
            .map(|(id, text)| Message {
                attachments: attach::load(&state.attachments, &id).unwrap_or_default(),
                id,
                text,
            })
            .collect();
        let args = StartArgs {
            thread_id: thread_id.clone(),
            cwd,
            messages,
            resume,
            fork: false,
            fork_at: None,
            options,
        };
        if let Err(err) = start(&app, args) {
            update_thread(&app, &thread_id, true, |thread| {
                thread.status = Status::Failed;
                thread.notice(err);
                thread.settle_follow_ups(false);
            });
        }
        // Pressed while the next turn was being started.
        if let Some(between) = between {
            between.over(&app);
        }
    }
}

/// Applies one event to the thread. Returns true once the turn's result has arrived.
fn handle_event<R: Runtime>(app: &AppHandle<R>, thread_id: &str, cwd: &str, event: &Value) -> bool {
    // Events from helper agents carry a parent id; only the main agent is shown.
    let from_helper = !event["parent_tool_use_id"].is_null();
    // What Claude Code says again after shortening the conversation is in the thread already.
    if matches!(event["type"].as_str(), Some("assistant" | "user")) {
        let again = event["uuid"].as_str().is_some_and(|entry| {
            app.state::<AppState>().runs.lock().unwrap().get(thread_id).is_some_and(|run| run.kept.contains(entry))
        });
        if again {
            return false;
        }
    }
    // What the agent says, and what its steps return, are entries in Claude Code's own
    // record of the session. The last one before a turn's result is where the turn ended.
    if !from_helper && matches!(event["type"].as_str(), Some("assistant" | "user")) {
        if let Some(entry) = event["uuid"].as_str() {
            if let Some(run) = app.state::<AppState>().runs.lock().unwrap().get_mut(thread_id) {
                run.last_entry = Some(entry.to_string());
            }
        }
    }
    if event["type"] == "system" {
        notice_background(app, thread_id, event);
    }
    match event["type"].as_str().unwrap_or_default() {
        "system" if event["subtype"] == "init" => {
            let session = event["session_id"].as_str();
            let model = event["model"].as_str();
            // The model's window, when a turn on it has said it for any thread: the turn's own result says it again.
            let window = model.and_then(|model| context::window_for(app, "claude", model));
            if session.is_some() || model.is_some() {
                update_thread(app, thread_id, true, |thread| {
                    if let Some(session) = session {
                        thread.session_id = Some(session.to_string());
                    }
                    let changed = model.is_some_and(|model| thread.model.as_deref() != Some(model));
                    if let Some(model) = model {
                        thread.model = Some(model.to_string());
                    }
                    if let Some(window) = window {
                        context::claude_window_known(thread, window, changed);
                    }
                });
            }
        }
        // The reply's words as they are written.
        "stream_event" if !from_helper => {
            let shown = app.state::<AppState>().runs.lock().unwrap().get_mut(thread_id).and_then(|run| run.writing.on(&event["event"], Instant::now()));
            // A reply's last event before its end says what it wrote.
            if event["event"]["type"] == "message_delta" {
                goal_spends(app, thread_id, event["event"]["usage"]["output_tokens"].as_u64().unwrap_or(0));
            }
            if let Some(shown) = shown {
                update_thread(app, thread_id, false, |thread| {
                    match shown {
                        Shown::Words(id, words) => show_words(thread, id, words),
                        Shown::Thought { item, text, ms } => show_thought(thread, item, text, ms, false),
                    }
                    thread.last_active_at = now_ms();
                });
            }
        }
        "assistant" if !from_helper => {
            let Some(blocks) = event["message"]["content"].as_array() else {
                return false;
            };
            let said = summaries(app, thread_id, cwd, blocks);
            // The items its text and thinking were shown as while they were written, block by
            // block, and how long each thinking took.
            let message = event["message"]["id"].as_str().unwrap_or_default();
            let written: Vec<Option<(String, Option<u64>)>> = {
                let state = app.state::<AppState>();
                let mut runs = state.runs.lock().unwrap();
                let mut writing = runs.get_mut(thread_id).map(|run| &mut run.writing);
                let now = Instant::now();
                blocks
                    .iter()
                    .map(|block| match block["type"].as_str() {
                        Some(kind @ ("text" | "thinking")) => writing.as_mut().and_then(|w| w.written(message, kind == "thinking", now)),
                        _ => None,
                    })
                    .collect()
            };
            // How full the context is: all that this reply's request read.
            let used = context::claude_used(&event["message"]["usage"]);
            // What each step runs, should it be left running in the background.
            let commands: Vec<(String, String)> = blocks
                .iter()
                .filter(|block| block["type"] == "tool_use")
                .filter_map(|block| Some((block["id"].as_str()?.to_string(), block["input"]["command"].as_str()?.trim().chars().take(COMMAND_AT_MOST).collect())))
                .collect();
            if used.is_some() || !commands.is_empty() {
                if let Some(run) = app.state::<AppState>().runs.lock().unwrap().get_mut(thread_id) {
                    run.commands.extend(commands);
                    if used.is_some() {
                        run.recount = false;
                        if let Some(model) = event["message"]["model"].as_str() {
                            run.said_model = Some(model.to_string());
                        }
                    }
                }
            }
            update_thread(app, thread_id, false, |thread| {
                if let Some(used) = used {
                    thread.tokens.get_or_insert_with(Tokens::default).context = used;
                }
                for ((block, summary), written) in blocks.iter().zip(said).zip(written) {
                    match block["type"].as_str() {
                        // Thinking that comes with words, in the item it streamed into. Thinking
                        // without words (a signature alone) is not shown.
                        Some("thinking") => {
                            let text = block["thinking"].as_str().unwrap_or_default().trim();
                            if !text.is_empty() {
                                let (id, ms) = match written {
                                    Some((id, ms)) => (id, ms),
                                    None => (new_id(), thought_ms(thread)),
                                };
                                show_thought(thread, id, text.to_string(), ms, false);
                            }
                        }
                        // Thinking kept from Ruddy: shown that it happened, never its data.
                        Some("redacted_thinking") => {
                            let ms = thought_ms(thread);
                            show_thought(thread, new_id(), String::new(), ms, true);
                        }
                        Some("text") => {
                            let text = block["text"].as_str().unwrap_or_default().trim();
                            if !text.is_empty() {
                                show_words(thread, written.map_or_else(new_id, |(id, _)| id), text.to_string());
                            }
                        }
                        // The agent's task list, as a checklist: one a turn, kept up to date where it is.
                        Some("tool_use") if block["name"] == "TodoWrite" && !claude_todos(&block["input"]).is_empty() => {
                            show_checklist(thread, claude_todos(&block["input"]));
                        }
                        Some("tool_use") => {
                            let name = block["name"].as_str().unwrap_or("tool");
                            thread.items.push(Item::Tool {
                                id: block["id"].as_str().map_or_else(new_id, str::to_string),
                                at: now_ms(),
                                name: name.to_string(),
                                summary,
                                state: ToolState::Running,
                                pictures: Vec::new(),
                                sent_files: None,
                                page: page_written(name, &block["input"], cwd),
                                app: None,
                                run: block["input"]["command"].as_str().filter(|_| name == "Bash").map(Ran::new),
                                marks: None,
                            });
                            // What the artifacts connector is sent may name the artifact (`publish_version`'s title).
                            if pane::is_connector(name) {
                                pane::remember_title(&block["input"]);
                            }
                        }
                        // A step a server runs: Anthropic's web search, fetch or code sandbox, or a
                        // tool of an MCP server the model reaches itself. Nothing here approves it,
                        // and its answer comes in the same message.
                        Some("server_tool_use" | "mcp_tool_use") => {
                            thread.items.push(Item::Tool {
                                id: block["id"].as_str().map_or_else(new_id, str::to_string),
                                at: now_ms(),
                                name: details::server_tool_name(block),
                                summary,
                                state: ToolState::Running,
                                pictures: Vec::new(),
                                sent_files: None,
                                page: None,
                                app: None,
                                run: None,
                                marks: None,
                            });
                        }
                        _ => {
                            if let Some((step, failed)) = details::server_result(block) {
                                for item in &mut thread.items {
                                    if let Item::Tool { id, state, .. } = item
                                        && id == step
                                    {
                                        *state = if failed { ToolState::Error } else { ToolState::Ok };
                                    }
                                }
                            }
                        }
                    }
                }
                thread.last_active_at = now_ms();
            });
        }
        // A helper's steps are not the thread's own: they are counted on the step that started it,
        // and shown when that step is opened (`details.rs`).
        "assistant" => {
            let (Some(parent), Some(blocks)) = (event["parent_tool_use_id"].as_str(), event["message"]["content"].as_array()) else {
                return false;
            };
            let more = blocks.iter().filter(|block| block["type"] == "tool_use" || details::is_server_use(block)).count() as u32;
            if more > 0 {
                update_thread(app, thread_id, false, |thread| {
                    for item in &mut thread.items {
                        if let Item::Tool { id, marks, .. } = item
                            && id == parent
                        {
                            let marks = marks.get_or_insert_with(Marks::default);
                            marks.steps = Some(marks.steps.unwrap_or(0) + more);
                        }
                    }
                });
            }
        }
        "user" if !from_helper => {
            // Tool results come back as user messages, with any pictures the step returned.
            let results = pictures::results(event);
            let published = pane::published(event);
            let connector = pane::connector_said(event);
            if !results.is_empty() {
                let receipt = sent_files::receipt(event, results.len());
                // The pictures are written first, so the store is not held while they are.
                let app_state = app.state::<AppState>();
                let folder = app_state.pictures.clone();
                let results: Vec<_> = results
                    .into_iter()
                    .map(|result| {
                        let shot = app_state.runs.lock().unwrap().get_mut(thread_id).is_some_and(|run| run.shots.remove(result.step));
                        let mut kept = pictures::keep(&folder, thread_id, result.step, &result.images);
                        // A screenshot the agent gave a file name comes back as a link to the
                        // saved file, without the picture. It shows on the step all the same.
                        if kept.is_empty() && shot && !result.failed {
                            let saved = app_state.browser.saved_pictures(thread_id, cwd, &result.texts);
                            kept = pictures::keep_files(&folder, thread_id, result.step, &saved);
                        }
                        (result, kept)
                    })
                    .collect();
                // What the commands printed is kept apart, also before the store is held.
                let commands = running_commands(app, thread_id);
                // A command left in the background has not ended: its own card follows it, not this one.
                let left_running = event["tool_use_result"]["backgroundTaskId"].is_string();
                // A command Stop cut off returns what Claude Code tells the agent of it, which it never printed.
                let stopped = app_state.runs.lock().unwrap().get(thread_id).is_some_and(|run| run.stopped);
                let ran: Vec<_> = results
                    .iter()
                    .filter(|(result, _)| commands.contains(result.step) && !left_running && !(stopped && result.failed))
                    .map(|(result, _)| {
                        let printed = printed(event, result);
                        let kept = outputs::keep(&app_state.outputs, thread_id, result.step, &printed.output);
                        (result.step.to_string(), printed, kept)
                    })
                    .collect();
                // What the step did, counted for its line. Claude Code reports one step's result per message.
                let counted = (results.len() == 1).then(|| results[0].0.step.to_string());
                update_thread(app, thread_id, false, |thread| {
                    if let Some(step) = &counted {
                        for item in &mut thread.items {
                            if let Item::Tool { id, name, marks, .. } = item
                                && id == step
                                && let Some(made) = details::marks(name, &event["tool_use_result"])
                            {
                                *marks = Some(made);
                            }
                        }
                    }
                    for (step, printed, kept) in &ran {
                        outputs::ended(&mut thread.items, step, printed, *kept);
                    }
                    if left_running {
                        for item in &mut thread.items {
                            if let Item::Tool { id, run, .. } = item
                                && results.iter().any(|(result, _)| result.step == id)
                            {
                                *run = None;
                            }
                        }
                    }
                    for item in &mut thread.items {
                        if let Item::Tool { id, name, summary, state, pictures, sent_files, page, .. } = item {
                            if let Some((result, kept)) = results.iter().find(|(result, _)| result.step == id) {
                                *state = if result.failed { ToolState::Error } else { ToolState::Ok };
                                if !kept.is_empty() {
                                    *pictures = kept.clone();
                                }
                                if name == sent_files::TOOL && sent_files.is_none()
                                    && let Some(paths) = sent_files::delivered(receipt, result)
                                {
                                    sent_files::keep(summary, sent_files, paths);
                                }
                            }
                            // Only the Artifact tool publishes; another tool's result may merely mention a page.
                            if let Some((_, made)) = published.as_ref().filter(|(step, _)| name == "Artifact" && step == id) {
                                if let Page::Artifact { title: Some(title), .. } = made {
                                    // "Published docs/page.html" becomes "Published Remote P2P explainer".
                                    let verb = summary.split(' ').next().unwrap_or("Published").to_string();
                                    *summary = format!("{verb} {title}");
                                }
                                *page = Some(made.clone());
                            }
                            // The artifacts connector publishes too, and answers in JSON of its own.
                            if let Some((_, said)) = connector.as_ref().filter(|(step, _)| pane::is_connector(name.as_str()) && step == id) {
                                pane::remember_title(said);
                                if let Some((made, again)) = pane::connector_page(said).filter(|_| pane::connector_publishes(name.as_str())) {
                                    let verb = if again { "Updated" } else { "Published" };
                                    let named = match &made {
                                        Page::Artifact { title: Some(title), .. } => title.clone(),
                                        _ => "an artifact".to_string(),
                                    };
                                    *summary = format!("{verb} {named}");
                                    *page = Some(made);
                                }
                            }
                        }
                    }
                });
            }
        }
        // Claude Code says it made the window it compacts in smaller (Claude's app shows it).
        "system" if event["subtype"] == "informational" && event["tag"] == "auto_compact_window" => {
            if let Some(text) = event["content"].as_str().filter(|text| !text.trim().is_empty()) {
                update_thread(app, thread_id, true, |thread| context::claude_told(thread, text));
            }
        }
        // Claude Code says when it begins to compact the conversation, and when it is done or has
        // given it up. A message sent meanwhile waits for it (`dispatch_as`): one taken at once
        // makes Claude Code give the compacting up.
        "system" if event["subtype"] == "status" => {
            let compacting = event["status"] == "compacting";
            let was = {
                let state = app.state::<AppState>();
                let store = state.store.lock().unwrap();
                store.data.threads.iter().find(|thread| thread.id == thread_id).map(|thread| thread.compacting.is_some())
            };
            if was.is_some_and(|was| was != compacting) {
                let since = now_ms();
                update_thread(app, thread_id, true, |thread| thread.compacting = compacting.then_some(since));
            }
        }
        // The conversation was shortened (`/compact`, or by itself when it grew too long).
        "system" if event["subtype"] == "compact_boundary" => {
            let about = &event["compact_metadata"];
            if let Some(run) = app.state::<AppState>().runs.lock().unwrap().get_mut(thread_id) {
                run.kept.extend(kept_entries(about));
                run.recount = true;
                run.compacted_from = about["pre_tokens"].as_u64();
            }
            let note = compact_note(about);
            update_thread(app, thread_id, true, |thread| {
                thread.notice(note);
                // How full it is now comes with the next reply, or from Claude Code at the turn's end.
                if let Some(count) = thread.tokens.as_mut() {
                    count.context = 0;
                }
            });
        }
        // The answer to a question asked on the side goes to whoever asked it.
        "control_response" => {
            let id = event["response"]["request_id"].as_str().unwrap_or_default();
            if id.starts_with("phone-off-") {
                return false;
            }
            if id.starts_with(PHONE) {
                phone_answered(app, thread_id, answer_of(event));
                return false;
            }
            if id.starts_with(MARK) {
                let said = answer_of(event).ok();
                if let Some((count, said)) = said.as_ref().and_then(|said| context::from_claude_report(said).map(|count| (count, said))) {
                    let source = said["autocompactSource"].as_str();
                    // Compacted, and no reply has counted it since: this is how full it is now. A
                    // process that waits on work it left in the background may not go for a long while.
                    let compacted = app.state::<AppState>().runs.lock().unwrap().get_mut(thread_id).filter(|run| run.recount).map(|run| {
                        run.recount = false;
                        run.compacted_from
                    });
                    update_thread(app, thread_id, true, |thread| {
                        context::claude_said(thread, &count, source);
                        if let Some(before) = compacted {
                            counted_after_compacting(thread, before, &count);
                        }
                    });
                }
                return false;
            }
            let asked = app.state::<AppState>().runs.lock().unwrap().get_mut(thread_id).and_then(|run| run.asks.remove(id));
            if let Some(asked) = asked {
                let _ = asked.send(answer_of(event));
            } else if let Some((id, answer)) = side_answer(event) {
                let waiting = app.state::<AppState>().runs.lock().unwrap().get_mut(thread_id).and_then(|run| run.sides.remove(&id));
                if let Some(waiting) = waiting {
                    let _ = waiting.send(answer);
                }
            }
        }
        // Whether claude.ai has the session, as Claude Code connects to it and loses it.
        "system" if event["subtype"] == "bridge_state" => {
            let reached = event["state"] == "connected";
            let changed = app.state::<AppState>().runs.lock().unwrap().get_mut(thread_id).filter(|run| run.reached != reached).map(|run| run.reached = reached);
            if changed.is_some() {
                crate::phone::tell(app);
            }
        }
        "control_request" => handle_request(app, thread_id, cwd, event),
        // A request Ruddy was asked that is no longer open: the phone, asked too, answered first.
        "control_cancel_request" => {
            let id = event["request_id"].as_str().unwrap_or_default().to_string();
            let taken = app.state::<AppState>().runs.lock().unwrap().get_mut(thread_id).and_then(|run| {
                run.pending.remove(&id)?;
                Some((run.phone, !run.pending.is_empty()))
            });
            if let Some((phone, waiting)) = taken {
                let now = if phone { ApprovalState::Elsewhere } else { ApprovalState::Expired };
                update_thread(app, thread_id, true, |thread| {
                    for item in &mut thread.items {
                        if let Item::Approval { id: asked, state, .. } = item {
                            if *asked == id && *state == ApprovalState::Pending {
                                *state = now;
                            }
                        }
                    }
                    if thread.status == Status::Waiting && !waiting {
                        thread.status = Status::Working;
                    }
                });
            }
        }
        "command_lifecycle" => {
            let uuid = event["command_uuid"].as_str().unwrap_or_default();
            let started = event["state"] == "started";
            let cancelled = event["state"] == "cancelled";
            let state = app.state::<AppState>();
            // A message Ruddy never wrote, which a process carried to claude.ai begins: the phone's.
            let outside = state.runs.lock().unwrap().get(thread_id).is_some_and(|run| {
                started && run.phone && !uuid.is_empty() && !run.unread.contains_key(uuid) && !run.cuts.contains(uuid)
            });
            if outside {
                from_phone(app, thread_id, uuid);
            }
            let read = state.runs.lock().unwrap().get_mut(thread_id).and_then(|run| {
                run.reports_reads = true;
                // The turn that begins now is the message's.
                if started {
                    run.between_turns = false;
                    run.idle_since = None;
                }
                // The turn under way is given up for a message that was sent to be taken at once.
                run.gave_way |= cancelled && !run.cuts.is_empty();
                if started && run.stopped {
                    // The turn it begins is not carried out: the message stays one never read.
                    None
                } else if started {
                    let cut = run.cuts.remove(uuid) && std::mem::take(&mut run.gave_way);
                    // A step was left running in the background so that it could be read.
                    let left = run.hurried.remove(uuid) && std::mem::take(&mut run.stepped_aside);
                    run.unread.remove(uuid).map(|item| (item, cut, left))
                } else {
                    None
                }
            });
            if let Some((item, cut, left)) = read {
                let options = state.runs.lock().unwrap().get(thread_id).map(|run| run.options.clone()).unwrap_or_default();
                update_thread(app, thread_id, true, |thread| {
                    // What goes before it ends on a line that says why it stops where it does.
                    if left {
                        thread.notice(LEFT_RUNNING);
                    } else if cut {
                        thread.notice(CUT_SHORT);
                    }
                    thread.mark_read(&item);
                    if let Some(asked) = goal_in_message(thread, &item) {
                        goal_begins(thread, asked, &options);
                    }
                });
            }
        }
        "result" => {
            let failed = event["is_error"].as_bool().unwrap_or(false);
            let session = event["session_id"].as_str();
            let message = result_error(event);
            // Fast mode was asked for and could not be had.
            let fast_off = (event["fast_mode_state"] == "disabled")
                .then(|| event["fast_mode_disabled_reason"].as_str().map(str::trim).filter(|reason| !reason.is_empty()))
                .flatten()
                .map(|reason| format!("Fast mode is off: {reason}"));
            let (ended_at, said_model, giving_way, fast_asked) = app
                .state::<AppState>()
                .runs
                .lock()
                .unwrap()
                .get(thread_id)
                .map(|run| (run.last_entry.clone(), run.said_model.clone(), !run.cuts.is_empty(), run.options.speed.as_deref() == Some("fast")))
                .unwrap_or_default();
            let fast_off = fast_off.filter(|_| fast_asked);
            let stopped = app.state::<AppState>().runs.lock().unwrap().get(thread_id).is_some_and(|run| run.stopped);
            // The turn was given up for a message sent to be taken at once, which Claude Code takes
            // up next (its result comes first). Whatever this result says, the thread is still at
            // work and the agent's input stays open. Not once Stop was pressed: no message is
            // taken up any more.
            let giving_way = giving_way && !stopped;
            // A turn Stop gave up ends in an error by Claude Code's word, and in "Stopped." by Ruddy's.
            // It is no place to cut a fork after: the step it was on has no answer in the record.
            let cut_off = failed && stopped;
            let failed = failed && !giving_way && !stopped;
            // The session it was to carry on is not there any more.
            let lost = failed && (event["startup_failure_reason"] == "resume_target_not_found" || message.as_deref().is_some_and(retention::session_is_gone));
            // The window of the model the turn ran on.
            let window = context::claude_window(event, said_model.as_deref());
            // Where the goal stands, which only the session's record says. A turn given up for a
            // message leaves the goal at work: Claude Code goes on with it after the message.
            let goal_seen = if giving_way { None } else { goal_seen(app, thread_id, session, !failed && !stopped) };
            let wrote = event["usage"]["output_tokens"].as_u64().unwrap_or(0);
            update_thread(app, thread_id, true, |thread| {
                // Whatever it compacted is done or given up by its turn's end.
                thread.compacting = None;
                if let Some(session) = session.filter(|_| !lost) {
                    thread.session_id = Some(session.to_string());
                }
                thread.marks.session_lost |= lost;
                if let Some(window) = window {
                    context::claude_window_known(thread, window, false);
                }
                // Once a turn: each result of a run says it again.
                let turn = thread.items.iter().rposition(|item| matches!(item, Item::User { .. })).map_or(0, |at| at + 1);
                if let Some(fast_off) = fast_off.filter(|off| !thread.items[turn..].iter().any(|item| matches!(item, Item::Notice { text, .. } if text == off))) {
                    thread.notice(fast_off);
                }
                if failed {
                    thread.status = Status::Failed;
                    thread.notice(message.unwrap_or_else(|| "Claude Code reported an error.".to_string()));
                } else if ended_at.is_some() && !cut_off {
                    // A turn that ended well is one a later fork can be cut after.
                    thread.leaf = ended_at;
                }
                if !giving_way {
                    if let Some(goal) = thread.goal.as_mut().filter(|goal| goal.state == GoalState::Active && goal.tokens == 0) {
                        goal.tokens = wrote;
                    }
                    goal_settled(thread, goal_seen, if stopped { GoalEnd::Stopped } else if failed { GoalEnd::Failed } else { GoalEnd::Clean });
                }
            });
            // Closing stdin tells the process there is nothing more to do. While
            // the agent has follow-ups it has not started on, it stays open: the
            // agent answers them as a turn of their own once this one is done.
            let state = app.state::<AppState>();
            let mut left = Vec::new();
            let mut over = false;
            let mut kept = false;
            if let Some(run) = state.runs.lock().unwrap().get_mut(thread_id) {
                // Where it compacts now, asked before its input closes: it answers before it goes.
                if !failed && !stopped {
                    let _ = write_line(run, &request(&format!("{MARK}{}", new_id()), &json!({ "subtype": "get_context_usage" })));
                }
                // What it left running in the background keeps the process there: a message sent
                // meanwhile goes to it, and is taken at once.
                let waits = !failed && !stopped && !run.background.is_empty();
                // So does the phone, which reaches the thread only while the process is there.
                kept = !failed && !stopped && run.phone && crate::phone::claude_on();
                if !giving_way && !waits && !kept && (failed || stopped || !run.reports_reads || run.unread.is_empty()) {
                    run.stdin = None;
                }
                // Left to itself Claude Code would go on with the messages it was handed, and would
                // wait on what runs in the background. What it did is in its record by now.
                if stopped && !(run.unread.is_empty() && run.background.is_empty()) {
                    end_run(run);
                }
                run.between_turns = true;
                if kept && !waits {
                    over = !giving_way && run.unread.is_empty();
                    run.idle_since = Some(Instant::now());
                }
                if waits {
                    left = run
                        .background
                        .iter()
                        .map(|(task, work)| (task.clone(), work.clone(), work.step.as_ref().and_then(|step| run.commands.get(step).cloned())))
                        .collect();
                    left.sort_by_key(|(_, work, _)| work.since);
                    // Unless a message waits to be taken next, the turn is over: only the work goes on.
                    over = !giving_way && run.unread.is_empty();
                }
                run.commands.clear();
                run.waited.clear();
            }
            if !left.is_empty() || kept {
                left_running(app, thread_id, left, over);
            }
            if kept {
                keep_few(&state, thread_id);
            }
            return true;
        }
        // What Claude Code says of the run as it goes: usage limits, retries, steps it refused.
        "system" | "rate_limit_event" if !from_helper => {
            if let Some(text) = status_notice(event) {
                let retry = event["subtype"] == "api_retry";
                update_thread(app, thread_id, true, |thread| {
                    if let Some(why) = goal_given_up(&text)
                        && let Some(goal) = thread.goal.as_mut().filter(|goal| goal.state == GoalState::Active)
                    {
                        goal.state = GoalState::Stuck;
                        goal.note = Some(why);
                        goal.secs = now_ms().saturating_sub(goal.since) / 1000;
                    }
                    // One line for a run of retries, saying the latest.
                    if retry
                        && let Some(Item::Notice { text: was, .. }) = thread.items.last_mut()
                        && was.starts_with(RETRYING)
                    {
                        *was = text;
                        return;
                    }
                    thread.notice(text);
                });
            }
        }
        _ => {}
    }
    false
}

/// The words after `/goal` that end a goal, as Claude Code reads them.
const GOAL_ENDS: [&str; 6] = ["clear", "stop", "off", "reset", "none", "cancel"];

/// What a message asks of the thread's goal.
#[derive(Debug, Clone, PartialEq, Eq)]
enum GoalAsk {
    Set(String),
    Clear,
}

/// Reads `/goal <what must be true>` and `/goal clear`. Claude Code takes either only as a whole
/// message. `/goal` alone asks how the goal stands, and changes nothing.
fn goal_command(text: &str) -> Option<GoalAsk> {
    let goal = text.trim().strip_prefix("/goal").filter(|rest| rest.starts_with(char::is_whitespace)).map(str::trim).filter(|goal| !goal.is_empty())?;
    Some(if GOAL_ENDS.contains(&goal.to_lowercase().as_str()) { GoalAsk::Clear } else { GoalAsk::Set(goal.to_string()) })
}

/// What a message in the thread asks of its goal.
fn goal_in_message(thread: &Thread, message: &str) -> Option<GoalAsk> {
    thread.items.iter().find_map(|item| match item {
        Item::User { id, text, attachments, .. } if id == message && attachments.is_empty() => goal_command(text),
        _ => None,
    })
}

/// The turn that begins is a goal's, or ends one. Claude Code can say so of a message Ruddy has
/// already taken for it: the goal is then left as it is.
fn goal_begins(thread: &mut Thread, asked: GoalAsk, options: &RunOptions) {
    match asked {
        GoalAsk::Clear => thread.goal = None,
        GoalAsk::Set(text) if thread.goal.as_ref().is_some_and(|goal| goal.state == GoalState::Active && goal.text == text) => {}
        GoalAsk::Set(text) => {
            thread.goal = Some(Goal { text, state: GoalState::Active, since: now_ms(), tokens: 0, secs: 0, note: None, options: options.clone() });
        }
    }
}

/// The messages that start a turn were handed over: a goal among them, by itself, is the thread's now.
fn goal_asked<R: Runtime>(app: &AppHandle<R>, thread_id: &str, messages: &[Message], options: &RunOptions) {
    let [only] = messages else { return };
    if !only.attachments.is_empty() {
        return;
    }
    if let Some(asked) = goal_command(&only.text) {
        update_thread(app, thread_id, true, |thread| goal_begins(thread, asked, options));
    }
}

/// A reply in a goal's turn is written: what it took is counted to the goal.
fn goal_spends<R: Runtime>(app: &AppHandle<R>, thread_id: &str, wrote: u64) {
    let at_work = {
        let state = app.state::<AppState>();
        let store = state.store.lock().unwrap();
        store.data.threads.iter().any(|thread| thread.id == thread_id && thread.goal.as_ref().is_some_and(|goal| goal.state == GoalState::Active))
    };
    if at_work {
        update_thread(app, thread_id, false, |thread| {
            if let Some(goal) = thread.goal.as_mut() {
                goal.tokens += wrote;
                goal.secs = now_ms().saturating_sub(goal.since) / 1000;
            }
        });
    }
}

/// Where a goal stands by Claude Code's own record of the session.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct GoalSeen {
    met: bool,
    tokens: Option<u64>,
    secs: Option<u64>,
}

/// How much of a record's end is read for its goal. What says a goal is met is written as its turn ends.
const GOAL_WITHIN: u64 = 4 << 20;

/// How long a record may take to say that a goal is met, once the turn's result is out.
const GOAL_WRITTEN_WITHIN: Duration = Duration::from_millis(500);

/// The last word on a goal at the end of a record (Claude Code 2.1.354). Its events say nothing
/// of a goal, so this is the only place that does: a `goal_status` with `met`, set down as the
/// goal is set (`sentinel`, not met), found met, or cleared (`sentinel`, met).
fn goal_in_record(end: &str, goal: &str) -> Option<GoalSeen> {
    let last = end.lines().rev().filter(|line| line.contains("\"goal_status\"")).find_map(|line| {
        let entry = serde_json::from_str::<Value>(line).ok()?;
        (entry["attachment"]["type"] == "goal_status").then(|| entry["attachment"].clone())
    })?;
    if last["condition"].as_str().map(str::trim) != Some(goal.trim()) {
        return None;
    }
    Some(GoalSeen {
        met: last["met"] == true && last["sentinel"] != true,
        tokens: last["tokens"].as_u64(),
        secs: last["durationMs"].as_u64().map(|ms| ms / 1000),
    })
}

/// The last `GOAL_WITHIN` bytes of a file, as text.
fn end_of(path: &std::path::Path) -> Option<String> {
    let mut file = std::fs::File::open(path).ok()?;
    let from = file.metadata().ok()?.len().saturating_sub(GOAL_WITHIN);
    file.seek(SeekFrom::Start(from)).ok()?;
    let mut end = Vec::new();
    file.read_to_end(&mut end).ok()?;
    Some(String::from_utf8_lossy(&end).into_owned())
}

/// Where the thread's goal stands by the session's record, if it has a goal that is not met.
/// With `went_well` the record is given a moment to say that it is.
fn goal_seen<R: Runtime>(app: &AppHandle<R>, thread_id: &str, session: Option<&str>, went_well: bool) -> Option<GoalSeen> {
    let goal = {
        let state = app.state::<AppState>();
        let store = state.store.lock().unwrap();
        store.data.threads.iter().find(|thread| thread.id == thread_id)?.goal.clone().filter(|goal| goal.state != GoalState::Met)?
    };
    let record = context::claude_record(session?)?;
    let deadline = Instant::now() + GOAL_WRITTEN_WITHIN;
    loop {
        let seen = goal_in_record(&end_of(&record)?, &goal.text)?;
        if seen.met || !went_well || goal.state != GoalState::Active || Instant::now() >= deadline {
            return Some(seen);
        }
        thread::sleep(Duration::from_millis(50));
    }
}

/// How a turn ended, for its goal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GoalEnd {
    Clean,
    Failed,
    Stopped,
}

/// Where the thread's goal stands once a turn is over. The record's word goes first: a goal that
/// was paused can be met by the turns after it. Without one, a turn that ended well met its goal.
fn goal_settled(thread: &mut Thread, seen: Option<GoalSeen>, end: GoalEnd) {
    let limit = thread
        .items
        .iter()
        .rev()
        .take_while(|item| !matches!(item, Item::User { .. }))
        .any(|item| matches!(item, Item::Notice { text, .. } if text.starts_with("Reached the ") && text.contains("usage limit")));
    let Some(goal) = thread.goal.as_mut() else { return };
    let met = seen.as_ref().is_some_and(|seen| seen.met);
    if !met && goal.state != GoalState::Active {
        return;
    }
    let (state, note) = match end {
        _ if met => (GoalState::Met, None),
        GoalEnd::Stopped => (GoalState::Paused, Some("Stopped.")),
        GoalEnd::Failed if limit => (GoalState::Stuck, Some("Your Claude usage limit was reached.")),
        GoalEnd::Failed => (GoalState::Paused, Some("The turn failed.")),
        GoalEnd::Clean if seen.is_some() => (GoalState::Paused, Some("The turn ended before it was met.")),
        GoalEnd::Clean => (GoalState::Met, None),
    };
    goal.state = state;
    goal.note = note.map(str::to_string);
    goal.secs = seen.as_ref().filter(|seen| seen.met).and_then(|seen| seen.secs).unwrap_or_else(|| now_ms().saturating_sub(goal.since) / 1000);
    if let Some(tokens) = seen.filter(|seen| seen.met).and_then(|seen| seen.tokens) {
        goal.tokens = tokens;
    }
}

/// Why Claude Code will not go on with a goal, from a line it says of the run. These are the words
/// its terminal has for it ("Goal paused · the goal check timed out · send a message to continue").
fn goal_given_up(said: &str) -> Option<String> {
    if !said.starts_with("Goal paused") && !said.starts_with("Goal cleared after") {
        return None;
    }
    let why = said.split(['\u{b7}', '\u{2014}']).nth(1).map(str::trim).filter(|why| !why.is_empty());
    Some(match why {
        Some(why) => {
            let mut letters = why.chars();
            let first: String = letters.next().map(|letter| letter.to_uppercase().collect()).unwrap_or_default();
            format!("{first}{}.", letters.as_str().trim_end_matches('.'))
        }
        None => first_line(said, 160),
    })
}

/// Has Claude Code let its own goal for the session go. It keeps one that is not met, through a
/// stop and into the next process, where the next message would carry it on. No model is asked.
fn clear_in_claude<R: Runtime>(app: &AppHandle<R>, thread_id: &str, cwd: &str, session: &str) -> Result<(), String> {
    // A process that waits between turns takes it itself.
    {
        let state = app.state::<AppState>();
        let mut runs = state.runs.lock().unwrap();
        if let Some(run) = runs.get_mut(thread_id).filter(|run| !run.stopped && run.stdin.is_some()) {
            let (uuid, line) = clear_line();
            write_line(run, &line)?;
            // Known, so that it is not taken for a message from the phone. It is no item's.
            run.unread.insert(uuid, String::new());
            return Ok(());
        }
    }
    // One that was stopped is let go first: two would write the session at once.
    let gone_by = Instant::now() + Duration::from_secs(5);
    while app.state::<AppState>().runs.lock().unwrap().contains_key(thread_id) && Instant::now() < gone_by {
        thread::sleep(Duration::from_millis(40));
    }
    say_once(cwd, session, &clear_line().1)
}

fn clear_line() -> (String, Value) {
    user_line(&Message { id: String::new(), text: "/goal clear".into(), attachments: Vec::new() }, false)
}

/// For tests: what would have been said to a session, by session. No Claude Code is started.
#[cfg(test)]
static SAID_ONCE: std::sync::LazyLock<Mutex<HashMap<String, String>>> = std::sync::LazyLock::new(Default::default);

#[cfg(test)]
fn say_once(_cwd: &str, session: &str, line: &Value) -> Result<(), String> {
    if session.starts_with("refuses-") {
        return Err("Claude Code kept its goal for this session.".into());
    }
    SAID_ONCE.lock().unwrap().insert(session.to_string(), line["message"]["content"].to_string());
    Ok(())
}

/// Hands one command to a session with no run, in a process that takes it and goes.
#[cfg(not(test))]
fn say_once(cwd: &str, session: &str, line: &Value) -> Result<(), String> {
    let bin = agents::find_bin("claude").ok_or("Claude Code is not installed.")?;
    let mut child = crate::sys::command(bin)
        .current_dir(cwd)
        .args(["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--resume", session])
        .env("PATH", agents::child_path())
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|err| format!("Could not start Claude Code: {err}"))?;
    let told = child.stdin.take().ok_or("Could not connect to Claude Code.".to_string()).and_then(|mut stdin| {
        writeln!(stdin, "{line}").map_err(|err| format!("Could not reach Claude Code: {err}"))
    });
    let deadline = Instant::now() + ASKED_WITHIN;
    while told.is_ok() && Instant::now() < deadline {
        match child.try_wait() {
            Ok(None) => thread::sleep(Duration::from_millis(40)),
            Ok(Some(ended)) if ended.success() => return Ok(()),
            _ => return Err("Claude Code kept its goal for this session.".into()),
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    told.and(Err("Claude Code did not answer in time.".into()))
}

/// What the strip over the composer does to the thread's goal. A goal is worked towards in the
/// turn it is set in, so clearing one at work stops that turn, and carrying it on sets it again.
pub fn goal_do<R: Runtime>(app: &AppHandle<R>, thread_id: &str, action: &str) -> Result<(), String> {
    let (goal, project, cwd, session, working) = {
        let state = app.state::<AppState>();
        let store = state.store.lock().unwrap();
        let thread = store.data.threads.iter().find(|t| t.id == thread_id).ok_or("That thread is no longer there.")?;
        let cwd = store.data.projects.iter().find(|p| p.id == thread.project_id).map(|p| p.path.clone());
        (thread.goal.clone(), thread.project_id.clone(), cwd, thread.session_id.clone(), matches!(thread.status, Status::Working | Status::Waiting))
    };
    let goal = goal.ok_or("This thread has no goal.")?;
    match action {
        "goal-dismiss" | "goal-clear" => {
            let stops = action == "goal-clear" && working && goal.state == GoalState::Active;
            if stops {
                stop(app, thread_id);
            }
            // Claude Code lets go of it first: if it does not, the strip still shows the goal it keeps.
            // One that is met it has let go of already. In a turn that is not the goal's, it is let be.
            if let (Some(session), Some(cwd)) = (session, cwd)
                && goal.state != GoalState::Met
                && (stops || !working)
            {
                clear_in_claude(app, thread_id, &cwd, &session)?;
            }
            // Not one set meanwhile.
            update_thread(app, thread_id, true, |thread| thread.goal = thread.goal.take().filter(|now| now.since != goal.since));
            Ok(())
        }
        "goal-resume" => {
            if working {
                return Err("The agent is at work in this thread.".into());
            }
            let again = crate::Choice::Resume { thread_id: thread_id.to_string() };
            crate::dispatch_as(app, &project, &format!("/goal {}", goal.text), again, goal.options, Vec::new(), crate::How::default()).map(|_| ())
        }
        _ => Err("Ruddy does not know that.".into()),
    }
}

/// What a notice of a retry begins with.
const RETRYING: &str = "Retrying";

/// What went wrong, as a failed result says it: its words, the errors it lists, or why the
/// run could not start.
fn result_error(event: &Value) -> Option<String> {
    let nonempty = |text: &str| Some(text.trim().to_string()).filter(|text| !text.is_empty());
    if let Some(said) = event["result"].as_str().and_then(nonempty) {
        return Some(said);
    }
    let errors: Vec<String> = event["errors"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|error| error.as_str().or(error["message"].as_str()).and_then(nonempty))
        .collect();
    if !errors.is_empty() {
        return Some(errors.join("\n"));
    }
    let reason = &event["startup_failure_reason"];
    reason.as_str().or(reason["message"].as_str()).and_then(nonempty)
}

/// The first words an event carries, under the names Claude Code gives them.
fn said_in(event: &Value) -> Option<String> {
    ["message", "text", "content", "reason", "error"]
        .iter()
        .filter_map(|key| event[*key].as_str())
        .map(str::trim)
        .find(|text| !text.is_empty())
        .map(str::to_string)
}

/// How long until a time in seconds since 1970, as a few words.
fn until(at: u64) -> Option<String> {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
    let minutes = at.checked_sub(now)?.div_ceil(60);
    Some(match (minutes / 60, minutes % 60) {
        (0, minutes) => format!("in {minutes} min"),
        (hours, 0) => format!("in {hours} h"),
        (hours, minutes) => format!("in {hours} h {minutes} min"),
    })
}

/// A short line for the thread from what Claude Code says of the run as it goes. None for what
/// is not worth a line, or is shown elsewhere.
fn status_notice(event: &Value) -> Option<String> {
    if event["type"] == "rate_limit_event" {
        let info = &event["rate_limit_info"];
        let which = match info["rateLimitType"].as_str() {
            Some("five_hour") => "5-hour ",
            Some(kind) if kind.starts_with("seven_day") => "weekly ",
            _ => "",
        };
        let resets = info["resetsAt"].as_u64().and_then(until).map(|when| format!(", resets {when}")).unwrap_or_default();
        return match info["status"].as_str()? {
            "rejected" => Some(format!("Reached the {which}usage limit{resets}")),
            "allowed_warning" => {
                let used = info["utilization"].as_f64().map(|used| if used <= 1.0 { used * 100.0 } else { used });
                let used = used.map(|used| format!(" ({}% used)", used.round() as u64)).unwrap_or_default();
                Some(format!("Close to the {which}usage limit{used}{resets}"))
            }
            _ => None,
        };
    }
    match event["subtype"].as_str()? {
        "api_retry" => {
            let why = match (event["error_status"].as_u64(), event["error"].as_str().map(str::trim).filter(|error| !error.is_empty())) {
                (Some(status), _) => format!(" after error {status}"),
                (None, Some(error)) => format!(" after {error}"),
                (None, None) => String::new(),
            };
            let tries = match (event["attempt"].as_u64(), event["max_retries"].as_u64()) {
                (Some(attempt), Some(most)) => format!(" ({attempt} of {most})"),
                (Some(attempt), None) => format!(" ({attempt})"),
                _ => String::new(),
            };
            Some(format!("{RETRYING} the request{why}{tries}"))
        }
        "permission_denied" => {
            let tool = event["tool_name"].as_str().map(|tool| format!(": {tool}")).unwrap_or_default();
            let why = said_in(event).map(|why| format!(". {why}")).unwrap_or_default();
            Some(format!("Not allowed{tool}{why}"))
        }
        "session_writes_lost" => Some(said_in(event).map_or_else(|| "Part of this session could not be saved".to_string(), |why| format!("Part of this session could not be saved: {why}"))),
        "notification" => said_in(event),
        "model_refusal_fallback" => {
            let to = ["fallback_model", "to_model", "model"].iter().find_map(|key| event[*key].as_str()).map(|model| format!(", answered by {model}")).unwrap_or_default();
            Some(said_in(event).unwrap_or_else(|| format!("The model declined{to}")))
        }
        "model_refusal_no_fallback" => Some(said_in(event).unwrap_or_else(|| "The model declined to answer".to_string())),
        // Its window for compacting is shown on the context ring, not as a line.
        "informational" if event["tag"] != "auto_compact_window" => said_in(event),
        _ => None,
    }
}

/// The agent's task list (`TodoWrite`) as checklist steps. Empty when it holds none Ruddy can read.
fn claude_todos(input: &Value) -> Vec<Todo> {
    input["todos"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|todo| {
            let title = todo["content"].as_str().map(str::trim).filter(|title| !title.is_empty())?;
            let status = match todo["status"].as_str()? {
                "completed" => TodoState::Done,
                "in_progress" => TodoState::InProgress,
                "pending" => TodoState::Pending,
                _ => return None,
            };
            Some(Todo { title: title.to_string(), status })
        })
        .collect()
}

/// Puts the agent's checklist in the thread: the turn's first one after the message it answers,
/// later ones in its place.
pub(crate) fn show_checklist(thread: &mut Thread, steps: Vec<Todo>) {
    let turn = thread.items.iter().rposition(|item| matches!(item, Item::User { .. })).map_or(0, |at| at + 1);
    let kept = thread.items[turn..].iter_mut().rev().find_map(|item| match item {
        Item::Checklist { steps, .. } => Some(steps),
        _ => None,
    });
    match kept {
        Some(kept) => *kept = steps,
        None => thread.items.push(Item::Checklist { id: new_id(), at: now_ms(), steps }),
    }
    thread.last_active_at = now_ms();
}

/// A turn ended with work still running in the background: each piece gets a card under it, and
/// with `over` the thread is idle. A message that was queued for the turn's end is taken now, by
/// the process that waits, and the thread works on.
fn left_running<R: Runtime>(app: &AppHandle<R>, thread_id: &str, left: Vec<(String, Left, Option<String>)>, over: bool) {
    let now = now_ms();
    let mut queued = Vec::new();
    update_thread(app, thread_id, true, |thread| {
        for (task, work, command) in left {
            if !thread.has_background(&task) {
                let what = if work.what.trim().is_empty() { "A command".to_string() } else { work.what };
                thread.items.push(Item::Background { id: new_id(), at: now, task, what, command, since: work.since, state: BackgroundState::Running, ended_at: None });
            }
        }
        if over && thread.status == Status::Working {
            queued = thread.settle_follow_ups(true);
            if queued.is_empty() {
                thread.status = Status::Idle;
            }
        }
    });
    let attachments = app.state::<AppState>().attachments.clone();
    for (id, text) in queued {
        let message = Message { attachments: attach::load(&attachments, &id).unwrap_or_default(), id, text };
        if !follow_up(app, thread_id, &message, false, false) {
            update_thread(app, thread_id, true, |thread| {
                thread.settle_follow_ups(false);
                thread.status = Status::Idle;
            });
        }
    }
}

/// Claude Code answered the request that carries the session to claude.ai: the thread keeps the
/// remote session it was given, for the next process to take back.
fn phone_answered<R: Runtime>(app: &AppHandle<R>, thread_id: &str, answer: Result<Value, String>) {
    match answer {
        Ok(said) => {
            if let Some(run) = app.state::<AppState>().runs.lock().unwrap().get_mut(thread_id) {
                run.reached = true;
            }
            if let Some(session) = said["bridge_session_id"].as_str().filter(|session| session.starts_with("cse_")).map(str::to_string) {
                update_thread(app, thread_id, true, |thread| {
                    thread.phone.get_or_insert_with(Default::default).session = Some(session);
                });
            }
            crate::phone::claude_said(app, None);
            crate::phone::tell(app);
        }
        Err(why) => crate::phone::claude_said(app, Some(why)),
    }
}

/// A message from the phone begins a turn: it shows in the thread at once, and what it says
/// follows from Claude Code's record of the session, where it is kept under the same id.
fn from_phone<R: Runtime>(app: &AppHandle<R>, thread_id: &str, uuid: &str) {
    let mut session = None;
    crate::threads::unarchive(app, thread_id);
    update_thread(app, thread_id, true, |thread| {
        session = thread.session_id.clone();
        if !thread.items.iter().any(|item| matches!(item, Item::User { id, .. } if id == uuid)) {
            thread.items.push(Item::User {
                id: uuid.to_string(),
                at: now_ms(),
                text: String::new(),
                attachments: Vec::new(),
                follow_up: None,
                steered: false,
                after: None,
                turn_id: None,
                lead: None,
                by: Some("phone".into()),
                device: None,
                about: Vec::new(),
                team_note: Vec::new(),
                team_shown: Vec::new(),
            });
        }
        if matches!(thread.status, Status::Idle | Status::Failed) {
            thread.status = Status::Working;
        }
        thread.last_active_at = now_ms();
    });
    let Some(session) = session else { return };
    let app = app.clone();
    let thread_id = thread_id.to_string();
    let uuid = uuid.to_string();
    thread::spawn(move || {
        // Claude Code writes the entry as it begins on it: a moment is allowed for that.
        for _ in 0..25 {
            if let Some((text, platform)) = context::claude_record(&session).and_then(|record| phone_words(&record, &uuid)) {
                let device = crate::phone::device_named(&platform);
                update_thread(&app, &thread_id, true, |thread| {
                    for item in &mut thread.items {
                        if let Item::User { id, text: said, device: from, .. } = item {
                            if *id == uuid {
                                *said = text.clone();
                                *from = Some(device.clone());
                            }
                        }
                    }
                });
                return;
            }
            thread::sleep(Duration::from_millis(200));
        }
    });
}

/// What a message in Claude Code's record says, and the platform it was sent from.
fn phone_words(record: &std::path::Path, uuid: &str) -> Option<(String, String)> {
    let file = std::fs::File::open(record).ok()?;
    let needle = format!("\"uuid\":\"{uuid}\"");
    let line = BufReader::new(file).lines().map_while(Result::ok).filter(|line| line.contains(&needle)).find_map(|line| {
        let entry: Value = serde_json::from_str(&line).ok()?;
        (entry["type"] == "user" && entry["uuid"] == uuid).then_some(entry)
    })?;
    let content = &line["message"]["content"];
    let text = match content.as_str() {
        Some(text) => text.to_string(),
        None => content
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|part| match part["type"].as_str() {
                Some("text") => part["text"].as_str().map(str::to_string),
                Some("image") => Some("[picture]".to_string()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n"),
    };
    Some((text.trim().to_string(), line["clientPlatform"].as_str().unwrap_or_default().to_string()))
}

/// At most `KEPT_FOR_THE_PHONE` processes wait for the phone: the ones that have waited longest go.
fn keep_few(state: &AppState, now: &str) {
    let mut runs = state.runs.lock().unwrap();
    let mut waiting: Vec<(Instant, String)> = runs
        .iter()
        .filter(|(id, run)| {
            id.as_str() != now && run.phone && run.between_turns && run.stdin.is_some() && run.background.is_empty() && run.unread.is_empty() && run.cuts.is_empty()
        })
        .filter_map(|(id, run)| Some((run.idle_since?, id.clone())))
        .collect();
    waiting.sort();
    let extra = (waiting.len() + 1).saturating_sub(KEPT_FOR_THE_PHONE);
    for (_, id) in waiting.into_iter().take(extra) {
        if let Some(run) = runs.get_mut(&id) {
            run.stdin = None;
        }
    }
}

/// Claude Code threads the phone reaches now.
pub fn phone_reached<R: Runtime>(app: &AppHandle<R>) -> usize {
    app.state::<AppState>().runs.lock().unwrap().values().filter(|run| run.phone && run.reached && run.stdin.is_some()).count()
}

/// The phone was turned off for Claude Code: each session leaves claude.ai, and processes that
/// only waited for the phone go.
pub fn phone_off<R: Runtime>(app: &AppHandle<R>) {
    let state = app.state::<AppState>();
    for run in state.runs.lock().unwrap().values_mut().filter(|run| run.phone) {
        // Under an id of its own: its answer says nothing of the session.
        let _ = write_line(run, &request(&format!("phone-off-{}", new_id()), &json!({ "subtype": "remote_control", "enabled": false })));
        run.phone = false;
        run.reached = false;
        if run.between_turns && run.background.is_empty() && run.unread.is_empty() && run.cuts.is_empty() {
            run.stdin = None;
        }
    }
}

/// How Claude Code says a thing in the background ended.
fn ended_as(status: &Value) -> BackgroundState {
    match status.as_str() {
        Some("completed") => BackgroundState::Done,
        Some("failed") => BackgroundState::Failed,
        _ => BackgroundState::Stopped,
    }
}

/// Follows what the agent leaves running in the background, from Claude Code's events: true
/// when the event was about it. `waited` is what the agent waits on in a step: part of its
/// turn, not left behind, until it is left running after all (`leave_step_running`).
fn track_background(event: &Value, tasks: &mut HashMap<String, Left>, waited: &mut HashMap<String, Left>) -> bool {
    let id = || event["task_id"].as_str().map(str::to_string);
    let what = |of: &Value| of["description"].as_str().unwrap_or_default().trim().to_string();
    let step = || event["tool_use_id"].as_str().map(str::to_string);
    match event["subtype"].as_str() {
        Some("task_started") => {
            if let Some(id) = id().filter(|_| event["is_backgrounded"] == true) {
                let work = tasks.entry(id).or_insert_with(|| Left { since: now_ms(), ..Left::default() });
                work.step = step().or(work.step.take());
                if work.what.is_empty() {
                    work.what = what(event);
                }
            } else if let Some(id) = id().filter(|_| event["parent_task_id"].is_null() && event["owned_by_subagent"] != true) {
                // What a helper waits on in a step of its own is the helper's.
                waited.insert(id, Left { what: what(event), step: step(), since: now_ms() });
            }
        }
        Some("task_notification") => {
            if let Some(id) = id() {
                tasks.remove(&id);
                waited.remove(&id);
            }
        }
        // Claude Code's whole list of them. It comes before each one's start. One the agent
        // waited on till now keeps its step and its start.
        Some("background_tasks_changed") => {
            let listed = event["tasks"].as_array().cloned().unwrap_or_default();
            let mut now = HashMap::new();
            for task in &listed {
                let Some(id) = task["task_id"].as_str() else { continue };
                let work = tasks.remove(id).or_else(|| waited.remove(id)).unwrap_or_else(|| Left { what: what(task), since: now_ms(), ..Left::default() });
                now.insert(id.to_string(), work);
            }
            *tasks = now;
        }
        // A step the agent waited on is left running, or is over.
        Some("task_updated") => {
            let Some(id) = id() else { return false };
            let patch = &event["patch"];
            if patch["is_backgrounded"] == true {
                if let Some(work) = waited.remove(&id) {
                    tasks.entry(id).or_insert(work);
                    return true;
                }
            } else if patch["status"].is_string() && patch["status"] != "running" {
                waited.remove(&id);
            }
            return false;
        }
        _ => return false,
    }
    true
}

/// A system event, for what the run has left running in the background and whether a turn is under way.
fn notice_background<R: Runtime>(app: &AppHandle<R>, thread_id: &str, event: &Value) {
    // A turn Claude Code began with no message: it tells the agent what ended in the background.
    let mut own_turn = false;
    noted_background(app, thread_id, event, &mut own_turn);
    if event["subtype"] == "task_notification" {
        if let Some(task) = event["task_id"].as_str() {
            let state = ended_as(&event["status"]);
            update_thread(app, thread_id, true, |thread| thread.background_ended(task, state, now_ms()));
        }
    }
    if own_turn {
        update_thread(app, thread_id, true, |thread| {
            let now = now_ms();
            thread.items.push(Item::Woke { id: new_id(), at: now });
            if thread.status == Status::Idle {
                thread.status = Status::Working;
            }
            // A thread Ruddy asked for is at work again, and reports again once this turn is over.
            if let Some(asked) = thread.asked.as_mut() {
                asked.since = now;
            }
        });
    }
}

fn noted_background<R: Runtime>(app: &AppHandle<R>, thread_id: &str, event: &Value, own_turn: &mut bool) {
    let state = app.state::<AppState>();
    let mut runs = state.runs.lock().unwrap();
    let Some(run) = runs.get_mut(thread_id) else { return };
    if event["subtype"] == "init" {
        *own_turn = run.between_turns && !run.stopped;
        run.between_turns = false;
    }
    // A step went into the background at Ruddy's word, for a message that waits to be read.
    if event["subtype"] == "task_updated" && event["patch"]["is_backgrounded"] == true && !run.hurried.is_empty() {
        run.stepped_aside = true;
    }
    // All of it is over while the agent waited: Claude Code tells it in a turn it begins itself.
    // Should none begin, its input is closed, and it goes.
    if track_background(event, &mut run.background, &mut run.waited) && run.background.is_empty() && run.between_turns {
        let pid = run.child.id();
        let app = app.clone();
        let thread_id = thread_id.to_string();
        thread::spawn(move || {
            thread::sleep(QUIET_AFTER_BACKGROUND);
            let state = app.state::<AppState>();
            let mut runs = state.runs.lock().unwrap();
            if let Some(run) = runs.get_mut(&thread_id).filter(|run| run.child.id() == pid) {
                if run.between_turns && run.background.is_empty() && run.unread.is_empty() && run.cuts.is_empty() && !(run.phone && crate::phone::claude_on()) {
                    run.stdin = None;
                }
            }
        });
    }
}

/// Claude Code's request for a question on the side (`side.rs`), with the side chat's earlier
/// questions and answers, which it takes as `history`.
fn side_request(id: &str, question: &str, earlier: &[(String, String)]) -> Value {
    let mut request = json!({ "subtype": "side_question", "question": question });
    if !earlier.is_empty() {
        let history: Vec<Value> = earlier.iter().map(|(asked, said)| json!({ "question": asked, "response": said })).collect();
        request["history"] = Value::Array(history);
    }
    json!({ "type": "control_request", "request_id": id, "request": request })
}

/// The answer to a request, if this is one: the request's id, and what was said or why nothing was.
fn side_answer(event: &Value) -> Option<(String, Result<String, String>)> {
    let response = &event["response"];
    let id = response["request_id"].as_str()?.to_string();
    let said = |value: &Value| value.as_str().map(str::trim).filter(|said| !said.is_empty()).map(str::to_string);
    let answer = if response["subtype"] == "success" {
        said(&response["response"]["response"]).ok_or_else(|| "Claude Code had no answer.".to_string())
    } else {
        Err(said(&response["error"]).unwrap_or_else(|| "Claude Code could not answer.".to_string()))
    };
    Some((id, answer))
}

/// Asks the thread's Claude Code a question on the side. A run that is at work answers between
/// its steps and carries on; an idle thread is asked in a process started for the question.
/// Neither adds anything to the conversation.
pub fn side<R: Runtime>(
    app: &AppHandle<R>,
    thread_id: &str,
    cwd: &str,
    session: &str,
    model: Option<&str>,
    question: &str,
    earlier: &[(String, String)],
) -> Result<String, String> {
    let id = format!("side-{}", new_id());
    let waiting = {
        let state = app.state::<AppState>();
        let mut runs = state.runs.lock().unwrap();
        runs.get_mut(thread_id).filter(|run| !run.stopped && run.stdin.is_some()).and_then(|run| {
            write_line(run, &side_request(&id, question, earlier)).ok()?;
            let (tell, answer) = mpsc::channel();
            run.sides.insert(id.clone(), tell);
            Some(answer)
        })
    };
    if let Some(answer) = waiting {
        match answer.recv_timeout(crate::side::PATIENCE) {
            Ok(answer) => return answer,
            Err(mpsc::RecvTimeoutError::Timeout) => return Err("Claude Code did not answer in time.".into()),
            // The run ended before it answered. The thread is idle now, and is asked as one.
            Err(mpsc::RecvTimeoutError::Disconnected) => {}
        }
    }
    side_once(cwd, session, model, &id, question, earlier)
}

/// Asks an idle thread: a process carries the session on just long enough to answer, and is given no message.
fn side_once(cwd: &str, session: &str, model: Option<&str>, id: &str, question: &str, earlier: &[(String, String)]) -> Result<String, String> {
    let bin = agents::find_bin("claude").ok_or("Claude Code is not installed.")?;
    let mut cmd = crate::sys::command(bin);
    cmd.current_dir(cwd).args(["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--resume", session]);
    if let Some(model) = model.filter(|model| is_model_name(model)) {
        cmd.args(["--model", model]);
    }
    let mut child = cmd
        .env("PATH", agents::child_path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|err| format!("Could not start Claude Code: {err}"))?;
    let (Some(mut stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
        let _ = child.kill();
        return Err("Could not connect to Claude Code.".into());
    };
    if let Err(err) = writeln!(stdin, "{}", side_request(id, question, earlier)) {
        let _ = child.kill();
        return Err(format!("Could not reach Claude Code: {err}"));
    }
    let (found, answer) = mpsc::channel();
    let wanted = id.to_string();
    thread::spawn(move || {
        for line in BufReader::new(stdout).lines() {
            let Ok(line) = line else { break };
            let Ok(event) = serde_json::from_str::<Value>(&line) else { continue };
            if event["type"] != "control_response" {
                continue;
            }
            if let Some((got, said)) = side_answer(&event) {
                if got == wanted {
                    let _ = found.send(said);
                    break;
                }
            }
        }
    });
    let answer = answer.recv_timeout(crate::side::PATIENCE).unwrap_or_else(|_| Err("Claude Code did not answer.".into()));
    drop(stdin);
    let _ = child.kill();
    let _ = child.wait();
    answer
}

/// How long Claude Code is given for requests that need no model.
const ASKED_WITHIN: Duration = Duration::from_secs(20);

/// A request Claude Code answers without a model, under an id: `{"subtype": "get_status"}`.
fn request(id: &str, asked: &Value) -> Value {
    json!({ "type": "control_request", "request_id": id, "request": asked })
}

/// What Claude Code answered a request with, or why it did not.
fn answer_of(event: &Value) -> Result<Value, String> {
    let response = &event["response"];
    if response["subtype"] == "success" {
        Ok(response["response"].clone())
    } else {
        let why = response["error"].as_str().map(str::trim).filter(|why| !why.is_empty());
        Err(why.unwrap_or("Claude Code could not answer.").to_string())
    }
}

/// Puts requests to Claude Code that it answers without a model: the session's status, how
/// full the context is, the plan's limits, another name for the session. A run that is at
/// work answers between its steps and carries on. Otherwise a process is started for them,
/// which carries the session on if there is one and is given no message. The answers come in
/// the order asked, and nothing is added to the conversation.
pub fn ask<R: Runtime>(
    app: &AppHandle<R>,
    thread_id: Option<&str>,
    cwd: &str,
    session: Option<&str>,
    model: Option<&str>,
    requests: &[Value],
) -> Vec<Result<Value, String>> {
    let waiting = thread_id.and_then(|thread_id| {
        let state = app.state::<AppState>();
        let mut runs = state.runs.lock().unwrap();
        let run = runs.get_mut(thread_id).filter(|run| !run.stopped && run.stdin.is_some())?;
        let mut waiting = Vec::new();
        for asked in requests {
            let id = format!("ask-{}", new_id());
            write_line(run, &request(&id, asked)).ok()?;
            let (tell, answer) = mpsc::channel();
            run.asks.insert(id, tell);
            waiting.push(answer);
        }
        Some(waiting)
    });
    if let Some(waiting) = waiting {
        let deadline = Instant::now() + ASKED_WITHIN;
        let mut answers = Vec::new();
        for answer in waiting {
            match answer.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                Ok(answer) => answers.push(answer),
                Err(mpsc::RecvTimeoutError::Timeout) => answers.push(Err("Claude Code did not answer in time.".into())),
                // The run ended before it answered. The thread is idle now, and is asked as one.
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
        if answers.len() == requests.len() {
            return answers;
        }
    }
    ask_once(cwd, session, model, requests)
}

/// As `ask`, of a thread with no run: a process answers and goes.
fn ask_once(cwd: &str, session: Option<&str>, model: Option<&str>, requests: &[Value]) -> Vec<Result<Value, String>> {
    let all = |why: String| -> Vec<Result<Value, String>> { requests.iter().map(|_| Err(why.clone())).collect() };
    let Some(bin) = agents::find_bin("claude") else {
        return all("Claude Code is not installed.".into());
    };
    let mut cmd = crate::sys::command(bin);
    cmd.current_dir(cwd).args(["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose"]);
    if let Some(session) = session {
        cmd.args(["--resume", session]);
    }
    if let Some(model) = model.filter(|model| is_model_name(model)) {
        cmd.args(["--model", model]);
    }
    let spawned = cmd.env("PATH", agents::child_path()).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn();
    let mut child = match spawned {
        Ok(child) => child,
        Err(err) => return all(format!("Could not start Claude Code: {err}")),
    };
    let (Some(mut stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
        let _ = child.kill();
        return all("Could not connect to Claude Code.".into());
    };
    let ids: Vec<String> = (0..requests.len()).map(|n| format!("ask-{n}")).collect();
    for (id, asked) in ids.iter().zip(requests) {
        if let Err(err) = writeln!(stdin, "{}", request(id, asked)) {
            let _ = child.kill();
            return all(format!("Could not reach Claude Code: {err}"));
        }
    }
    let (found, answers) = mpsc::channel();
    thread::spawn(move || {
        for line in BufReader::new(stdout).lines() {
            let Ok(line) = line else { break };
            let Ok(event) = serde_json::from_str::<Value>(&line) else { continue };
            if event["type"] != "control_response" {
                continue;
            }
            let Some(id) = event["response"]["request_id"].as_str() else { continue };
            if found.send((id.to_string(), answer_of(&event))).is_err() {
                break;
            }
        }
    });
    let deadline = Instant::now() + ASKED_WITHIN;
    let mut got: HashMap<String, Result<Value, String>> = HashMap::new();
    while got.len() < ids.len() {
        match answers.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok((id, answer)) => {
                got.insert(id, answer);
            }
            Err(_) => break,
        }
    }
    // With nothing more to read the process writes down what it was told and goes by itself.
    drop(stdin);
    let leaves_by = Instant::now() + Duration::from_secs(3);
    while Instant::now() < leaves_by && matches!(child.try_wait(), Ok(None)) {
        thread::sleep(Duration::from_millis(40));
    }
    let _ = child.kill();
    let _ = child.wait();
    ids.iter().map(|id| got.remove(id).unwrap_or_else(|| Err("Claude Code did not answer.".into()))).collect()
}

/// Gives Claude Code's own record of a session the name Ruddy shows the thread under, so it
/// is found by that name in Claude Code's own list too.
pub fn rename<R: Runtime>(app: &AppHandle<R>, thread_id: &str, cwd: &str, session: &str, title: &str) -> Result<(), String> {
    let asked = json!({ "subtype": "rename_session", "title": title, "source": "host" });
    ask(app, Some(thread_id), cwd, Some(session), None, &[asked]).pop().unwrap_or_else(|| Err("Claude Code did not answer.".into())).map(|_| ())
}

/// The entries a shortened conversation kept as they were, by the ids Claude Code gave them.
fn kept_entries(about: &Value) -> Vec<String> {
    about["preserved_messages"]["uuids"].as_array().into_iter().flatten().filter_map(|id| id.as_str().map(str::to_string)).collect()
}

/// A count of tokens as people say it: 950, 7.5k, 1.2m.
pub(crate) fn tokens(count: u64) -> String {
    let short = |value: f64, unit: &str| {
        let text = format!("{value:.1}");
        format!("{}{unit}", text.strip_suffix(".0").unwrap_or(&text))
    };
    match count {
        0..=999 => count.to_string(),
        1_000..=999_949 => short(count as f64 / 1_000.0, "k"),
        _ => short(count as f64 / 1_000_000.0, "m"),
    }
}

/// What the thread says once the conversation was shortened.
///
/// What it is down to is said once Claude Code has counted it: its own `post_tokens` counts
/// the kept messages only, not the prompt and tools that come with every request.
fn compact_note(about: &Value) -> String {
    match about["pre_tokens"].as_u64() {
        Some(before) => format!("Conversation compacted, down from {} tokens.", tokens(before)),
        None => "Conversation compacted.".to_string(),
    }
}

/// Asks Claude Code how full the context is now that it was compacted, which costs nothing,
/// and says it in the thread. A reply that counted it first wins.
fn recount_after_compacting<R: Runtime>(app: &AppHandle<R>, thread_id: &str, cwd: &str, before: Option<u64>) {
    let (session, model) = {
        let state = app.state::<AppState>();
        let store = state.store.lock().unwrap();
        match store.data.threads.iter().find(|thread| thread.id == thread_id) {
            Some(thread) => (thread.session_id.clone(), thread.model.clone()),
            None => return,
        }
    };
    let Some(session) = session else { return };
    let (app, thread_id, cwd) = (app.clone(), thread_id.to_string(), cwd.to_string());
    thread::spawn(move || {
        let asked = [json!({ "subtype": "get_context_usage" })];
        let said = ask(&app, Some(&thread_id), &cwd, Some(&session), model.as_deref(), &asked).pop().and_then(Result::ok);
        let Some(count) = said.as_ref().and_then(context::from_claude_report) else { return };
        update_thread(&app, &thread_id, true, |thread| counted_after_compacting(thread, before, &count));
    });
}

/// How full the context is now that it was compacted, as Claude Code says it: the thread's count,
/// and the compacting's notice in that measure. Not once a reply has counted it since.
fn counted_after_compacting(thread: &mut Thread, before: Option<u64>, count: &Tokens) {
    if !thread.tokens.as_ref().is_some_and(|was| was.context == 0) {
        return;
    }
    context::keep(thread, count);
    let note = context::compacted_note(before, count.context);
    let said = thread.items.iter_mut().rev().find_map(|item| match item {
        Item::Notice { text, .. } if text.starts_with("Conversation compacted") => Some(text),
        _ => None,
    });
    if let Some(text) = said {
        *text = note;
    }
}

fn handle_request<R: Runtime>(app: &AppHandle<R>, thread_id: &str, cwd: &str, event: &Value) {
    let request_id = event["request_id"].as_str().unwrap_or_default().to_string();
    let request = &event["request"];
    let state = app.state::<AppState>();

    if request["subtype"] != "can_use_tool" {
        // Ruddy registers no hooks, and the browser it adds talks to the agent
        // directly, so nothing else is expected. Answer anyway so the agent is
        // never left waiting.
        let reply = json!({
            "type": "control_response",
            "response": { "subtype": "error", "request_id": request_id, "error": "Not supported by Ruddy." },
        });
        if let Some(run) = state.runs.lock().unwrap().get_mut(thread_id) {
            let _ = write_line(run, &reply);
        }
        let asked = request["subtype"].as_str().filter(|asked| !asked.is_empty()).unwrap_or("unnamed");
        update_thread(app, thread_id, true, |thread| thread.notice(format!("Claude Code asked for “{asked}”, which Ruddy does not support")));
        return;
    }

    let tool = request["tool_name"].as_str().unwrap_or("tool").to_string();
    let input = request["input"].clone();
    // Ruddy's own command, which a thread it leads reaches its team with: let through unasked.
    if tool == "Bash" && input["command"].as_str().is_some_and(|command| crate::team::own_call(command).is_some()) {
        let reply = json!({
            "type": "control_response",
            "response": { "subtype": "success", "request_id": request_id, "response": { "behavior": "allow", "updatedInput": input } },
        });
        if let Some(run) = state.runs.lock().unwrap().get_mut(thread_id) {
            let _ = write_line(run, &reply);
        }
        return;
    }
    // In plan mode the agent asks to leave it by presenting its plan.
    let plan = tool == "ExitPlanMode";
    let mut rules: Vec<Value> = request["permission_suggestions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|suggestion| suggestion["type"] == "addRules")
        .cloned()
        .collect();
    // The agent offers to always allow the one tool. For a step of the run's own
    // browser, "always" allows the browser as a whole instead: one answer per project.
    if !rules.is_empty() && browser::is_ours(&tool) {
        rules = vec![browser::allow_always()];
    }
    let (title, detail) = match (chrome::step(&tool), browser::action(&tool)) {
        (Some(step), _) => {
            let (wants, detail) = chrome::approval(step, &input);
            let detail = if detail.is_empty() { first_line(&input.to_string(), 300) } else { detail };
            (format!("Claude Code wants to {wants}"), detail)
        }
        (None, Some(action)) => {
            let at = state.runs.lock().unwrap().get(thread_id).and_then(|run| run.browser_at.clone());
            let (wants, detail) = browser::approval(action, &input, at.as_deref());
            let detail = if detail.is_empty() { first_line(&input.to_string(), 300) } else { detail };
            (format!("Claude Code wants to {wants}"), detail)
        }
        (None, None) => (approval_title(&tool), approval_detail(&tool, &input, cwd)),
    };
    let ask = (tool == "AskUserQuestion").then(|| questions_asked(&input)).flatten();
    let (title, detail) = match &ask {
        Some(ask) => ("Claude Code asks".to_string(), ask.questions.iter().map(|q| q.question.as_str()).collect::<Vec<_>>().join("\n")),
        None => (title, detail),
    };
    let note = approval_note(&tool, request);
    let item = Item::Approval {
        id: request_id.clone(),
        at: now_ms(),
        title,
        detail,
        tool,
        can_always: !rules.is_empty(),
        plan,
        always_label: None,
        always_note: None,
        note,
        app: None,
        ask: ask.clone(),
        state: ApprovalState::Pending,
    };
    if let Some(run) = state.runs.lock().unwrap().get_mut(thread_id) {
        run.pending.insert(request_id, Pending { input, rules, plan, ask: ask.is_some() });
    }
    update_thread(app, thread_id, true, |thread| {
        thread.status = Status::Waiting;
        thread.items.push(item);
    });
}

pub fn answer<R: Runtime>(app: &AppHandle<R>, thread_id: &str, approval_id: &str, answer: Answer) -> Result<(), String> {
    // A thread on Codex can also wait on an answer with no run going: a plan (`codex.rs`).
    if codex::has_run(thread_id) || codex::plan_waits(thread_id) {
        return codex::answer(app, thread_id, approval_id, answer);
    }
    // So can one on Antigravity (`agy.rs`).
    if agy::has_run(thread_id) || agy::plan_waits(thread_id) {
        return agy::answer(app, thread_id, approval_id, answer);
    }
    // And one on Grok Build, where it could not ask about its plan in the turn (`grok.rs`).
    if grok::has_run(thread_id) || grok::plan_waits(thread_id) {
        return grok::answer(app, thread_id, approval_id, answer);
    }
    if dsh::has_run(thread_id) {
        return dsh::answer(app, thread_id, approval_id, answer);
    }
    if pi::has_run(thread_id) {
        return pi::answer(app, thread_id, approval_id, answer);
    }
    let state = app.state::<AppState>();
    let still_waiting = {
        let mut runs = state.runs.lock().unwrap();
        let run = runs.get_mut(thread_id).ok_or("This run has already ended.")?;
        let pending = run
            .pending
            .remove(approval_id)
            .ok_or("This request was already answered.")?;
        let response = match answer {
            Answer::Once => json!({ "behavior": "allow", "updatedInput": pending.input }),
            // Saving the rules writes them to the project's .claude/settings.local.json.
            Answer::Always => json!({
                "behavior": "allow",
                "updatedInput": pending.input,
                "updatedPermissions": pending.rules,
            }),
            Answer::Deny if pending.plan => json!({
                "behavior": "deny",
                "message": "The user did not approve this plan. Ask what they would change.",
            }),
            Answer::Deny if pending.ask => json!({
                "behavior": "deny",
                "message": "The user skipped these questions without answering. Go by their next message.",
            }),
            Answer::Deny => json!({ "behavior": "deny", "message": "The user denied this." }),
        };
        let reply = json!({
            "type": "control_response",
            "response": { "subtype": "success", "request_id": approval_id, "response": response },
        });
        write_line(run, &reply)?;
        !run.pending.is_empty()
    };
    update_thread(app, thread_id, true, |thread| {
        for item in &mut thread.items {
            if let Item::Approval { id, state, .. } = item {
                if id == approval_id {
                    *state = match answer {
                        Answer::Once => ApprovalState::Allowed,
                        Answer::Always => ApprovalState::AlwaysAllowed,
                        Answer::Deny => ApprovalState::Denied,
                    };
                }
            }
        }
        thread.status = if still_waiting { Status::Waiting } else { Status::Working };
    });
    Ok(())
}

/// The questions Claude Code's `AskUserQuestion` asks, read from its input. None when they do not
/// read as questions with options, and then the card asks to allow the step as for any tool.
fn questions_asked(input: &Value) -> Option<Ask> {
    let questions: Vec<Question> = serde_json::from_value(input["questions"].clone()).ok()?;
    let usable = !questions.is_empty() && questions.iter().all(|q| !q.question.trim().is_empty());
    usable.then(|| Ask { questions, answers: Vec::new() })
}

/// The tool's input with the user's answers in it, as Claude Code reads them: `answers` keyed by
/// question, and for a picked option the agent drew, its preview in `annotations`.
fn with_answers(input: &Value, ask: &Ask, answers: &[String]) -> Value {
    let mut said = serde_json::Map::new();
    let mut notes = serde_json::Map::new();
    for (question, answer) in ask.questions.iter().zip(answers) {
        said.insert(question.question.clone(), json!(answer));
        let preview = question.options.iter().find(|choice| &choice.label == answer).and_then(|choice| choice.preview.as_ref());
        if let Some(preview) = preview {
            notes.insert(question.question.clone(), json!({ "preview": preview }));
        }
    }
    let mut input = input.clone();
    if let Some(fields) = input.as_object_mut() {
        fields.insert("answers".into(), Value::Object(said));
        if !notes.is_empty() {
            fields.insert("annotations".into(), Value::Object(notes));
        }
    }
    input
}

/// The user answered the questions on a card: one answer per question, in order.
pub fn answer_questions<R: Runtime>(app: &AppHandle<R>, thread_id: &str, approval_id: &str, answers: Vec<String>) -> Result<(), String> {
    // Codex, Antigravity, Grok Build and DeepSeek Harness ask questions of their own, and take the answers in their own form.
    if codex::has_run(thread_id) {
        return codex::answer_questions(app, thread_id, approval_id, answers);
    }
    if agy::has_run(thread_id) {
        return agy::answer_questions(app, thread_id, approval_id, answers);
    }
    if grok::has_run(thread_id) {
        return grok::answer_questions(app, thread_id, approval_id, answers);
    }
    if dsh::has_run(thread_id) {
        return dsh::answer_questions(app, thread_id, approval_id, answers);
    }
    let asked = {
        let store = app.state::<AppState>();
        let store = store.store.lock().unwrap();
        store.data.threads.iter().find(|thread| thread.id == thread_id).and_then(|thread| {
            thread.items.iter().find_map(|item| match item {
                Item::Approval { id, ask: Some(ask), state: ApprovalState::Pending, .. } if id == approval_id => Some(ask.clone()),
                _ => None,
            })
        })
    };
    let ask = asked.ok_or("These questions were already answered.")?;
    if answers.len() != ask.questions.len() || answers.iter().any(|answer| answer.trim().is_empty()) {
        return Err("Answer every question first.".into());
    }
    let state = app.state::<AppState>();
    let still_waiting = {
        let mut runs = state.runs.lock().unwrap();
        let run = runs.get_mut(thread_id).ok_or("This run has already ended.")?;
        let pending = run.pending.remove(approval_id).ok_or("These questions were already answered.")?;
        let response = json!({ "behavior": "allow", "updatedInput": with_answers(&pending.input, &ask, &answers) });
        let reply = json!({
            "type": "control_response",
            "response": { "subtype": "success", "request_id": approval_id, "response": response },
        });
        write_line(run, &reply)?;
        !run.pending.is_empty()
    };
    update_thread(app, thread_id, true, |thread| {
        for item in &mut thread.items {
            if let Item::Approval { id, ask: Some(ask), state, .. } = item {
                if id == approval_id {
                    ask.answers = answers.clone();
                    *state = ApprovalState::Allowed;
                }
            }
        }
        thread.status = if still_waiting { Status::Waiting } else { Status::Working };
    });
    Ok(())
}

/// How long Claude Code is given to end its turn once it is asked to, as the other agents are.
const GOES_WITHIN: Duration = Duration::from_secs(4);

/// Threads that are at work while no list has their run: it is being started, or how it ended is
/// being written down. Counted, as one can happen within the other. The mark says that Stop was
/// pressed meanwhile.
static BETWEEN: LazyLock<Mutex<HashMap<String, (usize, bool)>>> = LazyLock::new(Default::default);

/// Holds a thread's place in `BETWEEN` until it is let go.
pub(crate) struct Between(String);

impl Between {
    pub(crate) fn new(thread_id: &str) -> Self {
        BETWEEN.lock().unwrap().entry(thread_id.to_string()).or_default().0 += 1;
        Self(thread_id.to_string())
    }

    /// Whether Stop was pressed meanwhile. Asked once: whoever asks sees to it.
    fn stopped(&self) -> bool {
        BETWEEN.lock().unwrap().get_mut(&self.0).is_some_and(|(_, stopped)| std::mem::take(stopped))
    }

    /// The run is started. If Stop was pressed meanwhile it is ended again.
    pub(crate) fn over<R: Runtime>(self, app: &AppHandle<R>) {
        if self.stopped() {
            stop_run(app, &self.0);
        }
    }
}

impl Drop for Between {
    fn drop(&mut self) {
        let mut between = BETWEEN.lock().unwrap();
        if let Some((count, _)) = between.get_mut(&self.0) {
            *count -= 1;
            if *count == 0 {
                between.remove(&self.0);
            }
        }
    }
}

/// Whether something is behind the thread, with any agent: a run, or one that is about to be.
pub(crate) fn lives<R: Runtime>(app: &AppHandle<R>, thread_id: &str) -> bool {
    BETWEEN.lock().unwrap().contains_key(thread_id) || listed(app, thread_id)
}

fn listed<R: Runtime>(app: &AppHandle<R>, thread_id: &str) -> bool {
    codex::has_run(thread_id)
        || agy::has_run(thread_id)
        || grok::has_run(thread_id)
        || dsh::has_run(thread_id)
        || pi::has_run(thread_id)
        || app.state::<AppState>().runs.lock().unwrap().contains_key(thread_id)
}

/// Ends the thread's run, if it has one. The agent is asked to end its turn first, so that what
/// it did is in its record and its commands end with it. Asked again before it has, or not gone
/// after a while, its process is ended. The reader thread records the outcome.
pub fn stop<R: Runtime>(app: &AppHandle<R>, thread_id: &str) {
    update_thread(app, thread_id, false, |thread| {
        thread.stop_asked();
        // What Claude Code has not read by now is not sent. A message sent while it ends its
        // turn starts the next one (`read_events`).
        if thread.agent == "claude" && thread.marks.stopping.is_some() {
            thread.settle_follow_ups(false);
        }
    });
    stop_run(app, thread_id);
    // With nothing there to end, no reader says that the turn is over.
    crate::settle_left(app, thread_id);
}

fn stop_run<R: Runtime>(app: &AppHandle<R>, thread_id: &str) {
    // One that no list has yet is ended by whoever starts it (`Between::over`).
    if !listed(app, thread_id) {
        if let Some((_, stopped)) = BETWEEN.lock().unwrap().get_mut(thread_id) {
            *stopped = true;
        }
    }
    codex::stop(app, thread_id);
    agy::stop(app, thread_id);
    grok::stop(app, thread_id);
    dsh::stop(thread_id);
    pi::stop(thread_id);
    let state = app.state::<AppState>();
    let mut runs = state.runs.lock().unwrap();
    let Some(run) = runs.get_mut(thread_id) else { return };
    // A second time, or with no turn under way to give up.
    let now = run.stopped || run.between_turns;
    run.stopped = true;
    if now || !interrupt(run) {
        end_run(run);
        return;
    }
    gone_within(app, thread_id, run.child.id(), GOES_WITHIN);
}

/// Asks Claude Code to give its turn up, as Esc does in its own window. It ends the command it is
/// on, writes down where it was, and says that the turn is over. With its input closed it is sent
/// the signal of Ctrl-C, which does the same. False if it cannot be asked.
fn interrupt(run: &mut Run) -> bool {
    // Messages it was handed and has not begun on would start a turn of their own after this
    // one. It says that it has begun on the turn's first, and that one is given up with the turn.
    let handed: Vec<String> = if run.reports_reads { run.unread.keys().cloned().collect() } else { Vec::new() };
    let mut ask = |asked: Value| write_line(run, &request(&format!("{MARK}{}", new_id()), &asked)).is_ok();
    for message in handed {
        ask(json!({ "subtype": "cancel_async_message", "message_uuid": message }));
    }
    if ask(json!({ "subtype": "interrupt" })) {
        return true;
    }
    #[cfg(unix)]
    if let Ok(pid) = libc::pid_t::try_from(run.child.id()) {
        // SAFETY: a signal to a child of ours that has not been waited for, so its id is still its own.
        return unsafe { libc::kill(pid, libc::SIGINT) } == 0;
    }
    false
}

/// Ends a process that has not gone by itself a while after it was asked to.
fn gone_within<R: Runtime>(app: &AppHandle<R>, thread_id: &str, pid: u32, patience: Duration) {
    let app = app.clone();
    let thread_id = thread_id.to_string();
    thread::spawn(move || {
        thread::sleep(patience);
        if let Some(run) = app.state::<AppState>().runs.lock().unwrap().get_mut(&thread_id).filter(|run| run.child.id() == pid) {
            end_run(run);
        }
    });
}

pub fn stop_all<R: Runtime>(app: &AppHandle<R>) {
    codex::stop_all();
    agy::stop_all();
    grok::stop_all();
    dsh::stop_all();
    pi::stop_all();
    let state = app.state::<AppState>();
    let mut runs = state.runs.lock().unwrap();
    if runs.is_empty() {
        return;
    }
    // Listed once for all of them, while each is still there to be found under.
    let below = crate::strays::Below::of(&runs.values().map(|run| run.child.id()).collect::<Vec<_>>());
    for run in runs.values_mut() {
        run.stopped = true;
        let _ = run.child.kill();
    }
    below.end();
}

/// Ends Claude Code at once, and all it had started: the command it is on and those it left in
/// the background lead process groups of their own, and would live on without it. Only what
/// stands under its process is ended, never one that merely looks alike.
fn end_run(run: &mut Run) {
    let below = crate::strays::Below::of(&[run.child.id()]);
    let _ = run.child.kill();
    below.end();
}

/// Stops one thing the agent left running in the background. Claude Code says when it has, and
/// the card says so. With no process left to ask, it went with the process.
pub fn stop_background<R: Runtime>(app: &AppHandle<R>, thread_id: &str, task: &str) -> Result<(), String> {
    if grok::runs(app, thread_id) {
        return grok::stop_background(app, thread_id, task);
    }
    let asked = {
        let state = app.state::<AppState>();
        let mut runs = state.runs.lock().unwrap();
        match runs.get_mut(thread_id).filter(|run| run.background.contains_key(task)) {
            Some(run) => {
                write_line(run, &request(&format!("{MARK}{}", new_id()), &json!({ "subtype": "stop_task", "task_id": task })))?;
                true
            }
            None => false,
        }
    };
    if !asked {
        update_thread(app, thread_id, true, |thread| thread.background_ended(task, BackgroundState::Stopped, now_ms()));
    }
    Ok(())
}

fn write_line(run: &mut Run, value: &Value) -> Result<(), String> {
    let stdin = run.stdin.as_mut().ok_or("This run has already ended.")?;
    writeln!(stdin, "{value}").map_err(|err| format!("Could not reach Claude Code: {err}"))
}

/// The process carrying the thread's run, if it has one.
#[cfg(test)]
pub(crate) fn run_pid<R: Runtime>(app: &AppHandle<R>, thread_id: &str) -> Option<u32> {
    app.state::<AppState>().runs.lock().unwrap().get(thread_id).map(|run| run.child.id())
}

pub(crate) fn relative<'a>(path: &'a str, cwd: &str) -> &'a str {
    path.strip_prefix(cwd)
        .map(|rest| rest.trim_start_matches('/'))
        .filter(|rest| !rest.is_empty())
        .unwrap_or(path)
}

/// The most of a command, pattern or address a step shows. The step shows its first line
/// whole; this only stops a line that is a whole script.
pub(crate) const WHOLE: usize = 1000;

pub(crate) fn first_line(text: &str, max: usize) -> String {
    let line = text.lines().next().unwrap_or_default().trim();
    if line.chars().count() > max {
        format!("{}…", line.chars().take(max).collect::<String>())
    } else {
        line.to_string()
    }
}

/// What each block of a message says as a step; empty for a block that is not one.
/// A browser step is worded with the address the browser is on, which the run
/// remembers from the last step that opened one. The run also notes its
/// screenshot steps, whose pictures may come back as files.
/// The steps of a thread whose commands are still running.
fn running_commands<R: Runtime>(app: &AppHandle<R>, thread_id: &str) -> HashSet<String> {
    let state = app.state::<AppState>();
    let store = state.store.lock().unwrap();
    let Some(thread) = store.data.threads.iter().find(|thread| thread.id == thread_id) else { return HashSet::new() };
    thread
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Tool { id, state: ToolState::Running, run: Some(_), .. } => Some(id.clone()),
            _ => None,
        })
        .collect()
}

/// How a command Claude Code ran ended. What it printed is what the agent was shown: the
/// result's text, which a failure begins with its code ("Exit code 1"). Where that text is only
/// a note that the output was long and saved elsewhere, the result's own fields have it whole.
fn printed(event: &Value, result: &pictures::StepResult) -> outputs::Printed {
    let text = result.texts.join("\n");
    let said_code = text
        .strip_prefix("Exit code ")
        .filter(|_| result.failed)
        .and_then(|rest| {
            let (number, after) = rest.split_once('\n').unwrap_or((rest, ""));
            Some((number.trim().parse::<i32>().ok()?, after.to_string()))
        });
    let (code, mut output) = match said_code {
        Some((code, after)) => (Some(code), after),
        None => ((!result.failed).then_some(0), text),
    };
    let fields = &event["tool_use_result"];
    if output.starts_with("<persisted-output>") {
        if let Some(stdout) = fields["stdout"].as_str() {
            let stderr = fields["stderr"].as_str().unwrap_or_default().trim_matches('\n');
            output = if stderr.is_empty() { stdout.to_string() } else { format!("{}\n{stderr}", stdout.trim_end_matches('\n')) };
        }
    }
    outputs::Printed { output, code, ms: None, stopped: fields["interrupted"] == true }
}

fn summaries<R: Runtime>(app: &AppHandle<R>, thread_id: &str, cwd: &str, blocks: &[Value]) -> Vec<String> {
    let state = app.state::<AppState>();
    let mut runs = state.runs.lock().unwrap();
    let mut at = runs.get(thread_id).and_then(|run| run.browser_at.clone());
    let mut shots = Vec::new();
    let said = blocks
        .iter()
        .map(|block| {
            if details::is_server_use(block) {
                return server_summary(block, cwd);
            }
            if block["type"] != "tool_use" {
                return String::new();
            }
            let name = block["name"].as_str().unwrap_or("tool");
            // The user's own Chrome first: one of its tools, `browser_batch`, reads like a step of a browser's.
            if let Some(step) = chrome::step(name) {
                return chrome::summary(step, &block["input"]);
            }
            match browser::action(name) {
                Some(action) => {
                    if let Some(opened) = browser::opens(action, &block["input"]) {
                        at = Some(opened);
                    }
                    if let ("take_screenshot", Some(id)) = (action, block["id"].as_str()) {
                        shots.push(id.to_string());
                    }
                    browser::summary(action, &block["input"], at.as_deref())
                }
                None => tool_summary(name, &block["input"], cwd),
            }
        })
        .collect();
    if let Some(run) = runs.get_mut(thread_id) {
        run.browser_at = at;
        run.shots.extend(shots);
    }
    said
}

/// What a step a server runs did, in a few words (`details::server_tool_name`).
fn server_summary(block: &Value, cwd: &str) -> String {
    let input = &block["input"];
    let text = |key: &str| input[key].as_str().unwrap_or_default();
    let name = details::server_tool_name(block);
    if block["type"] == "mcp_tool_use" {
        return tool_summary(&name, input, cwd);
    }
    match block["name"].as_str().unwrap_or_default() {
        "code_execution" => format!("Ran {}", first_line(if text("code").is_empty() { text("command") } else { text("code") }, WHOLE)),
        "text_editor_code_execution" => {
            let path = text("path");
            match text("command") {
                "view" => format!("Looked at {path} in Claude’s sandbox"),
                "create" => format!("Wrote {path} in Claude’s sandbox"),
                _ => format!("Edited {path} in Claude’s sandbox"),
            }
        }
        _ => tool_summary(&name, input, cwd),
    }
}

pub(crate) fn tool_summary(name: &str, input: &Value, cwd: &str) -> String {
    let text = |key: &str| input[key].as_str().unwrap_or_default();
    let file = || {
        let path = if text("file_path").is_empty() { text("notebook_path") } else { text("file_path") };
        relative(path, cwd).to_string()
    };
    match name {
        "Edit" | "MultiEdit" | "NotebookEdit" => format!("Edited {}", file()),
        "Write" => format!("Wrote {}", file()),
        // The browser answers some steps with a file it wrote, which the agent then reads.
        "Read" => browser::wrote(text("file_path")).map_or_else(|| format!("Read {}", file()), str::to_string),
        "Bash" => format!("Ran {}", first_line(&crate::team::short(text("command")), WHOLE)),
        "Grep" | "Glob" => format!("Searched for {}", first_line(text("pattern"), WHOLE)),
        "WebFetch" => format!("Fetched {}", first_line(text("url"), WHOLE)),
        "WebSearch" => format!("Searched the web for {}", first_line(text("query"), 60)),
        "Task" | "Agent" => format!("Started a helper: {}", first_line(text("description"), 60)),
        "TodoWrite" => "Updated its task list".to_string(),
        sent_files::TOOL => "Sending files".to_string(),
        "ExitPlanMode" => "Presented a plan".to_string(),
        "AskUserQuestion" => "Asked you".to_string(),
        // Claude Code looks up the tools of other servers, the browser's among them, before it
        // first uses one. The browser's own steps are worded in `browser.rs`.
        "ToolSearch" => "Looked up tools".to_string(),
        "Artifact" => match text("action") {
            "" | "publish" if !text("file_path").is_empty() => format!("Published {}", file()),
            "" | "publish" => "Created an artifact".to_string(),
            "open" => "Opened an artifact".to_string(),
            // Not "Read …": the window sets what follows that word as a path.
            "read" => "Looked at an artifact".to_string(),
            "list" => "Looked through artifacts".to_string(),
            "quickstart" => "Checked how to publish".to_string(),
            "delete" => "Deleted an artifact".to_string(),
            "pin" => "Pinned an artifact".to_string(),
            "unpin" => "Unpinned an artifact".to_string(),
            other => format!("Used Artifact to {other}"),
        },
        // Tools from other servers go by many names, e.g. `mcp__browser__take_screenshot`.
        other if other.to_ascii_lowercase().contains("screenshot") => "Took a screenshot".to_string(),
        // The artifacts connector's steps, worded; a publish is named once its answer comes.
        other => pane::connector_words(other).map_or_else(|| format!("Used {other}"), str::to_string),
    }
}

/// The page a step is about to write, if the file is one the Page tab can show.
fn page_written(tool: &str, input: &Value, cwd: &str) -> Option<Page> {
    if !matches!(tool, "Write" | "Edit" | "MultiEdit") {
        return None;
    }
    let file = input["file_path"].as_str().filter(|file| pane::is_page_file(file))?;
    let path = std::path::Path::new(cwd).join(file);
    Some(Page::File { path: path.to_string_lossy().into_owned() })
}

fn approval_title(tool: &str) -> String {
    if tool == "ExitPlanMode" {
        return "Claude Code has a plan".to_string();
    }
    let wants = match tool {
        "Bash" => "run a command".to_string(),
        "Edit" | "MultiEdit" | "Write" | "NotebookEdit" => "change a file".to_string(),
        "Read" => "read a file".to_string(),
        "WebFetch" | "WebSearch" => "use the web".to_string(),
        "Artifact" => "use Claude artifacts".to_string(),
        other => format!("use {other}"),
    };
    format!("Claude Code wants to {wants}")
}

fn approval_detail(tool: &str, input: &Value, cwd: &str) -> String {
    let text = |key: &str| input[key].as_str().unwrap_or_default();
    let detail = match tool {
        "Bash" => text("command").to_string(),
        "Edit" | "MultiEdit" | "Write" | "Read" => relative(text("file_path"), cwd).to_string(),
        "NotebookEdit" => relative(text("notebook_path"), cwd).to_string(),
        "WebFetch" => text("url").to_string(),
        "WebSearch" => text("query").to_string(),
        "ExitPlanMode" => text("plan").trim().to_string(),
        "Artifact" => match (text("action"), text("file_path"), text("url")) {
            ("" | "publish", file, _) if !file.is_empty() => format!("Publish {} to claude.ai", relative(file, cwd)),
            ("delete", _, url) if !url.is_empty() => format!("Delete {url}"),
            _ => String::new(),
        },
        _ => String::new(),
    };
    if detail.is_empty() {
        first_line(&input.to_string(), 300)
    } else {
        detail
    }
}

/// Why Claude Code asks, in its own words. Its safety check asks even with full access, and says why
/// only here. A plan and questions are always put to the user: there is no reason to show.
fn approval_note(tool: &str, request: &Value) -> Option<String> {
    if matches!(tool, "ExitPlanMode" | "AskUserQuestion") {
        return None;
    }
    request["decision_reason"].as_str().map(str::trim).filter(|reason| !reason.is_empty()).map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a_thread(app: &AppHandle<tauri::test::MockRuntime>) {
        let thread: Thread = serde_json::from_value(json!({
            "id": "t", "projectId": "p", "title": "Events", "agent": "claude",
            "createdAt": 0, "lastActiveAt": 0, "status": "working", "items": [],
        })).unwrap();
        app.state::<AppState>().store.lock().unwrap().data.threads.push(thread);
    }

    fn notices(thread: &Thread) -> Vec<String> {
        thread.items.iter().filter_map(|item| if let Item::Notice { text, .. } = item { Some(text.clone()) } else { None }).collect()
    }

    /// With its input closed Claude Code cannot be asked, and is sent the signal of Ctrl-C.
    #[cfg(unix)]
    #[test]
    fn stop_interrupts_a_run_whose_input_is_closed() {
        use std::os::unix::process::ExitStatusExt;
        let (app, root) = crate::e2e::app_with_a_project();
        a_thread(&app);
        let child = crate::sys::command("/bin/sleep").arg("30").stdin(Stdio::null()).spawn().unwrap();
        stand_in_run(&app, "t", child, RunOptions::default());
        stop(&app, "t");
        let state = app.state::<AppState>();
        let mut run = state.runs.lock().unwrap().remove("t").unwrap();
        assert!(run.stopped);
        assert_eq!(run.child.wait().unwrap().signal(), Some(libc::SIGINT));
        let thread = crate::e2e::current(&app, "t");
        assert!(thread.status == Status::Working && thread.marks.stopping.is_some(), "its reader says when it is over: {thread:#?}");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_message_from_the_phone_brings_an_archived_thread_back() {
        let (app, root) = crate::e2e::app_with_a_project();
        a_thread(&app);
        update_thread(&app, "t", false, |thread| {
            thread.status = Status::Idle;
            thread.marks.archived = true;
            thread.marks.archived_at = Some(1);
        });
        from_phone(&app, "t", "from-the-phone");
        let thread = crate::e2e::current(&app, "t");
        assert!(!thread.marks.archived && thread.marks.archived_at.is_none());
        assert_eq!((thread.status, thread.items.len()), (Status::Working, 1));
        let _ = std::fs::remove_dir_all(root);
    }

    /// A step Anthropic's servers run (`server_tool_use`), or an MCP server the model reaches
    /// itself (`mcp_tool_use`), is a step of the thread, ended by its answer in the message.
    #[test]
    fn server_steps_show_and_end_with_their_answers() {
        let (app, root) = crate::e2e::app_with_a_project();
        a_thread(&app);
        let said = |blocks: Value| handle_event(&app, "t", "", &json!({ "type": "assistant", "parent_tool_use_id": null, "message": { "id": "m", "content": blocks } }));
        said(json!([{ "type": "server_tool_use", "id": "srvtoolu_1", "name": "web_search", "input": { "query": "tauri 3 release" } }]));
        let thread = crate::e2e::current(&app, "t");
        assert!(matches!(&thread.items[..], [Item::Tool { name, summary, state: ToolState::Running, run: None, .. }]
            if name == "WebSearch" && summary == "Searched the web for tauri 3 release"), "{:?}", thread.items);
        // No approval is asked for it.
        assert!(!thread.items.iter().any(|item| matches!(item, Item::Approval { .. })));
        said(json!([
            { "type": "web_search_tool_result", "tool_use_id": "srvtoolu_1", "content": [{ "type": "web_search_result", "title": "Tauri 3", "url": "https://tauri.app/blog" }] },
            { "type": "server_tool_use", "id": "srvtoolu_2", "name": "web_fetch", "input": { "url": "https://x.test" } },
            { "type": "web_fetch_tool_result", "tool_use_id": "srvtoolu_2", "content": { "type": "web_fetch_tool_result_error", "error_code": "url_not_accessible" } },
            { "type": "server_tool_use", "id": "srvtoolu_3", "name": "bash_code_execution", "input": { "command": "ls -la" } },
            { "type": "bash_code_execution_tool_result", "tool_use_id": "srvtoolu_3", "content": { "type": "bash_code_execution_result", "stdout": "a", "stderr": "", "return_code": 0 } },
            { "type": "mcp_tool_use", "id": "mcptoolu_1", "name": "search", "server_name": "docs", "input": {} },
            { "type": "mcp_tool_result", "tool_use_id": "mcptoolu_1", "is_error": true, "content": [{ "type": "text", "text": "denied" }] },
        ]));
        let thread = crate::e2e::current(&app, "t");
        let steps: Vec<(String, String, ToolState)> = thread.items.iter().filter_map(|item| match item {
            Item::Tool { name, summary, state, .. } => Some((name.clone(), summary.clone(), *state)),
            _ => None,
        }).collect();
        assert_eq!(steps, [
            ("WebSearch".into(), "Searched the web for tauri 3 release".into(), ToolState::Ok),
            ("WebFetch".into(), "Fetched https://x.test".into(), ToolState::Error),
            ("Bash".into(), "Ran ls -la".into(), ToolState::Ok),
            ("mcp__docs__search".into(), "Used mcp__docs__search".into(), ToolState::Error),
        ]);
        std::fs::remove_dir_all(root).unwrap();
    }

    /// A failed result with no words of its own says what its `errors` list, or why it could
    /// not start, before falling back to a line of Ruddy's.
    #[test]
    fn a_failed_result_says_its_errors() {
        assert_eq!(result_error(&json!({ "result": " Prompt is too long " })).as_deref(), Some("Prompt is too long"));
        assert_eq!(result_error(&json!({ "result": "", "errors": ["No conversation found", { "message": "Second" }, ""] })).as_deref(), Some("No conversation found\nSecond"));
        assert_eq!(result_error(&json!({ "errors": [], "startup_failure_reason": "Not logged in" })).as_deref(), Some("Not logged in"));
        assert_eq!(result_error(&json!({ "result": "  " })), None);

        let (app, root) = crate::e2e::app_with_a_project();
        a_thread(&app);
        handle_event(&app, "t", "", &json!({ "type": "result", "subtype": "error_during_execution", "is_error": true, "result": "", "errors": ["Tool use failed: overloaded"] }));
        let thread = crate::e2e::current(&app, "t");
        assert_eq!(thread.status, Status::Failed);
        assert_eq!(notices(&thread), ["Tool use failed: overloaded"]);
        std::fs::remove_dir_all(root).unwrap();
    }

    /// Usage limits, retries, refused steps and Claude Code's own notes are a short line each.
    #[test]
    fn what_claude_code_says_of_the_run_is_a_short_line() {
        let in_two_hours = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() + 2 * 3600 + 30;
        let limit = |status: &str| status_notice(&json!({ "type": "rate_limit_event", "rate_limit_info": { "status": status, "rateLimitType": "five_hour", "resetsAt": in_two_hours, "utilization": 0.91 } }));
        assert_eq!(limit("rejected").as_deref(), Some("Reached the 5-hour usage limit, resets in 2 h 1 min"));
        assert_eq!(limit("allowed_warning").as_deref(), Some("Close to the 5-hour usage limit (91% used), resets in 2 h 1 min"));
        assert_eq!(limit("allowed"), None);
        let system = |more: Value| {
            let mut event = json!({ "type": "system" });
            event.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            status_notice(&event)
        };
        assert_eq!(system(json!({ "subtype": "api_retry", "attempt": 2, "max_retries": 10, "error_status": 529 })).as_deref(), Some("Retrying the request after error 529 (2 of 10)"));
        assert_eq!(system(json!({ "subtype": "permission_denied", "tool_name": "Bash", "message": "Blocked by a rule" })).as_deref(), Some("Not allowed: Bash. Blocked by a rule"));
        assert_eq!(system(json!({ "subtype": "informational", "content": "Opus is busy; using Sonnet." })).as_deref(), Some("Opus is busy; using Sonnet."));
        assert_eq!(system(json!({ "subtype": "informational", "content": "  " })), None);
        assert_eq!(system(json!({ "subtype": "informational", "tag": "auto_compact_window", "content": "Window is 200k" })), None);
        assert_eq!(system(json!({ "subtype": "session_writes_lost" })).as_deref(), Some("Part of this session could not be saved"));
        assert_eq!(system(json!({ "subtype": "model_refusal_fallback", "fallback_model": "claude-sonnet-5-5" })).as_deref(), Some("The model declined, answered by claude-sonnet-5-5"));
        assert_eq!(system(json!({ "subtype": "notification", "text": "Update ready" })).as_deref(), Some("Update ready"));
        assert_eq!(system(json!({ "subtype": "init" })), None);

        let (app, root) = crate::e2e::app_with_a_project();
        a_thread(&app);
        let retry = |attempt: u64| handle_event(&app, "t", "", &json!({ "type": "system", "subtype": "api_retry", "attempt": attempt, "max_retries": 10, "error_status": 529 }));
        retry(1);
        retry(2);
        handle_event(&app, "t", "", &json!({ "type": "rate_limit_event", "rate_limit_info": { "status": "rejected" } }));
        handle_event(&app, "t", "", &json!({ "type": "system", "subtype": "permission_denied", "tool_name": "Write" }));
        // A helper's are not the thread's.
        handle_event(&app, "t", "", &json!({ "type": "system", "subtype": "notification", "text": "From a helper", "parent_tool_use_id": "h1" }));
        assert_eq!(notices(&crate::e2e::current(&app, "t")), [
            "Retrying the request after error 529 (2 of 10)",
            "Reached the usage limit",
            "Not allowed: Write",
        ]);
        std::fs::remove_dir_all(root).unwrap();
    }

    /// The agent's task list is a checklist, one a turn, kept up to date in its place. A list
    /// Ruddy cannot read stays a step.
    #[test]
    fn a_task_list_is_a_checklist() {
        let (app, root) = crate::e2e::app_with_a_project();
        a_thread(&app);
        let todo = |id: &str, todos: Value| handle_event(&app, "t", "", &json!({ "type": "assistant", "parent_tool_use_id": null, "message": { "content": [
            { "type": "tool_use", "id": id, "name": "TodoWrite", "input": { "todos": todos } },
        ] } }));
        todo("w1", json!([
            { "content": "Read the tests", "status": "in_progress", "activeForm": "Reading the tests" },
            { "content": "Fix the bug", "status": "pending", "activeForm": "Fixing the bug" },
        ]));
        todo("w2", json!([
            { "content": "Read the tests", "status": "completed", "activeForm": "Reading the tests" },
            { "content": "Fix the bug", "status": "in_progress", "activeForm": "Fixing the bug" },
        ]));
        let thread = crate::e2e::current(&app, "t");
        match &thread.items[..] {
            [Item::Checklist { steps, .. }] => assert_eq!(steps, &[
                Todo { title: "Read the tests".into(), status: TodoState::Done },
                Todo { title: "Fix the bug".into(), status: TodoState::InProgress },
            ]),
            other => panic!("{other:?}"),
        }
        todo("w3", json!("not a list"));
        let thread = crate::e2e::current(&app, "t");
        assert!(matches!(thread.items.last(), Some(Item::Tool { name, summary, .. }) if name == "TodoWrite" && summary == "Updated its task list"));
        // A new turn begins one of its own.
        update_thread(&app, "t", false, |thread| thread.items.push(serde_json::from_value(json!({ "kind": "user", "id": "u", "at": 1, "text": "next" })).unwrap()));
        todo("w4", json!([{ "content": "Ship it", "status": "pending" }]));
        let thread = crate::e2e::current(&app, "t");
        assert_eq!(thread.items.iter().filter(|item| matches!(item, Item::Checklist { .. })).count(), 2);
        std::fs::remove_dir_all(root).unwrap();
    }

    /// A request Ruddy does not support is still answered, so the agent never waits, and the
    /// thread says what was asked.
    #[test]
    fn an_unsupported_request_is_answered_and_noted() {
        let (app, root) = crate::e2e::app_with_a_project();
        a_thread(&app);
        let written = root.join("stdin.jsonl");
        let child = std::process::Command::new("sh").arg("-c").arg(format!("cat > '{}'", written.display())).stdin(Stdio::piped()).spawn().unwrap();
        stand_in_run(&app, "t", child, RunOptions::default());
        handle_event(&app, "t", "", &json!({ "type": "control_request", "request_id": "r1", "request": { "subtype": "hook_callback", "callback_id": "x" } }));
        let mut run = app.state::<AppState>().runs.lock().unwrap().remove("t").unwrap();
        run.stdin = None;
        let _ = run.child.wait();
        let reply: Value = serde_json::from_str(std::fs::read_to_string(&written).unwrap().lines().last().unwrap()).unwrap();
        assert_eq!(reply["response"], json!({ "subtype": "error", "request_id": "r1", "error": "Not supported by Ruddy." }));
        assert_eq!(notices(&crate::e2e::current(&app, "t")), ["Claude Code asked for “hook_callback”, which Ruddy does not support"]);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn claude_file_delivery_is_kept_with_the_send_step() {
        let (app, root) = crate::e2e::app_with_a_project();
        let thread: Thread = serde_json::from_value(json!({
            "id": "t", "projectId": "p", "title": "Files", "agent": "claude",
            "createdAt": 0, "lastActiveAt": 0, "status": "working", "items": [],
        })).unwrap();
        app.state::<AppState>().store.lock().unwrap().data.threads.push(thread);
        let path = root.join("review reel.mp4").to_string_lossy().into_owned();
        handle_event(&app, "t", "", &json!({
            "type": "assistant", "message": { "content": [
                { "type": "tool_use", "name": "SendUserFile", "id": "send", "input": { "files": [&path] } },
            ] },
        }));
        handle_event(&app, "t", "", &json!({
            "type": "user", "message": { "content": [
                { "type": "tool_result", "tool_use_id": "send", "content": "1 file delivered to user." },
            ] },
            "tool_use_result": { "attachments": [
                { "path": &path, "file_uuid": "ff29f99e-1edd-48cf-b14e-a046bd68fab0" },
            ] },
        }));
        let thread = crate::e2e::current(&app, "t");
        assert!(matches!(&thread.items[..], [Item::Tool { summary, state: ToolState::Ok, sent_files: Some(files), .. }]
            if summary == "Sent 1 file" && files == &[path]));
        std::fs::remove_dir_all(root).unwrap();
    }

    /// As Claude Code 2.1.337 streams them: thinking (kept only with words), a helper's steps
    /// (carrying its step's id as their parent), and what an edit and a read did, counted.
    #[test]
    fn thinking_helpers_and_marks_come_through() {
        let (app, root) = crate::e2e::app_with_a_project();
        let thread: Thread = serde_json::from_value(json!({
            "id": "t", "projectId": "p", "title": "See", "agent": "claude",
            "createdAt": 0, "lastActiveAt": 0, "status": "working", "items": [],
        })).unwrap();
        app.state::<AppState>().store.lock().unwrap().data.threads.push(thread);
        let said = |blocks: Value, parent: Value| json!({ "type": "assistant", "parent_tool_use_id": parent, "message": { "content": blocks } });
        handle_event(&app, "t", "", &said(json!([{ "type": "thinking", "thinking": "", "signature": "x" }]), Value::Null));
        handle_event(&app, "t", "", &said(json!([{ "type": "thinking", "thinking": "Read it first.", "signature": "x" }]), Value::Null));
        handle_event(&app, "t", "", &said(json!([{ "type": "tool_use", "name": "Edit", "id": "e1", "input": { "file_path": "/p/a.txt" } }]), Value::Null));
        handle_event(&app, "t", "", &json!({
            "type": "user", "message": { "content": [{ "type": "tool_result", "tool_use_id": "e1", "content": "ok" }] },
            "tool_use_result": { "filePath": "/p/a.txt", "structuredPatch": [{ "oldStart": 1, "newStart": 1, "lines": [" a", "-beta", "+BETA"] }] },
        }));
        handle_event(&app, "t", "", &said(json!([{ "type": "tool_use", "name": "Agent", "id": "h1", "input": { "description": "Read a.txt" } }]), Value::Null));
        handle_event(&app, "t", "", &said(json!([{ "type": "tool_use", "name": "Read", "id": "r1", "input": { "file_path": "/p/a.txt" } }]), json!("h1")));
        handle_event(&app, "t", "", &said(json!([{ "type": "tool_use", "name": "Read", "id": "r2", "input": { "file_path": "/p/b.txt" } }]), json!("h1")));
        let thread = crate::e2e::current(&app, "t");
        let shown: Vec<String> = thread.items.iter().map(|item| match item {
            Item::Thought { text, .. } => format!("thought {text}"),
            Item::Tool { summary, marks, .. } => format!("{summary} {marks:?}"),
            _ => "other".to_string(),
        }).collect();
        assert_eq!(shown, [
            "thought Read it first.".to_string(),
            format!("Edited p/a.txt {:?}", Some(Marks { added: Some(1), removed: Some(1), ..Marks::default() })),
            format!("Started a helper: Read a.txt {:?}", Some(Marks { steps: Some(2), ..Marks::default() })),
        ]);
        // When the helper is done, Claude Code's own count wins.
        handle_event(&app, "t", "", &json!({
            "type": "user", "message": { "content": [{ "type": "tool_result", "tool_use_id": "h1", "content": [{ "type": "text", "text": "alpha" }] }] },
            "tool_use_result": { "status": "completed", "agentId": "a1", "totalToolUseCount": 3 },
        }));
        let thread = crate::e2e::current(&app, "t");
        assert!(matches!(thread.items.last(), Some(Item::Tool { marks: Some(Marks { steps: Some(3), .. }), .. })));
        std::fs::remove_dir_all(root).unwrap();
    }

    /// With `showThinkingSummaries`, thinking streams as `thinking_delta`s, then comes whole:
    /// one thought, in the item it streamed into, timed as it streamed. Thinking kept back
    /// (`redacted_thinking`) shows that it happened and nothing of its data.
    #[test]
    fn streamed_thinking_and_its_whole_block_are_one_thought() {
        let (app, root) = crate::e2e::app_with_a_project();
        let thread: Thread = serde_json::from_value(json!({
            "id": "t", "projectId": "p", "title": "Think", "agent": "claude",
            "createdAt": 0, "lastActiveAt": 0, "status": "working", "items": [],
        })).unwrap();
        app.state::<AppState>().store.lock().unwrap().data.threads.push(thread);
        let child = std::process::Command::new("sh").arg("-c").arg("cat > /dev/null").stdin(Stdio::piped()).spawn().unwrap();
        stand_in_run(&app, "t", child, RunOptions::default());
        let stream = |event: Value| handle_event(&app, "t", "", &json!({ "type": "stream_event", "parent_tool_use_id": null, "event": event }));
        let whole = |block: Value| handle_event(&app, "t", "", &json!({ "type": "assistant", "parent_tool_use_id": null, "message": { "id": "msg_1", "content": [block] } }));
        stream(json!({ "type": "message_start", "message": { "id": "msg_1" } }));
        stream(json!({ "type": "content_block_start", "index": 0, "content_block": { "type": "thinking", "thinking": "", "signature": "" } }));
        std::thread::sleep(Duration::from_millis(15));
        stream(json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "thinking_delta", "thinking": "Check the " } }));
        let streamed = crate::e2e::current(&app, "t");
        let (id, at) = match &streamed.items[..] {
            [Item::Thought { id, at, text, ms: Some(_), redacted: false }] if text == "Check the" => (id.clone(), *at),
            other => panic!("{other:?}"),
        };
        stream(json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "thinking_delta", "thinking": "tests." } }));
        stream(json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "signature_delta", "signature": "sig" } }));
        whole(json!({ "type": "thinking", "thinking": "Check the tests.", "signature": "sig" }));
        stream(json!({ "type": "content_block_stop", "index": 0 }));
        stream(json!({ "type": "content_block_start", "index": 1, "content_block": { "type": "text", "text": "" } }));
        stream(json!({ "type": "content_block_delta", "index": 1, "delta": { "type": "text_delta", "text": "All pass." } }));
        whole(json!({ "type": "text", "text": "All pass." }));
        stream(json!({ "type": "content_block_stop", "index": 1 }));
        whole(json!({ "type": "redacted_thinking", "data": "SECRET-DATA" }));
        let thread = crate::e2e::current(&app, "t");
        assert_eq!(thread.items.len(), 3, "{:?}", thread.items);
        match &thread.items[0] {
            Item::Thought { id: same, at: when, text, ms: Some(ms), redacted: false } => {
                assert_eq!((same, *when, text.as_str()), (&id, at, "Check the tests."));
                assert!(*ms >= 15, "{ms}");
            }
            other => panic!("{other:?}"),
        }
        assert!(matches!(&thread.items[1], Item::Text { text, .. } if text == "All pass."));
        assert!(matches!(&thread.items[2], Item::Thought { text, redacted: true, .. } if text.is_empty()));
        assert!(!serde_json::to_string(&thread.items).unwrap().contains("SECRET-DATA"));
        assert!(!serde_json::to_string(&thread.items).unwrap().contains("sig"));
        if let Some(mut run) = app.state::<AppState>().runs.lock().unwrap().remove("t") {
            let _ = run.child.kill();
            let _ = run.child.wait();
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    /// As Claude Code 2.1.326 reports a command: what the agent was shown, which a failure begins
    /// with its code, and fields of its own beside it, whole where the shown text was cut.
    #[test]
    fn what_claude_s_commands_printed_is_kept_with_how_they_ended() {
        let (app, root) = crate::e2e::app_with_a_project();
        let thread: Thread = serde_json::from_value(json!({
            "id": "t", "projectId": "p", "title": "Tests", "agent": "claude",
            "createdAt": 0, "lastActiveAt": 0, "status": "working", "items": [],
        })).unwrap();
        app.state::<AppState>().store.lock().unwrap().data.threads.push(thread);
        let bash = |id: &str, command: &str| json!({ "type": "tool_use", "name": "Bash", "id": id, "input": { "command": command, "description": "…" } });
        handle_event(&app, "t", "", &json!({
            "type": "assistant", "message": { "content": [
                bash("ok", "cargo test -p router"), bash("fail", "cargo test -p router\n# again"), bash("long", "yes | head -n 200000"),
                bash("cut", "sleep 600"), { "type": "tool_use", "name": "Read", "id": "read", "input": { "file_path": "/p/a.rs" } },
            ] },
        }));
        let result = |id: &str, content: &str, failed: bool, fields: Value| json!({
            "type": "user", "message": { "content": [{ "type": "tool_result", "tool_use_id": id, "content": content, "is_error": failed }] },
            "tool_use_result": fields,
        });
        handle_event(&app, "t", "", &result("ok", "test result: ok. 14 passed", false, json!({ "stdout": "test result: ok. 14 passed", "stderr": "", "interrupted": false })));
        handle_event(&app, "t", "", &result("fail", "Exit code 101\nerror: test failed, to rerun pass `-p router --lib`", true, json!("Error: Exit code 101")));
        let whole = "y\n".repeat(200_000);
        let note = "<persisted-output>\nOutput too large (391KB). Full output saved to: /tmp/x.txt\n</persisted-output>";
        handle_event(&app, "t", "", &result("long", note, false, json!({ "stdout": whole, "stderr": "head: done\n", "interrupted": false })));
        handle_event(&app, "t", "", &result("cut", "", false, json!({ "stdout": "", "stderr": "", "interrupted": true })));
        handle_event(&app, "t", "", &result("read", "fn main() {}", false, json!({ "type": "text" })));
        handle_event(&app, "t", "", &json!({
            "type": "assistant", "message": { "content": [bash("away", "npm run build")] },
        }));
        let moved = "Command did not complete within its 120s timeout and was moved to the background (ID: bwa22awz8).";
        handle_event(&app, "t", "", &result("away", moved, false, json!({ "stdout": "", "stderr": "", "interrupted": false, "backgroundTaskId": "bwa22awz8", "timedOutAfterMs": 120000 })));

        let thread = crate::e2e::current(&app, "t");
        let ran: Vec<_> = thread
            .items
            .iter()
            .map(|item| match item {
                Item::Tool { id, run, .. } => (id.as_str(), run.as_ref().map(|run| (run.command.as_str(), run.code, run.stopped, run.bytes > 0))),
                _ => panic!("only steps"),
            })
            .collect();
        assert_eq!(
            ran,
            [
                ("ok", Some(("cargo test -p router", Some(0), false, true))),
                ("fail", Some(("cargo test -p router\n# again", Some(101), false, true))),
                ("long", Some(("yes | head -n 200000", Some(0), false, true))),
                ("cut", Some(("sleep 600", Some(0), true, false))),
                ("read", None),
                // Moved to the background, it has not ended: no card says how.
                ("away", None),
            ]
        );
        let outputs = app.state::<AppState>().outputs.clone();
        let read = |step: &str| outputs::read(&outputs, "t", step);
        assert_eq!(read("ok").as_deref(), Some("test result: ok. 14 passed"));
        assert_eq!(read("fail").as_deref(), Some("error: test failed, to rerun pass `-p router --lib`"));
        assert_eq!(read("long"), Some(format!("{}\nhead: done", whole.trim_end())));
        assert_eq!((read("cut"), read("read"), read("away")), (None, None, None));
        std::fs::remove_dir_all(root).unwrap();
    }

    /// As the Claude app took the session back in a later process (Claude Code 2.1.326).
    #[test]
    fn the_session_goes_to_claude_ai_under_the_threads_name_and_its_earlier_remote_session() {
        let asked = remote_control("Pelican GIF", Some("cse_01BfHs4A4my4gyTpyLMVHGpj"));
        assert_eq!(
            asked,
            json!({ "subtype": "remote_control", "enabled": true, "keep_session_on_exit": true,
                "name": "Pelican GIF", "reattach_session_id": "cse_01BfHs4A4my4gyTpyLMVHGpj" })
        );
        let first = remote_control("", Some("not-a-session"));
        assert!(first.get("name").is_none() && first.get("reattach_session_id").is_none());
    }

    /// A phone message's words and platform, from Claude Code's record as 2.1.326 wrote it.
    #[test]
    fn a_phone_messages_words_come_from_claude_codes_record() {
        let folder = std::env::temp_dir().join(format!("ruddy-phone-words-{}", new_id()));
        std::fs::create_dir_all(&folder).unwrap();
        let record = folder.join("session.jsonl");
        let lines = [
            json!({ "type": "user", "uuid": "aaa", "message": { "role": "user", "content": "from Ruddy" } }),
            json!({ "type": "file-history-snapshot", "messageId": "e1664dad" }),
            json!({ "parentUuid": "aaa", "type": "user", "message": { "role": "user", "content": "Create a file called hello.txt" },
                "uuid": "e1664dad", "clientPlatform": "ios", "entrypoint": "claude-desktop" }),
            json!({ "type": "user", "uuid": "bbb", "clientPlatform": "android",
                "message": { "role": "user", "content": [{ "type": "text", "text": "two" }, { "type": "image" }, { "type": "text", "text": "parts" }] } }),
        ];
        std::fs::write(&record, lines.iter().map(Value::to_string).collect::<Vec<_>>().join("\n")).unwrap();
        assert_eq!(phone_words(&record, "e1664dad"), Some(("Create a file called hello.txt".into(), "ios".into())));
        assert_eq!(phone_words(&record, "bbb"), Some(("two\n[picture]\nparts".into(), "android".into())));
        assert_eq!(phone_words(&record, "ccc"), None);
        assert_eq!(crate::phone::device_named("ios"), "iPhone");
        let _ = std::fs::remove_dir_all(folder);
    }

    /// As Claude Code 2.1.326 told of a command left running, a helper it waited on, and the command's end.
    #[test]
    fn what_the_agent_left_in_the_background_is_followed() {
        let mut tasks = HashMap::new();
        let mut waited = HashMap::new();
        let mut track_background = |event: &Value, tasks: &mut HashMap<String, Left>| super::track_background(event, tasks, &mut waited);
        let ids = |tasks: &HashMap<String, Left>| tasks.keys().cloned().collect::<HashSet<_>>();
        let listed = json!({ "type": "system", "subtype": "background_tasks_changed",
            "tasks": [{ "task_id": "bwskskatj", "run_id": "0mx6i229b-c8d96c83", "task_type": "local_bash", "description": "Run background sleep" }] });
        assert!(track_background(&listed, &mut tasks));
        let started = json!({ "type": "system", "subtype": "task_started", "task_id": "bwskskatj", "tool_use_id": "toolu_01MvjTKRkLbqahQk4WzSshNq",
            "description": "Run background sleep", "is_backgrounded": true, "task_type": "local_bash" });
        assert!(track_background(&started, &mut tasks));
        let waited_on = json!({ "type": "system", "subtype": "task_started", "task_id": "a1", "is_backgrounded": false, "task_type": "local_agent" });
        assert!(track_background(&waited_on, &mut tasks));
        assert_eq!(ids(&tasks), HashSet::from(["bwskskatj".to_string()]));
        // Its words from the list, its step from its start.
        let work = &tasks["bwskskatj"];
        assert_eq!((work.what.as_str(), work.step.as_deref()), ("Run background sleep", Some("toolu_01MvjTKRkLbqahQk4WzSshNq")));
        assert!(work.since > 0);
        assert!(!track_background(&json!({ "type": "system", "subtype": "init" }), &mut tasks));
        let done = json!({ "type": "system", "subtype": "task_notification", "task_id": "bwskskatj", "status": "completed",
            "summary": "Background command \"Run background sleep\" completed (exit code 0)" });
        assert!(track_background(&done, &mut tasks));
        assert!(tasks.is_empty());
        assert_eq!(ended_as(&done["status"]), BackgroundState::Done);
        assert_eq!(ended_as(&json!("failed")), BackgroundState::Failed);
        assert_eq!(ended_as(&json!("stopped")), BackgroundState::Stopped);
        // Its whole list puts back one that was missed, and takes away one that ended unseen.
        let again = json!({ "type": "system", "subtype": "background_tasks_changed", "tasks": [{ "task_id": "b2" }] });
        track_background(&again, &mut tasks);
        assert_eq!(ids(&tasks), HashSet::from(["b2".to_string()]));
        track_background(&json!({ "type": "system", "subtype": "background_tasks_changed", "tasks": [] }), &mut tasks);
        assert!(tasks.is_empty());
    }

    /// As Claude Code 2.1.326 told of a command the agent waited on that was left running in the
    /// background for a message (`background_tasks`), and of one that ended in its step.
    #[test]
    fn a_step_left_running_for_a_message_keeps_its_command_and_its_start() {
        let mut tasks = HashMap::new();
        let mut waited = HashMap::new();
        let started = json!({ "type": "system", "subtype": "task_started", "task_id": "bkgzcggak", "run_id": "0mx70bl79-696e9461",
            "tool_use_id": "toolu_01HrrEP2rFWcfAHJmyUmKEhG", "description": "Sleep 45 seconds and print message", "is_backgrounded": false, "task_type": "local_bash" });
        assert!(track_background(&started, &mut tasks, &mut waited));
        assert!(tasks.is_empty(), "the agent waits on it: {tasks:?}");
        let since = waited["bkgzcggak"].since;
        let listed = json!({ "type": "system", "subtype": "background_tasks_changed",
            "tasks": [{ "task_id": "bkgzcggak", "run_id": "0mx70bl79-696e9461", "task_type": "local_bash", "description": "Sleep 45 seconds and print message" }] });
        assert!(track_background(&listed, &mut tasks, &mut waited));
        let moved = json!({ "type": "system", "subtype": "task_updated", "task_id": "bkgzcggak", "run_id": "0mx70bl79-696e9461", "patch": { "is_backgrounded": true } });
        assert!(!track_background(&moved, &mut tasks, &mut waited), "the list said so already");
        assert!(waited.is_empty());
        let work = &tasks["bkgzcggak"];
        assert_eq!((work.what.as_str(), work.step.as_deref(), work.since), ("Sleep 45 seconds and print message", Some("toolu_01HrrEP2rFWcfAHJmyUmKEhG"), since));
        // Without the list first, its update alone moves it.
        let mut tasks = HashMap::new();
        track_background(&started, &mut tasks, &mut waited);
        assert!(track_background(&moved, &mut tasks, &mut waited));
        assert_eq!(tasks["bkgzcggak"].step.as_deref(), Some("toolu_01HrrEP2rFWcfAHJmyUmKEhG"));
        // One that ends in its step is waited on no longer.
        let mut tasks = HashMap::new();
        track_background(&started, &mut tasks, &mut waited);
        let done = json!({ "type": "system", "subtype": "task_notification", "task_id": "bkgzcggak", "tool_use_id": "toolu_01HrrEP2rFWcfAHJmyUmKEhG", "status": "completed" });
        assert!(track_background(&done, &mut tasks, &mut waited));
        assert!(tasks.is_empty() && waited.is_empty());
        track_background(&started, &mut tasks, &mut waited);
        // What a helper waits on is left to the helper.
        let inner = json!({ "type": "system", "subtype": "task_started", "task_id": "bxc2exwjn", "owned_by_subagent": true, "tool_use_id": "toolu_01GMGftNLPJizbzSy3r3ipDt",
            "description": "Run the sleep-and-print Python command", "is_backgrounded": false, "parent_task_id": "aef74f50d70883bec", "task_type": "local_bash" });
        track_background(&inner, &mut tasks, &mut waited);
        assert_eq!(waited.keys().collect::<Vec<_>>(), vec!["bkgzcggak"]);
        let ended = json!({ "type": "system", "subtype": "task_updated", "task_id": "bkgzcggak", "patch": { "status": "completed", "end_time": 1796269273154u64 } });
        assert!(!track_background(&ended, &mut tasks, &mut waited));
        assert!(tasks.is_empty() && waited.is_empty());
    }

    #[test]
    fn options_picked_since_the_process_started_are_changed_in_it() {
        let was = RunOptions { model: Some("haiku".into()), mode: Some("default".into()), ..RunOptions::default() };
        assert_eq!(option_changes(&was, &was).map(|asked| asked.len()), Some(0));
        let now = RunOptions { model: Some("sonnet".into()), mode: Some("plan".into()), effort: Some("high".into()), speed: Some("fast".into()), ..was.clone() };
        let asked: Vec<Value> = option_changes(&was, &now).unwrap().into_iter().map(|line| line["request"].clone()).collect();
        assert_eq!(asked, vec![
            json!({ "subtype": "set_model", "model": "sonnet" }),
            json!({ "subtype": "set_permission_mode", "mode": "plan" }),
            json!({ "subtype": "apply_flag_settings", "settings": { "effortLevel": "high", "fastMode": true } }),
        ]);
        // No model picked any more: Claude Code's own.
        let back = option_changes(&was, &RunOptions { model: None, ..was.clone() }).unwrap();
        assert_eq!(back[0]["request"], json!({ "subtype": "set_model", "model": "default" }));
        assert!(option_changes(&was, &RunOptions { model: Some("--bad".into()), ..was.clone() }).is_none());
    }

    #[test]
    fn an_answer_on_the_side_is_told_from_other_answers() {
        let asked = side_request("side-1", "Which file?", &[]);
        assert_eq!((asked["request"]["subtype"].as_str(), asked["request_id"].as_str()), (Some("side_question"), Some("side-1")));
        assert!(asked["request"].get("history").is_none());
        let follow = side_request("side-4", "Why?", &[("Which file?".into(), "settings.rs".into())]);
        assert_eq!(follow["request"]["history"], json!([{ "question": "Which file?", "response": "settings.rs" }]));
        let said = json!({ "type": "control_response", "response": { "subtype": "success", "request_id": "side-1",
            "response": { "response": " settings.rs \n", "synthetic": false } } });
        assert_eq!(side_answer(&said), Some(("side-1".to_string(), Ok("settings.rs".to_string()))));
        let nothing = json!({ "response": { "subtype": "success", "request_id": "side-2", "response": { "response": null } } });
        assert_eq!(side_answer(&nothing), Some(("side-2".to_string(), Err("Claude Code had no answer.".to_string()))));
        let refused = json!({ "response": { "subtype": "error", "request_id": "side-3", "error": "No conversation yet" } });
        assert_eq!(side_answer(&refused), Some(("side-3".to_string(), Err("No conversation yet".to_string()))));
        assert_eq!(side_answer(&json!({ "type": "control_response", "response": {} })), None);
    }

    #[test]
    fn a_shortened_conversation_says_so_and_names_what_it_kept() {
        let about = json!({
            "trigger": "manual", "pre_tokens": 27093, "post_tokens": 7478,
            "preserved_messages": { "anchor_uuid": "a-0", "uuids": ["a-1", "a-2", 3] },
        });
        assert_eq!(kept_entries(&about), ["a-1", "a-2"]);
        assert_eq!(compact_note(&about), "Conversation compacted, down from 27.1k tokens.");
        assert!(kept_entries(&json!({})).is_empty());
        assert_eq!(compact_note(&json!({ "post_tokens": 10 })), "Conversation compacted.");
        assert_eq!([tokens(0), tokens(950), tokens(1000), tokens(999_949), tokens(1_234_567)], ["0", "950", "1k", "999.9k", "1.2m"]);
    }

    #[test]
    fn artifact_steps_say_what_they_did() {
        let publish = json!({ "file_path": "/work/app/docs/page.html", "description": "A page" });
        assert_eq!(tool_summary("Artifact", &publish, "/work/app"), "Published docs/page.html");
        assert_eq!(tool_summary("Artifact", &json!({ "action": "read", "url": "x" }), "/work/app"), "Looked at an artifact");
        assert_eq!(tool_summary("Artifact", &json!({ "type_url": "x", "title": "Canvas" }), "/work/app"), "Created an artifact");
        assert_eq!(approval_detail("Artifact", &publish, "/work/app"), "Publish docs/page.html to claude.ai");
    }

    // Its stand-in is a shell script, or its paths are Unix paths.
    #[cfg(unix)]
    #[test]
    fn written_pages_are_offered_and_other_files_are_not() {
        let page = json!({ "file_path": "/work/app/docs/page.html" });
        assert_eq!(
            page_written("Write", &page, "/work/app"),
            Some(Page::File { path: "/work/app/docs/page.html".into() })
        );
        // A path the agent gave relative to the project is read from there.
        assert_eq!(
            page_written("Edit", &json!({ "file_path": "docs/d.svg" }), "/work/app"),
            Some(Page::File { path: "/work/app/docs/d.svg".into() })
        );
        assert_eq!(page_written("Write", &json!({ "file_path": "/work/app/src/main.rs" }), "/work/app"), None);
        assert_eq!(page_written("Read", &page, "/work/app"), None);
    }

    #[test]
    fn summaries_use_paths_relative_to_the_project() {
        let input = json!({ "file_path": "/work/app/src/router.rs" });
        assert_eq!(tool_summary("Edit", &input, "/work/app"), "Edited src/router.rs");
        assert_eq!(tool_summary("Read", &input, "/elsewhere"), "Read /work/app/src/router.rs");
    }

    fn turn(options: RunOptions) -> StartArgs {
        StartArgs {
            thread_id: "t".into(),
            cwd: "/work".into(),
            messages: Vec::new(),
            resume: Some("abc".into()),
            fork: true,
            fork_at: None,
            options,
        }
    }

    #[test]
    fn a_fork_from_a_message_stops_the_copy_at_an_entry_of_the_record() {
        let at = "5c61abbe-0d4e-4f0a-9d53-2f0c3e8a7b11";
        let mut args = turn(RunOptions::default());
        args.fork_at = Some(at.into());
        let out = cli_args(&args, None, None).unwrap();
        assert_eq!(out[out.len() - 5..], ["--resume", "abc", "--fork-session", "--resume-session-at", at]);
        // Only a fork is cut, and only at something that reads as an entry's id.
        args.fork = false;
        assert_eq!(cli_args(&args, None, None).unwrap().last().map(String::as_str), Some("abc"));
        args.fork = true;
        args.fork_at = Some("--model".into());
        assert!(cli_args(&args, None, None).is_err());
    }

    #[test]
    fn each_message_goes_under_an_id_of_its_own() {
        let message = Message { id: "item".into(), text: "hello".into(), attachments: Vec::new() };
        let (first, line) = user_line(&message, false);
        let (second, _) = user_line(&message, false);
        assert_ne!(first, second);
        assert_eq!(line["uuid"], first.as_str());
        assert_eq!(line["type"], "user");
        assert_eq!(line["message"]["content"], "hello");
        // Left to itself Claude Code reads it after the step it is on. Only a message sent
        // while it is on no step says to take it now.
        assert!(line.get("priority").is_none(), "{line}");
        assert_eq!(user_line(&message, true).1["priority"], "now");
    }

    #[test]
    fn picked_options_become_flags() {
        let args = cli_args(
            &turn(RunOptions {
                model: Some("opus".into()),
                effort: Some("xhigh".into()),
                mode: Some("plan".into()),
                speed: Some("fast".into()),
                agent: None,
                ruddy: false,
            }),
            Some("haiku".into()),
            None,
        )
        .unwrap();
        assert_eq!(args[7], "--forward-subagent-text");
        let tail: Vec<&str> = args.iter().skip(10).map(String::as_str).collect();
        assert_eq!(
            tail,
            [
                "--model",
                "opus",
                "--effort",
                "xhigh",
                "--permission-mode",
                "plan",
                "--settings",
                r#"{"fastMode":true,"showThinkingSummaries":true}"#,
                "--resume",
                "abc",
                "--fork-session"
            ]
        );
    }

    #[test]
    fn standard_speed_adds_nothing_but_thinking_summaries() {
        let standard = RunOptions { speed: Some("standard".into()), ..Default::default() };
        let args = cli_args(&turn(standard), None, None).unwrap();
        assert_eq!(args.iter().filter(|a| *a == "--settings").count(), 1);
        let at = args.iter().position(|a| a == "--settings").unwrap();
        let settings: Value = serde_json::from_str(&args[at + 1]).unwrap();
        assert_eq!(settings, json!({ "showThinkingSummaries": true }));
        // Fast output joins the same settings, passed once.
        let fast = cli_args(&turn(RunOptions { speed: Some("fast".into()), ..Default::default() }), None, None).unwrap();
        assert_eq!(fast.iter().filter(|a| *a == "--settings").count(), 1);
        let at = fast.iter().position(|a| a == "--settings").unwrap();
        let settings: Value = serde_json::from_str(&fast[at + 1]).unwrap();
        assert_eq!(settings, json!({ "fastMode": true, "showThinkingSummaries": true }));
    }

    #[test]
    fn nothing_picked_leaves_the_agent_on_its_own_settings() {
        let args = cli_args(&turn(RunOptions::default()), None, None).unwrap();
        assert!(!args.iter().any(|a| a == "--model" || a == "--effort" || a == "--permission-mode"));
        // The fallback only fills in for a model that was not picked.
        let args = cli_args(&turn(RunOptions::default()), Some("haiku".into()), None).unwrap();
        assert!(args.windows(2).any(|pair| pair == ["--model", "haiku"]));
    }

    #[test]
    fn values_that_are_not_options_are_refused() {
        let with = |options| cli_args(&turn(options), None, None);
        assert!(with(RunOptions { model: Some("--resume".into()), ..Default::default() }).is_err());
        assert!(with(RunOptions { model: Some("a b".into()), ..Default::default() }).is_err());
        assert!(with(RunOptions { effort: Some("extreme".into()), ..Default::default() }).is_err());
        assert!(with(RunOptions { mode: Some("dontAsk".into()), ..Default::default() }).is_err());
        assert!(with(RunOptions { speed: Some("ludicrous".into()), ..Default::default() }).is_err());
        assert!(with(RunOptions { model: Some("claude-opus-5-5[1m]".into()), ..Default::default() }).is_ok());
    }

    #[test]
    fn a_plan_is_shown_in_full() {
        let input = json!({ "plan": "1. Write notes.txt\n2. Read it back\n", "planFilePath": "/x/plan.md" });
        assert_eq!(approval_title("ExitPlanMode"), "Claude Code has a plan");
        assert_eq!(approval_detail("ExitPlanMode", &input, "/work"), "1. Write notes.txt\n2. Read it back");
    }

    #[test]
    fn an_approval_says_why_it_was_asked() {
        let asked = |reason: Value| json!({ "subtype": "can_use_tool", "decision_reason": reason, "decision_reason_type": "safetyCheck" });
        assert_eq!(approval_note("Bash", &asked(json!(" Uses a zsh flag\n"))).as_deref(), Some("Uses a zsh flag"));
        assert_eq!(approval_note("Bash", &asked(json!(" \n"))), None);
        assert_eq!(approval_note("Bash", &asked(Value::Null)), None);
        assert_eq!(approval_note("Bash", &json!({ "subtype": "can_use_tool" })), None);
        // A plan's note says what a yes does, and questions have none.
        assert_eq!(approval_note("ExitPlanMode", &asked(json!("Asks"))), None);
        assert_eq!(approval_note("AskUserQuestion", &asked(json!("Asks"))), None);
    }

    /// With full access Claude Code still asks when its safety check stops a step, and offers no rule to keep.
    #[test]
    fn a_safety_checks_reason_is_on_the_card() {
        let (app, root) = crate::e2e::app_with_a_project();
        a_thread(&app);
        handle_event(&app, "t", "/work", &json!({ "type": "control_request", "request_id": "r-1", "request": {
            "subtype": "can_use_tool", "tool_name": "Bash", "input": { "command": "echo ${(P)name}" },
            "permission_suggestions": [], "decision_reason": "Uses a zsh flag", "decision_reason_type": "safetyCheck",
        } }));
        let thread = crate::e2e::current(&app, "t");
        assert!(matches!(&thread.items[..], [Item::Approval { detail, note: Some(note), can_always: false, state: ApprovalState::Pending, .. }]
            if detail == "echo ${(P)name}" && note == "Uses a zsh flag"), "{:?}", thread.items);
        assert_eq!(thread.status, Status::Waiting);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_screenshot_tool_is_named_for_what_it_does() {
        let none = json!({});
        assert_eq!(tool_summary("mcp__browser__take_screenshot", &none, "/work"), "Took a screenshot");
        assert_eq!(tool_summary("mcp__browser__click", &none, "/work"), "Used mcp__browser__click");
    }

    #[test]
    fn a_tool_lookup_and_a_file_the_browser_wrote_say_what_they_were() {
        let none = json!({});
        assert_eq!(tool_summary("ToolSearch", &none, "/work"), "Looked up tools");
        let outline = json!({ "file_path": "/data/browser/out/thread-1/page-2026-11-27T07-00-16-793Z.yml" });
        assert_eq!(tool_summary("Read", &outline, "/work"), "Read the page");
        let own = json!({ "file_path": "/work/browser/out/page-1.yml" });
        assert_eq!(tool_summary("Read", &own, "/work"), "Read browser/out/page-1.yml");
    }

    #[test]
    fn questions_go_back_with_their_answers() {
        let input = json!({ "questions": [
            { "question": "Which icons?", "header": "Icons", "multiSelect": false, "options": [
                { "label": "Button icons", "description": "The small ones", "preview": "<svg/>" },
                { "label": "None", "description": "Keep them" },
            ] },
            { "question": "Where?", "header": "Where", "multiSelect": true, "options": [
                { "label": "Chips", "description": "" }, { "label": "Rows", "description": "" },
            ] },
        ] });
        let ask = questions_asked(&input).expect("reads as questions");
        assert_eq!(ask.questions.len(), 2);
        assert!(ask.questions[1].multi_select);
        assert_eq!(ask.questions[0].options[0].preview.as_deref(), Some("<svg/>"));
        let said = with_answers(&input, &ask, &["Button icons".into(), "Chips, Rows".into()]);
        assert_eq!(said["answers"], json!({ "Which icons?": "Button icons", "Where?": "Chips, Rows" }));
        assert_eq!(said["annotations"], json!({ "Which icons?": { "preview": "<svg/>" } }));
        assert_eq!(said["questions"], input["questions"]);
        // Not questions: the card asks to allow the step, as for any tool.
        assert!(questions_asked(&json!({ "questions": [] })).is_none());
        assert!(questions_asked(&json!({ "command": "ls" })).is_none());
    }

    #[test]
    fn command_summaries_keep_the_first_line() {
        let input = json!({ "command": "cargo test -p router\necho done" });
        assert_eq!(tool_summary("Bash", &input, "/work"), "Ran cargo test -p router");
        assert_eq!(approval_detail("Bash", &input, "/work"), "cargo test -p router\necho done");
    }

    #[test]
    fn a_long_command_or_path_is_shown_whole() {
        let mkdir = "mkdir -p /private/tmp/claude-501/-Users-rika-Desktop-project-ruddy-app/29dda503-5e1a-4bd6-9f0c-0d2f3b6a1c77/scratchpad/readme-art";
        assert_eq!(tool_summary("Bash", &json!({ "command": mkdir }), "/work"), format!("Ran {mkdir}"));
        let pattern = "/private/tmp/claude-501/-Users-rika-Desktop-project-ruddy-app/**/scratchpad/*.png";
        assert_eq!(tool_summary("Glob", &json!({ "pattern": pattern }), "/work"), format!("Searched for {pattern}"));
        let url = format!("https://example.com/{}", "a".repeat(200));
        assert_eq!(tool_summary("WebFetch", &json!({ "url": url }), "/work"), format!("Fetched {url}"));
        // A line that is a whole script is cut, with a mark that it was.
        let script = format!("python3 -c '{}'", "x".repeat(3000));
        assert_eq!(tool_summary("Bash", &json!({ "command": script }), "/work").chars().count(), "Ran ".len() + WHOLE + 1);
    }
}

#[cfg(test)]
mod writing_tests {
    use super::*;

    fn delta(index: u64, words: &str) -> Value {
        json!({ "type": "content_block_delta", "index": index, "delta": { "type": "text_delta", "text": words } })
    }

    /// The order Claude Code 2.1.337 sends a message in, with `--include-partial-messages`: its
    /// whole text block comes after the block's last words and before the block stops.
    #[test]
    fn a_reply_shows_as_it_is_written_and_its_whole_block_takes_its_place() {
        let mut writing = Writing::default();
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        assert_eq!(writing.on(&json!({ "type": "message_start", "message": { "id": "msg_1" } }), at(0)), None);
        assert_eq!(writing.on(&json!({ "type": "content_block_start", "index": 0, "content_block": { "type": "text", "text": "" } }), at(0)), None);
        let Some(Shown::Words(item, words)) = writing.on(&delta(0, "Rivers car"), at(10)) else { panic!() };
        assert_eq!(words, "Rivers car");
        // Words soon after wait for the next telling.
        assert_eq!(writing.on(&delta(0, "ry water"), at(40)), None);
        assert_eq!(writing.on(&delta(0, " to the sea."), at(100)), Some(Shown::Words(item.clone(), "Rivers carry water to the sea.".to_string())));
        // A step's input is not words of the reply.
        assert_eq!(writing.on(&json!({ "type": "content_block_start", "index": 1, "content_block": { "type": "tool_use" } }), at(110)), None);
        assert_eq!(writing.on(&json!({ "type": "content_block_delta", "index": 1, "delta": { "type": "input_json_delta", "partial_json": "{" } }), at(300)), None);
        // The whole block is shown as the same item, once.
        assert_eq!(writing.written("msg_2", false, at(305)), None);
        assert_eq!(writing.written("msg_1", false, at(305)).map(|(id, _)| id), Some(item));
        assert_eq!(writing.written("msg_1", false, at(305)), None);
        assert_eq!(writing.on(&json!({ "type": "content_block_stop", "index": 0 }), at(310)), None);
    }

    #[test]
    fn a_blocks_last_words_show_when_it_stops() {
        let mut writing = Writing::default();
        let start = Instant::now();
        writing.on(&json!({ "type": "message_start", "message": { "id": "m" } }), start);
        writing.on(&json!({ "type": "content_block_start", "index": 0, "content_block": { "type": "text" } }), start);
        let Some(Shown::Words(item, _)) = writing.on(&delta(0, "One "), start) else { panic!() };
        assert_eq!(writing.on(&delta(0, "two."), start + Duration::from_millis(5)), None);
        assert_eq!(writing.on(&json!({ "type": "content_block_stop", "index": 0 }), start + Duration::from_millis(6)), Some(Shown::Words(item, "One two.".to_string())));
    }

    #[test]
    fn words_go_in_the_item_that_shows_them() {
        let mut thread: Thread = serde_json::from_value(json!({
            "id": "t", "projectId": "p", "title": "", "agent": "claude", "status": "working", "createdAt": 0, "lastActiveAt": 0, "items": []
        }))
        .unwrap();
        show_words(&mut thread, "a".into(), "Riv".into());
        show_words(&mut thread, "a".into(), "Rivers".into());
        show_words(&mut thread, "b".into(), "Seas".into());
        let texts: Vec<_> = thread.items.iter().filter_map(|item| if let Item::Text { id, text, .. } = item { Some((id.as_str(), text.as_str())) } else { None }).collect();
        assert_eq!(texts, [("a", "Rivers"), ("b", "Seas")]);
    }

    fn thinking(index: u64, words: &str) -> Value {
        json!({ "type": "content_block_delta", "index": index, "delta": { "type": "thinking_delta", "thinking": words } })
    }

    /// Thinking streams like words, as a thought timed from its block's start.
    #[test]
    fn thinking_shows_as_it_streams_and_is_timed() {
        let mut writing = Writing::default();
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        writing.on(&json!({ "type": "message_start", "message": { "id": "m" } }), at(0));
        writing.on(&json!({ "type": "content_block_start", "index": 0, "content_block": { "type": "thinking", "thinking": "", "signature": "" } }), at(0));
        let Some(Shown::Thought { item, text, ms }) = writing.on(&thinking(0, "Read the "), at(500)) else { panic!() };
        assert_eq!((text.as_str(), ms), ("Read the", Some(500)));
        assert_eq!(writing.on(&thinking(0, "file."), at(520)), None);
        // A signature is not words.
        assert_eq!(writing.on(&json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "signature_delta", "signature": "sig" } }), at(900)), None);
        // The whole block takes the same item, timed to now.
        assert_eq!(writing.written("m", false, at(1200)), None);
        assert_eq!(writing.written("m", true, at(1200)), Some((item, Some(1200))));
        assert_eq!(writing.on(&json!({ "type": "content_block_stop", "index": 0 }), at(1300)), None);
    }

    fn thread() -> Thread {
        serde_json::from_value(json!({
            "id": "t", "projectId": "p", "title": "", "agent": "claude", "status": "working", "createdAt": 0, "lastActiveAt": 0, "items": []
        }))
        .unwrap()
    }

    #[test]
    fn a_thought_stays_where_it_was_shown() {
        let mut thread = thread();
        show_thought(&mut thread, "a".into(), "Read".into(), Some(100), false);
        show_words(&mut thread, "b".into(), "Seas".into());
        let at = match &thread.items[0] { Item::Thought { at, .. } => *at, _ => panic!() };
        show_thought(&mut thread, "a".into(), "Read it first.".into(), Some(900), false);
        assert_eq!(thread.items.len(), 2);
        assert!(matches!(&thread.items[0], Item::Thought { id, at: same, text, ms: Some(900), redacted: false } if id == "a" && *same == at && text == "Read it first."));
        assert!(matches!(&thread.items[1], Item::Text { id, .. } if id == "b"));
        // A thought kept back is said so, and is not written out as such when it is not.
        show_thought(&mut thread, "c".into(), String::new(), None, true);
        let saved = serde_json::to_value(&thread.items).unwrap();
        assert_eq!(saved[2]["redacted"], true);
        assert!(saved[0].get("redacted").is_none());
        // Older threads, saved without it, still read.
        let old: Item = serde_json::from_value(json!({ "kind": "thought", "id": "x", "at": 1, "text": "Hm." })).unwrap();
        assert!(matches!(old, Item::Thought { redacted: false, .. }));
    }
}

#[cfg(test)]
mod goal_tests {
    use super::*;

    fn a_thread(app: &AppHandle<tauri::test::MockRuntime>) {
        let thread: Thread = serde_json::from_value(json!({
            "id": "t", "projectId": "p", "title": "Goals", "agent": "claude",
            "createdAt": 0, "lastActiveAt": 0, "status": "working", "items": [],
        })).unwrap();
        app.state::<AppState>().store.lock().unwrap().data.threads.push(thread);
    }

    fn goal_of(app: &AppHandle<tauri::test::MockRuntime>) -> Option<(String, GoalState, Option<String>, u64)> {
        crate::e2e::current(app, "t").goal.map(|goal| (goal.text, goal.state, goal.note, goal.tokens))
    }

    fn with_goal(app: &AppHandle<tauri::test::MockRuntime>, state: GoalState, status: Status) {
        update_thread(app, "t", false, |thread| {
            goal_begins(thread, GoalAsk::Set("the tests pass".into()), &RunOptions { effort: Some("low".into()), ..Default::default() });
            thread.goal.as_mut().unwrap().state = state;
            thread.status = status;
        });
    }

    fn one(text: &str) -> Vec<Message> {
        vec![Message { id: "m".into(), text: text.into(), attachments: Vec::new() }]
    }

    #[test]
    fn a_goal_is_read_only_from_a_whole_message_of_its_own() {
        assert_eq!(goal_command("/goal the tests pass"), Some(GoalAsk::Set("the tests pass".into())));
        assert_eq!(goal_command("  /goal\nthe tests pass\n"), Some(GoalAsk::Set("the tests pass".into())));
        for word in GOAL_ENDS {
            assert_eq!(goal_command(&format!("/goal {}", word.to_uppercase())), Some(GoalAsk::Clear));
        }
        for other in ["/goal", "/goal  ", "/goals are good", "set a /goal now", "goal x", ""] {
            assert_eq!(goal_command(other), None, "{other:?}");
        }
        assert_eq!(goal_command("/goal clear the old logs"), Some(GoalAsk::Set("clear the old logs".into())));
    }

    #[test]
    fn a_goal_begins_with_the_turn_it_is_set_in_and_goes_when_it_is_cleared() {
        let (app, root) = crate::e2e::app_with_a_project();
        a_thread(&app);
        let options = RunOptions { effort: Some("low".into()), ..Default::default() };
        goal_asked(&app, "t", &one("say hello"), &options);
        assert_eq!(goal_of(&app), None);
        // With another message beside it, it is plain words.
        goal_asked(&app, "t", &one("/goal the tests pass").into_iter().chain(one("and this")).collect::<Vec<_>>(), &options);
        assert_eq!(goal_of(&app), None);
        goal_asked(&app, "t", &one("/goal the tests pass"), &options);
        assert_eq!(goal_of(&app), Some(("the tests pass".into(), GoalState::Active, None, 0)));
        assert_eq!(crate::e2e::current(&app, "t").goal.unwrap().options, options);
        goal_asked(&app, "t", &one("/goal stop"), &options);
        assert_eq!(goal_of(&app), None);
        std::fs::remove_dir_all(root).unwrap();
    }

    /// One that waited for the turn before it is the thread's goal once Claude Code starts on it.
    #[test]
    fn a_queued_goal_begins_when_claude_starts_on_it() {
        let (app, root) = crate::e2e::app_with_a_project();
        a_thread(&app);
        let child = std::process::Command::new("sh").arg("-c").arg("cat > /dev/null").stdin(Stdio::piped()).spawn().unwrap();
        stand_in_run(&app, "t", child, RunOptions::default());
        update_thread(&app, "t", false, |thread| {
            thread.items.push(serde_json::from_value(json!({ "kind": "user", "id": "g", "at": 1, "text": "/goal the tests pass", "followUp": "queued" })).unwrap());
        });
        app.state::<AppState>().runs.lock().unwrap().get_mut("t").unwrap().unread.insert("u1".into(), "g".into());
        assert_eq!(goal_of(&app), None);
        handle_event(&app, "t", "", &json!({ "type": "command_lifecycle", "command_uuid": "u1", "state": "started" }));
        assert_eq!(goal_of(&app).map(|goal| goal.1), Some(GoalState::Active));
        let mut run = app.state::<AppState>().runs.lock().unwrap().remove("t").unwrap();
        run.stdin = None;
        let _ = run.child.wait();
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_goal_counts_what_its_turn_writes_and_settles_with_the_result() {
        let (app, root) = crate::e2e::app_with_a_project();
        a_thread(&app);
        with_goal(&app, GoalState::Active, Status::Working);
        let wrote = |tokens: u64| handle_event(&app, "t", "", &json!({ "type": "stream_event", "event": { "type": "message_delta", "usage": { "output_tokens": tokens } } }));
        wrote(40);
        wrote(2);
        assert_eq!(goal_of(&app), Some(("the tests pass".into(), GoalState::Active, None, 42)));
        handle_event(&app, "t", "", &json!({ "type": "result", "is_error": false, "session_id": "no-such-session", "usage": { "output_tokens": 42 } }));
        assert_eq!(goal_of(&app), Some(("the tests pass".into(), GoalState::Met, None, 42)));

        // Nothing was counted as it went: the result says it. A failed turn leaves the goal paused.
        with_goal(&app, GoalState::Active, Status::Working);
        update_thread(&app, "t", false, |thread| thread.goal = None);
        with_goal(&app, GoalState::Active, Status::Working);
        handle_event(&app, "t", "", &json!({ "type": "result", "is_error": true, "result": "Broke.", "session_id": "no-such-session", "usage": { "output_tokens": 7 } }));
        assert_eq!(goal_of(&app), Some(("the tests pass".into(), GoalState::Paused, Some("The turn failed.".into()), 7)));
        std::fs::remove_dir_all(root).unwrap();
    }

    /// The lines are the ones Claude Code 2.1.354 wrote for a goal that was met, and one cleared.
    #[test]
    fn the_session_record_says_whether_a_goal_is_met() {
        let line = |status: Value| json!({ "type": "attachment", "attachment": status }).to_string();
        let set = line(json!({ "type": "goal_status", "met": false, "sentinel": true, "condition": "a.txt exists" }));
        let met = line(json!({ "type": "goal_status", "met": true, "condition": "a.txt exists", "reason": "It does.", "iterations": 1, "durationMs": 2771, "tokens": 302 }));
        let cleared = line(json!({ "type": "goal_status", "met": true, "sentinel": true, "condition": "a.txt exists" }));
        let talk = json!({ "type": "user", "message": { "content": "what is \"goal_status\"?" } }).to_string();
        let seen = |lines: &[&String]| goal_in_record(&lines.iter().map(|line| line.as_str()).collect::<Vec<_>>().join("\n"), "a.txt exists");
        assert_eq!(seen(&[&set, &talk]), Some(GoalSeen::default()));
        assert_eq!(seen(&[&set, &met, &talk]), Some(GoalSeen { met: true, tokens: Some(302), secs: Some(2) }));
        assert_eq!(seen(&[&set, &cleared]).map(|seen| seen.met), Some(false));
        // Set again since: the word on the last one does not count for this one.
        assert_eq!(seen(&[&set, &met, &set]), Some(GoalSeen::default()));
        assert_eq!(seen(&[&talk]), None);
        assert_eq!(goal_in_record(&met, "something else"), None);
    }

    #[test]
    fn a_goal_settles_by_the_record_first_and_then_by_how_the_turn_ended() {
        let settle = |was: GoalState, notice: Option<&str>, seen: Option<GoalSeen>, end: GoalEnd| {
            let mut thread: Thread = serde_json::from_value(json!({
                "id": "t", "projectId": "p", "title": "G", "agent": "claude", "createdAt": 0, "lastActiveAt": 0, "status": "working",
                "items": [{ "kind": "user", "id": "u", "at": 1, "text": "/goal x" }],
            })).unwrap();
            goal_begins(&mut thread, GoalAsk::Set("x".into()), &RunOptions::default());
            thread.goal.as_mut().unwrap().state = was;
            if let Some(notice) = notice {
                thread.notice(notice);
            }
            goal_settled(&mut thread, seen, end);
            let goal = thread.goal.unwrap();
            (goal.state, goal.note, goal.tokens, goal.secs)
        };
        let met = || Some(GoalSeen { met: true, tokens: Some(302), secs: Some(2) });
        let unmet = || Some(GoalSeen::default());
        let said = |state, note: &str| (state, Some(note.to_string()), 0, 0);
        use GoalState::*;
        assert_eq!(settle(Active, None, met(), GoalEnd::Clean), (Met, None, 302, 2));
        assert_eq!(settle(Active, None, None, GoalEnd::Clean), (Met, None, 0, 0));
        assert_eq!(settle(Active, None, unmet(), GoalEnd::Clean), said(Paused, "The turn ended before it was met."));
        assert_eq!(settle(Active, None, unmet(), GoalEnd::Stopped), said(Paused, "Stopped."));
        assert_eq!(settle(Active, None, None, GoalEnd::Failed), said(Paused, "The turn failed."));
        assert_eq!(settle(Active, Some("Reached the 5-hour usage limit, resets in 2 h"), None, GoalEnd::Failed), said(Stuck, "Your Claude usage limit was reached."));
        // Claude Code keeps a paused goal: a later turn can meet it, and nothing else moves it.
        assert_eq!(settle(Paused, None, met(), GoalEnd::Clean).0, Met);
        assert_eq!(settle(Paused, None, None, GoalEnd::Clean).0, Paused);
    }

    #[test]
    fn a_goal_claude_gives_up_is_stuck_and_says_why() {
        assert_eq!(goal_given_up("Goal paused \u{b7} the goal check timed out \u{b7} send a message to continue").as_deref(), Some("The goal check timed out."));
        assert_eq!(goal_given_up("Retrying the request"), None);
        let (app, root) = crate::e2e::app_with_a_project();
        a_thread(&app);
        with_goal(&app, GoalState::Active, Status::Working);
        handle_event(&app, "t", "", &json!({ "type": "system", "subtype": "notification", "text": "Goal paused \u{b7} usage limit reached \u{b7} send a message to continue" }));
        handle_event(&app, "t", "", &json!({ "type": "result", "is_error": false, "session_id": "no-such-session" }));
        assert_eq!(goal_of(&app), Some(("the tests pass".into(), GoalState::Stuck, Some("Usage limit reached.".into()), 0)));
        std::fs::remove_dir_all(root).unwrap();
    }

    /// Stop ends the process before any result: the goal is paused as the run goes.
    #[cfg(unix)]
    #[test]
    fn stopping_a_goals_turn_pauses_it_and_clearing_it_stops_the_turn() {
        let (app, root) = crate::e2e::app_with_a_project();
        a_thread(&app);
        let session = format!("s-{}", new_id());
        update_thread(&app, "t", false, |thread| thread.session_id = Some(session.clone()));
        let at_work = || {
            let mut child = std::process::Command::new("sleep").arg("30").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
            let (pid, stdout) = (child.id(), child.stdout.take().unwrap());
            stand_in_run(&app, "t", child, RunOptions::default());
            with_goal(&app, GoalState::Active, Status::Working);
            let app = app.clone();
            thread::spawn(move || read_events(app, "t".into(), String::new(), pid, stdout, thread::spawn(String::new)))
        };
        let reader = at_work();
        stop(&app, "t");
        reader.join().unwrap();
        assert_eq!(goal_of(&app), Some(("the tests pass".into(), GoalState::Paused, Some("Stopped.".into()), 0)));
        assert!(!SAID_ONCE.lock().unwrap().contains_key(&session));

        let reader = at_work();
        goal_do(&app, "t", "goal-clear").unwrap();
        reader.join().unwrap();
        let thread = crate::e2e::current(&app, "t");
        assert_eq!((thread.goal, thread.status), (None, Status::Idle));
        // Claude Code keeps its own goal through a stop, so it is told to let go of it.
        assert!(SAID_ONCE.lock().unwrap().get(&session).is_some_and(|said| said.contains("/goal clear")));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_goal_claude_does_not_let_go_of_stays_in_the_strip() {
        let (app, root) = crate::e2e::app_with_a_project();
        a_thread(&app);
        update_thread(&app, "t", false, |thread| thread.session_id = Some("refuses-1".into()));
        with_goal(&app, GoalState::Paused, Status::Idle);
        assert_eq!(goal_do(&app, "t", "goal-clear"), Err("Claude Code kept its goal for this session.".into()));
        assert_eq!(goal_of(&app).map(|goal| goal.1), Some(GoalState::Paused));
        // With no session there is no one else to ask.
        update_thread(&app, "t", false, |thread| thread.session_id = None);
        goal_do(&app, "t", "goal-clear").unwrap();
        assert_eq!(goal_of(&app), None);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_strip_clears_dismisses_and_carries_on_a_goal() {
        let (app, root) = crate::e2e::app_with_a_project();
        a_thread(&app);
        let session = format!("s-{}", new_id());
        update_thread(&app, "t", false, |thread| thread.session_id = Some(session.clone()));
        assert_eq!(goal_do(&app, "t", "goal-clear"), Err("This thread has no goal.".into()));
        // One that is met Claude Code has let go of itself.
        with_goal(&app, GoalState::Met, Status::Idle);
        goal_do(&app, "t", "goal-dismiss").unwrap();
        assert_eq!(goal_of(&app), None);
        assert!(!SAID_ONCE.lock().unwrap().contains_key(&session));
        with_goal(&app, GoalState::Paused, Status::Idle);
        // By way of the command the window sends, for a Claude thread.
        crate::thread_do(app.clone(), "t".into(), "goal-clear".into(), None).unwrap();
        assert_eq!(goal_of(&app), None);
        assert!(SAID_ONCE.lock().unwrap().contains_key(&session));

        with_goal(&app, GoalState::Paused, Status::Working);
        assert_eq!(goal_do(&app, "t", "goal-resume"), Err("The agent is at work in this thread.".into()));
        assert_eq!(goal_do(&app, "t", "goal-dance"), Err("Ruddy does not know that.".into()));

        // Carried on, the goal is sent again on its own options. A process that waits takes it.
        let written = root.join("stdin.jsonl");
        let child = std::process::Command::new("sh").arg("-c").arg(format!("cat > '{}'", written.display())).stdin(Stdio::piped()).spawn().unwrap();
        stand_in_run(&app, "t", child, RunOptions { effort: Some("low".into()), ..Default::default() });
        app.state::<AppState>().runs.lock().unwrap().get_mut("t").unwrap().between_turns = true;
        update_thread(&app, "t", false, |thread| {
            thread.status = Status::Idle;
            thread.goal.as_mut().unwrap().note = Some("Stopped.".into());
        });
        goal_do(&app, "t", "goal-resume").unwrap();
        let thread = crate::e2e::current(&app, "t");
        assert_eq!(thread.status, Status::Working);
        assert!(matches!(thread.items.last(), Some(Item::User { text, .. }) if text == "/goal the tests pass"));
        let goal = thread.goal.unwrap();
        assert_eq!((goal.state, goal.note, goal.options.effort.as_deref()), (GoalState::Active, None, Some("low")));
        let mut run = app.state::<AppState>().runs.lock().unwrap().remove("t").unwrap();
        run.stdin = None;
        let _ = run.child.wait();
        assert!(std::fs::read_to_string(&written).unwrap().contains("/goal the tests pass"));
        std::fs::remove_dir_all(root).unwrap();
    }
}
