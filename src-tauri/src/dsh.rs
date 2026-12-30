//! Runs a thread's turns on DeepSeek Harness, through the Agent Client Protocol.
//!
//! DeepSeek Harness is a desktop app with a command, `dsh`, inside it. A run is
//! one `dsh --profile acp` process, started in the project folder. The two
//! sides exchange JSON-RPC messages, one per line. Ruddy says hello, opens the
//! session (a new one, or the one the thread carries on), sets the model and
//! the thinking level, and sends the prompt. The harness reports each message
//! and each step once it is whole, asks, with a request of its own, before a
//! step that goes beyond what the mode allows, and answers the prompt when the
//! turn is over. When a turn ends with nothing waiting, Ruddy closes its end
//! and the process goes.
//!
//! What is different from Claude Code and Codex:
//!
//! - A turn takes no message while it runs. A follow-up waits in the thread
//!   and starts the next turn, in the same process.
//! - The harness works freely inside what the mode allows and refuses the
//!   rest. The agent may then ask for that one step, with a reason of its
//!   own. There is no "always".
//! - The mode belongs to the session. A new session takes it from the
//!   environment it starts in. A session that is carried on only changes
//!   through the harness's other interface (`--profile sdk`), so a run in
//!   another mode than the session's makes that short call first.
//! - The interface has no call to fork a conversation, though the harness's own
//!   app can. Ruddy writes the copy that fork would write, and the run carries
//!   it on (`dsh/record.rs`). To know where a later fork can be cut, Ruddy reads
//!   where each turn ended from the harness's record of the session.
//! - Signing in happens in the harness's own app, and there is no command
//!   that says who is signed in. Ruddy asks for the models: the ones a
//!   DeepSeek account brings are listed only while signed in.
//! - The harness's own commands (`/goal`, `/plan`, `/compact`) exist only on
//!   its other interface, as does the review of a plan. So a goal, a turn in
//!   plan mode and a compaction are a run of another kind: one
//!   `dsh --profile sdk` process, told the command, which passes on the
//!   session's own record line by line and says when the command's work is
//!   over. It takes a message in the middle of a turn, has no call that stops
//!   one (a goal's round is cut by pausing the goal, anything else by ending
//!   the process), and cannot be given the run's browser.
//! - The harness's agent may set itself a goal in an ordinary turn. The
//!   harness then starts the next round by itself once the prompt is
//!   answered, where Ruddy would not see it. Such a goal is carried on in a
//!   run of the other kind.
//! - Over ACP the harness says nothing when it compacts the conversation by
//!   itself. Ruddy reads that from its record at the end of each turn, with what
//!   the harness measures by to decide when (`dsh/record.rs`). A run of the other
//!   kind passes the record on as it goes, and the thread says it at once.
//!
//! The harness calls its interfaces pre-release, so everything here reads
//! loosely: a message Ruddy does not know is passed over. Checked against
//! DeepSeek Harness 0.2.2-rc.5.

use crate::sys::RealPath;
use crate::agents::{self, AgentStatus, ModeOption, ModelOption, Options};
use crate::model::{
    now_ms, new_id, ApprovalState, Ask, Attachment, AttachmentKind, Choice, Goal, GoalState, Item, Marks, Page, Question, Ran, RunOptions, Status,
    Thread, Tokens, ToolState,
};
use crate::runner::{first_line, relative, show_thought, Answer, Message, StartArgs, WHOLE};
use crate::store::expire_approvals;
use crate::{attach, browser, context, details, outputs, pane, pictures, update_thread, AppState};
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, LazyLock, Mutex, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime};
use tauri::{AppHandle, Manager, Runtime};

/// The id threads and picks carry for this agent: the name of its command.
pub const ID: &str = "dsh";
pub const NAME: &str = "DeepSeek Harness";
/// The app the command comes in, and where the command is inside it.
#[cfg_attr(windows, allow(dead_code))]
const APP: &str = "DeepSeek Harness.app";
#[cfg_attr(windows, allow(dead_code))]
const INSIDE: &str = "Contents/Resources/runtime/cli/bin/dsh";
/// What macOS knows the app by.
#[cfg_attr(windows, allow(dead_code))]
const BUNDLE: &str = "com.deepseek.dsh";

/// What the harness may do without asking: value, name, description, risky.
/// The values are the harness's own names for its three presets, and Ruddy's for planning.
pub const MODES: [(&str, &str, &str, bool); 4] = [
    ("read-only", "Read only", "reads and answers, asks before each change", false),
    ("workspace-write", "This project", "works inside this project, asks before each step outside it", false),
    (PLAN_MODE, "Plan", "reads and proposes a plan, asks before each change until you approve it", false),
    ("danger-full-access", "Full access", "changes files and runs commands anywhere without asking", true),
];

/// The mode a run gets when none was picked: the harness's own.
pub const USUAL_MODE: &str = "workspace-write";

/// The mode in which the harness plans first. It is not one of its presets: a way of working
/// it is put in by a command of its own, and leaves once the plan is approved.
pub const PLAN_MODE: &str = "plan";
/// What the harness may do without asking while it plans. Plan mode itself holds nothing back.
const PLANS_IN: &str = "read-only";
/// The preset an approved plan is carried out in. While a plan is made the picker says Plan,
/// so it cannot say this as well: the plan's card does.
const CARRIES_OUT: &str = "workspace-write";
const CARRIES_OUT_NOTE: &str =
    "Approved, DeepSeek Harness carries the plan out in This project: it works inside this project and asks before each step outside it.";

/// The words after `/goal` that end a goal.
const GOAL_ENDS: [&str; 6] = ["clear", "stop", "off", "reset", "none", "cancel"];
/// Why a goal is held, where the harness does not say.
const STOPPED: &str = "You pressed Stop.";
const NOT_FINISHED: &str = "Its last turn did not finish.";
const LEFT: &str = "Nothing is working towards it now.";

/// The route a DeepSeek account's models are reached by. They are listed only while signed in.
const ACCOUNT: &str = "deepseek-account";
/// The route the harness starts on by itself. It wants an API key.
const SHIPPED: (&str, &str) = ("deepseek-official", "deepseek-v4-flash");
/// The variable an API key is read from, when one is exported.
const KEY: &str = "DEEPSEEK_API_KEY";

/// The version of the protocol Ruddy speaks.
const PROTOCOL: u64 = 1;
/// How long a process may take to go once Ruddy has closed its end.
const GOES_WITHIN: Duration = Duration::from_secs(4);
/// How long the harness may take over a question that starts no turn.
const PATIENCE: Duration = Duration::from_secs(20);
/// How long what the harness listed is believed while the sign-in has not changed.
const LISTED_FOR: Duration = Duration::from_secs(600);
/// The same, for a list without an account's models: it is the one that changes when the user signs in.
const UNSURE_FOR: Duration = Duration::from_secs(20);
/// How long a turn's end is waited for in the harness's record. The harness writes it down a
/// few milliseconds after it answers the prompt.
const NOTED_WITHIN: Duration = Duration::from_millis(400);

/// Where Ruddy keeps the little it writes for the harness. Set once, as the app starts.
static WORK: OnceLock<PathBuf> = OnceLock::new();

/// Says where Ruddy's own files for the harness go: a folder in the app data.
pub fn settle(dir: &Path) {
    let _ = WORK.set(dir.to_path_buf());
}

fn work_dir() -> PathBuf {
    WORK.get().cloned().unwrap_or_else(|| std::env::temp_dir().join("ruddy-dsh"))
}

/// The harness's command: the one chosen in Settings, on the PATH as the npm package puts it, or
/// inside the app (`find.rs` looks in each).
pub fn find() -> Option<PathBuf> {
    agents::find_bin(ID)
}

/// The folder of the command inside the harness's app, in `applications`.
#[cfg_attr(windows, allow(dead_code))]
pub fn cli_dir(applications: &Path) -> PathBuf {
    let inside = Path::new(INSIDE);
    applications.join(APP).join(inside.parent().unwrap_or(inside))
}

/// The harness's own folder, where it keeps its sessions and its sign-in.
fn harness_home() -> Option<PathBuf> {
    std::env::var_os("DSH_HOME")
        .filter(|home| !home.is_empty())
        .map(PathBuf::from)
        .or_else(|| crate::sys::home_var().map(|home| PathBuf::from(home).join(".dsh")))
}

/// The harness home that runs in `cwd` use: the user's, unless a test set one up for the folder.
fn home_for(cwd: &str) -> Option<PathBuf> {
    #[cfg(test)]
    if let Some(launch) = tests::launch_for(cwd) {
        return launch.home();
    }
    let _ = cwd;
    harness_home()
}

/// A place in the harness's record as a thread keeps it (`Item::User::after`, `Thread::leaf`):
/// the number of the event that ended a turn.
fn place(point: &str) -> Result<u64, String> {
    point.parse().map_err(|_| "Ruddy’s note of where to fork from is not one DeepSeek Harness would know.".to_string())
}

/// Where the session's last finished turn ends in the harness's own record, as a thread
/// keeps it. `None` if no turn has finished, or the record cannot be read.
pub fn leaf(cwd: &str, session: &str) -> Option<String> {
    let record = record::Record::read(&home_for(cwd)?, session).ok()?;
    record.leaf().map(|seq| seq.to_string())
}

/// Where a fork of the session is cut: at `point`, or with none after its last finished
/// turn. An error says why the session cannot be forked there.
pub fn fork_point(cwd: &str, session: &str, point: Option<&str>) -> Result<String, String> {
    let home = home_for(cwd).ok_or("Ruddy could not find where DeepSeek Harness keeps its conversations.")?;
    let point = point.map(place).transpose()?;
    record::Record::read(&home, session)?.boundary(point).map(|seq| seq.to_string())
}

/// When the harness's sign-in file last changed, and how long it is. Ruddy never opens it.
fn sign_in_file() -> Option<(SystemTime, u64)> {
    let about = harness_home()?.join(".credentials.yaml").metadata().ok()?;
    Some((about.modified().ok()?, about.len()))
}

/// A model as the harness names one: the route it is reached by, and its name there.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Route {
    provider: String,
    model: String,
}

impl Route {
    /// From the picker's value: `deepseek-account/deepseek-flash`.
    fn picked(value: &str) -> Option<Self> {
        let (provider, model) = value.split_once('/')?;
        Self::of(provider, model)
    }

    /// From the harness's own value, a list written as text: `["deepseek-account","deepseek-flash"]`.
    fn listed(value: &str) -> Option<Self> {
        let parts: Vec<String> = serde_json::from_str(value).ok()?;
        match parts.as_slice() {
            [provider, model] => Self::of(provider, model),
            _ => None,
        }
    }

    /// Both names go into a settings file and onto a command line, so they must look like names.
    fn of(provider: &str, model: &str) -> Option<Self> {
        let plain = |text: &str, more: &str| {
            !text.is_empty()
                && text.len() <= 80
                && !text.starts_with('-')
                && text.chars().all(|c| c.is_ascii_alphanumeric() || "-._".contains(c) || more.contains(c))
        };
        (plain(provider, "") && plain(model, ":/@")).then(|| Self { provider: provider.into(), model: model.into() })
    }

    fn value(&self) -> String {
        format!("{}/{}", self.provider, self.model)
    }

    fn wire(&self) -> String {
        json!([self.provider, self.model]).to_string()
    }
}

/// What a run asks the harness for, worked out from the pickers before anything starts.
#[derive(Debug, PartialEq, Eq)]
struct Settings {
    route: Option<Route>,
    effort: Option<String>,
    mode: &'static str,
}

impl Settings {
    /// `fallback_model` is used when no model was picked.
    fn from(options: &RunOptions, fallback_model: Option<String>) -> Result<Self, String> {
        let route = match options.model.clone().or(fallback_model) {
            Some(model) => Some(Route::picked(&model).ok_or_else(|| format!("“{model}” is not a model of DeepSeek Harness."))?),
            None => None,
        };
        if let Some(effort) = &options.effort {
            // The harness names its own levels, and refuses one it does not know.
            let plain = !effort.is_empty() && effort.len() <= 24 && effort.chars().all(|c| c.is_ascii_lowercase());
            if !plain {
                return Err(format!("“{effort}” is not a thinking level Ruddy can pass on."));
            }
        }
        let picked = options.mode.as_deref().unwrap_or(USUAL_MODE);
        let (mode, ..) =
            MODES.iter().find(|(value, ..)| *value == picked).ok_or_else(|| format!("“{picked}” is not a mode DeepSeek Harness has."))?;
        match options.speed.as_deref() {
            None | Some("standard") => {}
            Some(other) => return Err(format!("DeepSeek Harness has no “{other}” speed.")),
        }
        Ok(Self { route, effort: options.effort.clone(), mode })
    }

    /// What the harness may do without asking in this mode, by its own name for that.
    fn preset(&self) -> &'static str {
        if self.mode == PLAN_MODE { PLANS_IN } else { self.mode }
    }
}

/// Which of the harness's two interfaces a run talks through.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Face {
    /// `--profile acp`: a prompt at a time, each answered when its turn is over.
    Acp,
    /// `--profile sdk`: the one that runs the harness's own commands. The run is there for one of them.
    Sdk(Work),
}

/// What a run on the harness's other interface is there to do.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Work {
    /// Set a goal, and work towards it round after round.
    Goal(String),
    /// Carry on the goal the session has.
    GoalOn,
    /// One word said to the session's goal with nothing running: `clear`, or `pause`.
    GoalWord(&'static str),
    /// A turn in plan mode: the plan is put to the user before anything is carried out.
    Plan,
    /// Sum up the conversation so far, and carry on from the summary. What was written after
    /// `/compact`, if anything, is kept to say that the harness has no use for it.
    Compact(Option<String>),
}

/// What a message asks of the session's goal, if it is a goal command: `/goal <what must be
/// true>`, `/goal clear`, `/goal pause`, `/goal resume`.
fn goal_command(text: &str) -> Option<Work> {
    let rest = text.trim().strip_prefix("/goal")?;
    if rest.chars().next().is_some_and(|next| !next.is_whitespace()) {
        return None;
    }
    let words = rest.trim();
    if words.is_empty() {
        return None;
    }
    Some(match words.to_lowercase().as_str() {
        "resume" => Work::GoalOn,
        "pause" => Work::GoalWord("pause"),
        word if GOAL_ENDS.contains(&word) => Work::GoalWord("clear"),
        _ => Work::Goal(words.to_string()),
    })
}

/// What a message asks of the harness's own Compact: `/compact`, with or without words after it.
fn compact_command(text: &str) -> Option<Work> {
    let rest = text.trim().strip_prefix("/compact")?;
    if rest.chars().next().is_some_and(|next| !next.is_whitespace()) {
        return None;
    }
    Some(Work::Compact(Some(rest.trim().to_string()).filter(|words| !words.is_empty())))
}

/// The one of the harness's own commands that a turn's messages are, if they are one and
/// nothing else: a goal's, or `/compact`. With a file attached, the words go to the agent as
/// they are, as they do on Codex.
fn command(messages: &[Message]) -> Option<Work> {
    let [only] = messages else { return None };
    if !only.attachments.is_empty() {
        return None;
    }
    compact_command(&only.text).or_else(|| goal_command(&only.text))
}

/// Whether a message's words alone are one of the harness's commands.
fn is_command(text: &str) -> bool {
    compact_command(text).is_some() || goal_command(text).is_some()
}

/// The interface a turn goes through, and what for. A command of the harness's and a turn in
/// plan mode need the other one; everything else goes the usual way.
fn face_for(messages: &[Message], mode: &str) -> Face {
    match command(messages) {
        Some(work) => Face::Sdk(work),
        None if mode == PLAN_MODE => Face::Sdk(Work::Plan),
        None => Face::Acp,
    }
}

/// Ruddy's record of a goal, from what the harness says of it: in a line of the session's
/// record, or in what one of the agent's own goal tools returned. `was` is the record before,
/// and `why` is what held it, when this run did.
fn goal_from(goal: &Value, was: Option<&Goal>, options: &RunOptions, why: Option<&str>) -> Option<Goal> {
    let text = goal["objective"].as_str().map(str::trim).filter(|text| !text.is_empty())?.to_string();
    let same = was.filter(|was| was.text == text);
    let (state, note) = match goal["phase"].as_str().unwrap_or_default() {
        "active" => (GoalState::Active, None),
        // Why it is held is Ruddy's to say: Stop, or Ruddy closing.
        "paused" => (GoalState::Paused, why.map(str::to_string).or_else(|| same.and_then(|was| was.note.clone()))),
        "complete" => (GoalState::Met, None),
        "blocked" => (GoalState::Stuck, Some(blocked_note(&goal["blockedReason"], goal["maxGoalRounds"].as_u64()))),
        _ => (GoalState::Stuck, None),
    };
    Some(Goal {
        text,
        state,
        since: same.map_or_else(now_ms, |was| was.since),
        tokens: same.map_or(0, |was| was.tokens),
        secs: same.map_or(0, |was| was.secs),
        note,
        options: same.map_or_else(|| options.clone(), |was| was.options.clone()),
    })
}

/// Why the harness will not go on with a goal by itself, in words for the strip.
fn blocked_note(reason: &Value, rounds: Option<u64>) -> String {
    let said = reason["message"].as_str().map(str::trim).filter(|said| !said.is_empty());
    match (reason["code"].as_str(), said) {
        (Some("round-limit"), _) => match rounds {
            Some(rounds) => format!("It has taken the {rounds} rounds it may."),
            None => "It has taken as many rounds as it may.".to_string(),
        },
        (_, Some(said)) => first_line(said, 200).to_string(),
        _ => "DeepSeek Harness cannot go on with it by itself.".to_string(),
    }
}

/// What the thread says once the conversation was shortened, from the harness's own line:
/// "Compacted 7 history items (~539 tokens)."
fn compact_note(said: &str) -> String {
    let said = said.trim();
    if said.starts_with("No compactable") {
        return "There is nothing to shorten yet.".to_string();
    }
    let numbers: Vec<u64> = said.split(|c: char| !c.is_ascii_digit()).filter_map(|part| part.parse().ok()).collect();
    match numbers.as_slice() {
        [_, tokens] if said.starts_with("Compacted") => summed_up(Some(*tokens)),
        _ if said.is_empty() => "Conversation compacted.".to_string(),
        _ => said.to_string(),
    }
}

/// What the thread says once the harness summed up part of the conversation: about how much
/// of it, if it said.
fn summed_up(tokens: Option<u64>) -> String {
    match tokens.filter(|tokens| *tokens > 0) {
        Some(tokens) => format!("Conversation compacted: about {} tokens of it are now a summary.", crate::runner::tokens(tokens)),
        None => "Conversation compacted.".to_string(),
    }
}

/// What the thread says when something was written after `/compact`.
const NO_WORDS: &str = "DeepSeek Harness takes no instructions with /compact, so yours were left out.";

/// Puts the window and where the harness compacts on the thread's count, when it has one:
/// on `window`, or the window it has, given what a reply may write.
fn measure(thread: &mut Thread, window: Option<u64>, reserve: u64) {
    let Some(count) = thread.tokens.as_mut() else { return };
    if let Some(window) = window.or(count.window) {
        count.window = Some(window);
        count.compacts_at = context::dsh_compacts_at(window, reserve);
    }
}

/// Whether the harness can take these files. It reads pictures and text, not PDFs.
pub fn check(attachments: &[Attachment]) -> Result<(), String> {
    match attachments.iter().find(|file| file.kind == AttachmentKind::Pdf) {
        Some(pdf) => Err(format!(
            "DeepSeek Harness cannot read PDFs. Take {} off, or send it with a Claude Code model.",
            pdf.name
        )),
        None => Ok(()),
    }
}

/// Messages as the harness takes a prompt: pictures, attached text, then what was written.
/// `images` says whether the model the process was started on reads pictures.
fn blocks(messages: &[Message], images: bool) -> Result<Vec<Value>, String> {
    let mut prompt = Vec::new();
    for message in messages {
        check(&message.attachments)?;
        for file in &message.attachments {
            match file.kind {
                AttachmentKind::Image if !images => {
                    return Err(format!(
                        "This model of DeepSeek Harness cannot read pictures. Take {} off, or pick another model.",
                        file.name
                    ));
                }
                AttachmentKind::Image => prompt.push(json!({ "type": "image", "data": file.data, "mimeType": file.media_type })),
                // The harness joins text that follows text, so each piece ends its own paragraph.
                _ => prompt.push(text_block(&format!("{}\n\n", attach::as_text(file)))),
            }
        }
        if !message.text.is_empty() {
            prompt.push(text_block(&format!("{}\n\n", message.text)));
        }
    }
    // The last piece needs no gap after it.
    if let Some(text) = prompt.last_mut().and_then(|last| last.get_mut("text")) {
        if let Some(trimmed) = text.as_str().map(|said| said.trim_end().to_string()) {
            *text = json!(trimmed);
        }
    }
    Ok(prompt)
}

fn text_block(text: &str) -> Value {
    json!({ "type": "text", "text": text })
}

/// What the harness says a session is set to, and can be set to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct State {
    route: Option<Route>,
    models: Vec<Listed>,
    effort: Option<String>,
    efforts: Vec<String>,
}

/// A model in the harness's list.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Listed {
    route: Route,
    name: String,
    description: String,
}

/// Reads the `configOptions` of an answer: the model and the thinking level, each with its choices.
fn state(options: &Value) -> State {
    let mut state = State::default();
    let text = |from: &Value, key: &str| from[key].as_str().unwrap_or_default().to_string();
    for option in options.as_array().into_iter().flatten() {
        let current = option["currentValue"].as_str();
        let choices = option["options"].as_array().into_iter().flatten();
        match option["id"].as_str() {
            Some("model") => {
                state.route = current.and_then(Route::listed);
                // The models come under the routes they are reached by, or in one plain list.
                let models = choices.flat_map(|choice| match choice["options"].as_array() {
                    Some(inside) => inside.iter().collect::<Vec<_>>(),
                    None => vec![choice],
                });
                for model in models {
                    let Some(route) = model["value"].as_str().and_then(Route::listed) else { continue };
                    let name = text(model, "name");
                    state.models.push(Listed {
                        name: if name.is_empty() { route.model.clone() } else { name },
                        description: text(model, "description"),
                        route,
                    });
                }
            }
            Some("reasoning_effort") => {
                state.effort = current.map(str::to_string);
                state.efforts = choices.filter_map(|choice| choice["value"].as_str()).map(str::to_string).collect();
            }
            _ => {}
        }
    }
    state
}

/// How the harness is started: its command, and what a test adds to keep it away from the user's own.
#[derive(Clone, Debug)]
struct Launch {
    bin: PathBuf,
    env: Vec<(String, String)>,
    patches: Vec<PathBuf>,
    /// The model for a run that picked none.
    model: Option<String>,
}

impl Launch {
    fn found() -> Result<Self, String> {
        let bin = find().ok_or("DeepSeek Harness is not installed.")?;
        // RUDDY_DSH_MODEL sets the model for runs that did not pick one, e.g. a cheaper one while testing.
        let model = std::env::var("RUDDY_DSH_MODEL").ok().filter(|model| !model.is_empty());
        Ok(Self { bin, env: Vec::new(), patches: Vec::new(), model })
    }

    /// The harness home this launch uses: the one it names, or the user's.
    fn home(&self) -> Option<PathBuf> {
        let named = self.env.iter().find(|(name, _)| name == "DSH_HOME").map(|(_, home)| PathBuf::from(home));
        named.or_else(harness_home)
    }

    /// The harness on one of its profiles, in `cwd`, with pipes to talk through.
    fn command(&self, profile: &str, cwd: &Path, patches: &[PathBuf]) -> Command {
        let mut command = crate::sys::command(&self.bin);
        command.arg("--profile").arg(profile);
        for patch in self.patches.iter().chain(patches) {
            command.arg("--patch").arg(patch);
        }
        command.current_dir(cwd).env("PATH", agents::child_path());
        for (name, value) in &self.env {
            command.env(name, value);
        }
        command.stdin(Stdio::piped()).stdout(Stdio::piped());
        command
    }
}

/// What a client says first.
fn hello() -> Value {
    json!({
        "protocolVersion": PROTOCOL,
        // Ruddy reads no files and runs no terminals for the agent: the harness has its own tools.
        "clientCapabilities": { "fs": { "readTextFile": false, "writeTextFile": false }, "terminal": false },
        "clientInfo": { "name": "ruddy", "title": "Ruddy", "version": env!("CARGO_PKG_VERSION") },
    })
}

/// A short exchange with the harness outside any thread: a question at a time, each waited for.
struct Talk {
    child: Child,
    stdin: Option<ChildStdin>,
    answers: mpsc::Receiver<Value>,
    next: u64,
    deadline: Instant,
    /// What the agent said meanwhile.
    words: String,
}

impl Talk {
    fn start(mut command: Command) -> Result<Self, String> {
        let mut child =
            command.stderr(Stdio::null()).spawn().map_err(|err| format!("Could not start DeepSeek Harness: {err}"))?;
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            let _ = child.kill();
            return Err("Could not connect to DeepSeek Harness.".into());
        };
        let (found, answers) = mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                if let Ok(message) = serde_json::from_str::<Value>(&line) {
                    if found.send(message).is_err() {
                        break;
                    }
                }
            }
        });
        Ok(Self { child, stdin: Some(stdin), answers, next: 1, deadline: Instant::now() + PATIENCE, words: String::new() })
    }

    fn ask(&mut self, method: &str, params: Value) -> Result<Value, String> {
        let id = self.next;
        self.next += 1;
        let stdin = self.stdin.as_mut().ok_or("DeepSeek Harness has gone.")?;
        let mut asked = json!({ "jsonrpc": "2.0", "id": id, "method": method });
        // A question with nothing to it carries no `params` at all.
        if !params.is_null() {
            asked["params"] = params;
        }
        let mut say = |message: &Value| {
            writeln!(stdin, "{message}").and_then(|()| stdin.flush()).map_err(|err| format!("Could not reach DeepSeek Harness: {err}"))
        };
        say(&asked)?;
        loop {
            let left = self.deadline.saturating_duration_since(Instant::now());
            let message = self.answers.recv_timeout(left).map_err(|_| "DeepSeek Harness did not answer.".to_string())?;
            // An answer has an id and no method of its own.
            if let Some(method) = message["method"].as_str() {
                let update = &message["params"]["update"];
                if method == "session/update" && update["sessionUpdate"] == "agent_message_chunk" {
                    self.words.push_str(update["content"]["text"].as_str().unwrap_or_default());
                } else if !message["id"].is_null() {
                    // It asks to take a step, or something of Ruddy: neither is done here.
                    say(&match method {
                        "session/request_permission" => json!({ "jsonrpc": "2.0", "id": message["id"], "result": { "outcome": { "outcome": "cancelled" } } }),
                        _ => json!({ "jsonrpc": "2.0", "id": message["id"], "error": { "code": -32601, "message": "Ruddy does not do that here." } }),
                    })?;
                }
                continue;
            }
            if message["id"].as_u64() == Some(id) {
                return match message.get("error").filter(|error| !error.is_null()) {
                    Some(error) => Err(error_text(error)),
                    None => Ok(message["result"].clone()),
                };
            }
        }
    }

    /// Closes Ruddy's end, which ends the process, and waits for it a moment.
    fn end(mut self) {
        self.stdin = None;
        let patience = Instant::now() + GOES_WITHIN;
        while Instant::now() < patience && matches!(self.child.try_wait(), Ok(None)) {
            thread::sleep(Duration::from_millis(20));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Asks one question outside any thread, on a session of its own that can only read, and returns
/// what the agent said. The session's folder is taken away afterwards.
pub fn once(model: Option<&str>, effort: Option<&str>, text: &str, patience: Duration) -> Result<String, String> {
    let folder = work_dir().join("once");
    std::fs::create_dir_all(&folder).map_err(|err| format!("Could not make {}: {err}", folder.display()))?;
    // The harness knows a folder by where it really is.
    let folder = folder.real_path().unwrap_or(folder);
    once_in(&Launch::found()?, &folder, model, effort, text, patience)
}

fn once_in(launch: &Launch, folder: &Path, model: Option<&str>, effort: Option<&str>, text: &str, patience: Duration) -> Result<String, String> {
    let options = RunOptions { model: model.map(str::to_string), effort: effort.map(str::to_string), ..Default::default() };
    let settings = Settings::from(&options, launch.model.clone().or_else(usual_model))?;
    let patches = settings.route.iter().map(route_patch).collect::<Result<Vec<_>, _>>()?;
    let mut command = launch.command("acp", folder, &patches);
    command.env("DSH_PERMISSION_MODE", PLANS_IN);
    let mut talk = Talk::start(command)?;
    talk.deadline = Instant::now() + patience;
    let mut opened = None;
    let answer = (|| {
        talk.ask("initialize", hello())?;
        let made = talk.ask("session/new", json!({ "cwd": folder, "mcpServers": [] }))?;
        let session = made["sessionId"].as_str().ok_or("DeepSeek Harness did not say which session it opened.")?.to_string();
        opened = Some(session.clone());
        let mut now = state(&made["configOptions"]);
        let set = |option: &str, value: &str| json!({ "sessionId": session, "configId": option, "value": value });
        // The model first: the levels are its own.
        if let Some(route) = settings.route.as_ref().filter(|route| now.route.as_ref() != Some(*route)) {
            now = state(&talk.ask("session/set_config_option", set("model", &route.wire()))?["configOptions"]);
        }
        if let Some(effort) = settings.effort.as_deref().filter(|effort| now.effort.as_deref() != Some(*effort)) {
            talk.ask("session/set_config_option", set("reasoning_effort", effort))?;
        }
        talk.words.clear();
        talk.ask("session/prompt", json!({ "sessionId": session, "prompt": [text_block(text)] }))?;
        let _ = talk.ask("session/close", json!({ "sessionId": session }));
        let words = talk.words.trim().to_string();
        if words.is_empty() { Err("DeepSeek Harness had no answer.".to_string()) } else { Ok(words) }
    })();
    talk.end();
    // Only the session made here, by the id the harness gave it.
    if let Some(made) = opened.and_then(|session| record::folder(&launch.home()?, &session)) {
        let _ = std::fs::remove_dir_all(made);
    }
    answer
}

#[cfg(all(test, unix))]
mod once_tests {
    use super::*;

    /// A stand-in harness: it writes down what it is told, asks for a step before it answers, and
    /// says its words in two pieces.
    const STAND_IN: &str = r#"#!/bin/sh
echo "args $* mode $DSH_PERMISSION_MODE" >> "$DSH_HOME/told"
while IFS= read -r line; do
  echo "$line" >> "$DSH_HOME/told"
  id=$(printf '%s' "$line" | sed -E 's/.*"id":([0-9]+).*/\1/')
  case "$line" in
    *'"method":"session/new"'*)
      mkdir -p "$DSH_HOME/sessions/here/s-1" "$DSH_HOME/sessions/here/s-2"
      echo '{"id":'"$id"',"result":{"sessionId":"s-1","configOptions":[{"id":"model","currentValue":"[\"deepseek-account\",\"deepseek-flash\"]"},{"id":"reasoning_effort","currentValue":"low"}]}}' ;;
    *'"method":"session/prompt"'*)
      echo '{"id":'"$id"',"method":"session/request_permission","params":{}}'
      IFS= read -r refused; echo "$refused" >> "$DSH_HOME/told"
      echo '{"method":"session/update","params":{"update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"{\"prompts\":"}}}}'
      echo '{"method":"session/update","params":{"update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"[]}"}}}}'
      echo '{"id":'"$id"',"result":{"stopReason":"end_turn"}}' ;;
    *'"method"'*) echo '{"id":'"$id"',"result":{}}' ;;
  esac
done
"#;

    #[test]
    fn a_question_outside_a_thread_runs_on_the_harness_itself() {
        use std::os::unix::fs::PermissionsExt;
        let home = std::env::temp_dir().join(format!("ruddy-dsh-once-{}", new_id()));
        std::fs::create_dir_all(&home).unwrap();
        let bin = home.join("dsh");
        std::fs::write(&bin, STAND_IN).unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        let launch = Launch { bin, env: vec![("DSH_HOME".into(), home.to_string_lossy().into_owned())], patches: Vec::new(), model: None };
        let said = once_in(&launch, &home, Some("deepseek-account/deepseek-v4-pro"), Some("max"), "Write.", Duration::from_secs(20));
        assert_eq!(said.as_deref(), Ok("{\"prompts\":[]}"));
        let told = std::fs::read_to_string(home.join("told")).unwrap();
        assert!(told.starts_with("args --profile acp --patch ") && told.contains("mode read-only"), "{told}");
        assert!(told.contains(r#""value":"[\"deepseek-account\",\"deepseek-v4-pro\"]""#), "the model picked: {told}");
        assert!(told.contains(r#""configId":"reasoning_effort""#) && told.contains(r#""value":"max""#), "the level picked: {told}");
        assert!(told.contains(r#""outcome":"cancelled""#), "a step is refused: {told}");
        // Its own session is taken away, and no other.
        assert!(!home.join("sessions/here/s-1").exists() && home.join("sessions/here/s-2").exists());
        assert!(once_in(&launch, &home, Some("flash"), None, "x", Duration::from_secs(5)).is_err(), "no model of the harness");
        let _ = std::fs::remove_dir_all(home);
    }
}

/// What the harness can run on, as it listed it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Listing {
    /// Each model with the thinking levels it takes, lowest first.
    models: Vec<(Listed, Vec<String>)>,
    /// A DeepSeek account's models are among them: someone is signed in.
    account: bool,
}

impl Listing {
    /// The models to offer. With an account, its models: the route the harness starts on by
    /// itself is listed beside them all the same, and wants an API key the account does not bring.
    fn offered(&self) -> impl Iterator<Item = &(Listed, Vec<String>)> {
        self.models.iter().filter(|(model, _)| !self.account || model.route.provider == ACCOUNT)
    }
}

/// Asks the harness what it can run on. The harness only says so about a session, so
/// Ruddy keeps one, in a folder of its own, that never gets a prompt: it is carried on each
/// time, and made the first time. This uses none of the user's allowance. Takes about a second.
fn list(launch: &Launch) -> Result<Listing, String> {
    let folder = work_dir().join("models");
    std::fs::create_dir_all(&folder).map_err(|err| format!("Could not make {}: {err}", folder.display()))?;
    // The harness knows a folder by where it really is.
    let folder = folder.real_path().unwrap_or(folder);
    let mut talk = Talk::start(launch.command("acp", &folder, &[]))?;
    let listing = (|| -> Result<Listing, String> {
        talk.ask("initialize", hello())?;
        let kept = talk.ask("session/list", json!({ "cwd": folder })).unwrap_or_default();
        let kept = kept["sessions"].as_array().and_then(|all| all.first()).and_then(|session| session["sessionId"].as_str());
        let carried = kept.and_then(|session| {
            let asked = json!({ "sessionId": session, "cwd": folder, "mcpServers": [] });
            talk.ask("session/resume", asked).ok().map(|answer| (session.to_string(), answer))
        });
        let (session, answer) = match carried {
            Some(carried) => carried,
            None => {
                let answer = talk.ask("session/new", json!({ "cwd": folder, "mcpServers": [] }))?;
                let session = answer["sessionId"].as_str().ok_or("DeepSeek Harness did not say which session it opened.")?;
                (session.to_string(), answer)
            }
        };
        let first = state(&answer["configOptions"]);
        // The thinking levels are a model's own, and the harness names only those of the model
        // the session is set to. So the session is set to each in turn.
        let mut models = Vec::new();
        for listed in &first.models {
            let levels = if first.route.as_ref() == Some(&listed.route) {
                first.efforts.clone()
            } else {
                let asked = json!({ "sessionId": session, "configId": "model", "value": listed.route.wire() });
                match talk.ask("session/set_config_option", asked) {
                    Ok(answer) => {
                        let now = state(&answer["configOptions"]);
                        if now.route.as_ref() == Some(&listed.route) { now.efforts } else { Vec::new() }
                    }
                    Err(_) => Vec::new(),
                }
            };
            models.push((listed.clone(), levels));
        }
        let _ = talk.ask("session/close", json!({ "sessionId": session }));
        let account = models.iter().any(|(model, _)| model.route.provider == ACCOUNT);
        Ok(Listing { models, account })
    })();
    talk.end();
    listing
}

/// What the harness listed last, and what it was true of.
struct Known {
    bin: PathBuf,
    sign_in: Option<(SystemTime, u64)>,
    at: Instant,
    listing: Result<Listing, String>,
}

/// Held while the harness is asked, so two askers share one answer.
static KNOWN: LazyLock<Mutex<Option<Known>>> = LazyLock::new(Default::default);

/// What the harness can run on. Check again asks it even if the list is recent and the sign-in file is unchanged.
fn listing(launch: &Launch, fresh: bool) -> Result<Listing, String> {
    let sign_in = sign_in_file();
    let mut known = KNOWN.lock().unwrap();
    if let Some(known) = known.as_ref() {
        let sure = known.listing.as_ref().is_ok_and(|listing| listing.account);
        let keep_for = if sure { LISTED_FOR } else { UNSURE_FOR };
        if !fresh && known.at.elapsed() < keep_for && known.bin == launch.bin && known.sign_in == sign_in {
            return known.listing.clone();
        }
    }
    let listing = list(launch);
    *known = Some(Known { bin: launch.bin.clone(), sign_in, at: Instant::now(), listing: listing.clone() });
    listing
}

/// The first model the harness last offered, without asking it again: for a run that picked none.
fn usual_model() -> Option<String> {
    // Never waited for: while the harness is being asked, there is no answer to give.
    let known = KNOWN.try_lock().ok()?;
    let listing = known.as_ref()?.listing.as_ref().ok()?;
    listing.offered().next().map(|(model, _)| model.route.value())
}

/// Whether the harness is there and signed in. Its threads are run from here.
pub fn status() -> AgentStatus {
    let mut status = AgentStatus {
        id: ID.into(),
        name: NAME.into(),
        supported: true,
        hint: Some("not installed".into()),
        // Signing in and out happens in the harness's own app.
        app: Some(NAME.into()),
        ..Default::default()
    };
    let Ok(launch) = Launch::found() else {
        return status;
    };
    status.installed = true;
    status.version = agents::version(&launch.bin);
    status.path = Some(agents::short_path(&launch.bin));
    let exported = std::env::var_os(KEY).is_some_and(|key| !key.is_empty());
    // With no sign-in file and no key there is nothing to ask the harness about.
    let listed = (exported || sign_in_file().is_some_and(|(_, length)| length > 4)).then(|| listing(&launch, false));
    let (signed_in, plan, key_source) = match listed {
        Some(Ok(listing)) if listing.account => (Some(true), Some("DeepSeek account".to_string()), None),
        _ if exported => (Some(true), Some("API key".to_string()), Some(KEY.to_string())),
        None => (Some(false), None, None),
        // Something is kept that is not an account Ruddy can see: a key, or an account the
        // harness could not reach just now.
        Some(_) => (None, None, None),
    };
    status.hint = match signed_in {
        Some(true) => None,
        Some(false) => Some("sign in".into()),
        None => Some("sign-in unknown".into()),
    };
    status.signed_in = signed_in;
    status.plan = plan;
    status.key_source = key_source;
    status
}

/// Opens the harness's own app, where signing in and out happens. Returns once macOS has taken the request.
#[cfg(not(windows))]
pub fn open_app() -> Result<(), String> {
    let opened = crate::sys::command("/usr/bin/open").args(["-b", BUNDLE]).stdin(Stdio::null()).output();
    match opened {
        Ok(out) if out.status.success() => Ok(()),
        _ => Err("The DeepSeek Harness app is not on this Mac. Sign in with DeepSeek Harness itself, then check again.".into()),
    }
}

/// On Windows: the app's program, in the folder it was installed to.
#[cfg(windows)]
pub fn open_app() -> Result<(), String> {
    let program = windows_install().map(|dir| dir.join(WINDOWS_EXE)).filter(|exe| exe.is_file());
    match program {
        // Not `sys::command` and not in the agents' job: the app stays open after Ruddy.
        Some(exe) => std::process::Command::new(exe).spawn().map(|_| ()).map_err(|err| format!("Could not open DeepSeek Harness: {err}")),
        None => Err("The DeepSeek Harness app is not on this PC. Sign in with DeepSeek Harness itself, then check again.".into()),
    }
}

/// The app's program on Windows.
#[cfg(windows)]
const WINDOWS_EXE: &str = "DeepSeek Harness.exe";

/// Where DeepSeek Harness is installed on Windows: the folder its command setup wrote down, or
/// else the installer's own.
#[cfg(windows)]
pub fn windows_install() -> Option<PathBuf> {
    let noted = windows_registry::CURRENT_USER
        .open(r"Software\DeepSeekHarness\Command")
        .and_then(|key| key.get_string("Directory"))
        .ok()
        .map(PathBuf::from)
        // The command's folder is `<install>\resources\runtime\cli\bin`.
        .and_then(|bin| bin.ancestors().nth(4).map(Path::to_path_buf));
    let usual = std::env::var_os("LOCALAPPDATA").map(|local| PathBuf::from(local).join("Programs").join("DeepSeek Harness"));
    [noted, usual].into_iter().flatten().find(|dir| dir.join(WINDOWS_EXE).is_file())
}

/// The usual list for tests that run the harness.
#[cfg(test)]
pub fn options() -> Result<Options, String> {
    options_with_refresh(false)
}

/// The models, thinking levels and modes to offer, as the harness lists them.
pub fn options_with_refresh(fresh: bool) -> Result<Options, String> {
    let launch = Launch::found()?;
    Ok(offered(&listing(&launch, fresh)?))
}

/// Where Default's model comes from: a run with none picked goes on the first model offered (`usual_model`).
pub const ACCOUNT_FIRST_FROM: &str = "first model in account";
pub const LISTED_FIRST_FROM: &str = "first model DeepSeek Harness lists";

fn offered(listing: &Listing) -> Options {
    let first = listing.offered().next().map(|(model, _)| model.route.value());
    let from = if listing.account { ACCOUNT_FIRST_FROM } else { LISTED_FIRST_FROM };
    Options {
        default_source: first.as_ref().map(|_| from.to_string()),
        default_model: first,
        // The harness keeps a level per session, and says none of its own for a new one: it picks.
        default_effort: None,
        models: listing
            .offered()
            .map(|(model, levels)| ModelOption {
                value: Some(model.route.value()),
                name: model.name.clone(),
                description: model.description.clone(),
                resolved: Some(model.route.value()),
                efforts: levels.clone(),
                // The picker hides a mode called auto from models that cannot take Claude Code's. None here is.
                auto_mode: true,
                fast: false,
                group: None,
            })
            .collect(),
        modes: MODES
            .iter()
            .map(|(value, name, description, risky)| ModeOption {
                value: value.to_string(),
                name: name.to_string(),
                description: description.to_string(),
                risky: *risky,
            })
            .collect(),
        default_mode: Some(USUAL_MODE.to_string()),
        commands: own_commands(),
    }
}

/// The harness's own commands that a thread in Ruddy can use. The harness lists none to a
/// client, and runs them only on its other interface: these are the two Ruddy passes on.
fn own_commands() -> Vec<agents::CommandOption> {
    [("goal", "Keep working until something is true", "<what must be true>"), ("compact", "Sum up the conversation so far to make room", "")]
        .into_iter()
        .map(|(name, about, hint)| agents::CommandOption::new(name, format!("/{name}"), about, hint))
        .collect()
}

/// The settings that start the harness on one model: the profile's own row, overlaid.
/// The model a process starts on also decides whether it takes pictures.
fn route_patch(route: &Route) -> Result<PathBuf, String> {
    let folder = work_dir().join("routes");
    let name: String =
        route.value().chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '.' { c } else { '_' }).collect();
    let file = folder.join(format!("{name}.yml"));
    // Both names are plain (`Route::of`), and a JSON string is a YAML one.
    let text = format!("- id: acp\n  config:\n    provider: {}\n    model: {}\n", json!(route.provider), json!(route.model));
    if std::fs::read_to_string(&file).is_ok_and(|was| was == text) {
        return Ok(file);
    }
    std::fs::create_dir_all(&folder)
        .and_then(|()| std::fs::write(&file, text))
        .map_err(|err| format!("Could not write {}: {err}", file.display()))?;
    Ok(file)
}

/// The mode each session is known to be in, by the harness's id of it. Only what this run of
/// Ruddy set itself is here, so a session carried on after a restart is set once more.
static MODES_SET: LazyLock<Mutex<HashMap<String, String>>> = LazyLock::new(Default::default);

/// Says some of the harness's own commands to a session nothing is running in, and returns
/// what each came to. The interface a turn runs on has none, so the harness's other one is
/// started for a moment and carries the session on.
fn say_to(launch: &Launch, cwd: &str, session: &str, route: &Route, lines: &[String]) -> Result<Vec<Value>, String> {
    let mut talk = Talk::start(launch.command("sdk", Path::new(cwd), &[]))?;
    let said = (|| -> Result<Vec<Value>, String> {
        // The harness wants a model named here. It is not used: no turn is started.
        talk.ask("initialize", json!({ "cwd": cwd, "provider": route.provider, "model": route.model }))?;
        talk.ask("session/resume", json!({ "sessionId": session }))?;
        let mut answers = Vec::new();
        for line in lines {
            let answer = talk.ask("session/query", json!({ "sessionId": session, "contentBlocks": [text_block(line)] }))?;
            answers.push(answer["execution"]["result"].clone());
        }
        let _ = talk.ask("shutdown", Value::Null);
        Ok(answers)
    })();
    talk.end();
    said
}

/// Puts a session that exists into a mode, with `/permission`. A session Ruddy left planning,
/// or knows nothing of, is taken out of plan mode as well: that stays with a session too.
fn set_mode(launch: &Launch, cwd: &str, session: &str, mode: &str, route: &Route) -> Result<(), String> {
    let planning = MODES_SET.lock().unwrap().get(session).is_none_or(|known| known == PLAN_MODE);
    let mut lines = Vec::new();
    if planning {
        lines.push("/plan off".to_string());
    }
    lines.push(format!("/permission {mode}"));
    let set = say_to(launch, cwd, session, route, &lines).and_then(|answers| {
        let result = answers.last().cloned().unwrap_or_default();
        if result["kind"] == "success" {
            Ok(())
        } else {
            Err(result["text"].as_str().or(result["message"].as_str()).unwrap_or("It did not say why.").to_string())
        }
    });
    set.map_err(|why| {
        held(&why, cwd, session, None).unwrap_or_else(|| format!("DeepSeek Harness could not switch this conversation to {}: {why}", mode_name(mode)))
    })
}

/// The settings a run on the harness's other interface starts with: what that interface
/// gives the agent and a run in Ruddy cannot honour is taken away. A timetable needs the
/// process to stay, cards are for a window of the harness's own, Ruddy has no card for the
/// agent's questions, and its plugins are the user's to manage in the harness's own app.
fn quiet_patch() -> Result<PathBuf, String> {
    let folder = work_dir().join("sdk");
    let file = folder.join("quiet.yml");
    let text: String = ["tool-plugin-manager", "tool-schedule", "present", "tool-ask-user"]
        .iter()
        .map(|row| format!("- id: {row}\n  disabled: true\n"))
        .collect();
    if std::fs::read_to_string(&file).is_ok_and(|was| was == text) {
        return Ok(file);
    }
    std::fs::create_dir_all(&folder)
        .and_then(|()| std::fs::write(&file, text))
        .map_err(|err| format!("Could not write {}: {err}", file.display()))?;
    Ok(file)
}

fn mode_name(mode: &str) -> &str {
    MODES.iter().find(|(value, ..)| *value == mode).map_or(mode, |(_, name, ..)| name)
}

/// The session a run works in.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Opening {
    New,
    /// The harness's own id of the session to carry on.
    Resume(String),
}

/// What Ruddy asked the harness, kept until the answer comes back under the same id.
#[derive(Debug)]
enum Asked {
    Hello,
    /// The session to work in.
    Session,
    /// A change to the session's model or thinking level, named as the harness names it.
    Set(&'static str),
    /// A turn. Its answer comes when the turn is over.
    Prompt,
    /// One of the harness's own commands, said on its other interface.
    Said(Cmd),
    /// A message, or a word for the goal, handed to a run at work on the other interface.
    /// The ids are those of the messages that asked.
    Follow(Vec<String>),
    /// Nothing to do with the answer.
    Other,
}

/// One of the harness's own commands that a run says, and what its answer is for.
#[derive(Debug)]
enum Cmd {
    /// Its answer changes nothing.
    Quiet,
    /// The mode the session is put in. A refusal ends the run.
    Mode(&'static str),
    /// What the run is there for.
    Main,
    /// The preset an approved plan is carried out in. Once it is answered the approval
    /// itself goes to the harness: the request it waits under, the question's id, and the
    /// answer that approves.
    Approving { request: Value, question: String, approve: String },
    /// A message that set a waiting plan aside, sent as the next turn in plan mode. The run is
    /// there for it from here on. The ids are the messages'.
    Again(Vec<String>),
}

/// An approval the user has not answered yet.
#[derive(Debug)]
struct Pending {
    /// The id the harness asked under. The answer goes back under the same one.
    request: Value,
    reply: Reply,
    /// The harness's own id of a question, by which it may take the question back.
    asked: Option<String>,
}

/// What an approval's answer looks like, which goes by who asked.
#[derive(Debug)]
enum Reply {
    /// The harness's own names for yes, this once, and for no.
    Options { allow: Option<String>, reject: Option<String> },
    /// Leave for one step, asked on the other interface: yes or no in its own two words.
    Leave,
    /// A plan put up for review: the question's id, and the answer that approves.
    Plan { question: String, approve: String },
    /// Questions for the user, on a card: the harness's id for each, in order.
    Questions(Vec<String>),
}

impl Reply {
    /// The answer that says nobody answered: the run stopped, or the question was set aside.
    fn unanswered(&self) -> Value {
        match self {
            Reply::Options { .. } => json!({ "outcome": { "outcome": "cancelled" } }),
            Reply::Leave => json!({ "outcome": "cancelled" }),
            Reply::Plan { .. } | Reply::Questions(_) => json!({ "cancelled": true }),
        }
    }
}

/// A step the agent has started.
#[derive(Debug)]
struct Call {
    /// The step's item in the thread.
    item: String,
    /// The tool, as the harness names it.
    tool: String,
    input: Value,
    over: bool,
}

/// How a turn ended.
#[derive(Debug, PartialEq, Eq)]
enum Outcome {
    Completed,
    /// Stopped by the user.
    Interrupted,
    Failed(String),
}

/// What a message from the harness means for the thread. Working these out needs only the
/// run; carrying them out needs the app, and happens once the run is no longer held.
enum Effect {
    /// Change the thread. `save` writes it to disk as well.
    Change { save: bool, apply: Box<dyn FnOnce(&mut Thread) + Send> },
    /// A step returned pictures, as base64: keep copies and show them on the step. `said` is
    /// what a browser's screenshot said in words when it came back without its picture.
    Picture { step: String, images: Vec<String>, said: Vec<String> },
    /// A command is over: keep what it printed, and say on its step how it ended.
    Output { step: String, printed: outputs::Printed },
    /// What a step that is over did, kept for when it is opened, and the marks its line carries.
    Detail { step: String, detail: details::Detail, marks: Option<Marks> },
    /// The turn is over.
    TurnEnded(Outcome),
}

fn change(save: bool, apply: impl FnOnce(&mut Thread) + Send + 'static) -> Effect {
    Effect::Change { save, apply: Box::new(apply) }
}

/// Shows a thought that came whole. It took about as long as it has been since the item before.
fn written_thought(item: String, words: &str) -> Option<Effect> {
    let text = words.trim().to_string();
    if text.is_empty() {
        return None;
    }
    Some(change(false, move |thread| {
        // A thought shown before keeps the time it was given then.
        let known = thread.items.iter().any(|shown| matches!(shown, Item::Thought { id, .. } if *id == item));
        let before = thread.items.last().filter(|_| !known).and_then(|item| serde_json::to_value(item).ok()).and_then(|item| item["at"].as_u64());
        let ms = before.map(|before| now_ms().saturating_sub(before)).filter(|ms| *ms > 0);
        show_thought(thread, item, text, ms, false);
        thread.last_active_at = now_ms();
    }))
}

/// Shows a thought as far as it has come, with how long it has taken so far. Nothing while it is only blanks.
fn thought(item: String, words: &str, began: Instant) -> Option<Effect> {
    let text = words.trim().to_string();
    if text.is_empty() {
        return None;
    }
    let ms = u64::try_from(began.elapsed().as_millis()).ok().filter(|ms| *ms > 0);
    Some(change(false, move |thread| {
        show_thought(thread, item, text, ms, false);
        thread.last_active_at = now_ms();
    }))
}

pub struct Run {
    /// Tells this run from a later one of the same thread.
    serial: u64,
    child: Option<Child>,
    /// Where lines for the harness go. `None` before the process is there, and once Ruddy has nothing more to say.
    input: Option<Box<dyn Write + Send>>,
    cwd: String,
    settings: Settings,
    opening: Opening,
    /// The first turn's messages, held until the session is ready for them.
    first: Option<Vec<Message>>,
    /// The harness's own id of the session, once it has one.
    session: Option<String>,
    /// The process takes pictures in a prompt.
    images: bool,
    /// The model and the thinking level were asked for, whatever came of it.
    set_model: bool,
    set_effort: bool,
    /// A prompt is with the harness, and its turn is not over.
    prompting: bool,
    asked: HashMap<u64, Asked>,
    next_id: u64,
    /// Approvals the user has not answered, by the id of their item in the thread.
    pending: HashMap<String, Pending>,
    /// The steps of this run, by the harness's id of each.
    calls: HashMap<String, Call>,
    /// What the agent has said, by the harness's id of each message: its item in the thread, and its words.
    said: HashMap<String, (String, String)>,
    /// What the agent is thinking, by the harness's id of each message: its item in the thread,
    /// its words, and when it began. Apart from `said`, as thinking carries its reply's id.
    thoughts: HashMap<String, (String, String, Instant)>,
    /// The key of thinking that came without an id, until the agent says or does something.
    unnamed_thought: Option<String>,
    /// The browser the run was given, if one was ready when it started.
    browser: Option<browser::ForAcp>,
    /// The address the run's browser is on, as the thread shows it. `None` until a step opens one.
    browser_at: Option<String>,
    /// The steps that are opening an address, each with where the browser was before.
    opening_pages: HashMap<String, Option<String>>,
    stopped: bool,
    /// Nothing more will be asked of this process.
    closing: bool,
    /// How the run ended is already in the thread.
    settled: bool,
    /// What the run was started with, for follow-ups that start the next run.
    options: RunOptions,
    /// Where the harness keeps the session's record, read for where each turn ended.
    home: Option<PathBuf>,
    /// The folder of the copy this run made for a fork, until the harness has opened it. A
    /// copy the harness never opened is taken away again when the run ends.
    copied: Option<PathBuf>,
    /// The interface this run talks through.
    face: Face,
    /// The harness's own commands this run has still to say, each once the one before is answered.
    script: VecDeque<(String, Cmd)>,
    /// The harness's id of the command the run is there for, once the harness has it.
    main: Option<String>,
    /// Commands whose work the harness says is over, each with how it ended and its last words.
    done: HashMap<String, (String, String)>,
    /// The harness's agent is in a turn, as it last said.
    turning: bool,
    /// When the turn under way began, for what a goal has taken.
    turn_began: Option<Instant>,
    /// Why the last turn failed, if it did.
    turn_error: Option<String>,
    /// The session has a goal that this process works towards by itself.
    goal_active: bool,
    /// An approved plan is being carried out.
    carrying: bool,
    /// The agent set itself a goal in a turn that was for something else: when this run is
    /// over, one that works towards the goal takes its place.
    hand_over: bool,
    /// What the thread is told at the next message from the harness: decided at a moment the
    /// thread could not be changed.
    later: Vec<Effect>,
    /// Compactions a run of the other kind has seen summed up and not seen end: about how
    /// many tokens each took in, by the harness's id of it.
    summed: HashMap<String, Option<u64>>,
    /// What a reply may write and the model's window, as such a run last saw them set up.
    reserve: Option<u64>,
    window: Option<u64>,
}

/// Live runs, by thread id. A thread has at most one. Kept here and not with the app's state, as Codex's are.
static RUNS: LazyLock<Mutex<HashMap<String, Run>>> = LazyLock::new(Default::default);
static SERIAL: AtomicU64 = AtomicU64::new(1);

impl Run {
    fn new(cwd: &str, settings: Settings, opening: Opening, first: Vec<Message>, options: RunOptions) -> Self {
        Self {
            serial: SERIAL.fetch_add(1, Ordering::Relaxed),
            child: None,
            input: None,
            cwd: cwd.to_string(),
            settings,
            opening,
            first: Some(first),
            session: None,
            images: false,
            set_model: false,
            set_effort: false,
            prompting: false,
            asked: HashMap::new(),
            next_id: 1,
            pending: HashMap::new(),
            calls: HashMap::new(),
            said: HashMap::new(),
            thoughts: HashMap::new(),
            unnamed_thought: None,
            browser: None,
            browser_at: None,
            opening_pages: HashMap::new(),
            stopped: false,
            closing: false,
            settled: false,
            options,
            home: None,
            copied: None,
            face: Face::Acp,
            script: VecDeque::new(),
            main: None,
            done: HashMap::new(),
            turning: false,
            turn_began: None,
            turn_error: None,
            goal_active: false,
            carrying: false,
            hand_over: false,
            later: Vec::new(),
            summed: HashMap::new(),
            reserve: None,
            window: None,
        }
    }

    /// What this run is there for, if it talks through the harness's other interface.
    fn sdk(&self) -> Option<&Work> {
        match &self.face {
            Face::Sdk(work) => Some(work),
            Face::Acp => None,
        }
    }

    /// Whether this run works towards a goal on the other interface, and the harness has taken it.
    fn on_a_goal(&self) -> bool {
        matches!(self.sdk(), Some(Work::Goal(_) | Work::GoalOn)) && self.main.is_some() && !self.settled && self.input.is_some()
    }

    /// The mode a step's approval is asked in, for what its card says.
    fn asks_in(&self) -> &'static str {
        if self.carrying { CARRIES_OUT } else { self.settings.mode }
    }

    fn send(&mut self, value: &Value) -> Result<(), String> {
        let input = self.input.as_mut().ok_or("This run has already ended.")?;
        writeln!(input, "{value}")
            .and_then(|()| input.flush())
            .map_err(|err| format!("Could not reach DeepSeek Harness: {err}"))
    }

    /// Asks the harness something. A question that cannot be sent is never answered,
    /// and the run ends when the process does.
    fn ask(&mut self, method: &str, params: Value, asked: Asked) {
        let id = self.next_id;
        self.next_id += 1;
        let mut question = json!({ "jsonrpc": "2.0", "id": id, "method": method });
        // A question with nothing to it carries no `params` at all.
        if !params.is_null() {
            question["params"] = params;
        }
        if self.send(&question).is_ok() {
            self.asked.insert(id, asked);
        }
    }

    /// Says one of the harness's own commands to the session, on the other interface.
    fn say(&mut self, line: &str, asked: Asked) {
        let Some(session) = self.session.clone() else { return };
        self.ask("session/query", json!({ "sessionId": session, "contentBlocks": [text_block(line)] }), asked);
    }

    fn tell(&mut self, method: &str, params: Value) {
        let _ = self.send(&json!({ "jsonrpc": "2.0", "method": method, "params": params }));
    }

    /// The process is there: its input is where the run's lines go, and the run says hello.
    fn begin(&mut self, child: Option<Child>, input: Box<dyn Write + Send>) {
        self.child = child;
        self.input = Some(input);
        let hello = if self.sdk().is_some() { self.other_hello() } else { hello() };
        self.ask("initialize", hello, Asked::Hello);
    }

    /// What the harness's other interface is told first: where the work is, and on which
    /// model. There the model is the process's, not the session's.
    fn other_hello(&self) -> Value {
        let route = self.settings.route.clone().or_else(|| Route::of(SHIPPED.0, SHIPPED.1));
        let mut hello = json!({
            "cwd": self.cwd,
            "provider": route.as_ref().map(|route| route.provider.clone()),
            "model": route.as_ref().map(|route| route.model.clone()),
            // The harness asks Ruddy before a step that goes beyond the mode, and puts a plan to it for review.
            "approvalRequests": true,
            "capabilities": { "userQuestions": true },
        });
        if let Some(effort) = &self.settings.effort {
            hello["reasoningEffort"] = json!(effort);
        }
        hello
    }

    /// Opens the session on the other interface: the one this run carries on, or a new one
    /// under an id Ruddy picks, which the harness makes at the first thing it is told.
    fn other_open(&mut self) -> Vec<Effect> {
        match self.opening.clone() {
            Opening::Resume(session) => {
                self.ask("session/resume", json!({ "sessionId": session }), Asked::Session);
                Vec::new()
            }
            Opening::New => self.other_session(new_id()),
        }
    }

    /// The session is there: what the run is for is said, a command at a time.
    fn other_session(&mut self, session: String) -> Vec<Effect> {
        self.session = Some(session.clone());
        // A copy made for a fork is the thread's session from here on.
        self.copied = None;
        let Some(work) = self.sdk().cloned() else { return Vec::new() };
        let known = MODES_SET.lock().unwrap().get(&session).cloned();
        let mode = self.settings.mode;
        // Only work the agent does needs the mode. A session that is not known to be in it is put there.
        if matches!(work, Work::Goal(_) | Work::GoalOn | Work::Plan) && known.as_deref() != Some(mode) {
            // A session Ruddy left planning, or knows nothing of, is taken out of plan mode first.
            if mode != PLAN_MODE && known.as_deref().is_none_or(|known| known == PLAN_MODE) {
                self.script.push_back(("/plan off".to_string(), Cmd::Quiet));
            }
            self.script.push_back((format!("/permission {}", self.settings.preset()), Cmd::Mode(mode)));
        }
        match &work {
            Work::Goal(objective) => {
                // The harness keeps one goal, and takes no other while it has one that is not met.
                self.script.push_back(("/goal clear".to_string(), Cmd::Quiet));
                self.script.push_back((format!("/goal {objective}"), Cmd::Main));
            }
            Work::GoalOn => self.script.push_back(("/goal resume".to_string(), Cmd::Main)),
            Work::GoalWord(word) => self.script.push_back((format!("/goal {word}"), Cmd::Main)),
            Work::Plan => {
                let line = plan_line(self.first.as_deref().unwrap_or_default());
                self.script.push_back((line, Cmd::Main));
            }
            // Never with the words: the harness (0.2.2-rc.5) knows the command only when it is alone,
            // and would take `/compact <words>` for a message, and answer it.
            Work::Compact(_) => self.script.push_back(("/compact".to_string(), Cmd::Main)),
        }
        let model = self.settings.route.as_ref().map(Route::value);
        let mut effects = vec![change(true, move |thread| {
            thread.session_id = Some(session);
            if model.is_some() {
                thread.model = model;
            }
        })];
        effects.extend(self.say_next());
        effects
    }

    /// Says the next of the harness's commands that wait. Each goes once the one before is answered.
    fn say_next(&mut self) -> Vec<Effect> {
        let Some(session) = self.session.clone() else { return Vec::new() };
        let Some((line, cmd)) = self.script.pop_front() else { return Vec::new() };
        let mut blocks = vec![text_block(&line)];
        let mut effects = Vec::new();
        if matches!(cmd, Cmd::Main) {
            self.settled = false;
            self.prompting = true;
            let first = self.first.take().unwrap_or_default();
            if self.sdk() == Some(&Work::Plan) {
                blocks.extend(pictures_of(&first));
            }
            let ids: Vec<String> = first.iter().map(|message| message.id.clone()).collect();
            effects.push(change(true, move |thread| {
                for id in &ids {
                    thread.mark_read(id);
                }
            }));
        }
        self.ask("session/query", json!({ "sessionId": session, "contentBlocks": blocks }), Asked::Said(cmd));
        effects
    }

    /// The harness answered one of its own commands.
    fn said_back(&mut self, cmd: Cmd, result: &Value, error: Option<String>) -> Vec<Effect> {
        let outcome = &result["execution"]["result"];
        let ok = error.is_none() && outcome["kind"] == "success";
        match cmd {
            Cmd::Quiet => self.say_next(),
            Cmd::Mode(mode) => {
                if !ok {
                    let said = error.unwrap_or_else(|| outcome["text"].as_str().unwrap_or("It did not say why.").to_string());
                    return self.fail(format!("DeepSeek Harness could not switch this conversation to {}: {}", mode_name(mode), why(&said)));
                }
                if let Some(session) = &self.session {
                    MODES_SET.lock().unwrap().insert(session.clone(), mode.to_string());
                }
                self.say_next()
            }
            Cmd::Approving { request, question, approve } => {
                if let Some(session) = self.session.clone().filter(|_| ok) {
                    MODES_SET.lock().unwrap().insert(session, CARRIES_OUT.to_string());
                }
                // The plan is approved whatever became of the preset: left as it was, each change is asked for.
                let _ = self.send(&json!({ "jsonrpc": "2.0", "id": request, "result": { "answers": [{ "id": question, "selected": [approve] }] } }));
                Vec::new()
            }
            Cmd::Main => self.main_back(result, error),
            Cmd::Again(ids) => {
                // The agent has the message from here on.
                let mut effects = vec![change(true, move |thread| {
                    for id in &ids {
                        thread.mark_read(id);
                    }
                })];
                if ok {
                    self.main = outcome_id(result);
                    effects.extend(self.other_over());
                } else {
                    let said = error.unwrap_or_else(|| outcome["text"].as_str().unwrap_or("DeepSeek Harness did not take the message.").to_string());
                    effects.extend(self.fail(why(&said)));
                }
                effects
            }
        }
    }

    /// The harness answered the command the run is there for.
    fn main_back(&mut self, result: &Value, error: Option<String>) -> Vec<Effect> {
        let Some(work) = self.sdk().cloned() else { return Vec::new() };
        if let Some(error) = error {
            return self.fail(why(&error));
        }
        // A line the harness took for a message is no command it knows.
        if result["kind"] != "command" {
            return self.fail("This DeepSeek Harness does not have that command.".to_string());
        }
        let outcome = &result["execution"]["result"];
        let said = outcome["text"].as_str().unwrap_or_default().to_string();
        if outcome["kind"] != "success" {
            let mut effects = Vec::new();
            match work {
                Work::Plan => return self.fail(why(&said)),
                Work::GoalOn | Work::GoalWord(_) if said.starts_with("No goal") => effects.push(change(true, |thread| {
                    thread.goal = None;
                    thread.notice("DeepSeek Harness has no goal for this conversation any more.");
                })),
                _ => {
                    let said = first_line(&why(&said), 300).to_string();
                    effects.push(change(false, move |thread| thread.notice(said)));
                }
            }
            effects.extend(self.finish(Outcome::Completed));
            return effects;
        }
        match work {
            Work::Compact(words) => {
                let note = compact_note(&said);
                let shortened = said.trim_start().starts_with("Compacted");
                let mut effects = vec![change(false, move |thread| {
                    thread.notice(note);
                    if words.is_some() && shortened {
                        thread.notice(NO_WORDS);
                    }
                    // How full it is now comes with the next reply.
                    if let Some(count) = thread.tokens.as_mut().filter(|_| shortened) {
                        count.context = 0;
                    }
                })];
                effects.extend(self.finish(Outcome::Completed));
                effects
            }
            // What became of the goal came before this answer, as a line of the session's record.
            Work::GoalWord(_) => self.finish(Outcome::Completed),
            Work::Goal(_) | Work::GoalOn | Work::Plan => {
                self.main = outcome_id(result);
                self.other_over()
            }
        }
    }

    /// The run's work on the other interface is over: the thread is told how.
    fn finish(&mut self, outcome: Outcome) -> Vec<Effect> {
        if self.settled {
            return Vec::new();
        }
        self.prompting = false;
        self.settled = true;
        self.pending.clear();
        vec![Effect::TurnEnded(outcome)]
    }

    /// Ends the run if the work it is there for is over: the harness has said so of the
    /// command, and its agent is in no turn.
    fn other_over(&mut self) -> Vec<Effect> {
        if self.settled || self.turning {
            return Vec::new();
        }
        let Some((reason, last)) = self.main.as_ref().and_then(|main| self.done.get(main)).cloned() else {
            return Vec::new();
        };
        let goal = matches!(self.sdk(), Some(Work::Goal(_) | Work::GoalOn));
        let mut effects = Vec::new();
        let outcome = match reason.as_str() {
            "completed" => Outcome::Completed,
            "aborted" if self.stopped => Outcome::Interrupted,
            // Held or cleared at the user's word, by the strip or by a command: the goal says which.
            "aborted" => Outcome::Completed,
            "max-tokens" | "max_tokens" => {
                effects.push(change(false, |thread| thread.notice("The reply was cut short: it reached the model’s limit.")));
                Outcome::Completed
            }
            _ => match self.turn_error.take() {
                Some(error) => {
                    if goal {
                        effects.push(change(false, |thread| hold(thread, NOT_FINISHED)));
                    }
                    Outcome::Failed(why(&error))
                }
                // A goal the harness will not go on with says why itself, on the strip.
                None if goal => {
                    effects.push(change(false, |thread| hold(thread, LEFT)));
                    Outcome::Completed
                }
                None => Outcome::Failed(if last.trim().is_empty() { "DeepSeek Harness stopped before it replied.".to_string() } else { why(&last) }),
            },
        };
        // A goal the agent set itself in a turn that was for something else is carried on.
        if !goal && self.goal_active && outcome == Outcome::Completed && !self.stopped {
            self.hand_over = true;
        }
        effects.extend(self.finish(outcome));
        effects
    }

    /// Hands a message to a run at work on the other interface, which takes one in the middle
    /// of a turn and reads it when the turn is over. False if the message is left waiting in
    /// the thread, to start the next run.
    fn hand(&mut self, message: &Message) -> bool {
        let Some(work) = self.sdk().cloned() else { return false };
        // Only a run that works turn after turn takes one, and only once its work has begun.
        if !matches!(work, Work::Goal(_) | Work::GoalOn | Work::Plan) || self.main.is_none() || self.settled || self.input.is_none() {
            return false;
        }
        let Some(session) = self.session.clone() else { return false };
        let one = std::slice::from_ref(message);
        let ids = vec![message.id.clone()];
        match command(one) {
            // A word for the goal goes to the run that works towards it. A goal that is set
            // anew is the same goal with other words: the round under way gives way to it.
            Some(asked) if !matches!(asked, Work::Compact(_)) && work != Work::Plan => {
                let line = match asked {
                    Work::Goal(objective) => format!("/goal edit {objective}"),
                    Work::GoalOn => "/goal resume".to_string(),
                    Work::GoalWord(word) => format!("/goal {word}"),
                    Work::Plan | Work::Compact(_) => return false,
                };
                self.say(&line, Asked::Follow(ids));
                true
            }
            // Any other command waits for this run to end, and starts the next.
            Some(_) => false,
            None => {
                let Ok(blocks) = blocks(one, true) else { return false };
                // A plan that waits for its answer has it in this message: not yet. Closing the
                // review ends the turn, and the harness may call the run's work over before it
                // has read the message. So the message is sent as the next turn in plan mode,
                // and that turn is what the run is there for from here on.
                if self.pending.values().any(|pending| matches!(pending.reply, Reply::Plan { .. })) {
                    self.set_plan_aside();
                    self.main = None;
                    let mut said = vec![text_block(&plan_line(one))];
                    said.extend(pictures_of(one));
                    self.ask("session/query", json!({ "sessionId": session, "contentBlocks": said }), Asked::Said(Cmd::Again(ids)));
                    return true;
                }
                self.ask("session/prompt", json!({ "sessionId": session, "contentBlocks": blocks }), Asked::Follow(ids));
                true
            }
        }
    }

    /// Says one word to the goal this run works towards. False if it works towards none.
    fn goal_word(&mut self, word: &str) -> bool {
        if !self.on_a_goal() {
            return false;
        }
        self.say(&format!("/goal {word}"), Asked::Other);
        true
    }

    /// The plan the thread waits on is not approved: the user wrote something else. The
    /// harness ends the turn and stays in plan mode, and the message starts the next turn there.
    fn set_plan_aside(&mut self) {
        let plans: Vec<String> =
            self.pending.iter().filter(|(_, pending)| matches!(pending.reply, Reply::Plan { .. })).map(|(id, _)| id.clone()).collect();
        for id in plans {
            let Some(pending) = self.pending.remove(&id) else { continue };
            let _ = self.send(&json!({ "jsonrpc": "2.0", "id": pending.request, "result": pending.reply.unanswered() }));
            self.later.push(change(true, move |thread| {
                settle_approval(thread, &id, ApprovalState::Denied);
                if !thread.items.iter().any(|item| matches!(item, Item::Approval { state: ApprovalState::Pending, .. })) {
                    thread.status = Status::Working;
                }
            }));
        }
    }

    /// Asks for the session: a new one, or the one this run carries on.
    fn open(&mut self) {
        // The browser is the session's for as long as this process lasts, so a session that is
        // carried on is given it again.
        let servers: Vec<Value> = self.browser.iter().map(|given| given.server.clone()).collect();
        let mut params = json!({ "cwd": self.cwd, "mcpServers": servers });
        let method = match &self.opening {
            Opening::New => "session/new",
            Opening::Resume(session) => {
                params["sessionId"] = json!(session);
                "session/resume"
            }
        };
        self.ask(method, params, Asked::Session);
    }

    /// Brings the session to the model and the thinking level that were picked, one at a time,
    /// and then sends the first turn. `now` is what the harness last said the session is set to.
    fn ready(&mut self, now: &State) -> Vec<Effect> {
        let Some(session) = self.session.clone() else { return Vec::new() };
        if let Some(route) = self.settings.route.clone().filter(|_| !self.set_model) {
            self.set_model = true;
            if now.route.as_ref() != Some(&route) {
                let params = json!({ "sessionId": session, "configId": "model", "value": route.wire() });
                self.ask("session/set_config_option", params, Asked::Set("model"));
                return Vec::new();
            }
        }
        if let Some(effort) = self.settings.effort.clone().filter(|_| !self.set_effort) {
            self.set_effort = true;
            if now.effort.as_deref() != Some(effort.as_str()) {
                let params = json!({ "sessionId": session, "configId": "reasoning_effort", "value": effort });
                self.ask("session/set_config_option", params, Asked::Set("thinking level"));
                return Vec::new();
            }
        }
        match self.first.take() {
            Some(first) => self.prompt(&first),
            None => Vec::new(),
        }
    }

    /// Sends a turn's messages. The agent has them from here on.
    fn prompt(&mut self, messages: &[Message]) -> Vec<Effect> {
        let Some(session) = self.session.clone() else { return Vec::new() };
        let prompt = match blocks(messages, self.images) {
            Ok(prompt) => prompt,
            Err(why) => return self.fail(why),
        };
        self.settled = false;
        self.prompting = true;
        self.ask("session/prompt", json!({ "sessionId": session, "prompt": prompt }), Asked::Prompt);
        let ids: Vec<String> = messages.iter().map(|message| message.id.clone()).collect();
        // Thinking from before is over: the next turn's is its own.
        let mut effects = self.thought_over();
        effects.push(change(true, move |thread| {
            for id in &ids {
                thread.mark_read(id);
            }
        }));
        effects
    }

    /// Asks the harness to stop the running turn. False if there is none it could stop.
    fn cancel(&mut self) -> bool {
        let Some(session) = self.session.clone().filter(|_| self.prompting && self.input.is_some()) else {
            return false;
        };
        if self.sdk().is_none() {
            self.tell("session/cancel", json!({ "sessionId": session }));
        }
        // What the agent was thinking stops here, and the thread is told with the next message.
        let thought = self.thought_over();
        self.later.extend(thought);
        // What the harness was waiting on is answered too, as the protocol asks.
        for (_, pending) in std::mem::take(&mut self.pending) {
            let _ = self.send(&json!({ "jsonrpc": "2.0", "id": pending.request, "result": pending.reply.unanswered() }));
        }
        // The other interface has no call that stops a turn. A goal's round is cut by holding
        // the goal, and the harness then says the work is over. Anything else is stopped by
        // ending the process, which the harness does in good order when asked.
        if self.sdk().is_some() && !self.goal_word("pause") {
            self.close();
        }
        true
    }

    /// Nothing more will be said to this process, which ends it.
    fn close(&mut self) {
        if !self.closing && self.input.is_some() {
            match self.face {
                Face::Acp => {
                    if let Some(session) = self.session.clone() {
                        self.ask("session/close", json!({ "sessionId": session }), Asked::Other);
                    }
                }
                Face::Sdk(_) => self.ask("shutdown", Value::Null, Asked::Other),
            }
        }
        self.closing = true;
        self.input = None;
    }

    fn kill(&mut self) {
        self.closing = true;
        self.input = None;
        if let Some(child) = self.child.as_mut() {
            let _ = child.kill();
        }
    }

    /// The run cannot go on: say why in the thread, and end.
    fn fail(&mut self, why: String) -> Vec<Effect> {
        self.close();
        self.settled = true;
        self.prompting = false;
        self.pending.clear();
        vec![Effect::TurnEnded(Outcome::Failed(why))]
    }

    /// Takes one message from the harness and says what it means for the thread.
    fn on_message(&mut self, message: &Value) -> Vec<Effect> {
        let asks = !message["id"].is_null();
        let mut effects = std::mem::take(&mut self.later);
        effects.extend(match message["method"].as_str() {
            Some(method) if asks => self.on_request(method, &message["id"], &message["params"]),
            Some(method) => self.on_note(method, &message["params"]),
            None if asks => self.on_answer(message),
            None => Vec::new(),
        });
        effects
    }

    /// The harness answered something Ruddy asked.
    fn on_answer(&mut self, message: &Value) -> Vec<Effect> {
        let Some(asked) = message["id"].as_u64().and_then(|id| self.asked.remove(&id)) else {
            return Vec::new();
        };
        let error = message.get("error").filter(|error| !error.is_null()).map(error_text);
        let result = &message["result"];
        match (asked, error) {
            (Asked::Hello, None) if self.sdk().is_some() => self.other_open(),
            (Asked::Session, None) if self.sdk().is_some() => match self.opening.clone() {
                Opening::Resume(session) => self.other_session(session),
                Opening::New => Vec::new(),
            },
            (Asked::Hello, None) => {
                if result["protocolVersion"].as_u64().is_some_and(|version| version != PROTOCOL) {
                    return self.fail("This DeepSeek Harness speaks a newer protocol than Ruddy knows.".into());
                }
                self.images = result["agentCapabilities"]["promptCapabilities"]["image"] == true;
                self.open();
                Vec::new()
            }
            (Asked::Hello, Some(error)) => self.fail(format!("DeepSeek Harness did not start: {error}")),
            (Asked::Session, None) => {
                let session = match &self.opening {
                    Opening::Resume(session) => Some(session.clone()),
                    Opening::New => result["sessionId"].as_str().map(str::to_string),
                };
                let Some(session) = session else {
                    return self.fail("DeepSeek Harness did not say which session it opened.".into());
                };
                // A new session took its mode from what the process was started with.
                if self.opening == Opening::New {
                    MODES_SET.lock().unwrap().insert(session.clone(), self.settings.mode.to_string());
                }
                self.session = Some(session.clone());
                // A copy made for a fork is the thread's session from here on.
                self.copied = None;
                let now = state(&result["configOptions"]);
                let model = now.route.as_ref().map(Route::value);
                let mut effects = vec![change(true, move |thread| {
                    thread.session_id = Some(session);
                    if model.is_some() {
                        thread.model = model;
                    }
                })];
                effects.extend(self.ready(&now));
                effects
            }
            (Asked::Session, Some(error)) => {
                // One that is open elsewhere is not lost: `held` says who has it.
                let lost = matches!(self.opening, Opening::Resume(_)) && !error.contains(HELD) && crate::retention::session_is_gone(&error);
                let mut effects: Vec<Effect> = lost.then(|| change(true, |thread| thread.marks.session_lost = true)).into_iter().collect();
                effects.extend(self.fail(match &self.opening {
                    Opening::New => format!("DeepSeek Harness could not start: {}", why(&error)),
                    Opening::Resume(session) => held(&error, &self.cwd, session, self.child.as_ref().map(Child::id))
                        .unwrap_or_else(|| format!("DeepSeek Harness could not carry on this conversation: {}", why(&error))),
                }));
                effects
            }
            (Asked::Set(_), None) => {
                let now = state(&result["configOptions"]);
                let model = now.route.as_ref().map(Route::value);
                let mut effects = vec![change(true, move |thread| {
                    if model.is_some() {
                        thread.model = model;
                    }
                })];
                effects.extend(self.ready(&now));
                effects
            }
            (Asked::Set(what), Some(error)) => self.fail(format!("DeepSeek Harness would not take the {what} that was picked: {}", why(&error))),
            (Asked::Prompt, answer) => {
                if !self.prompting {
                    return Vec::new();
                }
                self.prompting = false;
                self.settled = true;
                self.pending.clear();
                let mut effects = self.thought_over();
                let (outcome, note) = match answer {
                    Some(error) => (Outcome::Failed(why(&error)), None),
                    None => match result["stopReason"].as_str() {
                        Some("cancelled") => (Outcome::Interrupted, None),
                        Some("max_tokens") => (Outcome::Completed, Some("The reply was cut short: it reached the model’s limit.")),
                        Some("max_turn_requests") => (Outcome::Completed, Some("DeepSeek Harness stopped: the turn had taken as many steps as it allows.")),
                        Some("refusal") => (Outcome::Completed, Some("The model declined to go on.")),
                        _ => (Outcome::Completed, None),
                    },
                };
                if let Some(note) = note {
                    effects.push(change(false, move |thread| thread.notice(note)));
                }
                // The agent set itself a goal in this turn, and the harness has begun the next
                // round by itself, where this interface would not show it. The goal is carried
                // on by a run that works towards one. A turn that did not end well holds it.
                if self.goal_active {
                    if outcome == Outcome::Completed && !self.stopped {
                        self.hand_over = true;
                    } else {
                        let why = if self.stopped { STOPPED } else { NOT_FINISHED };
                        effects.push(change(false, move |thread| hold(thread, why)));
                    }
                }
                effects.push(Effect::TurnEnded(outcome));
                effects
            }
            (Asked::Said(cmd), error) => self.said_back(cmd, result, error),
            (Asked::Follow(ids), error) => {
                // The agent has the message from here on, or the goal the word.
                let mut effects = vec![change(true, move |thread| {
                    for id in &ids {
                        thread.mark_read(id);
                    }
                })];
                let refused = &result["execution"]["result"];
                let said = error.or_else(|| (refused["kind"] == "error").then(|| refused["text"].as_str().unwrap_or_default().to_string()));
                if let Some(said) = said.filter(|said| !said.trim().is_empty()) {
                    let said = first_line(&why(&said), 300).to_string();
                    effects.push(change(false, move |thread| thread.notice(said)));
                }
                effects
            }
            (Asked::Other, _) => Vec::new(),
        }
    }

    /// The harness tells Ruddy something: what the agent said, or a step it took.
    fn on_note(&mut self, method: &str, params: &Value) -> Vec<Effect> {
        if self.sdk().is_some() {
            return self.on_other_note(method, params);
        }
        if method != "session/update" {
            return Vec::new();
        }
        // Only the session Ruddy asked for is shown.
        if let (Some(mine), Some(theirs)) = (&self.session, params["sessionId"].as_str()) {
            if mine != theirs {
                return Vec::new();
            }
        }
        let update = &params["update"];
        match update["sessionUpdate"].as_str() {
            // What the agent says: a note while it works, or its reply. The harness sends each
            // message whole; were one to come in pieces, they are joined.
            Some("agent_message_chunk") => {
                let Some(more) = update["content"]["text"].as_str().filter(|_| update["content"]["type"] == "text") else {
                    return Vec::new();
                };
                let key = update["messageId"].as_str().map_or_else(new_id, str::to_string);
                let mut effects = self.thought_over();
                effects.extend(self.says(key, more));
                effects
            }
            // What the agent thinks, a piece at a time, under the id of the message it leads to.
            Some("agent_thought_chunk") => {
                let Some(more) = update["content"]["text"].as_str().filter(|_| update["content"]["type"] == "text") else {
                    return Vec::new();
                };
                self.thinks(update["messageId"].as_str(), more)
            }
            Some("tool_call") => {
                let mut effects = self.thought_over();
                effects.extend(self.step_started(update));
                effects
            }
            Some("tool_call_update") => self.step_changed(update),
            // How full the context is, said after every reply.
            Some("usage_update") => {
                let (Some(used), window) = (update["used"].as_u64(), update["size"].as_u64()) else { return Vec::new() };
                vec![change(false, move |thread| {
                    let count = thread.tokens.get_or_insert_with(Tokens::default);
                    count.context = used;
                    if window.is_some() {
                        count.window = window;
                    }
                })]
            }
            _ => Vec::new(),
        }
    }

    /// The agent's thinking, a piece at a time, under the harness's id of the message it belongs to.
    fn thinks(&mut self, key: Option<&str>, more: &str) -> Vec<Effect> {
        let key = match key.filter(|key| !key.is_empty()) {
            Some(key) => key.to_string(),
            None => self.unnamed_thought.get_or_insert_with(new_id).clone(),
        };
        let (item, words, began) = self.thoughts.entry(key).or_insert_with(|| (new_id(), String::new(), Instant::now()));
        words.push_str(more);
        thought(item.clone(), words, *began).into_iter().collect()
    }

    /// The agent says or does something, or the turn is over: what it was thinking is done,
    /// with how long it took. Thinking after this is a thought of its own.
    fn thought_over(&mut self) -> Vec<Effect> {
        self.unnamed_thought = None;
        self.thoughts.drain().filter_map(|(_, (item, words, began))| thought(item, &words, began)).collect()
    }

    /// Words of the agent's, under the harness's id of the message they belong to.
    fn says(&mut self, key: String, more: &str) -> Vec<Effect> {
        let (item, words) = self.said.entry(key).or_insert_with(|| (new_id(), String::new()));
        words.push_str(more);
        let (id, text) = (item.clone(), words.trim().to_string());
        if text.is_empty() {
            return Vec::new();
        }
        vec![change(false, move |thread| {
            let known = thread.items.iter_mut().find_map(|item| match item {
                Item::Text { id: mine, text, .. } if *mine == id => Some(text),
                _ => None,
            });
            match known {
                Some(shown) => *shown = text,
                None => thread.items.push(Item::Text { id, at: now_ms(), text, ask: None }),
            }
            thread.last_active_at = now_ms();
        })]
    }

    /// The harness's other interface tells Ruddy something: a line of the session's record,
    /// whether its agent is in a turn, or that a command's work is over.
    fn on_other_note(&mut self, method: &str, params: &Value) -> Vec<Effect> {
        // It tells of every session in the process, a helper's too. Only the thread's is shown.
        let mine = self.session.as_deref().is_some_and(|mine| params["sessionId"].as_str() == Some(mine));
        match method {
            "session.event" if mine => self.on_event(&params["event"]),
            "session.status" if mine => {
                self.turning = params["status"] == "running";
                self.other_over()
            }
            "session.query.completed" if mine => {
                if let Some(command) = params["commandId"].as_str() {
                    let text = |key: &str| params[key].as_str().unwrap_or_default().to_string();
                    self.done.insert(command.to_string(), (text("finishReason"), text("finalResponse")));
                }
                self.other_over()
            }
            "user-question.cancelled" => self.question_withdrawn(params["requestId"].as_str().unwrap_or_default()),
            _ => Vec::new(),
        }
    }

    /// One line of the session's own record, as the other interface passes it on.
    fn on_event(&mut self, event: &Value) -> Vec<Effect> {
        let data = &event["data"];
        match event["type"].as_str() {
            Some("turn/start") => {
                self.turning = true;
                self.turn_began = Some(Instant::now());
                Vec::new()
            }
            Some("assistant/message") => {
                let message = &data["message"];
                let key = message["id"].as_str().map_or_else(new_id, str::to_string);
                let mut effects = Vec::new();
                // The message comes whole, its thinking and its words in the order they were written.
                let mut thoughts = 0;
                for block in message["content"].as_array().into_iter().flatten() {
                    match (block["type"].as_str(), block["text"].as_str()) {
                        (Some("text"), Some(more)) => effects.extend(self.says(key.clone(), more)),
                        (Some("reasoning"), Some(words)) => {
                            // Its own id from the message's, so a message told again is shown once.
                            let item = format!("{key}-thought-{thoughts}");
                            thoughts += 1;
                            effects.extend(written_thought(item, words));
                        }
                        _ => {}
                    }
                }
                // What the request read and wrote is about what the conversation takes up now.
                let usage = &data["usage"];
                if let (Some(read), Some(written)) = (usage["inputTokens"].as_u64(), usage["outputTokens"].as_u64()) {
                    let towards_goal = matches!(self.sdk(), Some(Work::Goal(_) | Work::GoalOn));
                    let measures = self.reserve.map(|reserve| (self.window, reserve));
                    effects.push(change(false, move |thread| {
                        thread.tokens.get_or_insert_with(Tokens::default).context = read + written;
                        if let Some((window, reserve)) = measures {
                            measure(thread, window, reserve);
                        }
                        if let Some(goal) = thread.goal.as_mut().filter(|_| towards_goal) {
                            goal.tokens += read + written;
                        }
                    }));
                }
                effects
            }
            Some("tool/call") => {
                // The step's input comes as text, as the model wrote it.
                let input = data["arguments"].as_str().and_then(|written| serde_json::from_str::<Value>(written).ok());
                let input = input.unwrap_or_else(|| data["arguments"].clone());
                self.step_started(&json!({ "toolCallId": data["callId"], "title": data["name"], "rawInput": input }))
            }
            Some("tool/result") => {
                let message = &data["message"];
                let pieces: Vec<Value> =
                    message["content"].as_array().into_iter().flatten().map(|piece| json!({ "type": "content", "content": piece })).collect();
                let status = if message["isError"] == true { "failed" } else { "completed" };
                self.step_changed(&json!({ "toolCallId": message["toolCallId"], "status": status, "content": pieces }))
            }
            Some("turn/end") => {
                self.turning = false;
                let reason = &data["reason"];
                self.turn_error = (reason["kind"] == "error").then(|| reason["error"]["message"].as_str().unwrap_or("The turn failed.").to_string());
                // A later fork can be cut here: the line's number is the place.
                let leaf = event["seq"].as_u64().map(|seq| seq.to_string());
                let took = self.turn_began.take().map(|began| began.elapsed().as_secs());
                let towards_goal = matches!(self.sdk(), Some(Work::Goal(_) | Work::GoalOn));
                vec![change(true, move |thread| {
                    if leaf.is_some() {
                        thread.leaf = leaf;
                    }
                    if let (Some(took), Some(goal)) = (took, thread.goal.as_mut().filter(|_| towards_goal)) {
                        goal.secs += took;
                    }
                    thread.last_active_at = now_ms();
                })]
            }
            Some("compaction/summary") => {
                if let Some(id) = data["compactionId"].as_str() {
                    self.summed.insert(id.to_string(), data["shadowedTokenCount"].as_u64());
                }
                Vec::new()
            }
            // One the harness did by itself. What `/compact` did is said from its own answer.
            Some("compaction/end") => {
                let summed = data["compactionId"].as_str().and_then(|id| self.summed.remove(id));
                let failed = data.get("error").is_some_and(|error| !error.is_null());
                match summed {
                    Some(tokens) if !failed && !matches!(self.sdk(), Some(Work::Compact(_))) => {
                        let note = summed_up(tokens);
                        vec![change(true, move |thread| thread.notice(note))]
                    }
                    _ => Vec::new(),
                }
            }
            Some("request/header") => {
                self.reserve = data["header"]["config"]["maxTokens"].as_u64();
                self.measured()
            }
            Some("request/context") => {
                self.window = data["contextWindow"].as_u64();
                self.measured()
            }
            Some("goal/change") if data["operation"] == "clear" => {
                self.goal_active = false;
                vec![change(true, |thread| thread.goal = None)]
            }
            // Set, edited, held, carried on, met or blocked. Here every goal that is active is
            // one this process works towards.
            Some("goal/change") => {
                self.goal_active = data["goal"]["phase"] == "active";
                self.goal_told(&data["goal"])
            }
            _ => Vec::new(),
        }
    }

    /// Where the harness compacts, now that the run knows what a reply may write.
    fn measured(&self) -> Vec<Effect> {
        let Some(reserve) = self.reserve else { return Vec::new() };
        let window = self.window;
        vec![change(false, move |thread| measure(thread, window, reserve))]
    }

    /// Keeps what the harness says of the session's goal with the thread.
    fn goal_told(&mut self, goal: &Value) -> Vec<Effect> {
        let (goal, options) = (goal.clone(), self.options.clone());
        let why = self.stopped.then_some(STOPPED);
        vec![change(true, move |thread| {
            if let Some(told) = goal_from(&goal, thread.goal.as_ref(), &options, why) {
                thread.goal = Some(told);
            }
        })]
    }

    /// What one of the agent's own goal tools returned: the goal, or none, and whether this
    /// process works towards it by itself.
    fn goal_seen(&mut self, told: &Value) -> Vec<Effect> {
        if told["goal"].is_null() {
            self.goal_active = false;
            return vec![change(true, |thread| thread.goal = None)];
        }
        let armed = told["activation"] == "armed";
        let mut goal = told["goal"].clone();
        let active = goal["phase"] == "active";
        // A goal that is not met and that nothing works towards is, for the thread, held.
        if active && !armed {
            goal["phase"] = json!("paused");
        }
        self.goal_active = active && armed;
        self.goal_told(&goal)
    }

    fn step_started(&mut self, update: &Value) -> Vec<Effect> {
        let Some(id) = update["toolCallId"].as_str().filter(|id| !id.is_empty()) else { return Vec::new() };
        // A step that is still going is being told about again.
        if self.calls.get(id).is_some_and(|call| !call.over) {
            return self.step_changed(update);
        }
        let tool = update["title"].as_str().unwrap_or("tool").to_string();
        let input = update["rawInput"].clone();
        let item = new_id();
        if let Some(to) = browser::action(&tool).and_then(|action| browser::opens(action, &input)) {
            let before = self.browser_at.replace(to);
            self.opening_pages.insert(id.to_string(), before);
        }
        let step = step(&tool, &input, &self.cwd, self.browser_at.as_deref());
        let run = input["command"].as_str().filter(|_| tool == "bash").map(Ran::new);
        self.calls.insert(id.to_string(), Call { item: item.clone(), tool, input, over: false });
        let mut effects = vec![change(false, move |thread| {
            thread.items.push(Item::Tool {
                id: item,
                at: now_ms(),
                name: step.name,
                summary: step.summary,
                state: ToolState::Running,
                pictures: Vec::new(),
                sent_files: None,
                page: step.page,
                app: None,
                run,
                marks: None,
            });
            thread.last_active_at = now_ms();
        })];
        // A step may be told about only once it is over.
        if matches!(update["status"].as_str(), Some("completed" | "failed")) {
            effects.extend(self.step_changed(update));
        }
        effects
    }

    fn step_changed(&mut self, update: &Value) -> Vec<Effect> {
        let Some(id) = update["toolCallId"].as_str() else { return Vec::new() };
        let mut state = match update["status"].as_str() {
            Some("completed") => ToolState::Ok,
            Some("failed") => ToolState::Error,
            _ => return Vec::new(),
        };
        let Some(call) = self.calls.get_mut(id) else { return Vec::new() };
        call.over = true;
        let (item, tool, input) = (call.item.clone(), call.tool.clone(), call.input.clone());
        // What the step returned comes wrapped, a piece at a time: `{"type":"content","content":{…}}`.
        let pieces: Vec<Value> =
            update["content"].as_array().into_iter().flatten().filter(|piece| piece["type"] == "content").map(|piece| piece["content"].clone()).collect();
        let pieces = Value::Array(pieces);
        let (images, texts) = pictures::returned(&pieces);
        if tool == "bash" && command_failed(&texts) {
            state = ToolState::Error;
        }
        let ran = (tool == "bash").then(|| Effect::Output { step: item.clone(), printed: printed(&texts, state) });
        // A page that never opened leaves the browser where it was.
        if let Some(before) = self.opening_pages.remove(id) {
            let to = browser::action(&tool).and_then(|action| browser::opens(action, &input));
            if state == ToolState::Error && self.browser_at == to {
                self.browser_at = before;
            }
        }
        let step = item.clone();
        let mut effects = vec![change(false, move |thread| {
            for item in &mut thread.items {
                if let Item::Tool { id, state: was, .. } = item {
                    if *id == step {
                        *was = state;
                    }
                }
            }
        })];
        effects.extend(ran);
        // What any other step did is kept, for when it is opened.
        if tool != "bash" {
            let detail = step_detail(&tool, &input, update, &texts, state == ToolState::Error, &self.cwd);
            effects.extend(detail.map(|(detail, marks)| Effect::Detail { step: item.clone(), detail, marks }));
        }
        // The agent's goal tools return the goal as it stands. On the usual interface nothing
        // else says that the agent set itself one.
        if self.sdk().is_none() && state == ToolState::Ok && matches!(tool.as_str(), "create_goal" | "update_goal" | "get_goal") {
            if let Some(told) = texts.first().and_then(|text| serde_json::from_str::<Value>(text).ok()) {
                effects.extend(self.goal_seen(&told));
            }
        }
        // A screenshot the agent gave a file name comes back as a link to the saved file,
        // without the picture. It shows on the step all the same.
        let named = images.is_empty() && state == ToolState::Ok && browser::action(&tool) == Some("take_screenshot");
        let said: Vec<String> = if named { texts.iter().map(|text| text.to_string()).collect() } else { Vec::new() };
        // A picture the user sent is not something the step made: the agent looking at it again shows nothing.
        let sent = tool == "read_image" && input["file_path"].as_str().is_some_and(is_attachment);
        if !sent && (!images.is_empty() || !said.is_empty()) {
            let images = images.iter().map(|image| image.to_string()).collect();
            effects.push(Effect::Picture { step: item, images, said });
        }
        effects
    }

    /// The harness asks Ruddy for something: the user's leave for a step that goes beyond the mode.
    fn on_request(&mut self, method: &str, request: &Value, params: &Value) -> Vec<Effect> {
        match (method, self.sdk().is_some()) {
            ("session/request_permission", false) => {
                // The request names the step. What the step is, the harness said when it started.
                let asked = &params["toolCall"];
                let known = asked["toolCallId"].as_str().and_then(|id| self.calls.get(id));
                let tool = known.map(|call| call.tool.clone()).or(asked["title"].as_str().map(str::to_string)).unwrap_or_else(|| "tool".into());
                let input = known.map(|call| call.input.clone()).unwrap_or_else(|| asked["rawInput"].clone());
                let wanted = wanted(&tool, &input, &self.cwd, self.asks_in());
                let option = |kind: &str| {
                    let offered = params["options"].as_array().into_iter().flatten();
                    offered.filter(|option| option["kind"] == kind).find_map(|option| option["optionId"].as_str()).map(str::to_string)
                };
                let reply = Reply::Options {
                    allow: option("allow_once").or_else(|| option("allow_always")),
                    reject: option("reject_once").or_else(|| option("reject_always")),
                };
                self.asks(request, reply, None, wanted)
            }
            // The other interface asks the same thing in other words: the step by its id, and a reason.
            ("approval/request", true) => {
                let known = params["callId"].as_str().and_then(|id| self.calls.get(id));
                let tool = known.map(|call| call.tool.clone()).or(params["toolName"].as_str().map(str::to_string)).unwrap_or_else(|| "tool".into());
                let input = known.map(|call| call.input.clone()).unwrap_or_default();
                let mut wanted = wanted(&tool, &input, &self.cwd, self.asks_in());
                // A helper's step is not among this run's: the harness's own reason says what it is.
                if let (None, Some(reason)) = (known, params["reason"].as_str().filter(|reason| !reason.is_empty())) {
                    wanted.detail = reason.to_string();
                }
                self.asks(request, Reply::Leave, None, wanted)
            }
            ("user-question/ask", true) => self.question_asked(request, params),
            _ => {
                let error = json!({ "code": -32601, "message": "Not supported by Ruddy." });
                let _ = self.send(&json!({ "jsonrpc": "2.0", "id": request, "error": error }));
                Vec::new()
            }
        }
    }

    /// Puts an approval in the thread, which waits on the user from here.
    fn asks(&mut self, request: &Value, reply: Reply, asked: Option<String>, wanted: Wanted) -> Vec<Effect> {
        let id = new_id();
        let plan = matches!(reply, Reply::Plan { .. });
        self.pending.insert(id.clone(), Pending { request: request.clone(), reply, asked });
        let item = Item::Approval {
            id,
            at: now_ms(),
            title: wanted.title,
            detail: wanted.detail,
            tool: wanted.tool,
            can_always: false,
            plan,
            always_label: None,
            always_note: None,
            note: Some(wanted.note),
            app: None,
            ask: None,
            state: ApprovalState::Pending,
        };
        vec![change(true, move |thread| {
            thread.status = Status::Waiting;
            thread.items.push(item);
        })]
    }

    /// The harness has a question for the user: a plan put up for review, or questions to answer
    /// on a card. Ones that do not read as questions are answered as if nobody had seen them, and
    /// the thread says so.
    fn question_asked(&mut self, request: &Value, params: &Value) -> Vec<Effect> {
        let review = params["questions"].as_array().into_iter().flatten().find(|question| question["intent"]["kind"] == "plan-review");
        let asked = review.and_then(|review| Some((review["id"].as_str()?, review["intent"]["approve"].as_str()?, review)));
        let Some((question, approve, review)) = asked else {
            if review.is_none() {
                if let Some((ids, ask)) = questions_of(&params["questions"]) {
                    return self.asks_questions(request, ids, params["requestId"].as_str().map(str::to_string), ask);
                }
            }
            let _ = self.send(&json!({ "jsonrpc": "2.0", "id": request, "result": { "cancelled": true } }));
            return vec![change(true, |thread| thread.notice("DeepSeek Harness asked something Ruddy could not show, so it went unanswered."))];
        };
        let wanted = Wanted {
            title: "DeepSeek Harness has a plan".to_string(),
            detail: review["detail"].as_str().unwrap_or_default().trim().to_string(),
            tool: "Plan".to_string(),
            note: CARRIES_OUT_NOTE.to_string(),
        };
        let reply = Reply::Plan { question: question.to_string(), approve: approve.to_string() };
        self.asks(request, reply, params["requestId"].as_str().map(str::to_string), wanted)
    }

    /// Puts the harness's questions in the thread as a card to answer.
    fn asks_questions(&mut self, request: &Value, ids: Vec<String>, asked: Option<String>, ask: Ask) -> Vec<Effect> {
        let id = new_id();
        self.pending.insert(id.clone(), Pending { request: request.clone(), reply: Reply::Questions(ids), asked });
        let item = Item::Approval {
            id,
            at: now_ms(),
            title: "DeepSeek Harness asks".to_string(),
            detail: ask.questions.iter().map(|q| q.question.as_str()).collect::<Vec<_>>().join("\n"),
            tool: "AskUserQuestion".to_string(),
            can_always: false,
            plan: false,
            always_label: None,
            always_note: None,
            note: None,
            app: None,
            ask: Some(ask),
            state: ApprovalState::Pending,
        };
        vec![change(true, move |thread| {
            thread.status = Status::Waiting;
            thread.items.push(item);
        })]
    }

    /// Sends the user's answers to the harness's questions, one per question in order.
    fn answer_questions(&mut self, approval: &str, ask: &Ask, answers: &[String]) -> Result<(), String> {
        let Some(Pending { reply: Reply::Questions(ids), .. }) = self.pending.get(approval) else {
            return Err("These questions were already answered.".into());
        };
        if ids.len() != answers.len() || ask.questions.len() != answers.len() || answers.iter().any(|answer| answer.trim().is_empty()) {
            return Err("Answer every question first.".into());
        }
        let said = questions_answer(ids, &ask.questions, answers);
        let pending = self.pending.remove(approval).ok_or("These questions were already answered.")?;
        self.send(&json!({ "jsonrpc": "2.0", "id": pending.request, "result": said }))
    }

    /// The harness took a question back: nobody can answer it any more.
    fn question_withdrawn(&mut self, asked: &str) -> Vec<Effect> {
        let gone: Vec<String> =
            self.pending.iter().filter(|(_, pending)| pending.asked.as_deref() == Some(asked)).map(|(id, _)| id.clone()).collect();
        let mut effects = Vec::new();
        for id in gone {
            self.pending.remove(&id);
            effects.push(change(true, move |thread| {
                settle_approval(thread, &id, ApprovalState::Expired);
                if !thread.items.iter().any(|item| matches!(item, Item::Approval { state: ApprovalState::Pending, .. })) {
                    thread.status = Status::Working;
                }
            }));
        }
        effects
    }

    /// Sends the user's answer to an approval. The harness takes yes for this one step, or no.
    fn answer(&mut self, approval: &str, answer: Answer) -> Result<(), String> {
        let pending = self.pending.remove(approval).ok_or("This request was already answered.")?;
        let yes = !matches!(answer, Answer::Deny);
        let result = match pending.reply {
            Reply::Options { allow, reject } => {
                let outcome = match if yes { allow } else { reject } {
                    Some(option) => json!({ "outcome": "selected", "optionId": option }),
                    // With no such answer on offer, the step is left undone.
                    None => json!({ "outcome": "cancelled" }),
                };
                json!({ "outcome": outcome })
            }
            Reply::Leave => json!({ "outcome": if yes { "allowed-once" } else { "rejected" } }),
            // The preset the plan is carried out in comes first: the approval goes to the
            // harness once that is answered, so the first step is already taken in it.
            Reply::Plan { question, approve } if yes => {
                self.carrying = true;
                self.say(&format!("/permission {CARRIES_OUT}"), Asked::Said(Cmd::Approving { request: pending.request, question, approve }));
                return Ok(());
            }
            // Not yet: the harness ends the turn and stays in plan mode, for what the user writes next.
            reply @ Reply::Plan { .. } => reply.unanswered(),
            // Questions skipped: the harness is told the user dismissed them.
            reply @ Reply::Questions(_) => reply.unanswered(),
        };
        self.send(&json!({ "jsonrpc": "2.0", "id": pending.request, "result": result }))
    }
}

/// A turn in plan mode as the harness's own command: `/plan`, what was written, and the text
/// that was attached after it. The command's name has to come first.
fn plan_line(messages: &[Message]) -> String {
    let mut parts = Vec::new();
    for message in messages {
        if !message.text.trim().is_empty() {
            parts.push(message.text.trim().to_string());
        }
        for file in message.attachments.iter().filter(|file| file.kind != AttachmentKind::Image) {
            parts.push(attach::as_text(file));
        }
    }
    if parts.is_empty() {
        parts.push("See what is attached.".to_string());
    }
    format!("/plan {}", parts.join("\n\n"))
}

/// The pictures attached to some messages, as the other interface takes them beside a command.
fn pictures_of(messages: &[Message]) -> Vec<Value> {
    let files = messages.iter().flat_map(|message| &message.attachments).filter(|file| file.kind == AttachmentKind::Image);
    files.map(|file| json!({ "type": "image", "data": file.data, "mimeType": file.media_type, "name": file.name })).collect()
}

/// The harness's id of a command it has taken.
fn outcome_id(result: &Value) -> Option<String> {
    result["execution"]["commandId"].as_str().map(str::to_string)
}

/// A goal that nothing works towards any more is held, and says why.
fn hold(thread: &mut Thread, why: &str) {
    if let Some(goal) = thread.goal.as_mut().filter(|goal| goal.state == GoalState::Active) {
        goal.state = GoalState::Paused;
        goal.note = Some(why.to_string());
    }
}

/// What the harness said went wrong, without what it puts in front of every such line.
fn why(error: &str) -> String {
    let said = error.trim();
    let said = said.strip_prefix("Internal error: ").unwrap_or(said);
    let said = said.strip_prefix("Invalid params: ").unwrap_or(said);
    let said = said.strip_prefix("turn failed: ").unwrap_or(said);
    let said: String = said.chars().take(600).collect();
    if said.contains("no API key for provider route") {
        format!("DeepSeek Harness has no sign-in for this model. Open DeepSeek Harness and sign in, or pick another model. It said: {said}")
    } else {
        said
    }
}

/// What an error the harness answered with says. Over ACP its message can be only
/// "Internal error", with the reason in `data.details`: the reason is what is said then.
fn error_text(error: &Value) -> String {
    let said = error["message"].as_str().filter(|said| !said.is_empty()).unwrap_or("DeepSeek Harness reported an error.");
    match error["data"]["details"].as_str().map(str::trim).filter(|details| !details.is_empty() && !said.contains(details)) {
        Some(details) => details.to_string(),
        None => said.to_string(),
    }
}

/// How the harness says another process has a session open. It lets one process at a time
/// write to a session (a lock on `session.lock` in its folder), until that process ends.
const HELD: &str = "is already owned by an active write handle";

/// Says who has the session open, if that is why the harness would not open it: most often
/// the harness's own app, which opens every conversation shown in it, Ruddy's too, and keeps
/// it open until the app quits. `ours` is the run's own process, never the one to blame.
fn held(error: &str, cwd: &str, session: &str, ours: Option<u32>) -> Option<String> {
    if !error.contains(HELD) {
        return None;
    }
    let lock = home_for(cwd).and_then(|home| record::folder(&home, session)).map(|dir| dir.join("session.lock"));
    let holders = lock.map(|lock| holders(&lock)).unwrap_or_default();
    Some(held_by(holders.into_iter().filter(|holder| Some(holder.pid) != ours).collect()))
}

/// A process that has a file open.
struct Holder {
    pid: u32,
    /// Its program's file name.
    program: String,
    /// Its whole command line.
    command: String,
}

fn held_by(holders: Vec<Holder>) -> String {
    let app = holders.iter().find(|holder| is_the_app(&holder.command));
    match app.or(holders.first()) {
        Some(holder) if is_the_app(&holder.command) => {
            "The DeepSeek Harness app has this conversation open, so it can’t go on here. Quit the app, then try again.".into()
        }
        Some(Holder { pid, program, .. }) if !program.is_empty() => {
            format!("{program} (process {pid}) has this conversation open, so it can’t go on here. Stop it, then try again.")
        }
        Some(Holder { pid, .. }) => format!("Process {pid} has this conversation open, so it can’t go on here. Stop it, then try again."),
        None => "Another DeepSeek Harness has this conversation open, so it can’t go on here. Close it, then try again.".into(),
    }
}

/// Whether a command line is the harness's own app. Its window's host runs `lib/index.js`;
/// the command-line harness, Ruddy's runs among them, runs `lib/cli.js` from the same place.
fn is_the_app(command: &str) -> bool {
    command.replace('\\', "/").contains("/dsh-desktop-host/lib/index.js")
}

/// The processes that have a file open. Asked of the system only when a session is refused.
#[cfg(unix)]
fn holders(file: &Path) -> Vec<Holder> {
    let quiet = |command: &mut Command| command.stdin(Stdio::null()).stderr(Stdio::null()).output().ok();
    let Some(listed) = quiet(crate::sys::command("/usr/sbin/lsof").arg("-t").arg("--").arg(file)) else {
        return Vec::new();
    };
    let said = |pid: u32, column: &str| {
        quiet(crate::sys::command("/bin/ps").args(["-o", column, "-p", &pid.to_string()]))
            .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string())
            .unwrap_or_default()
    };
    String::from_utf8_lossy(&listed.stdout)
        .lines()
        .filter_map(|line| line.trim().parse::<u32>().ok())
        .map(|pid| {
            let path = said(pid, "comm=");
            let program = Path::new(&path).file_name().map_or(path.clone(), |name| name.to_string_lossy().into_owned());
            Holder { pid, program, command: said(pid, "command=") }
        })
        .collect()
}

/// The processes that have a file open, as the Restart Manager lists them, with
/// their names and command lines from WMI. Asked only when a session is refused.
#[cfg(windows)]
fn holders(file: &Path) -> Vec<Holder> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::ERROR_MORE_DATA;
    use windows_sys::Win32::System::RestartManager::{RmEndSession, RmGetList, RmRegisterResources, RmStartSession, CCH_RM_SESSION_KEY, RM_PROCESS_INFO};
    let wide: Vec<u16> = file.as_os_str().encode_wide().chain([0]).collect();
    let mut key = [0u16; CCH_RM_SESSION_KEY as usize + 1];
    let mut session = 0u32;
    let mut pids: Vec<u32> = Vec::new();
    // SAFETY: every buffer outlives the calls that are given it, and the list is sized as asked.
    unsafe {
        if RmStartSession(&mut session, 0, key.as_mut_ptr()) != 0 {
            return Vec::new();
        }
        let names = [wide.as_ptr()];
        if RmRegisterResources(session, 1, names.as_ptr(), 0, std::ptr::null(), 0, std::ptr::null()) == 0 {
            let mut infos: Vec<RM_PROCESS_INFO> = Vec::new();
            // The list can grow between asking its size and reading it.
            for _ in 0..3 {
                let (mut needed, mut count, mut reasons) = (0u32, infos.len() as u32, 0u32);
                let said = RmGetList(session, &mut needed, &mut count, infos.as_mut_ptr(), &mut reasons);
                if said == 0 {
                    pids = infos[..count as usize].iter().map(|info| info.Process.dwProcessId).collect();
                    break;
                }
                if said != ERROR_MORE_DATA {
                    break;
                }
                infos = vec![std::mem::zeroed(); needed as usize + 2];
            }
        }
        RmEndSession(session);
    }
    if pids.is_empty() {
        return Vec::new();
    }
    let filter = pids.iter().map(|pid| format!("ProcessId={pid}")).collect::<Vec<_>>().join(" OR ");
    let script = format!("Get-CimInstance Win32_Process -Filter '{filter}' | ForEach-Object {{ \"$($_.ProcessId)`t$($_.Name)`t$($_.CommandLine)\" }}");
    let listed = crate::sys::command(crate::sys::system32("WindowsPowerShell\\v1.0\\powershell.exe"))
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map(|out| String::from_utf8_lossy(&out.stdout).into_owned())
        .unwrap_or_default();
    let mut said: HashMap<u32, (String, String)> = listed
        .lines()
        .filter_map(|line| {
            let mut parts = line.trim_end_matches('\r').splitn(3, '\t');
            let pid = parts.next()?.trim().parse().ok()?;
            Some((pid, (parts.next().unwrap_or_default().to_string(), parts.next().unwrap_or_default().to_string())))
        })
        .collect();
    pids.into_iter()
        .map(|pid| {
            let (program, command) = said.remove(&pid).unwrap_or_default();
            Holder { pid, program, command }
        })
        .collect()
}

/// Whether a command that ran reported a failure. The harness calls such a step completed,
/// and ends what the command printed with the code it left with: `[exit code: 1]`.
fn command_failed(printed: &[&str]) -> bool {
    let last = printed.last().and_then(|text| text.trim_end().lines().last());
    let code = last.and_then(|line| line.strip_prefix("[exit code: ")?.strip_suffix(']')?.parse::<i64>().ok());
    code.is_some_and(|code| code != 0)
}

/// How a command the harness ran ended. What it printed ends with its code where it failed,
/// `[exit code: 1]`; that line goes to the card's foot.
fn printed(texts: &[&str], state: ToolState) -> outputs::Printed {
    let text = texts.join("\n");
    let body = text.trim_end();
    let said = body.rsplit_once('\n').map_or(("", body), |(before, last)| (before, last));
    let code = said.1.strip_prefix("[exit code: ").and_then(|rest| rest.strip_suffix(']')?.parse::<i32>().ok());
    match code {
        Some(code) => outputs::Printed { output: said.0.to_string(), code: Some(code), ms: None, stopped: false },
        None => outputs::Printed { output: text, code: (state == ToolState::Ok).then_some(0), ms: None, stopped: false },
    }
}

/// Whether a path is one of the files the harness keeps of what the user sent it.
fn is_attachment(path: &str) -> bool {
    path.contains("/attachments/v") && path.contains("/objects/")
}

/// A step, before it is an item in the thread.
struct Step {
    /// The tool it stands for, under the name Claude Code has for it, so the window's icons apply.
    name: String,
    summary: String,
    page: Option<Page>,
}

/// What a step that is over did, to show when it is opened, and the marks its line carries: the
/// lines a read read, what a change changed, what any other step returned. A step that failed
/// shows what it said went wrong.
fn step_detail(tool: &str, input: &Value, update: &Value, texts: &[&str], failed: bool, cwd: &str) -> Option<(details::Detail, Option<Marks>)> {
    let said = crate::agy::said_by(texts, &update["rawOutput"]);
    let as_text = || details::text(&said).map(|detail| (detail, None));
    if failed {
        return as_text();
    }
    let path = input["file_path"].as_str().or(input["path"].as_str()).unwrap_or_default();
    match tool {
        "read" | "read_file" | "view_file" => details::read_text(path, &said, cwd).or_else(as_text),
        "edit" | "write" | "patch" | "apply_patch" | "multi_edit" | "write_file" | "edit_file" => {
            crate::agy::acp_diffs(&update["content"], cwd).or_else(|| details::unified_diff(path, &said, cwd)).or_else(as_text)
        }
        // A tool Ruddy has no name for may still say what it changed.
        _ => crate::agy::acp_diffs(&update["content"], cwd).or_else(as_text),
    }
}

/// Whether a run is given Ruddy's browser. The harness takes servers with a session only on the
/// interface a turn usually runs on (`acp`), and cannot ask before a server's step, so a
/// read-only run, where each change is to be asked for, goes without.
fn takes_a_browser(acp: bool, mode: &str) -> bool {
    acp && mode != "read-only"
}

/// A tool of the harness as a step in the thread, worded as Claude Code's steps are.
/// `at` is the address the run's browser is on.
fn step(tool: &str, input: &Value, cwd: &str, at: Option<&str>) -> Step {
    let text = |key: &str| input[key].as_str().unwrap_or_default();
    let file = || relative(text("file_path"), cwd).to_string();
    let page = || {
        let file = input["file_path"].as_str().filter(|file| pane::is_page_file(file))?;
        Some(Page::File { path: Path::new(cwd).join(file).to_string_lossy().into_owned() })
    };
    let (name, summary, page) = match tool {
        // The browser answers some steps with a file it wrote, which the agent then reads.
        "read" => ("Read", browser::wrote(text("file_path")).map_or_else(|| format!("Read {}", file()), str::to_string), None),
        "read_image" if is_attachment(text("file_path")) => ("Read", "Looked at the picture you sent".to_string(), None),
        "read_image" => ("Read", browser::wrote(text("file_path")).map_or_else(|| format!("Read {}", file()), str::to_string), None),
        "write" => ("Write", format!("Wrote {}", file()), page()),
        "edit" => ("Edit", format!("Edited {}", file()), page()),
        "bash" => ("Bash", format!("Ran {}", first_line(&crate::team::short(text("command")), WHOLE)), None),
        "glob" | "grep" => ("Grep", format!("Searched for {}", first_line(text("pattern"), WHOLE)), None),
        "web_fetch" => ("WebFetch", format!("Fetched {}", first_line(text("url"), WHOLE)), None),
        "todo_write" => ("TodoWrite", "Updated its task list".to_string(), None),
        "create_goal" => ("TodoWrite", format!("Set itself a goal: {}", first_line(text("objective"), 80)), None),
        "update_goal" => ("TodoWrite", "Updated its goal".to_string(), None),
        "get_goal" => ("TodoWrite", "Looked at its goal".to_string(), None),
        "exit_plan_mode" => ("TodoWrite", "Put its plan up for review".to_string(), None),
        "subagent" | "subagent_fork" => ("Agent", format!("Started a helper: {}", first_line(text("description"), 60)), None),
        "send_message" | "wait_agent" | "list_agents" => ("Agent", "Checked on its helpers".to_string(), None),
        "workflow" => ("Agent", "Ran a workflow".to_string(), None),
        "skill" => ("ToolSearch", format!("Used the skill {}", first_line(text("name"), 60)), None),
        "working_directory" if !text("cd").is_empty() => ("Bash", format!("Moved to {}", relative(text("cd"), cwd)), None),
        "working_directory" => ("Bash", "Checked which folder it is in".to_string(), None),
        "job_output" | "job_list" => ("Bash", "Checked a command it left running".to_string(), None),
        "job_kill" => ("Bash", "Stopped a command it left running".to_string(), None),
        other => {
            // A browser's steps say what they did, as they do for the other agents.
            let summary = match browser::action(other) {
                Some(action) => browser::summary(action, input, at),
                None if other.to_ascii_lowercase().contains("screenshot") => "Took a screenshot".to_string(),
                None => format!("Used {other}"),
            };
            return Step { name: other.to_string(), summary, page: None };
        }
    };
    Step { name: name.to_string(), summary, page }
}

/// The harness's questions as a card asks them, with the harness's id for each. None when there
/// are none, or when one has no id or no words.
fn questions_of(asked: &Value) -> Option<(Vec<String>, Ask)> {
    let asked = asked.as_array().filter(|all| !all.is_empty())?;
    let mut ids = Vec::new();
    let mut questions = Vec::new();
    for one in asked {
        let id = one["id"].as_str().map(str::trim).filter(|id| !id.is_empty())?;
        let question = one["question"].as_str().map(str::trim).filter(|said| !said.is_empty())?;
        let options = match &one["options"] {
            Value::Null => Vec::new(),
            Value::Array(all) => all
                .iter()
                .map(|option| {
                    let label = option["label"].as_str().map(str::trim).filter(|label| !label.is_empty())?;
                    let description = option["description"].as_str().unwrap_or_default().trim().to_string();
                    Some(Choice { label: label.to_string(), description, preview: None })
                })
                .collect::<Option<Vec<_>>>()?,
            _ => return None,
        };
        ids.push(id.to_string());
        questions.push(Question {
            question: question.to_string(),
            header: one["header"].as_str().unwrap_or_default().trim().to_string(),
            multi_select: one["multiSelect"] == true,
            options,
        });
    }
    Some((ids, Ask { questions, answers: Vec::new() }))
}

/// The answers to the harness's questions in its form: each question's id with the labels picked,
/// and the user's own words as `custom`. A card gives several labels joined by ", ".
fn questions_answer(ids: &[String], questions: &[Question], answers: &[String]) -> Value {
    let said: Vec<Value> = ids
        .iter()
        .zip(questions)
        .zip(answers)
        .map(|((id, question), answer)| {
            let answer = answer.trim();
            let is_label = |said: &str| question.options.iter().any(|option| option.label == said);
            let picked: Vec<&str> = if question.multi_select { answer.split(", ").collect() } else { vec![answer] };
            if picked.iter().all(|label| is_label(label)) {
                json!({ "id": id, "selected": picked })
            } else {
                json!({ "id": id, "selected": [], "custom": answer })
            }
        })
        .collect();
    json!({ "answers": said })
}

/// What an approval says: its title, what is under it, and the tool it stands for.
struct Wanted {
    title: String,
    detail: String,
    tool: String,
    /// Why this is asked, and why there is no "always".
    note: String,
}

/// What the agent asks leave for. The step names the access it wants and gives a reason of its own.
fn wanted(tool: &str, input: &Value, cwd: &str, mode: &str) -> Wanted {
    let text = |key: &str| input[key].as_str().map(str::trim).unwrap_or_default();
    let everything = text("sandbox_permissions") == "danger-full-access";
    let (wants, what, stands_for) = match tool {
        "write" | "edit" => {
            let file = text("file_path");
            let outside = Path::new(file).is_absolute() && !Path::new(file).starts_with(cwd);
            let wants = if outside { "change a file outside this project" } else { "change a file" };
            (wants.to_string(), relative(file, cwd).to_string(), if tool == "write" { "Write" } else { "Edit" })
        }
        "bash" if everything => ("run a command with full access".to_string(), text("command").to_string(), "Bash"),
        "bash" => ("run a command that changes this project".to_string(), text("command").to_string(), "Bash"),
        other => (format!("use {other} with more access"), first_line(&input.to_string(), 300), other),
    };
    let detail = match (what.is_empty(), text("justification")) {
        (false, "") => what,
        (false, reason) => format!("{what}\n\nIts reason: {reason}"),
        (true, reason) => reason.to_string(),
    };
    let note = match mode {
        "read-only" => "In Read only, each change is asked for on its own: DeepSeek Harness has no Always.",
        PLAN_MODE => "While it plans, each change is asked for on its own: DeepSeek Harness has no Always.",
        _ => "Inside this project it works without asking. Each step outside it is asked for on its own: DeepSeek Harness has no Always.",
    };
    Wanted { title: format!("DeepSeek Harness wants to {wants}"), detail, tool: stands_for.to_string(), note: note.to_string() }
}

fn settle_approval(thread: &mut Thread, approval: &str, now: ApprovalState) {
    for item in &mut thread.items {
        if let Item::Approval { id, state, .. } = item {
            if id == approval && *state == ApprovalState::Pending {
                *state = now;
            }
        }
    }
}

/// Whether the thread runs on DeepSeek Harness. A thread stays on the agent it was started with.
pub fn runs<R: Runtime>(app: &AppHandle<R>, thread_id: &str) -> bool {
    let state = app.state::<AppState>();
    let store = state.store.lock().unwrap();
    store.data.threads.iter().any(|thread| thread.id == thread_id && thread.agent == ID)
}

/// Whether the thread has a run going on DeepSeek Harness.
pub fn has_run(thread_id: &str) -> bool {
    RUNS.lock().unwrap().contains_key(thread_id)
}

pub fn start<R: Runtime>(app: &AppHandle<R>, args: StartArgs) -> Result<(), String> {
    start_for(app, args, None)
}

/// The harness that runs in `cwd` use: the one on this machine, unless a test set one up for the folder.
fn launch_in(cwd: &str) -> Result<Launch, String> {
    // The tests give some projects a harness of their own, away from the user's.
    #[cfg(test)]
    if let Some(launch) = tests::launch_for(cwd) {
        return Ok(launch);
    }
    let _ = cwd;
    Launch::found()
}

/// Starts a run. With `work`, one on the harness's other interface that is there for that.
fn start_for<R: Runtime>(app: &AppHandle<R>, args: StartArgs, work: Option<Work>) -> Result<(), String> {
    let launch = launch_in(&args.cwd)?;
    start_with(app, args, launch, work)
}

fn start_with<R: Runtime>(app: &AppHandle<R>, args: StartArgs, launch: Launch, work: Option<Work>) -> Result<(), String> {
    let settings = Settings::from(&args.options, launch.model.clone().or_else(usual_model))?;
    for message in &args.messages {
        check(&message.attachments)?;
    }
    let face = match work {
        Some(work) => Face::Sdk(work),
        None => face_for(&args.messages, settings.mode),
    };
    let acp = face == Face::Acp;
    if let Face::Sdk(work) = &face {
        let carries_on = args.resume.is_some();
        match work {
            Work::Goal(_) | Work::GoalOn if settings.mode == PLAN_MODE => {
                return Err("A goal is worked towards, not planned. Pick the access it should have in place of Plan, then set it again.".into());
            }
            Work::Compact(_) if !carries_on => return Err("There is no conversation to shorten yet.".into()),
            Work::GoalOn | Work::GoalWord(_) if !carries_on => return Err("This thread has no goal yet.".into()),
            _ => {}
        }
    }
    // The harness is not asked for a fork: Ruddy copies the parent's record up to where the
    // fork is cut, and the run carries the copy on. The copy is made off the caller's thread.
    let (opening, copy) = match args.resume {
        Some(parent) if args.fork => (Opening::New, Some((parent, args.fork_at.clone()))),
        Some(session) => (Opening::Resume(session), None),
        None => (Opening::New, None),
    };
    // A session that is carried on keeps its own mode. If that is not known to be the one
    // picked, it is set before the run, through the harness's other interface.
    let mode_route = settings.route.clone().or_else(|| Route::of(SHIPPED.0, SHIPPED.1));
    let in_mode = |session: &str, mode: &str| MODES_SET.lock().unwrap().get(session).map(String::as_str) == Some(mode);
    // A run on the other interface sets the mode itself, as its first words to the session.
    let to_set = match &opening {
        Opening::Resume(session) if acp && !in_mode(session, settings.mode) => mode_route.clone().map(|route| (session.clone(), route)),
        _ => None,
    };
    let patches = match (&settings.route, acp) {
        (Some(route), true) => vec![route_patch(route)?],
        (None, true) => Vec::new(),
        (_, false) => vec![quiet_patch()?],
    };
    let (mode, preset) = (settings.mode, settings.preset());
    let profile = if acp { "acp" } else { "sdk" };

    let mut run = Run::new(&args.cwd, settings, opening, args.messages, args.options);
    run.home = launch.home();
    run.face = face;
    let serial = run.serial;
    // A run of this thread whose turn is over may still be on its way out. It makes room,
    // and is left a moment to finish what it was writing down. The run gets its browser and
    // its place in the list in one go: a run that is ending removes the browser's folder,
    // which this run uses too, while it is listed.
    let before = {
        let mut runs = RUNS.lock().unwrap();
        if takes_a_browser(acp, mode) {
            run.browser = app.state::<AppState>().browser.for_acp(&args.thread_id);
        }
        runs.insert(args.thread_id.clone(), run)
    };
    let make_room = |mut before: Run| {
        before.close();
        let patience = Instant::now() + GOES_WITHIN;
        while Instant::now() < patience && before.child.as_mut().is_some_and(|child| matches!(child.try_wait(), Ok(None))) {
            thread::sleep(Duration::from_millis(50));
        }
        before.kill();
        if let Some(child) = before.child.as_mut() {
            let _ = child.wait();
        }
    };
    // The other interface opens a session only once no other process has it, so there the
    // run before is waited for. The usual one waits its turn for the session by itself.
    let mut waits_for = None;
    match before {
        Some(before) if acp => {
            thread::spawn(move || make_room(before));
        }
        before => waits_for = before,
    }
    let app = app.clone();
    let (thread_id, cwd) = (args.thread_id, args.cwd);
    // Setting the mode means waiting for the harness, so the rest happens off the caller's thread.
    thread::spawn(move || {
        if let Some(before) = waits_for {
            make_room(before);
        }
        let mine = |run: &&mut Run| run.serial == serial;
        let begun = (|| {
            let mut to_set = to_set;
            if let Some((parent, point)) = copy {
                let home = launch.home().ok_or("Ruddy could not find where DeepSeek Harness keeps its conversations.")?;
                let point = point.as_deref().map(place).transpose()?;
                let forked = record::Record::read(&home, &parent)?.fork(point)?;
                // The copy is in the mode its parent was last put in.
                let parents = MODES_SET.lock().unwrap().get(&parent).cloned();
                if let Some(parents) = parents {
                    MODES_SET.lock().unwrap().insert(forked.id.clone(), parents);
                }
                if acp && !in_mode(&forked.id, mode) {
                    to_set = mode_route.clone().map(|route| (forked.id.clone(), route));
                }
                match RUNS.lock().unwrap().get_mut(&thread_id).filter(mine) {
                    Some(run) => {
                        run.opening = Opening::Resume(forked.id);
                        run.copied = Some(forked.dir);
                    }
                    // Another run took this one's place meanwhile: nothing will open the copy.
                    None => {
                        let _ = std::fs::remove_dir_all(&forked.dir);
                        return Err(String::new());
                    }
                }
            }
            if let Some((session, route)) = to_set {
                set_mode(&launch, &cwd, &session, mode, &route)?;
                MODES_SET.lock().unwrap().insert(session, mode.to_string());
            }
            let mut command = launch.command(profile, Path::new(&cwd), &patches);
            // The mode a new session starts in. A session that is carried on does not read it.
            let mut child = command
                .env("DSH_PERMISSION_MODE", preset)
                .stderr(Stdio::piped())
                .spawn()
                .map_err(|err| format!("Could not start DeepSeek Harness: {err}"))?;
            crate::strays::started(&child, command.get_program());
            match (child.stdin.take(), child.stdout.take(), child.stderr.take()) {
                (Some(stdin), Some(stdout), Some(stderr)) => Ok((child, stdin, stdout, stderr)),
                _ => {
                    let _ = child.kill();
                    Err("Could not connect to DeepSeek Harness.".to_string())
                }
            }
        })();
        let (stdout, mut stderr) = match begun {
            Ok((mut child, stdin, stdout, stderr)) => {
                let mut runs = RUNS.lock().unwrap();
                match runs.get_mut(&thread_id).filter(mine).filter(|run| !run.stopped && !run.closing) {
                    Some(run) => run.begin(Some(child), Box::new(stdin)),
                    // Stopped, or replaced, while the harness was being started.
                    None => {
                        let _ = child.kill();
                        let _ = child.wait();
                        let stopped = runs.get(&thread_id).is_some_and(|run| run.serial == serial);
                        drop(runs);
                        if stopped {
                            ended(&app, &thread_id, serial, &cwd, String::new());
                        }
                        return;
                    }
                }
                (stdout, stderr)
            }
            Err(why) => {
                let listed = RUNS.lock().unwrap().get_mut(&thread_id).filter(mine).map(|run| run.stopped);
                match listed {
                    // Stopped before it began: that is how the thread says it ended.
                    Some(true) => ended(&app, &thread_id, serial, &cwd, String::new()),
                    Some(false) => {
                        if let Some(run) = RUNS.lock().unwrap().get_mut(&thread_id).filter(mine) {
                            run.settled = true;
                        }
                        update_thread(&app, &thread_id, true, |thread| {
                            tidy(thread);
                            thread.status = Status::Failed;
                            thread.notice(why);
                        });
                        ended(&app, &thread_id, serial, &cwd, String::new());
                    }
                    None => {}
                }
                return;
            }
        };
        let errors = thread::spawn(move || {
            let mut text = String::new();
            let _ = stderr.read_to_string(&mut text);
            text
        });
        read_messages(app, thread_id, serial, cwd, stdout, errors);
    });
    Ok(())
}

/// Whether the thread's run took a message now. `None` if the thread has no run on DeepSeek
/// Harness. On the interface a turn usually runs on, the harness takes nothing while one runs:
/// the message stays in the thread, held, and the run finds it there when the turn is over. A
/// run that works towards a goal, or plans, is handed the message now.
pub fn follow_up(thread_id: &str, message: &Message) -> Option<bool> {
    let mut runs = RUNS.lock().unwrap();
    let run = runs.get_mut(thread_id)?;
    if run.stopped || run.closing {
        return Some(false);
    }
    Some(run.hand(message))
}

/// What the strip over the composer does to the thread's goal: clear it, carry it on, or put
/// away one that is met or that the harness will not go on with.
pub fn goal_do<R: Runtime>(app: &AppHandle<R>, thread_id: &str, action: &str) -> Result<(), String> {
    let (thread, cwd) = {
        let state = app.state::<AppState>();
        let store = state.store.lock().unwrap();
        let thread = store.data.threads.iter().find(|t| t.id == thread_id).cloned().ok_or("That thread is no longer there.")?;
        let cwd = store.data.projects.iter().find(|p| p.id == thread.project_id).map(|p| p.path.clone()).ok_or("That project is no longer in Ruddy.")?;
        (thread, cwd)
    };
    let goal = thread.goal.clone().ok_or("This thread has no goal.")?;
    match action {
        "goal-dismiss" => {
            update_thread(app, thread_id, true, |thread| thread.goal = None);
            Ok(())
        }
        "goal-clear" => {
            // A run that works towards it ends it itself: the round under way is cut, and the run is over.
            let live = RUNS.lock().unwrap().get_mut(thread_id).is_some_and(|run| run.goal_word("clear"));
            update_thread(app, thread_id, true, |thread| thread.goal = None);
            if let (false, Some(session)) = (live, thread.session_id.clone()) {
                let launch = launch_in(&cwd)?;
                let route = goal.options.model.as_deref().and_then(Route::picked).or_else(|| Route::of(SHIPPED.0, SHIPPED.1));
                // The harness takes a second to start, so it is told off the caller's thread. It
                // may have no goal for the session any more: Ruddy has none either way.
                if let Some(route) = route {
                    thread::spawn(move || {
                        let _ = say_to(&launch, &cwd, &session, &route, &["/goal clear".to_string()]);
                    });
                }
            }
            Ok(())
        }
        "goal-resume" => {
            if matches!(thread.status, Status::Working | Status::Waiting) {
                return Err("The agent is at work in this thread.".into());
            }
            let session = thread.session_id.clone().ok_or("This thread has nothing to carry on.")?;
            update_thread(app, thread_id, true, |thread| {
                thread.status = Status::Working;
                thread.last_active_at = now_ms();
                if let Some(goal) = thread.goal.as_mut() {
                    goal.state = GoalState::Active;
                    goal.note = None;
                }
            });
            let args =
                StartArgs { thread_id: thread_id.to_string(), cwd, messages: Vec::new(), resume: Some(session), fork: false, fork_at: None, options: towards(goal.options) };
            start_for(app, args, Some(Work::GoalOn)).inspect_err(|err| {
                let err = err.clone();
                update_thread(app, thread_id, true, |thread| {
                    thread.status = Status::Failed;
                    thread.notice(err);
                    hold(thread, NOT_FINISHED);
                });
            })
        }
        _ => Err("Ruddy does not know that.".into()),
    }
}

/// The picks a goal is worked towards with. One the agent set itself while it planned is
/// worked towards in the harness's usual mode: planning is not working.
fn towards(mut options: RunOptions) -> RunOptions {
    if options.mode.as_deref() == Some(PLAN_MODE) {
        options.mode = None;
    }
    options
}

pub fn answer<R: Runtime>(app: &AppHandle<R>, thread_id: &str, approval_id: &str, answer: Answer) -> Result<(), String> {
    {
        let mut runs = RUNS.lock().unwrap();
        let run = runs.get_mut(thread_id).ok_or("This run has already ended.")?;
        run.answer(approval_id, answer)?;
    }
    update_thread(app, thread_id, true, |thread| {
        settle_approval(
            thread,
            approval_id,
            match answer {
                // There is no "always" to keep: yes is for this one step.
                Answer::Once | Answer::Always => ApprovalState::Allowed,
                Answer::Deny => ApprovalState::Denied,
            },
        );
        // What the harness did with the answer may be in the thread already.
        let waiting = thread.items.iter().any(|item| matches!(item, Item::Approval { state: ApprovalState::Pending, .. }));
        let working = RUNS.lock().unwrap().get(thread_id).is_some_and(|run| run.prompting);
        if waiting {
            thread.status = Status::Waiting;
        } else if working {
            thread.status = Status::Working;
        }
    });
    Ok(())
}

/// The user answered the harness's questions on a card: one answer per question, in order.
pub fn answer_questions<R: Runtime>(app: &AppHandle<R>, thread_id: &str, approval_id: &str, answers: Vec<String>) -> Result<(), String> {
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
    {
        let mut runs = RUNS.lock().unwrap();
        let run = runs.get_mut(thread_id).ok_or("This run has already ended.")?;
        run.answer_questions(approval_id, &ask, &answers)?;
    }
    update_thread(app, thread_id, true, |thread| {
        for item in &mut thread.items {
            if let Item::Approval { id, ask: Some(ask), state, .. } = item {
                if id == approval_id {
                    ask.answers.clone_from(&answers);
                    *state = ApprovalState::Allowed;
                }
            }
        }
        let waiting = thread.items.iter().any(|item| matches!(item, Item::Approval { state: ApprovalState::Pending, .. }));
        let working = RUNS.lock().unwrap().get(thread_id).is_some_and(|run| run.prompting);
        if waiting {
            thread.status = Status::Waiting;
        } else if working {
            thread.status = Status::Working;
        }
    });
    Ok(())
}

/// Ends the thread's run, if it has one on DeepSeek Harness. The harness is asked to stop the
/// turn, which also ends the command it is on; the reader records the outcome.
pub fn stop(thread_id: &str) {
    let mut runs = RUNS.lock().unwrap();
    let Some(run) = runs.get_mut(thread_id) else { return };
    let again = run.stopped;
    run.stopped = true;
    // Asked twice, or with no turn to stop yet, the process is ended instead.
    if again || !run.cancel() {
        run.kill();
        return;
    }
    gone_within(thread_id, run.serial, GOES_WITHIN);
}

/// Ends every run, as Ruddy closes. Each is asked to stop first, so the commands they are on end with them.
pub fn stop_all() {
    let mut runs = RUNS.lock().unwrap();
    let mut asked = false;
    for run in runs.values_mut() {
        run.stopped = true;
        asked |= run.cancel();
    }
    if asked {
        thread::sleep(Duration::from_millis(300));
    }
    for run in runs.values_mut() {
        run.kill();
    }
}

/// Ends a process that has not gone by itself a while after it was asked to.
fn gone_within(thread_id: &str, serial: u64, patience: Duration) {
    let thread_id = thread_id.to_string();
    thread::spawn(move || {
        thread::sleep(patience);
        if let Some(run) = RUNS.lock().unwrap().get_mut(&thread_id).filter(|run| run.serial == serial) {
            run.kill();
        }
    });
}

fn read_messages<R: Runtime>(
    app: AppHandle<R>,
    thread_id: String,
    serial: u64,
    cwd: String,
    stdout: ChildStdout,
    errors: JoinHandle<String>,
) {
    for line in BufReader::new(stdout).lines() {
        let Ok(line) = line else { break };
        let Ok(message) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        // The run is held only while the message is read. The thread is changed after,
        // because sending a message holds the thread first and the run second.
        let effects = match RUNS.lock().unwrap().get_mut(&thread_id).filter(|run| run.serial == serial) {
            Some(run) => run.on_message(&message),
            None => break,
        };
        for effect in effects {
            carry_out(&app, &thread_id, serial, &cwd, effect);
        }
    }
    // What the harness printed on its way out. It also prints what it is doing as it goes,
    // so only its last words say why it went.
    let errors = errors.join().unwrap_or_default();
    let last: Vec<&str> = errors.lines().map(str::trim).filter(|line| !line.is_empty()).rev().take(3).collect();
    let last: String = last.into_iter().rev().collect::<Vec<_>>().join("\n").chars().take(600).collect();
    ended(&app, &thread_id, serial, &cwd, last);
}

/// The run's process has gone, or never came. If a later run of the thread took this one's
/// place, the thread is that run's now. Otherwise the thread says how the run ended, and a
/// message that was waiting starts the next one.
fn ended<R: Runtime>(app: &AppHandle<R>, thread_id: &str, serial: u64, cwd: &str, errors: String) {
    let over = match RUNS.lock().unwrap().get_mut(thread_id).filter(|run| run.serial == serial) {
        Some(run) => {
            run.closing = true;
            run.input = None;
            // The run's browser goes with the process, and what it wrote for the agent can go
            // too. Done while this run is still the one listed: a later run uses the same folder.
            app.state::<AppState>().browser.forget(thread_id);
            (run.stopped, run.settled, run.options.clone(), run.child.take(), run.copied.take(), run.hand_over)
        }
        None => return,
    };
    let (stopped, settled, options, child, copied, hand_over) = over;
    if let Some(mut child) = child {
        let _ = child.wait();
    }
    // A copy made for a fork that the harness never opened would only sit in its list.
    if let Some(copied) = copied {
        let _ = std::fs::remove_dir_all(copied);
    }

    let mut next = None;
    let mut goal_on = None;
    update_thread(app, thread_id, true, |thread| {
        // A process that went without saying how its turn ended.
        if !settled {
            tidy(thread);
            if stopped {
                thread.status = Status::Idle;
                thread.notice("Stopped.");
            } else {
                thread.status = Status::Failed;
                thread.notice(if errors.is_empty() { "DeepSeek Harness stopped before it replied.".to_string() } else { errors });
            }
        }
        // A message sent just as the run was ending found no turn to wait for. After a turn
        // that went well it starts the next one; otherwise it is kept, marked as not sent.
        // A thread whose goal is to be carried on was left at work when its turn ended.
        let handing = hand_over && settled && thread.status == Status::Working;
        let waiting = thread.settle_follow_ups((thread.status == Status::Idle || handing) && !stopped);
        if !waiting.is_empty() {
            thread.status = Status::Working;
            next = Some((waiting, thread.session_id.clone()));
        } else if handing && !stopped && thread.goal.as_ref().is_some_and(|goal| goal.state == GoalState::Active) {
            // A goal the agent set itself is carried on, by a run that works towards one. One
            // it met before this process had gone needs none.
            goal_on = thread.session_id.clone();
        }
        if goal_on.is_none() {
            if handing && next.is_none() {
                thread.status = Status::Idle;
                if stopped {
                    thread.notice("Stopped.");
                }
            }
            // A goal that nothing works towards any more is held, and says so.
            hold(thread, if stopped { STOPPED } else { LEFT });
        }
        thread.last_active_at = now_ms();
    });

    let unlist = || {
        let mut runs = RUNS.lock().unwrap();
        if runs.get(thread_id).is_some_and(|run| run.serial == serial) {
            runs.remove(thread_id);
        }
    };
    if let Some(session) = goal_on {
        let args = StartArgs {
            thread_id: thread_id.to_string(),
            cwd: cwd.to_string(),
            messages: Vec::new(),
            resume: Some(session),
            fork: false,
            fork_at: None,
            options: towards(options),
        };
        if let Err(err) = start_for(app, args, Some(Work::GoalOn)) {
            update_thread(app, thread_id, true, |thread| {
                thread.status = Status::Failed;
                thread.notice(err);
                hold(thread, NOT_FINISHED);
            });
            unlist();
        }
        return;
    }
    let Some((waiting, resume)) = next else {
        unlist();
        return;
    };
    let folder = app.state::<AppState>().attachments.clone();
    let messages = waiting
        .into_iter()
        .map(|(id, text)| Message { attachments: attach::load(&folder, &id).unwrap_or_default(), id, text })
        .collect();
    // The next run takes this one's place in the list as it starts.
    let args =
        StartArgs { thread_id: thread_id.to_string(), cwd: cwd.to_string(), messages, resume, fork: false, fork_at: None, options };
    if let Err(err) = start(app, args) {
        update_thread(app, thread_id, true, |thread| {
            thread.status = Status::Failed;
            thread.notice(err);
            thread.settle_follow_ups(false);
        });
        unlist();
    }
}

/// What is left open when a turn is over can no longer be answered or finish.
fn tidy(thread: &mut Thread) {
    expire_approvals(thread);
    for item in &mut thread.items {
        if let Item::Tool { state, .. } = item {
            if *state == ToolState::Running {
                *state = ToolState::Error;
            }
        }
    }
}

fn carry_out<R: Runtime>(app: &AppHandle<R>, thread_id: &str, serial: u64, cwd: &str, effect: Effect) {
    match effect {
        Effect::Change { save, apply } => update_thread(app, thread_id, save, apply),
        Effect::Output { step, printed } => {
            let kept = outputs::keep(&app.state::<AppState>().outputs, thread_id, &step, &printed.output);
            update_thread(app, thread_id, false, |thread| outputs::ended(&mut thread.items, &step, &printed, kept));
        }
        Effect::Detail { step, detail, marks } => {
            details::keep(&app.state::<AppState>().outputs, thread_id, &step, &detail);
            if let Some(marks) = marks {
                update_thread(app, thread_id, false, move |thread| crate::agy::set_marks(thread, &step, marks));
            }
        }
        Effect::Picture { step, images, said } => {
            let state = app.state::<AppState>();
            let folder = state.pictures.clone();
            let images: Vec<&str> = images.iter().map(String::as_str).collect();
            let mut kept = pictures::keep(&folder, thread_id, &step, &images);
            if kept.is_empty() && !said.is_empty() {
                let said: Vec<&str> = said.iter().map(String::as_str).collect();
                let saved = state.browser.saved_pictures(thread_id, cwd, &said);
                kept = pictures::keep_files(&folder, thread_id, &step, &saved);
            }
            if !kept.is_empty() {
                update_thread(app, thread_id, false, |thread| {
                    for item in &mut thread.items {
                        if let Item::Tool { id, pictures, .. } = item {
                            if *id == step {
                                *pictures = kept.clone();
                            }
                        }
                    }
                });
            }
        }
        Effect::TurnEnded(outcome) => turn_ended(app, thread_id, serial, cwd, outcome),
    }
}

/// Where the turn that just ended stands in the harness's own record of the session: the
/// number of the event that ended it, which is where a later fork is cut. The harness
/// writes that event a moment after it answers the prompt (also for a turn that was
/// stopped), so with `wait` this looks again for a while, until the record shows an end
/// later than the one the thread knows.
fn turn_end_in_record<R: Runtime>(app: &AppHandle<R>, thread_id: &str, serial: u64, wait: bool) -> Option<InRecord> {
    let (home, session) = {
        let runs = RUNS.lock().unwrap();
        let run = runs.get(thread_id).filter(|run| run.serial == serial)?;
        (run.home.clone()?, run.session.clone()?)
    };
    let known: Option<u64> = {
        let state = app.state::<AppState>();
        let store = state.store.lock().unwrap();
        let thread = store.data.threads.iter().find(|thread| thread.id == thread_id);
        thread.and_then(|thread| thread.leaf.as_deref()).and_then(|leaf| leaf.parse().ok())
    };
    let patience = Instant::now() + NOTED_WITHIN;
    loop {
        // A record that cannot be read now will not be readable in a moment either.
        let record = record::Record::read(&home, &session).ok()?;
        match record.leaf() {
            Some(seq) if known.is_none_or(|known| seq > known) => {
                return Some(InRecord { leaf: seq.to_string(), compacted: record.compacted_in(seq), window: record.window(), reserve: record.reserve() })
            }
            _ if !wait || Instant::now() >= patience => return None,
            _ => thread::sleep(Duration::from_millis(10)),
        }
    }
}

/// What the harness's record says of a turn that ended.
struct InRecord {
    /// The `seq` of its `turn/end`, as the thread keeps it.
    leaf: String,
    /// About how many tokens each compaction in the turn summed up, if it said.
    compacted: Vec<Option<u64>>,
    /// The model's window and what a reply may write, as the requests are set up now.
    window: Option<u64>,
    reserve: Option<u64>,
}

/// Records how a turn ended. Messages that waited for it start the next turn, in the same
/// process; with none, Ruddy closes its end and the process goes.
fn turn_ended<R: Runtime>(app: &AppHandle<R>, thread_id: &str, serial: u64, cwd: &str, outcome: Outcome) {
    // A run on the other interface is told where each turn ends, as it ends.
    let told = RUNS.lock().unwrap().get(thread_id).is_some_and(|run| run.serial == serial && run.sdk().is_some());
    // A turn that failed may have left no end in the record: it is looked for, not waited for.
    let in_record = if told { None } else { turn_end_in_record(app, thread_id, serial, !matches!(outcome, Outcome::Failed(_))) };
    let mut next = None;
    update_thread(app, thread_id, true, |thread| {
        if let Some(found) = in_record {
            // A message that starts the next turn starts it here, and a later fork can be cut here.
            thread.leaf = Some(found.leaf);
            // The harness compacted the conversation by itself during the turn.
            for tokens in found.compacted {
                thread.notice(summed_up(tokens));
            }
            if let Some(reserve) = found.reserve {
                measure(thread, found.window, reserve);
            }
        }
        // The thread is held here, and the run inside it: the same order as when a message is sent.
        let mut runs = RUNS.lock().unwrap();
        let mut run = runs.get_mut(thread_id).filter(|run| run.serial == serial);
        let stopped = run.as_ref().is_none_or(|run| run.stopped);
        tidy(thread);
        let went_well = outcome == Outcome::Completed && !stopped;
        match outcome {
            Outcome::Failed(why) => {
                thread.status = Status::Failed;
                thread.notice(why);
            }
            _ if went_well => thread.status = Status::Idle,
            _ => {
                thread.status = Status::Idle;
                thread.notice("Stopped.");
            }
        }
        let waiting = thread.settle_follow_ups(went_well);
        // Messages that waited start the next turn in this process, if it is one this process
        // can run. A command of the harness's, and anything after a run on its other
        // interface, starts a run of its own once this one has gone.
        let here = !waiting.is_empty()
            && run.as_ref().is_some_and(|run| run.sdk().is_none() && !run.hand_over && !waiting.iter().any(|(_, text)| is_command(text)));
        if here {
            thread.status = Status::Working;
            next = Some(waiting);
        } else {
            // A goal the agent set itself is carried on at once, by the run that takes this
            // one's place: the thread is at work all the while.
            if went_well && waiting.is_empty() && run.as_ref().is_some_and(|run| run.hand_over) {
                thread.status = Status::Working;
            }
            if let Some(run) = run.as_mut() {
                run.close();
            }
        }
        thread.last_active_at = now_ms();
    });

    let Some(waiting) = next else {
        gone_within(thread_id, serial, GOES_WITHIN);
        return;
    };
    let folder = app.state::<AppState>().attachments.clone();
    let messages: Vec<Message> = waiting
        .into_iter()
        .map(|(id, text)| Message { attachments: attach::load(&folder, &id).unwrap_or_default(), id, text })
        .collect();
    let effects = match RUNS.lock().unwrap().get_mut(thread_id).filter(|run| run.serial == serial) {
        Some(run) => run.prompt(&messages),
        None => vec![Effect::TurnEnded(Outcome::Failed("The run ended before the next message could be sent.".into()))],
    };
    for effect in effects {
        carry_out(app, thread_id, serial, cwd, effect);
    }
}

mod record;
pub mod side;

#[cfg(test)]
mod tests;
