//! Runs a thread's turns on Grok Build, through the Agent Client Protocol.
//!
//! Grok Build is xAI's coding agent. Its command, `grok`, comes with an installer of its own.
//! A run is one `grok agent --no-leader stdio` process, started in the project folder:
//! without `--no-leader` it would hand the session to a process it shares between windows, which
//! has flags of its own. The two sides exchange JSON-RPC messages, one per line. Ruddy says
//! hello, opens the session (a new one, the one the thread carries on, or a copy of another for
//! a fork), sets the model, the thinking level and whether it plans, and sends the prompt. Grok
//! sends its reply a piece at a time and each step as it goes, asks with a request of its own
//! before a step the mode does not allow, and answers the prompt when the turn is over. When a
//! turn ends with nothing waiting, Ruddy closes its end and the process goes. A process that left
//! something running in the background stays for as long as that runs: it would end with it.
//!
//! What is different from Antigravity, which speaks the same protocol (`agy.rs`):
//!
//! - The mode is said as the process starts (`Settings::args`) and as the session opens
//!   (`Settings::meta`). A session has only two modes of its own that Ruddy sets: plan, and not.
//! - A message sent while a turn runs is an `_x.ai/interject`: the model reads it at its next
//!   step. A second prompt would only wait for the turn to end.
//! - Grok asks the user questions (`_x.ai/ask_user_question`) and for leave to carry its plan out
//!   (`_x.ai/exit_plan_mode`) in the middle of a turn, and goes on in it with the answer.
//! - A goal outlives the prompt that set it: Grok answers the prompt and goes on in rounds of its
//!   own until the goal is met or paused. The thread's turn is over only then.
//! - A copy of a session belongs to the process that made it until that process is gone, so the
//!   process that forks a session also works in the copy.
//! - How full the conversation is comes with each prompt's answer. After a command of Grok's own
//!   or a round of a goal that says nothing, `_x.ai/session/info` does, which starts no turn.
//! - Grok counts the prompts of a session from 0, a message that steers a turn among them
//!   (`_x.ai/rewind/points`). Where a turn ended is the last of them, which a fork copies up to,
//!   that one too (`targetPromptIndex`), and an undo goes back to before one.
//! - Grok lets one process at a time have a session open. Whatever Ruddy asks about one outside a
//!   run is asked of that run's process, or of one of its own once no run has it (`Borrowed`).
//!
//! Ruddy never starts Grok's browser sign-in from here (`authenticate` with `grok.com`), and
//! never reads the files it keeps its sign-in in. Signing in and out is `grok login` and
//! `grok logout` (`signin.rs`).
//!
//! Checked against grok 2.0.31.

use crate::agents::{self, AgentStatus, ModeOption, ModelOption, Options};
use crate::model::{
    self, now_ms, new_id, ApprovalState, Ask, Attachment, AttachmentKind, BackgroundState, Goal, GoalState, Item, Marks, Page, Question, Ran, RunOptions, Status, Thread,
    Todo, TodoState, Tokens, ToolState, STOPPED,
};
use crate::report::{McpServer, McpState};
use crate::runner::{first_line, relative, show_thought, thought_ms, Answer, Message, StartArgs, WHOLE};
use crate::store::expire_approvals;
use crate::{attach, browser, details, find, outputs, pane, pictures, update_thread, AppState, Choice, How};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, LazyLock, Mutex, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, Runtime};

/// The id threads and picks carry for this agent: the name of its command.
pub const ID: &str = "grok";
pub const NAME: &str = "Grok Build";

/// What Grok may do without asking: value, name, description, risky. The values are Grok's own
/// permission modes. Its default is named for what it does. Auto still asks before risky steps;
/// only Full access is risky.
pub const MODES: [(&str, &str, &str, bool); 5] = [
    (USUAL_MODE, "Ask first", "asks before edits and commands", false),
    (EDITS_MODE, "Accept edits", "edits files without asking, asks before commands", false),
    (AUTO_MODE, "Auto", "edits and runs safe commands, asks before risky steps", false),
    (PLAN_MODE, "Plan", "plans first, asks before edits and commands", false),
    (FULL_ACCESS, "Full access", "edits files and runs commands without asking", true),
];

/// The mode a run gets when none was picked: Grok's own.
pub const USUAL_MODE: &str = "default";
const EDITS_MODE: &str = "acceptEdits";
const AUTO_MODE: &str = "auto";
/// The mode Grok only plans in, until its plan is approved.
const PLAN_MODE: &str = "plan";
/// Grok working without asking, its always-approve.
pub const FULL_ACCESS: &str = "bypassPermissions";

/// The thinking levels Grok names, lowest first. A model takes some of them, or none.
const LEVELS: [&str; 7] = ["none", "minimal", "low", "medium", "high", "xhigh", "max"];
/// The levels of a model that takes one, when it has not said which: what Grok offers for it.
const USUAL_LEVELS: [&str; 4] = ["low", "medium", "high", "xhigh"];

/// What the thread says when a turn ended on a step the user denied.
const ENDED_THERE: &str = "Grok Build ended the turn there.";

/// The words that end a goal. Claude Code and Codex take the same ones.
const GOAL_ENDS: [&str; 6] = ["clear", "stop", "off", "reset", "none", "cancel"];

/// The version of the protocol Ruddy speaks.
const PROTOCOL: u64 = 1;
/// How long a process may take to go once Ruddy has closed its end.
const GOES_WITHIN: Duration = Duration::from_secs(4);
/// How long `grok` may take over a question that starts no turn.
const PATIENCE: Duration = Duration::from_secs(20);
/// The same, for an undo: Grok reads the whole conversation back first.
const UNDOES_WITHIN: Duration = Duration::from_secs(60);
/// How long a process whose background work is over may wait for the turn Grok begins about it,
/// before its input is closed. Grok begins that turn at once.
const QUIET_AFTER_BACKGROUND: Duration = Duration::from_secs(3);
/// How long what `grok models` listed is believed.
const LISTED_FOR: Duration = Duration::from_secs(600);
/// The same, for a listing that failed: it is the one that changes when the user signs in.
const UNSURE_FOR: Duration = Duration::from_secs(20);

/// Where Ruddy keeps the little it notes for Grok Build. Set once, as the app starts.
static WORK: OnceLock<PathBuf> = OnceLock::new();

/// Says where Ruddy's own notes for Grok Build go: a folder in the app data.
pub fn settle(dir: &Path) {
    let _ = WORK.set(dir.to_path_buf());
}

fn work_dir() -> PathBuf {
    WORK.get().cloned().unwrap_or_else(|| std::env::temp_dir().join("ruddy-grok"))
}

/// Grok's command: the one chosen in Settings, or where its installer puts it (`find.rs`).
pub fn find() -> Option<PathBuf> {
    agents::find_bin(ID)
}

/// The command that runs in `cwd`: the one on this machine, unless a test set one up for the folder.
fn bin_in(cwd: &str) -> Result<PathBuf, String> {
    #[cfg(test)]
    if let Some(bin) = tests::bin_for(cwd) {
        return Ok(bin);
    }
    let _ = cwd;
    find().ok_or_else(|| "Grok Build is not installed.".to_string())
}

/// The first of these fields that holds text: Grok writes some names in two ways.
fn text_of<'a>(said: &'a Value, keys: &[&str]) -> &'a str {
    keys.iter().find_map(|key| said[*key].as_str()).unwrap_or_default()
}

/// A name Grok gives a model: `grok-4.7`, `grok-4.7[fast=true]`, `team/model:tag`. It goes into
/// JSON, or is an argument of its own, but is checked all the same.
fn plain(text: &str) -> bool {
    !text.is_empty() && text.len() <= 120 && text.starts_with(|c: char| c.is_ascii_alphanumeric()) && text.chars().all(|c| c.is_ascii_alphanumeric() || "-._/:[]=,@".contains(c))
}

/// What a run asks Grok for, worked out from the pickers before anything starts.
#[derive(Debug, PartialEq, Eq)]
struct Settings {
    /// The model as Grok names it: the fast one of a pair, where fast was picked.
    model: Option<String>,
    effort: Option<String>,
    /// What Grok may do without asking, one of `MODES`.
    mode: &'static str,
}

impl Settings {
    fn from(options: &RunOptions) -> Result<Self, String> {
        if let Some(model) = options.model.as_deref().filter(|model| !plain(model)) {
            return Err(format!("“{model}” is not a model of Grok Build."));
        }
        if let Some(effort) = options.effort.as_deref().filter(|effort| !LEVELS.contains(effort)) {
            return Err(format!("“{effort}” is not a thinking level Grok Build has."));
        }
        let picked = options.mode.as_deref().unwrap_or(USUAL_MODE);
        let (mode, ..) = MODES.iter().find(|(value, ..)| *value == picked).ok_or_else(|| format!("“{picked}” is not a mode Grok Build has."))?;
        let model = match options.speed.as_deref() {
            None | Some("standard") => options.model.clone(),
            Some("fast") => {
                let model = options.model.as_deref().ok_or("Pick a model to run it fast.")?;
                Some(fast_of(model).ok_or_else(|| format!("{} has no fast speed in Grok Build.", pretty(model)))?)
            }
            Some(other) => return Err(format!("Grok Build has no “{other}” speed.")),
        };
        Ok(Self { model, effort: options.effort.clone(), mode })
    }

    /// What `grok` is started with for the run. Auto has no flag: the session is told (`meta`).
    fn args(&self) -> Vec<&'static str> {
        match self.mode {
            EDITS_MODE => vec!["--permission-mode", EDITS_MODE, "agent", "--no-leader", "stdio"],
            PLAN_MODE => vec!["--permission-mode", PLAN_MODE, "agent", "--no-leader", "stdio"],
            FULL_ACCESS => vec!["agent", "--always-approve", "--no-leader", "stdio"],
            _ => vec!["agent", "--no-leader", "stdio"],
        }
    }

    /// What goes with the request that opens the session.
    fn meta(&self) -> Option<Value> {
        match self.mode {
            AUTO_MODE => Some(json!({ "autoMode": true })),
            FULL_ACCESS => Some(json!({ "yoloMode": true })),
            _ => None,
        }
    }

    /// The mode of the session itself: it plans, or it does not.
    fn session_mode(&self) -> &'static str {
        if self.mode == PLAN_MODE { PLAN_MODE } else { USUAL_MODE }
    }
}

/// A model as Grok told of it, in its own words: each fast variant is one of its own here.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Noted {
    id: String,
    #[serde(default)]
    name: Option<String>,
    /// What Grok says it is good for, in a line.
    #[serde(default)]
    description: Option<String>,
    /// The thinking levels it takes, lowest first, where a session has listed them.
    #[serde(default)]
    levels: Vec<String>,
    /// It takes one, though it has not said which there are.
    #[serde(default)]
    thinks: bool,
    /// The level it has when none is picked.
    #[serde(default)]
    level: Option<String>,
    /// How much of a conversation it can take.
    #[serde(default)]
    window: Option<u64>,
}

/// A model as the picker offers it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Listed {
    value: String,
    name: String,
    description: String,
    levels: Vec<String>,
    level: Option<String>,
    /// The id of the same model run fast, if Grok has one.
    fast: Option<String>,
}

/// What Grok offers, and the model it is on when none is picked.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Listing {
    models: Vec<Listed>,
    default: Option<String>,
}

/// The name of a model that has given none: `grok-4.7` is Grok 4.7.
fn pretty(id: &str) -> String {
    let words = id.split(['-', '_']).map(|word| {
        let mut letters = word.chars();
        letters.next().map(|first| first.to_uppercase().chain(letters).collect::<String>()).unwrap_or_default()
    });
    words.filter(|word| !word.is_empty()).collect::<Vec<_>>().join(" ")
}

/// The model `id` is the fast variant of, by its name alone.
fn slow_of(id: &str) -> Option<&str> {
    id.strip_suffix("[fast=true]").or_else(|| id.strip_suffix("-fast")).filter(|slow| !slow.is_empty())
}

/// Reads what `grok models` prints: the default on a line of its own, `Default model: grok-4.7`,
/// then a line per model, `  * grok-4.7 (default)`.
fn parse_models(printed: &str) -> (Vec<String>, Option<String>) {
    let mut default = None;
    let mut ids: Vec<String> = Vec::new();
    for line in printed.lines().map(str::trim) {
        if let Some(named) = line.strip_prefix("Default model:") {
            default = Some(named.trim().to_string()).filter(|id| plain(id));
        } else if let Some(listed) = line.strip_prefix("* ").or_else(|| line.strip_prefix("- ")) {
            let id = listed.split_whitespace().next().unwrap_or_default();
            if plain(id) && !ids.iter().any(|known| known == id) {
                ids.push(id.to_string());
                if listed.ends_with("(default)") && default.is_none() {
                    default = Some(id.to_string());
                }
            }
        }
    }
    (ids, default)
}

/// Reads the models Grok tells a client of: `{"currentModelId", "availableModels": [{"modelId",
/// "name", "description", "_meta": {"totalContextTokens", "supportsReasoningEffort",
/// "reasoningEfforts": [{"value"}], "reasoningEffort"}}]}`.
fn noted_in(said: &Value) -> Vec<Noted> {
    let models = said["availableModels"].as_array().into_iter().flatten();
    models
        .filter_map(|model| {
            let id = model["modelId"].as_str().filter(|id| plain(id))?;
            let about = &model["_meta"];
            let listed = ["reasoningEfforts", "supportedReasoningEfforts"].iter().find_map(|key| about[*key].as_array());
            let levels = sorted(listed.into_iter().flatten().filter_map(|level| level.as_str().or(level["value"].as_str())).map(str::to_string).collect());
            Some(Noted {
                id: id.to_string(),
                name: model["name"].as_str().filter(|name| !name.trim().is_empty() && *name != id).map(str::to_string),
                description: model["description"].as_str().map(|about| first_line(about, 300)).filter(|about| !about.is_empty()),
                thinks: about["supportsReasoningEffort"] == true || !levels.is_empty(),
                levels,
                level: about["reasoningEffort"].as_str().filter(|level| LEVELS.contains(level)).map(str::to_string),
                window: about["totalContextTokens"].as_u64().filter(|window| *window > 0),
            })
        })
        .collect()
}

/// Levels Ruddy knows, lowest first, each once.
fn sorted(mut levels: Vec<String>) -> Vec<String> {
    levels.retain(|level| LEVELS.contains(&level.as_str()));
    levels.sort_by_key(|level| LEVELS.iter().position(|known| known == level));
    levels.dedup();
    levels
}

/// The file what Grok said of its models is kept in: `grok models` gives their ids alone.
fn models_file() -> PathBuf {
    work_dir().join("models.json")
}

fn noted() -> Vec<Noted> {
    std::fs::read(models_file()).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default()
}

/// Lays what was said now over what was known: a session lists the levels of the one model it
/// is on, and the next only says that it takes one.
fn laid_over(mut known: Vec<Noted>, now: Vec<Noted>) -> Vec<Noted> {
    for model in now {
        match known.iter_mut().find(|was| was.id == model.id) {
            Some(was) => {
                *was = Noted {
                    id: model.id,
                    name: model.name.or(was.name.take()),
                    description: model.description.or(was.description.take()),
                    levels: if model.levels.is_empty() && model.thinks { std::mem::take(&mut was.levels) } else { model.levels },
                    thinks: model.thinks,
                    level: model.level.or(was.level.take()),
                    window: model.window.or(was.window),
                }
            }
            None => known.push(model),
        }
    }
    known
}

/// Keeps what Grok said of its models, for the pickers and for where it compacts on each.
fn keep_noted(now: Vec<Noted>) {
    /// Held from reading the file to writing it: two runs may be told of a model at once.
    static KEEPING: Mutex<()> = Mutex::new(());
    if now.is_empty() {
        return;
    }
    let _keeping = KEEPING.lock().unwrap_or_else(|err| err.into_inner());
    let was = noted();
    let next = laid_over(was.clone(), now);
    if next != was {
        if let Ok(bytes) = serde_json::to_vec(&next) {
            write_whole(&models_file(), &bytes);
        }
    }
}

/// How much of a conversation a model can take, as Grok last said.
pub fn window_of(model: &str) -> Option<u64> {
    noted().into_iter().find(|known| known.id == model).and_then(|known| known.window)
}

/// The id of a model's fast variant, if Grok has one.
fn fast_of(model: &str) -> Option<String> {
    let listed = KNOWN.lock().unwrap_or_else(|err| err.into_inner());
    let from_list = listed.as_ref().and_then(|known| known.listing.as_ref().ok()).and_then(|listing| listing.models.iter().find(|known| known.value == model)?.fast.clone());
    from_list.or_else(|| noted().into_iter().map(|known| known.id).find(|id| slow_of(id) == Some(model)))
}

/// Puts the ids Grok listed and what it said of each together, a model and its fast variant as one.
fn listing_of(ids: &[String], default: Option<String>, said: &[Noted]) -> Listing {
    let mut all: Vec<String> = ids.to_vec();
    if all.is_empty() {
        all.extend(said.iter().map(|model| model.id.clone()));
    }
    let models = all
        .iter()
        .filter(|id| !slow_of(id).is_some_and(|slow| all.iter().any(|other| other == slow)))
        .map(|id| {
            let about = said.iter().find(|model| &model.id == id).cloned().unwrap_or_default();
            let levels = if about.levels.is_empty() && about.thinks { USUAL_LEVELS.map(str::to_string).to_vec() } else { about.levels };
            Listed {
                value: id.clone(),
                name: about.name.unwrap_or_else(|| pretty(id)),
                description: about.description.unwrap_or_default(),
                level: about.level.filter(|level| levels.contains(level)),
                levels,
                fast: all.iter().find(|other| slow_of(other) == Some(id)).cloned(),
            }
        })
        .collect();
    let default = default.map(|id| slow_of(&id).filter(|slow| all.iter().any(|other| other == slow)).map_or(id.clone(), str::to_string));
    Listing { models, default }
}

/// Runs one of `grok`'s own commands that starts no turn, and returns what it printed.
fn ask_grok(bin: &Path, args: &[&str], cwd: Option<&str>) -> Result<(bool, String), String> {
    let mut command = crate::sys::command(bin);
    command.args(args).env("PATH", agents::child_path());
    if let Some(cwd) = cwd {
        command.current_dir(cwd);
    }
    let (ended, said) = find::run(&mut command, PATIENCE, 4 * 1024 * 1024).map_err(|why| format!("Ruddy could not run grok: {why}."))?;
    Ok((ended.success(), String::from_utf8_lossy(&said).into_owned()))
}

/// Ruddy's end of a talk with a `grok` process no turn runs in, a question at a time.
struct Talk<'a> {
    out: &'a mut dyn Write,
    said: &'a mpsc::Receiver<Value>,
    until: Instant,
    next: u64,
}

impl Talk<'_> {
    /// Asks, and waits for the answer. An error comes with the reason Grok gives for it.
    fn ask(&mut self, method: &str, params: Value) -> Result<Value, String> {
        let id = self.next;
        self.next += 1;
        self.send(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))?;
        loop {
            let message = self.said.recv_timeout(self.until.saturating_duration_since(Instant::now())).map_err(|_| format!("{NAME} did not answer."))?;
            if message["method"].is_null() && message["id"].as_u64() == Some(id) {
                return match message.get("error").filter(|error| !error.is_null()) {
                    Some(error) => Err(error_text(error)),
                    None => Ok(message["result"].clone()),
                };
            }
            // No turn runs here, so nothing it asks is for the user. Unanswered, it would wait.
            if message["method"].is_string() && !message["id"].is_null() {
                self.send(&json!({ "jsonrpc": "2.0", "id": message["id"], "error": { "code": -32601, "message": "Not supported by Ruddy." } }))?;
            }
        }
    }

    fn send(&mut self, message: &Value) -> Result<(), String> {
        writeln!(self.out, "{message}").and_then(|()| self.out.flush()).map_err(|err| format!("Could not reach {NAME}: {err}"))
    }

    /// Opens a session: with no servers, as no turn runs in it.
    fn open(&mut self, session: &str, cwd: &str) -> Result<(), String> {
        let opens = json!({ "sessionId": session, "cwd": cwd, "mcpServers": [] });
        match self.ask("session/resume", opens.clone()) {
            // One whose process was ended in a turn only opens with its history.
            Err(why) if why.contains(ONLY_IDLE) => self.ask("session/load", opens).map(|_| ()),
            opened => opened.map(|_| ()),
        }
    }
}

/// What Grok says of a session whose process was ended in a turn, when it is to be resumed.
const ONLY_IDLE: &str = "only IDLE sessions";

/// A process of its own, apart from any run, that is greeted and then asked what `talk` asks. No
/// turn is started in it, so nothing goes to a model. `talk` is given the greeting as well.
fn apart<T>(bin: &Path, cwd: &Path, patience: Duration, talk: impl FnOnce(&mut Talk, &Value) -> Result<T, String>) -> Result<T, String> {
    let mut command = crate::sys::command(bin);
    command.args(["agent", "--no-leader", "stdio"]).current_dir(cwd).env("PATH", agents::child_path());
    let mut process = crate::side::Process::start(command, NAME)?;
    let (out, said) = process.talk();
    let mut asking = Talk { out, said, until: Instant::now() + patience, next: 1 };
    let answer = asking.ask("initialize", hello()).and_then(|greeting| talk(&mut asking, &greeting));
    process.end();
    answer
}

/// The user's API key is named where a session could not be opened without (`wants_key`).
fn with_key(talk: &mut Talk, greeting: &Value) -> Result<(), String> {
    if wants_key(greeting) {
        talk.ask("authenticate", json!({ "methodId": KEY_METHOD }))?;
    }
    Ok(())
}

/// An answer of Grok's own methods, which wraps what some of them say in a `result` of its own.
pub(crate) fn unwrapped(result: &Value) -> &Value {
    if result["result"].is_object() { &result["result"] } else { result }
}

/// What Grok says as it is greeted over the protocol, and the models it has, with what it says of
/// each. No session is opened, and nothing goes to a model.
fn greeted(bin: &Path) -> Option<(Value, Value)> {
    let told = apart(bin, &std::env::temp_dir(), PATIENCE, |talk, greeting| {
        let models = models_told(talk, greeting);
        Ok((greeting.clone(), models))
    });
    told.ok()
}

/// The models Grok lists once it is greeted, or the ones its greeting named where it lists none.
fn models_told(talk: &mut Talk, greeting: &Value) -> Value {
    // A key it does not take is no reason to go without the names.
    let _ = with_key(talk, greeting);
    let listed = talk.ask("_x.ai/models/list", json!({})).unwrap_or_default();
    let listed = unwrapped(&listed);
    let any = listed["availableModels"].as_array().is_some_and(|models| !models.is_empty());
    if any { listed.clone() } else { greeting["_meta"]["modelState"].clone() }
}

fn list(bin: &Path) -> Result<Listing, String> {
    let greeting = {
        let bin = bin.to_path_buf();
        thread::spawn(move || greeted(&bin))
    };
    let printed = ask_grok(bin, &["models"], None);
    let (greeting, said) = greeting.join().ok().flatten().unwrap_or_default();
    let now = noted_in(&said);
    keep_noted(now.clone());
    if kept_in(&commands_file()).is_none() {
        keep_commands(&greeting["_meta"]["availableCommands"]);
    }
    let (ids, default) = parse_models(&printed?.1);
    let known = laid_over(noted(), now.clone());
    // What Grok said of models it no longer lists is no list of its models.
    let ids = if ids.is_empty() { now.into_iter().map(|model| model.id).collect() } else { ids };
    if ids.is_empty() {
        return Err("Grok Build listed no models. Sign in under Settings › Grok Build, then try again.".into());
    }
    Ok(listing_of(&ids, default.or_else(|| said["currentModelId"].as_str().map(str::to_string)), &known))
}

/// What Grok listed last, and what it was true of.
struct Known {
    bin: PathBuf,
    at: Instant,
    listing: Result<Listing, String>,
}

static KNOWN: LazyLock<Mutex<Option<Known>>> = LazyLock::new(Default::default);
/// Held while `grok` is asked, so two askers share one answer. A run that only looks a model up
/// in `KNOWN` does not wait for it.
static ASKING: Mutex<()> = Mutex::new(());

fn listing(bin: &Path, fresh: bool) -> Result<Listing, String> {
    let _asking = ASKING.lock().unwrap_or_else(|err| err.into_inner());
    if let Some(known) = KNOWN.lock().unwrap_or_else(|err| err.into_inner()).as_ref() {
        let keep_for = if known.listing.is_ok() { LISTED_FOR } else { UNSURE_FOR };
        if !fresh && known.at.elapsed() < keep_for && known.bin == bin {
            return known.listing.clone();
        }
    }
    let listing = list(bin);
    *KNOWN.lock().unwrap_or_else(|err| err.into_inner()) = Some(Known { bin: bin.to_path_buf(), at: Instant::now(), listing: listing.clone() });
    listing
}

/// The models, thinking levels and modes to offer.
pub fn options(fresh: bool) -> Result<Options, String> {
    let bin = find().ok_or("Grok Build is not installed.")?;
    let seen = OWN_DEFAULT.lock().unwrap_or_else(|err| err.into_inner()).clone();
    Ok(offered(&listing(&bin, fresh)?, seen.as_ref()))
}

/// The model and thinking level a new session last opened on, before Ruddy set either: what
/// Grok itself runs on when nothing is picked. Until a run has opened one, `grok models` says.
static OWN_DEFAULT: Mutex<Option<(String, Option<String>)>> = Mutex::new(None);

/// Forgets what Grok listed and opened on: no one is signed in, or someone else may be next,
/// with other models.
pub fn forget_account() {
    *KNOWN.lock().unwrap_or_else(|err| err.into_inner()) = None;
    *OWN_DEFAULT.lock().unwrap_or_else(|err| err.into_inner()) = None;
}

/// Where Default's model and level come from, when Grok has said them, and when not.
pub const OWN_DEFAULT_FROM: &str = "Grok Build\u{2019}s own default";
pub const FIRST_LISTED_FROM: &str = "first model Grok Build lists";

fn offered(listing: &Listing, seen: Option<&(String, Option<String>)>) -> Options {
    let named = |id: &str| listing.models.iter().find(|model| model.value == id || model.fast.as_deref() == Some(id));
    let opened = seen.and_then(|(id, level)| named(id).map(|model| (model, level.clone())));
    let said = opened.or_else(|| listing.default.as_deref().and_then(named).map(|model| (model, model.level.clone())));
    let (default_model, default_effort, default_source) = match said {
        Some((model, level)) => (Some(model.value.clone()), level.filter(|level| model.levels.contains(level)), Some(OWN_DEFAULT_FROM.to_string())),
        None => (listing.models.first().map(|model| model.value.clone()), None, listing.models.first().map(|_| FIRST_LISTED_FROM.to_string())),
    };
    Options {
        models: listing
            .models
            .iter()
            .map(|model| ModelOption {
                value: Some(model.value.clone()),
                name: model.name.clone(),
                description: model.description.clone(),
                resolved: Some(model.value.clone()),
                efforts: model.levels.clone(),
                // The picker hides a mode called auto from models that cannot take Claude Code's. None here is.
                auto_mode: true,
                fast: model.fast.is_some(),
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
        default_model,
        default_effort,
        default_source,
    }
}

/// A command as it is kept: its name, what is said of it, and what goes after it.
type Kept = (String, String, String);

/// Grok's own commands as 2.0.31 listed them, for before it has said which there are.
const COMMANDS: [(&str, &str, &str); 9] = [
    ("goal", "Set a goal that Grok Build will pursue to completion.", ""),
    ("compact", "Compress conversation history to save context window", ""),
    ("deep-research", "Research a query with bounded parallelism, cross-check the evidence, and report", "<query>"),
    ("workflow", "Launch a saved workflow, list runs, or manage a run", "<name> [args] | runs"),
    ("code-review", "Run an extremely strict maintainability review for abstraction quality", ""),
    ("create-skill", "Interactively create a new Grok skill", ""),
    ("create-workflow", "Create a workflow here", "<what the workflow should do>"),
    ("flush", "Flush conversation memory to disk now", ""),
    ("dream", "Run memory consolidation (merge new notes into organized topics)", ""),
];

/// Commands Ruddy does not offer. Plan and always-approve are modes in the Mode menu, and the
/// context, the session and the plan's use are Ruddy's own. The rest belong to Grok's own window.
const NOT_OFFERED: [&str; 28] = [
    "plan", "always-approve", "context", "session-info", "usage", "memory", "feedback", "statusline", "hooks-trust", "hooks-list", "hooks-add", "hooks-remove",
    "hooks-untrust", "loop", "builtin:loop", "fork", "resume", "changelog", "config-agents", "docs", "doctor", "import-claude", "personas", "privacy",
    "release-notes", "team", "timestamps", "workflows",
];

/// The file the commands Grok was last told of are kept in, skills included.
fn commands_file() -> PathBuf {
    work_dir().join("commands.json")
}

/// The file the commands a run in the project in `cwd` was last told of are kept in: one for
/// each project, by its path (FNV-1a, which stays the same from one Ruddy to the next).
fn project_commands_file(cwd: &str) -> PathBuf {
    let hash = cwd.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3));
    work_dir().join("commands").join(format!("{hash:016x}.json"))
}

/// The commands kept in `file`.
fn kept_in(file: &Path) -> Option<Vec<Kept>> {
    std::fs::read(file).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok())
}

/// Grok's own commands and the user's skills, as Grok was last told of them.
fn own_commands() -> Vec<agents::CommandOption> {
    let usual = || COMMANDS.iter().map(|(name, about, hint)| (name.to_string(), about.to_string(), hint.to_string())).collect();
    offered_of(kept_in(&commands_file()).unwrap_or_else(usual))
}

/// All the commands there are in the project in `cwd`, its own skills included: as the last run
/// there was told of them, or before one as `grok inspect` finds them there.
pub fn project_commands(cwd: &str) -> Vec<agents::CommandOption> {
    if let Some(kept) = kept_in(&project_commands_file(cwd)) {
        return offered_of(kept);
    }
    let mut commands = own_commands();
    let Ok(bin) = bin_in(cwd) else { return commands };
    let Ok((true, printed)) = ask_grok(&bin, &["inspect", "--json"], Some(cwd)) else { return commands };
    let found = offered_of(skills_in(&serde_json::from_str(&printed).unwrap_or_default()));
    commands.extend(found.into_iter().filter(|skill| !commands.iter().any(|known| known.name == skill.name)).collect::<Vec<_>>());
    commands
}

/// The skills `grok inspect --json` found that the user may ask for by name.
fn skills_in(inspected: &Value) -> Vec<Kept> {
    let skills = inspected["skills"].as_array().into_iter().flatten().filter(|skill| skill["userInvocable"] == true);
    skills.filter_map(|skill| Some((skill["name"].as_str()?.to_string(), skill["description"].as_str().unwrap_or_default().to_string(), String::new()))).collect()
}

/// The ones of `listed` that the "/" list offers.
fn offered_of(listed: Vec<Kept>) -> Vec<agents::CommandOption> {
    listed
        .iter()
        .filter(|(name, ..)| agents::is_command_name(name) && !NOT_OFFERED.contains(&name.as_str()))
        .map(|(name, about, hint)| {
            let hint = if name == "goal" { "<what must be true>" } else { hint };
            agents::CommandOption::new(name, format!("/{name}"), about, hint)
        })
        .collect()
}

/// Keeps the commands every project has, for the "/" list of one no run has been in yet.
fn keep_commands(listed: &Value) {
    keep_in(&commands_file(), listed);
}

/// Keeps the commands a run in the project in `cwd` was told of. Whether they are others than before.
fn keep_project_commands(cwd: &str, listed: &Value) -> bool {
    keep_in(&project_commands_file(cwd), listed)
}

/// `listed` without the skills, commands and workflows that are the project's own, which no
/// other project has. Grok reads Cursor's and Claude Code's folders too.
fn shared_commands(cwd: &str, listed: &Value) -> Value {
    let mut its_own: Vec<String> = Vec::new();
    for folder in agents::project_folders(Path::new(cwd), agents::real_home().as_deref()) {
        for home in [".grok", ".cursor", ".claude", ".agents"] {
            for kind in ["skills", "commands", "workflows"] {
                for path in agents::inside(&folder.join(home).join(kind)) {
                    its_own.extend(path.file_stem().and_then(|name| name.to_str()).map(str::to_string));
                    its_own.extend(agents::Written::read(&path.join("SKILL.md")).and_then(|written| written.field("name").map(str::to_string)));
                }
            }
        }
    }
    let listed = listed.as_array().into_iter().flatten();
    listed.filter(|command| !command["name"].as_str().is_some_and(|name| its_own.iter().any(|own| own == name))).cloned().collect()
}

/// Writes the commands `listed` names to `file`. False if there are none, or the file has them already.
fn keep_in(file: &Path, listed: &Value) -> bool {
    let Some(listed) = listed.as_array() else { return false };
    let text = |value: &Value| value.as_str().unwrap_or_default().to_string();
    let named: Vec<Kept> =
        listed.iter().filter_map(|command| Some((command["name"].as_str()?.to_string(), text(&command["description"]), text(&command["input"]["hint"])))).collect();
    if named.is_empty() {
        return false;
    }
    let Ok(bytes) = serde_json::to_vec(&named) else { return false };
    if std::fs::read(file).is_ok_and(|was| was == bytes) {
        return false;
    }
    write_whole(file, &bytes)
}

/// Writes a file in one step: another run, or the window's list, may read it meanwhile.
fn write_whole(file: &Path, bytes: &[u8]) -> bool {
    // A name of its own: two runs may write the same file at once.
    let part = file.with_extension(format!("{}.part", new_id()));
    let kept = std::fs::create_dir_all(file.parent().unwrap_or(file)).and_then(|()| std::fs::write(&part, bytes)).and_then(|()| std::fs::rename(&part, file));
    if kept.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    kept.is_ok()
}

/// Whether `grok whoami --format json` says someone is signed in, and their email, which it may leave out.
fn signed_in_as(printed: &str) -> Option<(bool, Option<String>)> {
    let said: Value = serde_json::from_str(printed.trim()).ok()?;
    let signed_in = said["isAuthenticated"].as_bool().or_else(|| said["status"].as_str().map(|status| status == "authenticated"))?;
    Some((signed_in, said["userInfo"]["email"].as_str().filter(|email| email.contains('@')).map(str::to_string)))
}

/// A row of the table `grok about` prints: `Subscription Tier   Free`.
fn about_row<'a>(printed: &'a str, name: &str) -> Option<&'a str> {
    printed.lines().find_map(|line| line.trim().strip_prefix(name)).map(str::trim).filter(|value| !value.is_empty() && *value != "-" && !value.eq_ignore_ascii_case("unknown"))
}

/// Whether Ruddy was started with an API key of xAI's, which Grok uses when no one is signed in.
fn has_api_key() -> bool {
    std::env::var(KEY_SOURCE).is_ok_and(|key| !key.trim().is_empty())
}

/// Where that key comes from, as Settings names it.
const KEY_SOURCE: &str = "XAI_API_KEY";

/// What Settings shows for an account used by its key.
pub(crate) const BY_KEY: &str = "API key";

/// Whether Grok Build is there and signed in, as its own commands say. Its threads are run from here.
pub fn status() -> AgentStatus {
    match find() {
        Some(bin) => status_of(&bin, has_api_key()),
        None => AgentStatus { id: ID.into(), name: NAME.into(), supported: true, hint: Some("not installed".into()), ..Default::default() },
    }
}

fn status_of(bin: &Path, api_key: bool) -> AgentStatus {
    let mut status = AgentStatus {
        id: ID.into(),
        name: NAME.into(),
        supported: true,
        installed: true,
        version: agents::version(bin),
        path: Some(agents::short_path(bin)),
        key_source: api_key.then(|| KEY_SOURCE.into()),
        ..Default::default()
    };
    // It says so in its answer, whatever it exits with.
    let who = ask_grok(bin, &["whoami", "--format", "json"], None).ok().and_then(|(_, printed)| signed_in_as(&printed));
    let (signed_in, email) = match who {
        Some((true, email)) => (Some(true), email),
        // The key is Grok's own fallback: with it, no one needs to be signed in.
        _ if api_key => {
            status.signed_in = Some(true);
            status.plan = Some(BY_KEY.into());
            return status;
        }
        Some((false, _)) => (Some(false), None),
        None => (None, None),
    };
    // One who uses a key was answered above, and keeps their models.
    match signed_in {
        Some(false) => forget_account(),
        Some(true) => crate::phone::grok_signed_in(),
        None => {}
    }
    status.signed_in = signed_in;
    status.email = email;
    status.hint = match signed_in {
        Some(true) => None,
        Some(false) => Some("sign in".into()),
        None => Some("sign-in unknown".into()),
    };
    if signed_in == Some(true) {
        let about = ask_grok(bin, &["about"], None).map(|(_, printed)| printed).unwrap_or_default();
        status.plan = about_row(&about, "Subscription Tier").map(str::to_string).or_else(|| usage_from(bin).ok().and_then(|usage| usage.plan));
        status.email = status.email.or_else(|| about_row(&about, "User Email").filter(|email| email.contains('@')).map(str::to_string));
    }
    status
}

/// How much of the plan is used, as `grok usage --json` says.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Usage {
    /// `Free`, `SuperGrok`.
    pub plan: Option<String>,
    /// How much of it is used, in percent.
    pub used: Option<f64>,
    /// When it is full again, in milliseconds since 1970.
    pub resets_at: Option<u64>,
    /// Whether use past the plan is paid for: `disabled`, or how it is.
    pub beyond: Option<String>,
}

/// Reads what `grok usage --json` prints: `{"status": "ok", "plan": "Free", "usedPercent": 1.5,
/// "resetsAt": "2027-01-28T07:22:22Z", "payAsYouGo": {"mode": "disabled"}}`.
fn parse_usage(printed: &str) -> Option<Usage> {
    let said: Value = serde_json::from_str(printed.trim()).ok()?;
    if said["status"].as_str().is_some_and(|status| status != "ok") {
        return None;
    }
    let text = |value: &Value| value.as_str().map(str::trim).filter(|text| !text.is_empty()).map(str::to_string);
    let usage = Usage {
        plan: text(&said["plan"]),
        used: said["usedPercent"].as_f64().filter(|used| used.is_finite() && *used >= 0.0),
        resets_at: said["resetsAt"].as_str().and_then(crate::report::epoch_ms),
        beyond: text(&said["payAsYouGo"]["mode"]),
    };
    (usage.plan.is_some() || usage.used.is_some()).then_some(usage)
}

fn usage_from(bin: &Path) -> Result<Usage, String> {
    let (_, printed) = ask_grok(bin, &["usage", "--json"], None)?;
    parse_usage(&printed).ok_or_else(|| "Grok Build did not say what is left.".into())
}

/// How much of the plan is used. Nothing goes to a model for it.
pub fn usage() -> Result<Usage, String> {
    usage_from(&find().ok_or("Grok Build is not installed.")?)
}

/// The MCP servers Grok is set up with in the project in `cwd`: those `grok inspect` finds there,
/// the ones it takes over from Cursor and Claude Code included, or else those of `grok mcp list`.
/// They are started only for a session, so whether they connect it does not say here.
pub(crate) fn mcp_servers(cwd: &str) -> Result<Vec<McpServer>, String> {
    let bin = bin_in(cwd)?;
    let inspected = ask_grok(&bin, &["inspect", "--json"], Some(cwd)).ok().filter(|(ok, _)| *ok).and_then(|(_, printed)| serde_json::from_str::<Value>(&printed).ok());
    if let Some(servers) = inspected.as_ref().and_then(|said| said["mcpServers"].as_array()) {
        return Ok(parse_mcp(servers));
    }
    let (ok, printed) = ask_grok(&bin, &["mcp", "list", "--json"], Some(cwd))?;
    match serde_json::from_str::<Value>(printed.trim()) {
        Ok(Value::Array(servers)) if ok => Ok(parse_mcp(&servers)),
        _ => Err("Grok Build did not list its MCP servers.".into()),
    }
}

/// Reads a list of MCP servers. The command, the address and the settings are left out: any of
/// them can hold a key.
fn parse_mcp(servers: &[Value]) -> Vec<McpServer> {
    servers
        .iter()
        .filter_map(|server| {
            let off = server["enabled"] == false || server["disabled"] == true;
            Some(McpServer { name: server["name"].as_str()?.to_string(), state: if off { McpState::Off } else { McpState::On }, tools: None, why: None })
        })
        .collect()
}

/// Whether Grok can take these files. It reads pictures and text. PDFs are not sent.
pub fn check(attachments: &[Attachment]) -> Result<(), String> {
    match attachments.iter().find(|file| file.kind == AttachmentKind::Pdf) {
        Some(pdf) => Err(format!("Ruddy cannot send PDFs to Grok Build. Take {} off, or send it with Claude Code.", pdf.name)),
        None => Ok(()),
    }
}

/// Messages as Grok takes a prompt: pictures, attached text, then what was written.
/// `images` says whether this Grok said it reads pictures.
fn blocks(messages: &[Message], images: bool) -> Result<Vec<Value>, String> {
    let mut prompt = Vec::new();
    for message in messages {
        check(&message.attachments)?;
        for file in &message.attachments {
            match file.kind {
                AttachmentKind::Image if !images => {
                    return Err(format!("This Grok Build cannot read pictures. Take {} off.", file.name));
                }
                AttachmentKind::Image => prompt.push(json!({ "type": "image", "data": file.data, "mimeType": file.media_type })),
                _ => prompt.push(text_block(&format!("{}\n\n", attach::as_text(file)))),
            }
        }
        if !message.text.is_empty() {
            prompt.push(text_block(&format!("{}\n\n", message.text)));
        }
    }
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

/// What Grok says a session is set to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct State {
    model: Option<String>,
    level: Option<String>,
    /// The levels the model takes. Empty when it takes none.
    levels: Vec<String>,
    mode: Option<String>,
}

impl State {
    /// Reads the `configOptions` of an answer: the model and, where the model takes one, the thinking level.
    fn read(&mut self, options: &Value) {
        let Some(options) = options.as_array() else { return };
        let find = |id: &str| options.iter().find(|option| option["id"] == id);
        if let Some(model) = find("model").and_then(|option| option["currentValue"].as_str()) {
            self.model = Some(model.to_string());
        }
        let level = find("reasoning_effort");
        self.level = level.and_then(|option| option["currentValue"].as_str()).map(str::to_string);
        let offered = level.and_then(|option| option["options"].as_array()).into_iter().flatten();
        self.levels = sorted(offered.filter_map(|choice| choice["value"].as_str()).map(str::to_string).collect());
    }
}

/// What a client says first. Ruddy reads no files and runs no terminals for the agent: Grok has its own tools.
pub(crate) fn hello() -> Value {
    json!({
        "protocolVersion": PROTOCOL,
        "clientCapabilities": {},
        "clientInfo": { "name": "ruddy", "title": "Ruddy", "version": env!("CARGO_PKG_VERSION") },
    })
}

/// Grok's name for signing in with an API key of the user's.
const KEY_METHOD: &str = "xai.api_key";

/// Whether no one is signed in, by the ways Grok offers to sign in as it is greeted. Its remote
/// control needs the user's account: an API key is none.
pub(crate) fn no_account(greeting: &Value) -> bool {
    greeting["authMethods"].as_array().is_some_and(|ways| !ways.is_empty() && ways.iter().all(|way| way["id"] != "cached_token"))
}

/// Whether the user's API key has to be named before a session opens: only where no one is signed
/// in. It is the only way in Ruddy ever names: the others start a sign-in in the user's browser.
fn wants_key(greeting: &Value) -> bool {
    let offers = |way: &str| greeting["authMethods"].as_array().into_iter().flatten().any(|method| method["id"] == way);
    offers(KEY_METHOD) && !offers("cached_token")
}

/// The session a run works in.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Opening {
    New,
    /// Grok's own id of the session to carry on.
    Resume(String),
    /// The session a copy is made of, for a fork, and the last of its prompts the copy takes
    /// along. All of them, without one.
    Fork(String, Option<u64>),
}

/// A place in Grok's record of a session, as a thread keeps it (`Item::User::after`,
/// `Thread::leaf`): the prompt it is after, by its number in the session and, as a thread may go
/// on in another session where the numbers begin again, by Grok's id of it.
fn place(index: u64, message: &str) -> String {
    if message.is_empty() { index.to_string() } else { format!("{index}:{message}") }
}

/// The number of the prompt a place is after.
fn prompt_at(place: &str) -> Option<u64> {
    place.split(':').next()?.parse().ok()
}

/// A prompt of a session, as `_x.ai/rewind/points` lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Point {
    index: u64,
    /// Grok's id of the prompt, or for a message that steered a turn Ruddy's own.
    message: String,
}

/// Reads `{"rewind_points": [{"prompt_index", "messageId", …}]}`, the first prompt first.
fn points_in(said: &Value) -> Vec<Point> {
    let listed = unwrapped(said)["rewind_points"].as_array().into_iter().flatten();
    let mut points: Vec<Point> =
        listed.filter_map(|point| Some(Point { index: point["prompt_index"].as_u64()?, message: point["messageId"].as_str().unwrap_or_default().to_string() })).collect();
    points.sort_by_key(|point| point.index);
    points
}

/// What Ruddy asked Grok, kept until the answer comes back under the same id.
#[derive(Debug)]
enum Asked {
    Hello,
    /// To use the API key Ruddy was started with.
    Key,
    /// A copy of the session, for a fork.
    Copy,
    /// The session to work in.
    Session,
    /// A change to the session's model, thinking level or mode, as the thread words it.
    Set(&'static str),
    /// How full the session is, and where it compacts by itself.
    Info,
    /// The same, before a prompt that may have to wait for the conversation to be compacted.
    Room,
    /// That compacting.
    MakesRoom,
    /// The same as `Info`, once the turn's last prompt is answered: the turn ends with it.
    Last,
    /// Where the turn ended in Grok's record, asked then too.
    Points,
    /// A turn.
    Prompt,
    /// A message that steers the turn, by its id.
    Steer(String),
    /// To leave a goal alone that the thread is not on.
    Pause,
    /// To end something that runs in the background, by Grok's id of it.
    Kill(String),
    /// Something whose answer changes nothing in the thread.
    Other,
    /// Something a caller outside the run waits to hear.
    Told(mpsc::Sender<Result<Value, String>>),
}

/// What is given back to Grok for something it asked the user.
#[derive(Debug, PartialEq, Eq)]
enum Reply {
    /// Leave for a step: Grok's own names for yes, this once, and for no.
    Step { allow: Option<String>, reject: Option<String> },
    Questions,
    /// Leave to carry a plan out.
    Plan,
}

/// Something Grok asked that the user has not answered yet.
#[derive(Debug)]
struct Pending {
    /// The id Grok asked under. The answer goes back under the same one.
    request: Value,
    reply: Reply,
    /// The step it is about, by Grok's id of it.
    call: Option<String>,
}

impl Pending {
    /// The answer that says nobody answered: the run stopped.
    fn unanswered(&self) -> Value {
        match self.reply {
            Reply::Step { .. } => json!({ "outcome": { "outcome": "cancelled" } }),
            Reply::Questions | Reply::Plan => json!({ "outcome": "cancelled" }),
        }
    }
}

/// A step the agent has started.
#[derive(Debug)]
struct Call {
    /// The step's item in the thread. None for one the thread shows in another way, or not at all.
    item: Option<String>,
    /// The tool as Grok names it, or the server's own name for one of a server's tools.
    tool: String,
    input: Value,
    over: bool,
    /// What its command has printed so far. Grok says no more of a command that is stopped.
    so_far: String,
}

/// A command or a helper that runs on in the background.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Left {
    /// The agent's few words for it.
    what: String,
    /// What it runs, when it is a command.
    command: Option<String>,
    since: u64,
}

/// Whether Grok was asked where the turn ended in its record: once a turn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Placed {
    #[default]
    Not,
    Asked,
}

/// How a turn ended.
#[derive(Debug, PartialEq, Eq)]
enum Outcome {
    Completed,
    /// Stopped by the user.
    Interrupted,
    Failed(String),
}

/// What a message from Grok means for the thread. Working these out needs only the
/// run; carrying them out needs the app, and happens once the run is no longer held.
enum Effect {
    /// Change the thread. `save` writes it to disk as well.
    Change { save: bool, apply: Box<dyn FnOnce(&mut Thread) + Send> },
    /// A step returned pictures, as base64: keep copies and show them on the step. `said` is
    /// what a browser's screenshot said in words when it came back without its picture, and
    /// `files` are where Grok says it saved the ones it made.
    Picture { step: String, images: Vec<String>, said: Vec<String>, files: Vec<PathBuf> },
    /// A command is over: keep what it printed, and say on its step how it ended.
    Output { step: String, printed: outputs::Printed },
    /// What a step that is over did, kept for when it is opened, and the marks its line carries.
    Detail { step: String, detail: details::Detail, marks: Option<Marks> },
    /// The project has other commands than it had: the window's "/" list is read again.
    CommandsKept,
    /// Nothing runs in the background any more, and no turn is under way: unless Grok begins one
    /// about it, the process goes.
    Quiet,
    /// The turn is over.
    TurnEnded(Outcome),
}

fn change(save: bool, apply: impl FnOnce(&mut Thread) + Send + 'static) -> Effect {
    Effect::Change { save, apply: Box::new(apply) }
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

fn read_now(ids: Vec<String>) -> Effect {
    change(true, move |thread| {
        for id in &ids {
            thread.mark_read(id);
        }
    })
}

/// A message Grok took into the turn under way, which it steers.
fn steered_now(id: String) -> Effect {
    change(true, move |thread| thread.mark_steered(&id))
}

/// What fills each session's context, as Grok last said: `_x.ai/session/info`'s `context`.
static FILLED: LazyLock<Mutex<HashMap<String, Value>>> = LazyLock::new(Default::default);

fn keep_filled(session: &str, context: &Value) {
    if context["used"].as_u64().is_some_and(|used| used > 0) {
        FILLED.lock().unwrap_or_else(|err| err.into_inner()).insert(session.to_string(), context.clone());
    }
}

/// What sets where a run's session compacts, apart from its model's window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Ceiling {
    /// The user's pick on the Context card, in tokens.
    pick: Option<u64>,
    /// The share of the window Grok compacts at by itself, in percent, where it or its settings say.
    percent: Option<u64>,
}

/// Puts the thread's window, where Grok has said it, and where it compacts in it.
fn place_ceiling(thread: &mut Thread, window: Option<u64>, ceiling: Ceiling) {
    let count = thread.tokens.get_or_insert_with(Tokens::default);
    let Some(window) = window.or(count.window).filter(|window| *window > 0) else { return };
    count.window = Some(window);
    count.compacts_at = crate::context::grok_resolve(window, ceiling.pick, ceiling.percent).0;
}

/// How `grok` is started for a run: with `percent`, the share of the window it compacts at.
fn grok_command(bin: &Path, args: &[&str], cwd: &str, percent: Option<u64>) -> Command {
    let mut command = crate::sys::command(bin);
    command.args(args).current_dir(cwd).env("PATH", agents::child_path()).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    if let Some(percent) = percent {
        command.env(crate::context::GROK_PERCENT_ENV, percent.to_string());
    }
    command
}

/// What a turn is, for what Ruddy does around it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Turn {
    #[default]
    Words,
    /// `/goal <what must be true>`, or `/goal resume`: Grok works on it until it is met or paused.
    Goal,
    /// `/compact`.
    Compact,
}

/// How a goal Grok was on ended.
#[derive(Clone, Debug, PartialEq, Eq)]
enum GoalEnd {
    Met,
    /// Paused, by the user or by Grok after this many rounds that came to nothing.
    Paused(Option<u64>),
    /// Any other end, in Grok's word for it.
    Other(String),
}

/// What a turn's messages ask of Grok's own commands, if they are one and nothing else.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Own {
    Goal(String),
    /// `/goal resume`.
    GoalResumes,
    /// `/goal pause`: where a turn begins no goal is at work, so this is Ruddy's.
    GoalPauses,
    /// `/goal clear` and the like. Grok has no way to clear a goal, so this is Ruddy's too.
    GoalEnds,
    Compact,
}

fn command_of(messages: &[Message]) -> Option<Own> {
    let [only] = messages else { return None };
    if !only.attachments.is_empty() {
        return None;
    }
    let text = only.text.trim();
    let after = |word: &str| text.strip_prefix(word).filter(|rest| rest.is_empty() || rest.starts_with(char::is_whitespace)).map(str::trim);
    if after("/compact").is_some() {
        return Some(Own::Compact);
    }
    let goal = after("/goal").filter(|goal| !goal.is_empty())?;
    match goal.to_lowercase().as_str() {
        // Grok answers this one itself, in the thread.
        "status" => None,
        "resume" => Some(Own::GoalResumes),
        "pause" => Some(Own::GoalPauses),
        word if GOAL_ENDS.contains(&word) => Some(Own::GoalEnds),
        _ => Some(Own::Goal(goal.to_string())),
    }
}

/// Where a thread's goal stands once its turn is over.
fn goal_settled(thread: &mut Thread, end: Option<GoalEnd>, went_well: bool, failed: bool) {
    let Some(goal) = thread.goal.as_mut() else { return };
    let (state, note) = match end {
        Some(GoalEnd::Met) => (GoalState::Met, None),
        _ if failed => (GoalState::Paused, Some("The turn failed.".to_string())),
        _ if !went_well => (GoalState::Paused, Some("Stopped.".to_string())),
        Some(GoalEnd::Paused(Some(rounds))) => (GoalState::Paused, Some(format!("Paused after {rounds} rounds without progress."))),
        Some(GoalEnd::Paused(None)) => (GoalState::Paused, Some("Grok Build paused it.".to_string())),
        Some(GoalEnd::Other(word)) => (GoalState::Stuck, Some(format!("Grok Build ended it: {}.", word.replace('_', " ")))),
        None => (GoalState::Paused, Some("The turn ended before it was met.".to_string())),
    };
    goal.state = state;
    goal.note = note;
    goal.secs = goal.secs.max(now_ms().saturating_sub(goal.since) / 1000);
}

/// A plan of Grok's, for the user to approve.
#[derive(Debug, Clone, PartialEq, Eq)]
struct PlanMade {
    title: String,
    text: String,
}

/// The title of the card a plan waits for its answer on.
const HAS_A_PLAN: &str = "Grok Build has a plan";

/// A plan without what its file begins with, its name and its steps between two lines of dashes.
fn plan_text(written: &str) -> String {
    let body = written.trim_start().strip_prefix("---\n").and_then(|rest| rest.split_once("\n---")).map_or(written, |(_, body)| body.trim_start_matches('-'));
    body.trim().to_string()
}

/// What Grok is told once a plan is approved that it ended its turn on.
const CARRY_OUT: &str = "Approved. Go ahead.";

/// The mode a plan made in `PLAN_MODE` is carried out in once approved. The picker says Plan
/// then, so it cannot say this as well: the plan's answer does. A plan Grok made in any other
/// mode is carried out in the mode it was made in.
const CARRIES_OUT: &str = USUAL_MODE;
const CARRIES_OUT_NOTE: &str = "Approved, Grok Build carries it out in Ask first.";

/// The card a plan waits for its answer on.
fn plan_card(id: String, plan: PlanMade, mode: Option<&str>) -> Item {
    Item::Approval {
        id,
        at: now_ms(),
        tool: "Plan".into(),
        title: plan.title,
        detail: plan.text,
        can_always: false,
        plan: true,
        always_label: None,
        always_note: None,
        note: (mode == Some(PLAN_MODE)).then(|| CARRIES_OUT_NOTE.into()),
        app: None,
        ask: None,
        state: ApprovalState::Pending,
    }
}

/// A plan that waits for its answer with Grok's turn over and its process gone, so the answer
/// starts the next run. Grok only ends a turn so when it could not ask about the plan in it.
#[derive(Debug)]
struct Planned {
    /// The plan's card in the thread, by the id of its item.
    approval: String,
    /// Grok's own id of the session the plan was made in.
    session: String,
    cwd: String,
    /// What the run that planned was started with.
    options: RunOptions,
}

/// Live runs, by thread id. A thread has at most one.
static RUNS: LazyLock<Mutex<HashMap<String, Run>>> = LazyLock::new(Default::default);

/// The plans that wait with no run, by thread id. Held only for a moment, and never while
/// asking for the thread itself.
static PLANS: LazyLock<Mutex<HashMap<String, Planned>>> = LazyLock::new(Default::default);

/// Runs whose place another run of the thread took while their turn was still under way. Each is
/// listened to until Grok says that the turn is over, by its own number.
static LEAVING: LazyLock<Mutex<HashMap<u64, Run>>> = LazyLock::new(Default::default);

static SERIAL: AtomicU64 = AtomicU64::new(1);

pub struct Run {
    /// Tells this run from a later one of the same thread.
    serial: u64,
    child: Option<Child>,
    /// Where lines for Grok go. `None` before the process is there, and once Ruddy has nothing more to say.
    input: Option<Box<dyn Write + Send>>,
    cwd: String,
    settings: Settings,
    opening: Opening,
    /// The first turn's messages, held until the session is ready for them.
    first: Option<Vec<Message>>,
    /// Grok's own id of the session, once it has one.
    session: Option<String>,
    /// The session is open. A copy made for a fork that never was is of no use, and is deleted.
    opened: bool,
    /// The session is read back with its history, which the thread has already.
    replays: bool,
    /// What the session is set to, as Grok last said.
    state: State,
    /// This Grok takes pictures in a prompt.
    images: bool,
    /// The model, the thinking level and the mode were asked for, whatever came of it.
    set_model: bool,
    set_effort: bool,
    set_mode: bool,
    /// A turn is with Grok, and not over.
    prompting: bool,
    /// The messages that started the turn, by their id.
    messages: Vec<String>,
    /// The id of the turn's prompt, until it is answered.
    last_prompt: Option<u64>,
    /// The turn's prompt is answered, with this error or this result. What is left of the turn
    /// are rounds of its goal, messages Grok has not taken yet, and how full the session is.
    ending: Option<(Option<String>, Value)>,
    /// What Grok is running now, by its own id of the prompt. A round of a goal is one, and so is
    /// a message that came just as the turn ended.
    running_prompt: Option<String>,
    /// How full the session is has to be asked: the prompt's answer does not say.
    recount: bool,
    /// Where the turn ended was asked. It ends once all that was asked about it is answered.
    placed: Placed,
    /// Messages that steer the turn and that Grok has not taken yet, by their id.
    steering: Vec<String>,
    /// Messages sent while something waits on the user's answer, each with its words. Grok would
    /// not take them then: they steer the turn once all is answered. Where the turn ends with a
    /// Deny, they start the next one.
    held: Vec<Message>,
    asked: HashMap<u64, Asked>,
    next_id: u64,
    /// What the user has not answered, by the id of its item in the thread.
    pending: HashMap<String, Pending>,
    /// The steps of this run, by Grok's id of each.
    calls: HashMap<String, Call>,
    /// The reply being streamed: its item in the thread, and its words.
    said: Option<(String, String)>,
    /// What the agent is thinking: its item in the thread, its words, and when it began.
    thinking: Option<(String, String, Instant)>,
    /// The thread shows a thought for the step Grok is on, or that there was one.
    thought: bool,
    /// What runs in the background, by Grok's id of each.
    background: HashMap<String, Left>,
    /// The turn is over, and the process stays for what runs in the background.
    waiting: bool,
    /// The turn under way is one Grok began itself, as something in the background had ended.
    waking: bool,
    /// How that turn ended, in Grok's word for it.
    woke_to: Option<String>,
    /// The user denied a step, and Grok has done nothing since: the turn may have ended there.
    denied: bool,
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
    /// What the turn under way is: one of Grok's own commands, or plain words.
    turn: Turn,
    /// Grok is at work on a goal in this session, whoever set it.
    goal_on: bool,
    /// How the goal of this turn ended, once it has.
    goal_end: Option<GoalEnd>,
    /// The thread's goal, in the user's words.
    goal: Option<String>,
    /// The goal is taken up again. Grok may know of none any more: it is set anew then.
    goal_resumes: bool,
    /// The turn's checklist in the thread, by the id of its item, once Grok has set one out.
    checklist: Option<String>,
    /// A plan Grok kept in this turn because it could not ask about it.
    plan: Option<PlanMade>,
    /// How full the conversation is, and how much the model can take, as far as Grok has said.
    context: u64,
    window: Option<u64>,
    /// What sets where the session compacts.
    ceiling: Ceiling,
    /// The user's picks for that, by model: Grok may move the session to another.
    picks: BTreeMap<String, u64>,
    /// The process was started to compact where the user picked.
    told_pick: bool,
    /// The conversation was compacted for the prompt that is next, so that it goes now.
    made_room: bool,
    /// The messages that wait for that.
    after_room: Option<Vec<Message>>,
}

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
            opened: false,
            replays: false,
            state: State::default(),
            images: false,
            set_model: false,
            set_effort: false,
            set_mode: false,
            prompting: false,
            messages: Vec::new(),
            last_prompt: None,
            ending: None,
            running_prompt: None,
            recount: false,
            placed: Placed::Not,
            steering: Vec::new(),
            held: Vec::new(),
            asked: HashMap::new(),
            next_id: 1,
            pending: HashMap::new(),
            calls: HashMap::new(),
            said: None,
            thinking: None,
            thought: false,
            background: HashMap::new(),
            waiting: false,
            waking: false,
            woke_to: None,
            denied: false,
            browser: None,
            browser_at: None,
            opening_pages: HashMap::new(),
            stopped: false,
            closing: false,
            settled: false,
            options,
            turn: Turn::Words,
            goal_on: false,
            goal_end: None,
            goal: None,
            goal_resumes: false,
            checklist: None,
            plan: None,
            context: 0,
            window: None,
            ceiling: Ceiling::default(),
            picks: BTreeMap::new(),
            told_pick: false,
            made_room: false,
            after_room: None,
        }
    }

    fn send(&mut self, value: &Value) -> Result<(), String> {
        let input = self.input.as_mut().ok_or("This run has already ended.")?;
        writeln!(input, "{value}").and_then(|()| input.flush()).map_err(|err| format!("Could not reach Grok Build: {err}"))
    }

    /// Asks Grok something, and returns the question's id. A question that cannot be
    /// sent is never answered, and the run ends when the process does.
    fn ask(&mut self, method: &str, params: Value, asked: Asked) -> Option<u64> {
        let id = self.next_id;
        self.next_id += 1;
        let question = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        self.send(&question).ok()?;
        self.asked.insert(id, asked);
        Some(id)
    }

    fn tell(&mut self, method: &str, params: Value) {
        let _ = self.send(&json!({ "jsonrpc": "2.0", "method": method, "params": params }));
    }

    fn reply(&mut self, request: &Value, result: Value) -> Result<(), String> {
        self.send(&json!({ "jsonrpc": "2.0", "id": request, "result": result }))
    }

    /// The process is there: its input is where the run's lines go, and the run says hello.
    fn begin(&mut self, child: Option<Child>, input: Box<dyn Write + Send>) {
        self.child = child;
        self.input = Some(input);
        self.ask("initialize", hello(), Asked::Hello);
    }

    /// Asks for the session: a new one, the one this run carries on, or a copy of one.
    fn open(&mut self) {
        match self.opening.clone() {
            Opening::New => self.open_with("session/new", None),
            Opening::Resume(session) => self.open_with("session/resume", Some(&session)),
            Opening::Fork(parent, upto) => {
                let mut params = json!({ "sourceSessionId": parent, "sourceCwd": self.cwd, "newCwd": self.cwd });
                if let Some(upto) = upto {
                    params["targetPromptIndex"] = json!(upto);
                }
                self.ask("_x.ai/session/fork", params, Asked::Copy);
            }
        }
    }

    fn open_with(&mut self, method: &str, session: Option<&str>) {
        // The browser is the session's for as long as this process lasts, so a session that is
        // carried on is given it again.
        let servers: Vec<Value> = self.browser.iter().map(|given| given.server.clone()).collect();
        let mut params = json!({ "cwd": self.cwd, "mcpServers": servers });
        if let Some(session) = session {
            params["sessionId"] = json!(session);
        }
        if let Some(meta) = self.settings.meta() {
            params["_meta"] = meta;
        }
        self.ask(method, params, Asked::Session);
    }

    /// Brings the session to the model, the thinking level and the mode that were picked, one
    /// at a time, and then sends the first turn. A model is set first: it has levels of its own.
    fn ready(&mut self) -> Vec<Effect> {
        let Some(session) = self.session.clone() else { return Vec::new() };
        let set = |option: &str, value: &str| json!({ "sessionId": session, "configId": option, "value": value });
        if let Some(model) = self.settings.model.clone().filter(|_| !self.set_model) {
            self.set_model = true;
            if self.state.model.as_deref() != Some(model.as_str()) {
                self.ask("session/set_config_option", set("model", &model), Asked::Set("model"));
                return Vec::new();
            }
        }
        if let Some(level) = self.settings.effort.clone().filter(|_| !self.set_effort) {
            self.set_effort = true;
            // A model without levels takes none: the picker offers none for it either.
            if self.state.levels.contains(&level) && self.state.level.as_deref() != Some(level.as_str()) {
                self.ask("session/set_config_option", set("reasoning_effort", &level), Asked::Set("thinking level"));
                return Vec::new();
            }
        }
        if !self.set_mode {
            self.set_mode = true;
            let mode = self.settings.session_mode();
            if self.state.mode.as_deref().unwrap_or(USUAL_MODE) != mode {
                self.ask("session/set_mode", json!({ "sessionId": session, "modeId": mode }), Asked::Set("mode"));
                return Vec::new();
            }
        }
        let Some(first) = self.first.take() else { return Vec::new() };
        self.ask("_x.ai/session/info", json!({ "sessionId": session }), Asked::Info);
        self.next_turn(first)
    }

    /// Starts a turn with these messages: at once, or, where the user had Grok compact sooner
    /// than the conversation is long by now, once it is known that Grok did or Ruddy had it do so.
    fn next_turn(&mut self, messages: Vec<Message>) -> Vec<Effect> {
        let command = messages.first().is_some_and(|message| message.text.trim_start().starts_with('/'));
        // How long a copy is, or a conversation something was taken out of, Ruddy does not know yet.
        let unknown = self.context == 0 && self.opening != Opening::New;
        let full = self.ceiling.pick.is_some_and(|pick| unknown || self.context >= pick);
        let made_room = std::mem::take(&mut self.made_room);
        if full && !command && !made_room {
            if let Some(session) = self.session.clone() {
                self.after_room = Some(messages);
                if self.ask("_x.ai/session/info", json!({ "sessionId": session }), Asked::Room).is_some() {
                    self.settled = false;
                    return Vec::new();
                }
                let messages = self.after_room.take().unwrap_or_default();
                return self.prompt(&messages);
            }
        }
        self.prompt(&messages)
    }

    /// How full the session is before a prompt that waits for room. On an API key Grok compacts
    /// by itself where it was told to (`context::GROK_PERCENT_ENV`). Signed in, its host does that,
    /// at a share of its own: there Ruddy asks for it with `/compact`, once, and then sends the prompt.
    fn makes_room(&mut self, info: &Value) -> Vec<Effect> {
        let mut effects = self.informed(info);
        let Some(messages) = self.after_room.take() else { return effects };
        let still_full = self.ceiling.pick.is_some_and(|pick| self.context >= pick);
        let by_itself = self.told_pick && info["context"]["autoCompactThresholdPercent"].as_u64().is_some();
        if let (true, false, Some(session)) = (still_full, by_itself, self.session.clone()) {
            let prompt = json!({ "sessionId": session, "prompt": [text_block("/compact")] });
            if self.ask("session/prompt", prompt, Asked::MakesRoom).is_some() {
                self.after_room = Some(messages);
                effects.push(change(false, |thread| thread.compacting = Some(now_ms())));
                return effects;
            }
        }
        effects.extend(self.prompt(&messages));
        effects
    }

    /// Sends a turn's messages. The agent has them from here on.
    fn prompt(&mut self, messages: &[Message]) -> Vec<Effect> {
        let Some(session) = self.session.clone() else { return Vec::new() };
        // Each turn sets out its own steps, and has its own plan.
        self.checklist = None;
        self.plan = None;
        self.said = None;
        self.goal_end = None;
        self.goal_resumes = false;
        self.thought = false;
        self.waiting = false;
        let ids: Vec<String> = messages.iter().map(|message| message.id.clone()).collect();
        let command = command_of(messages);
        // Thinking from before is over: the next turn's is its own.
        let mut effects = self.thought_over();
        // A goal that is not at work only has to be let go here. Grok takes a goal it has paused up
        // again with any message: `answered` has it leave one alone that the thread is not on.
        if let Some(own @ (Own::GoalEnds | Own::GoalPauses)) = &command {
            let ends = *own == Own::GoalEnds;
            self.settled = true;
            if ends {
                self.goal = None;
            }
            effects.extend([
                read_now(ids),
                change(true, move |thread| {
                    if ends {
                        thread.goal = None;
                    } else if let Some(goal) = thread.goal.as_mut().filter(|goal| goal.state == GoalState::Active) {
                        goal.state = GoalState::Paused;
                    }
                }),
                Effect::TurnEnded(Outcome::Completed),
            ]);
            return effects;
        }
        let prompt = match blocks(messages, self.images) {
            Ok(prompt) => prompt,
            Err(why) => return self.fail(why),
        };
        let Some(id) = self.ask("session/prompt", json!({ "sessionId": session, "prompt": prompt }), Asked::Prompt) else {
            return self.fail("The message could not be sent to Grok Build.".into());
        };
        self.last_prompt = Some(id);
        self.messages.clone_from(&ids);
        self.ending = None;
        self.recount = false;
        self.placed = Placed::Not;
        self.settled = false;
        self.prompting = true;
        self.denied = false;
        effects.push(read_now(ids));
        self.turn = match command {
            Some(Own::Goal(text)) => {
                self.goal = Some(text.clone());
                let options = self.options.clone();
                effects.push(change(true, move |thread| {
                    let since = now_ms();
                    thread.goal = Some(Goal { text, state: GoalState::Active, since, tokens: 0, secs: 0, note: None, options });
                }));
                Turn::Goal
            }
            Some(Own::GoalResumes) => {
                self.goal_resumes = true;
                effects.push(change(true, |thread| {
                    if let Some(goal) = thread.goal.as_mut() {
                        goal.state = GoalState::Active;
                        goal.note = None;
                    }
                }));
                Turn::Goal
            }
            Some(Own::Compact) => {
                effects.push(change(false, |thread| thread.compacting = Some(now_ms())));
                Turn::Compact
            }
            _ => Turn::Words,
        };
        effects
    }

    /// Hands a message to the turn under way, which it steers. False if there is no turn of the
    /// user's to steer: the message then waits in the thread, and starts the next turn.
    fn steer(&mut self, message: &Message) -> bool {
        // Once the prompt is answered only a goal's rounds are left to steer.
        let over = self.waking || self.ending.is_some() && !self.goal_goes_on();
        if self.session.is_none() || !self.prompting || over || self.settled || self.closing || self.input.is_none() {
            return false;
        }
        // A command is read only where a turn begins. It waits, and starts the next one.
        if message.text.trim_start().starts_with('/') || blocks(std::slice::from_ref(message), self.images).is_err() {
            return false;
        }
        // While something waits on the user, Grok does not take a message. It waits for the answer.
        if !self.pending.is_empty() || self.denied {
            self.held.push(Message { id: message.id.clone(), text: message.text.clone(), attachments: message.attachments.clone() });
            return true;
        }
        self.send_steer(message)
    }

    fn send_steer(&mut self, message: &Message) -> bool {
        let (Some(session), Ok(content)) = (self.session.clone(), blocks(std::slice::from_ref(message), self.images)) else { return false };
        let words: Vec<&str> = content.iter().filter_map(|block| block["text"].as_str()).collect();
        let mut params = json!({ "sessionId": session, "text": words.concat(), "interjectionId": message.id });
        if content.iter().any(|block| block["type"] != "text") {
            params["content"] = json!(content);
        }
        if self.ask("_x.ai/interject", params, Asked::Steer(message.id.clone())).is_none() {
            return false;
        }
        self.steering.push(message.id.clone());
        true
    }

    /// Sends what waited for the user's answers, once none is left to give.
    fn send_held(&mut self) {
        if self.session.is_none() || !self.pending.is_empty() || !self.prompting || self.settled || self.closing || self.input.is_none() {
            return;
        }
        for message in std::mem::take(&mut self.held) {
            self.send_steer(&message);
        }
    }

    /// The agent does something: a step the user denied did not end its turn, and the turn
    /// takes what waited.
    fn goes_on(&mut self) {
        if std::mem::take(&mut self.denied) {
            self.send_held();
        }
    }

    /// Whether Grok works on in rounds of its own on the goal this turn is about.
    fn goal_goes_on(&self) -> bool {
        self.goal_on && self.turn == Turn::Goal
    }

    /// The turn's prompt is answered. It says how full the session is, but for Grok's own commands.
    fn answered(&mut self, error: Option<String>, result: &Value) -> Vec<Effect> {
        if !self.prompting {
            return Vec::new();
        }
        self.last_prompt = None;
        let mut effects = Vec::new();
        match result["_meta"]["totalTokens"].as_u64().filter(|used| *used > 0) {
            Some(used) => effects.push(self.counts(used)),
            None => self.recount |= error.is_none(),
        }
        // What Grok was running is this prompt, unless it has gone on to something else since.
        let went_well = error.is_none() && result["stopReason"] == "end_turn";
        let mine = result["_meta"]["promptId"].as_str();
        // Grok's id of the turn: an undo finds it by that in Grok's record. An error names none.
        if let Some(turn) = mine.or(self.running_prompt.as_deref()).map(str::to_string) {
            let messages = std::mem::take(&mut self.messages);
            effects.push(change(false, move |thread| messages.iter().for_each(|message| thread.in_turn(message, &turn))));
        }
        if !went_well || mine.is_none() || self.running_prompt.as_deref() == mine {
            self.running_prompt = None;
        }
        if went_well && self.goal_resumes && !self.goal_on && self.goal_end.is_none() {
            self.goal_resumes = false;
            // Grok has no goal to take up in this session: it is set again.
            if let (Some(goal), Some(session)) = (self.goal.clone(), self.session.clone()) {
                let prompt = json!({ "sessionId": session, "prompt": [text_block(&format!("/goal {goal}"))] });
                if let Some(id) = self.ask("session/prompt", prompt, Asked::Prompt) {
                    self.last_prompt = Some(id);
                    return effects;
                }
            }
        }
        if went_well && self.goal_on && self.turn != Turn::Goal {
            // A goal the thread is not on came back to work with this message. It is paused again.
            if let Some(session) = self.session.clone() {
                self.ask("session/prompt", json!({ "sessionId": session, "prompt": [text_block("/goal pause")] }), Asked::Pause);
            }
        }
        // The rounds of a goal say nothing of how full the session is.
        self.recount |= went_well && self.goal_goes_on();
        self.ending = Some((error, result.clone()));
        effects.extend(self.wind_up());
        effects
    }

    /// Ends the turn, if its prompt is answered and nothing of it is left.
    fn wind_up(&mut self) -> Vec<Effect> {
        // A turn Grok began itself has no prompt of Ruddy's: it is over once nothing runs.
        if self.waking && self.ending.is_none() && self.running_prompt.is_none() {
            let reason = self.woke_to.take().unwrap_or_else(|| "end_turn".into());
            self.ending = Some((None, json!({ "stopReason": reason })));
            self.recount = true;
        }
        let Some((error, result)) = &self.ending else { return Vec::new() };
        let went_well = error.is_none() && result["stopReason"] == "end_turn" && !self.stopped;
        let waits = self.goal_goes_on() || self.running_prompt.is_some() || !self.steering.is_empty() || self.asked.values().any(|asked| matches!(asked, Asked::Pause));
        if went_well && waits {
            return Vec::new();
        }
        if let Some(session) = self.session.clone() {
            if went_well && std::mem::take(&mut self.recount) {
                self.ask("_x.ai/session/info", json!({ "sessionId": session }), Asked::Last);
            }
            // Grok does not say while a turn runs, and only its own record has every prompt.
            if self.placed == Placed::Not {
                self.placed = Placed::Asked;
                self.ask("_x.ai/rewind/points", json!({ "sessionId": session }), Asked::Points);
            }
        }
        if self.asked.values().any(|asked| matches!(asked, Asked::Last | Asked::Points)) {
            return Vec::new();
        }
        let Some((error, result)) = self.ending.take() else { return Vec::new() };
        self.turn_over(error, &result)
    }

    /// Grok begins a turn of its own, as something it left in the background has ended.
    fn wakes(&mut self) -> Vec<Effect> {
        self.waiting = false;
        self.waking = true;
        self.woke_to = None;
        self.prompting = true;
        self.settled = false;
        self.ending = None;
        self.recount = false;
        // It is no prompt of the session's: the turn before it stays the last one.
        self.placed = Placed::Asked;
        self.messages.clear();
        self.denied = false;
        self.thought = false;
        self.said = None;
        self.checklist = None;
        self.plan = None;
        self.goal_end = None;
        self.turn = Turn::Words;
        vec![change(true, |thread| {
            let now = now_ms();
            thread.items.push(Item::Woke { id: new_id(), at: now });
            if thread.status == Status::Idle {
                thread.status = Status::Working;
            }
            // A thread Ruddy asked for is at work again, and reports again once this turn is over.
            if let Some(asked) = thread.asked.as_mut() {
                asked.since = now;
            }
            thread.last_active_at = now;
        })]
    }

    /// Takes a turn's messages into the process that waits for what it left in the background: a
    /// new one would end that. None where it cannot: another mode is said as the process starts.
    fn takes_up(&mut self, session: &str, settings: Settings, options: &RunOptions, ceiling: Ceiling, messages: &[Message]) -> Option<Vec<Effect>> {
        let gone = self.child.is_some() && !self.running();
        if !self.waiting || self.stopped || self.closing || gone || self.session.as_deref() != Some(session) || self.settings.mode != settings.mode {
            return None;
        }
        // What it was told as it started was the pick from then.
        self.told_pick &= self.ceiling.pick == ceiling.pick;
        self.ceiling.pick = ceiling.pick;
        self.settings = settings;
        self.options = options.clone();
        (self.set_model, self.set_effort) = (false, false);
        self.waiting = false;
        self.settled = false;
        self.first = Some(messages.iter().map(|message| Message { id: message.id.clone(), text: message.text.clone(), attachments: message.attachments.clone() }).collect());
        Some(self.ready())
    }

    /// The turn is over.
    fn turn_over(&mut self, answer: Option<String>, result: &Value) -> Vec<Effect> {
        if !self.prompting {
            return Vec::new();
        }
        self.prompting = false;
        self.settled = true;
        self.waking = false;
        self.running_prompt = None;
        // What a helper in the background still asks can be answered no more: it is told so, and goes on.
        for (_, pending) in std::mem::take(&mut self.pending) {
            if !self.background.is_empty() {
                let _ = self.reply(&pending.request, pending.unanswered());
            }
        }
        // What waited for an answer was never sent, nor was what Grok has not taken: both start the next turn.
        self.held.clear();
        self.steering.clear();
        let mut effects = self.thought_over();
        effects.extend(self.cut_short());
        let denied = self.denied || result["_meta"]["cancellationCategory"] == "PermissionRejected";
        let (outcome, note) = match answer {
            Some(error) => (Outcome::Failed(why(&error)), None),
            None => match result["stopReason"].as_str() {
                Some("cancelled") if denied && !self.stopped => (Outcome::Completed, Some(ENDED_THERE)),
                Some("cancelled") => (Outcome::Interrupted, None),
                Some("max_tokens") => (Outcome::Completed, Some("The reply was cut short: it reached the model’s limit.")),
                Some("max_turn_requests") => (Outcome::Completed, Some("Grok Build stopped: the turn had taken as many steps as it allows.")),
                Some("refusal") => (Outcome::Completed, Some("The model declined to go on.")),
                _ => (Outcome::Completed, None),
            },
        };
        if let Some(note) = note {
            effects.push(change(false, move |thread| thread.notice(note)));
        }
        effects.push(Effect::TurnEnded(outcome));
        effects
    }

    /// Commands that were still going as the turn ended: Grok says nothing more of them, so what
    /// they had printed is kept as it was.
    fn cut_short(&mut self) -> Vec<Effect> {
        let mut effects = Vec::new();
        for call in self.calls.values_mut().filter(|call| !call.over && is_command(&call.tool)) {
            call.over = true;
            if let Some(step) = call.item.clone() {
                let printed = outputs::Printed { output: std::mem::take(&mut call.so_far), code: None, ms: None, stopped: true };
                effects.push(Effect::Output { step, printed });
            }
        }
        effects
    }

    /// Asks Grok to stop the running turn. False if there is none it could stop.
    fn cancel(&mut self) -> bool {
        let Some(session) = self.session.clone().filter(|_| self.prompting && self.input.is_some()) else {
            return false;
        };
        self.tell("session/cancel", json!({ "sessionId": session }));
        // Between two rounds of a goal nothing runs that could be cancelled: the goal is paused.
        if self.ending.is_some() && self.goal_goes_on() {
            self.ask("session/prompt", json!({ "sessionId": session, "prompt": [text_block("/goal pause")] }), Asked::Pause);
        }
        // What waited for an answer is not sent: it stays in the thread, marked so.
        self.held.clear();
        // What Grok was waiting on is answered too, as the protocol asks.
        for (_, pending) in std::mem::take(&mut self.pending) {
            let _ = self.reply(&pending.request, pending.unanswered());
        }
        true
    }

    /// The copy that was made for a fork, if it was never opened: no thread has it.
    fn unused_copy(&mut self) -> Option<String> {
        if self.opened || !matches!(self.opening, Opening::Fork(..)) {
            return None;
        }
        self.session.take()
    }

    /// Nothing more is asked of Grok: its input is closed, and the process goes.
    fn close(&mut self) {
        // What it still waits on is answered, as it may not go before it is.
        for (_, pending) in std::mem::take(&mut self.pending) {
            let _ = self.reply(&pending.request, pending.unanswered());
        }
        self.closing = true;
        self.input = None;
    }

    /// Whether its process is still there.
    fn running(&mut self) -> bool {
        self.child.as_mut().is_some_and(|child| matches!(child.try_wait(), Ok(None)))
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
        self.ending = None;
        self.held.clear();
        self.steering.clear();
        vec![Effect::TurnEnded(Outcome::Failed(why))]
    }

    /// Takes one message from Grok and says what it means for the thread.
    fn on_message(&mut self, message: &Value) -> Vec<Effect> {
        let asks = !message["id"].is_null();
        match message["method"].as_str() {
            Some(method) if asks => self.on_request(method, &message["id"], &message["params"]),
            Some(method) => self.on_note(method, &message["params"]),
            None if asks => self.on_answer(message),
            None => Vec::new(),
        }
    }

    /// Grok answered something Ruddy asked.
    fn on_answer(&mut self, message: &Value) -> Vec<Effect> {
        let Some(id) = message["id"].as_u64() else { return Vec::new() };
        let Some(asked) = self.asked.remove(&id) else { return Vec::new() };
        let error = message.get("error").filter(|error| !error.is_null()).map(error_text);
        let result = &message["result"];
        match (asked, error) {
            (Asked::Hello, None) => {
                if result["protocolVersion"].as_u64().is_some_and(|version| version != PROTOCOL) {
                    return self.fail("This Grok Build speaks a newer protocol than Ruddy knows.".into());
                }
                self.images = result["agentCapabilities"]["promptCapabilities"]["image"] == true;
                if wants_key(result) {
                    self.ask("authenticate", json!({ "methodId": KEY_METHOD }), Asked::Key);
                } else {
                    self.open();
                }
                Vec::new()
            }
            (Asked::Hello, Some(error)) => self.fail(format!("Grok Build did not start: {}", why(&error))),
            (Asked::Key, None) => {
                self.open();
                Vec::new()
            }
            (Asked::Key, Some(error)) => self.fail(format!("Grok Build would not take the API key: {}", why(&error))),
            (Asked::Copy, None) => match result["newSessionId"].as_str().map(str::to_string) {
                // The copy is this process's until it goes, so it is also worked in here.
                Some(copy) => {
                    self.open_with("session/resume", Some(&copy));
                    self.session = Some(copy);
                    Vec::new()
                }
                None => self.fail("Grok Build did not say which session it copied to.".into()),
            },
            (Asked::Copy, Some(error)) => self.fail(format!("Grok Build could not copy the conversation: {}", why(&error))),
            (Asked::Session, None) => self.opened(result),
            (Asked::Session, Some(error)) => {
                // A session whose process was ended in a turn is not resumed while Grok takes it
                // to be at work. Read back with its history, it is.
                if let (Opening::Resume(session), false, true) = (self.opening.clone(), self.replays, error.contains(ONLY_IDLE)) {
                    self.replays = true;
                    self.open_with("session/load", Some(&session));
                    return Vec::new();
                }
                let mut effects = Vec::new();
                if matches!(self.opening, Opening::Resume(_)) && phone::held(&error) && phone::on(&self.cwd) {
                    let pending: Vec<String> = self.first.iter().flatten().map(|message| message.id.clone()).collect();
                    effects.push(change(false, move |thread| phone::not_taken(thread, &pending)));
                    effects.extend(self.fail(phone::OPEN_ELSEWHERE.into()));
                    return effects;
                }
                if matches!(self.opening, Opening::Resume(_)) && session_gone(&error) {
                    effects.push(change(true, |thread| thread.marks.session_lost = true));
                }
                effects.extend(self.fail(match &self.opening {
                    Opening::New => format!("Grok Build could not start: {}", why(&error)),
                    Opening::Resume(_) => format!("Grok Build could not carry on this conversation: {}", why(&error)),
                    Opening::Fork(..) => format!("Grok Build could not copy the conversation: {}", why(&error)),
                }));
                effects
            }
            (Asked::Set(what), None) => {
                if what == "mode" {
                    self.state.mode = Some(self.settings.session_mode().to_string());
                }
                let mut effects = self.now_set(&result["configOptions"]);
                effects.extend(self.ready());
                effects
            }
            (Asked::Set(what), Some(error)) => self.fail(format!("Grok Build would not take the {what} that was picked: {}", why(&error))),
            (Asked::Info, None) => self.informed(unwrapped(result)),
            (Asked::Info | Asked::Pause, Some(_)) => self.wind_up(),
            (Asked::Room, answer) => {
                let info = if answer.is_none() { unwrapped(result).clone() } else { Value::Null };
                self.makes_room(&info)
            }
            // Made room or not, the prompt goes: how full the conversation is now comes with its answer.
            (Asked::MakesRoom, answer) => {
                let mut effects = vec![change(false, |thread| thread.compacting = None)];
                if let Some(said) = answer {
                    let said = format!("The conversation could not be compacted: {}", first_line(&why(&said), 300));
                    effects.push(change(false, move |thread| thread.notice(said)));
                }
                self.made_room = true;
                let messages = self.after_room.take().unwrap_or_default();
                if !self.stopped && !messages.is_empty() {
                    effects.extend(self.next_turn(messages));
                }
                effects
            }
            (Asked::Last, answer) => {
                let mut effects = if answer.is_none() { self.informed(unwrapped(result)) } else { Vec::new() };
                effects.extend(self.wind_up());
                effects
            }
            (Asked::Points, answer) => {
                let mut effects = Vec::new();
                match answer {
                    None => effects.extend(points_in(result).last().map(|last| {
                        let ended = place(last.index, &last.message);
                        change(true, move |thread| thread.leaf = Some(ended))
                    })),
                    // It has begun something else since, and is asked once that is over. Otherwise
                    // the thread keeps the last place it knows, which a fork can still be cut at.
                    Some(_) if self.running_prompt.is_some() => self.placed = Placed::Not,
                    Some(_) => {}
                }
                effects.extend(self.wind_up());
                effects
            }
            // Grok has said so itself by now, unless it knows nothing of it any more.
            (Asked::Kill(task), None) => self.task_over(&task, BackgroundState::Stopped),
            (Asked::Kill(_), Some(error)) => {
                let said = first_line(&why(&error), 300);
                vec![change(true, move |thread| thread.notice(said))]
            }
            (Asked::Other, _) => Vec::new(),
            (Asked::Told(waits), answer) => {
                let _ = waits.send(answer.map_or_else(|| Ok(result.clone()), Err));
                Vec::new()
            }
            (Asked::Prompt, answer) if self.last_prompt == Some(id) => self.answered(answer, result),
            (Asked::Prompt, _) => Vec::new(),
            (Asked::Steer(message), answer) => {
                self.steering.retain(|sent| *sent != message);
                let mut effects = match answer {
                    None => {
                        // What it says from here on is another reply, after the message.
                        self.said = None;
                        vec![steered_now(message)]
                    }
                    // It waits in the thread, and starts the next turn.
                    Some(said) => {
                        let said = first_line(&why(&said), 300).to_string();
                        vec![change(false, move |thread| thread.notice(said))]
                    }
                };
                effects.extend(self.wind_up());
                effects
            }
            (Asked::Pause, None) => self.wind_up(),
        }
    }

    /// The session is there.
    fn opened(&mut self, result: &Value) -> Vec<Effect> {
        let session = match &self.opening {
            Opening::Resume(session) => Some(session.clone()),
            Opening::Fork(..) => self.session.clone(),
            Opening::New => result["sessionId"].as_str().map(str::to_string),
        };
        let Some(session) = session else {
            return self.fail("Grok Build did not say which session it opened.".into());
        };
        self.session = Some(session.clone());
        self.opened = true;
        self.replays = false;
        // What the history said while it was read back is in the thread already.
        self.said = None;
        self.thinking = None;
        self.calls.clear();
        self.running_prompt = None;
        self.state.mode = result["modes"]["currentModeId"].as_str().map(str::to_string);
        self.state.model = result["models"]["currentModelId"].as_str().map(str::to_string);
        let mut effects = vec![change(true, move |thread| thread.session_id = Some(session))];
        effects.extend(self.models_are(&result["models"]));
        effects.extend(self.now_set(&result["configOptions"]));
        // A new session opens on Grok's own default, before anything picked is set.
        if let (Opening::New, Some(model)) = (&self.opening, self.state.model.clone()) {
            *OWN_DEFAULT.lock().unwrap_or_else(|err| err.into_inner()) = Some((model, self.state.level.clone()));
        }
        effects.extend(self.ready());
        effects
    }

    /// The model as the picker names it: the plain one, where its fast variant runs.
    fn shown_model(&self, model: &str) -> String {
        let fast = self.settings.model.as_deref() == Some(model) && self.options.model.as_deref() != Some(model);
        fast.then(|| self.options.model.clone()).flatten().unwrap_or_else(|| model.to_string())
    }

    /// Takes what the session is set to now into the thread, and keeps the model's levels for the picker.
    fn now_set(&mut self, options: &Value) -> Vec<Effect> {
        self.state.read(options);
        let Some(model) = self.state.model.clone() else { return Vec::new() };
        if options.is_array() {
            let thinks = !self.state.levels.is_empty();
            keep_noted(vec![Noted { id: model.clone(), levels: self.state.levels.clone(), thinks, ..Default::default() }]);
        }
        let shown = self.shown_model(&model);
        let window = window_of(&model).or(self.window);
        self.window = window;
        let ceiling = self.ceiling;
        vec![change(true, move |thread| {
            thread.model = Some(shown);
            if thread.tokens.is_some() || window.is_some() {
                place_ceiling(thread, window, ceiling);
            }
        })]
    }

    /// The models Grok tells of: how much the session's own can take is the thread's window.
    fn models_are(&mut self, said: &Value) -> Vec<Effect> {
        let models = noted_in(said);
        let now = self.state.model.as_deref().or(said["currentModelId"].as_str());
        let window = now.and_then(|now| models.iter().find(|model| model.id == now)).and_then(|model| model.window);
        keep_noted(models);
        let Some(window) = window else { return Vec::new() };
        self.window = Some(window);
        let ceiling = self.ceiling;
        vec![change(false, move |thread| place_ceiling(thread, Some(window), ceiling))]
    }

    /// How full the conversation is now.
    fn counts(&mut self, used: u64) -> Effect {
        self.context = used;
        let (window, ceiling) = (self.window, self.ceiling);
        change(false, move |thread| {
            thread.tokens.get_or_insert_with(Tokens::default).context = used;
            place_ceiling(thread, window, ceiling);
        })
    }

    /// What `_x.ai/session/info` says: how full the session is, of how much, and, where this
    /// process compacts it and not Grok's host, at which share of that.
    fn informed(&mut self, info: &Value) -> Vec<Effect> {
        let context = &info["context"];
        if let Some(session) = &self.session {
            keep_filled(session, context);
        }
        if let Some(window) = context["total"].as_u64().filter(|window| *window > 0) {
            self.window = Some(window);
        }
        if let Some(percent) = context["autoCompactThresholdPercent"].as_u64().filter(|percent| (1..=100).contains(percent) && !self.told_pick) {
            self.ceiling.percent = Some(percent);
        }
        match context["used"].as_u64().filter(|used| *used > 0) {
            Some(used) => vec![self.counts(used)],
            None => Vec::new(),
        }
    }

    /// Grok tells Ruddy something: what the agent said, or a step it took.
    fn on_note(&mut self, method: &str, params: &Value) -> Vec<Effect> {
        // Only the session Ruddy asked for is shown.
        if let (Some(mine), Some(theirs)) = (&self.session, params["sessionId"].as_str()) {
            if mine != theirs {
                return Vec::new();
            }
        }
        match method.trim_start_matches('_') {
            "session/update" => self.on_update(&params["update"]),
            "x.ai/session_notification" => self.on_own_update(&params["update"]),
            // These come by themselves as well as among the others.
            "x.ai/task_backgrounded" | "x.ai/task_completed" => {
                let mut update = if params["update"].is_object() { params["update"].clone() } else { params.clone() };
                update["sessionUpdate"] = json!(method.trim_start_matches('_').trim_start_matches("x.ai/"));
                self.on_own_update(&update)
            }
            "x.ai/models/update" => self.models_are(params),
            "x.ai/agent_host/goal" => self.on_goal(params),
            "x.ai/queue/changed" => {
                // Of the prompt that is answered, this is only late.
                let answered = self.ending.as_ref().and_then(|(_, result)| result["_meta"]["promptId"].as_str());
                self.running_prompt = params["runningPromptId"].as_str().filter(|id| Some(*id) != answered).map(str::to_string);
                // Ruddy has given it nothing to do.
                if self.waiting && !self.stopped && self.running_prompt.is_some() {
                    return self.wakes();
                }
                self.wind_up()
            }
            _ => Vec::new(),
        }
    }

    fn on_update(&mut self, update: &Value) -> Vec<Effect> {
        if update["sessionUpdate"] == "available_commands_update" {
            let listed = &update["availableCommands"];
            keep_commands(&shared_commands(&self.cwd, listed));
            return if keep_project_commands(&self.cwd, listed) { vec![Effect::CommandsKept] } else { Vec::new() };
        }
        // A session that is read back tells its history first, which the thread has.
        if self.session.is_none() || self.replays {
            return Vec::new();
        }
        let words = || update["content"]["text"].as_str().filter(|_| update["content"]["type"] == "text");
        match update["sessionUpdate"].as_str() {
            // Between two turns the agent says nothing: these are notes of Grok's own window.
            Some("agent_message_chunk" | "agent_thought_chunk" | "tool_call" | "plan") if self.waiting => Vec::new(),
            // The reply, a piece at a time.
            Some("agent_message_chunk") => {
                let Some(more) = words() else { return Vec::new() };
                // Grok's own words about a goal it takes up or leaves: the goal's strip says it.
                let own = update["_meta"]["hostTurn"] == true;
                if own && (self.ending.is_some() || self.goal_resumes && self.goal.is_some()) {
                    return Vec::new();
                }
                self.goes_on();
                let mut effects = self.thought_over();
                effects.extend(self.says(more));
                effects
            }
            // What the agent thinks, a piece at a time.
            Some("agent_thought_chunk") => {
                let Some(more) = words() else { return Vec::new() };
                self.goes_on();
                self.thinks(more)
            }
            Some("tool_call") => {
                self.goes_on();
                let mut effects = self.thought_over();
                effects.extend(self.step_started(update));
                effects
            }
            Some("tool_call_update") => self.step_changed(update, None),
            // The checklist as it stands now.
            Some("plan") => self.steps_are(&update["entries"]),
            Some("current_mode_update") => {
                self.state.mode = update["currentModeId"].as_str().map(str::to_string);
                Vec::new()
            }
            // Grok changed the session's settings itself, as when it moves to another model.
            Some("config_option_update") => self.now_set(&update["configOptions"]),
            // `session_info_update` names the session. Ruddy names a thread by its first message,
            // and the user may have named it since, so its name stays.
            _ => Vec::new(),
        }
    }

    /// What Grok tells of beside the protocol's own updates.
    fn on_own_update(&mut self, update: &Value) -> Vec<Effect> {
        if self.session.is_none() || self.replays {
            return Vec::new();
        }
        match update["sessionUpdate"].as_str() {
            Some("auto_compact_started") => {
                let mut effects = self.thought_over();
                if let Some(window) = update["context_window"].as_u64().filter(|window| *window > 0) {
                    self.window = Some(window);
                }
                effects.extend(update["tokens_used"].as_u64().filter(|used| *used > 0).map(|used| self.counts(used)));
                effects.push(change(true, |thread| {
                    thread.compacting.get_or_insert_with(now_ms);
                }));
                effects
            }
            Some("auto_compact_completed") => {
                let (before, after) = (update["tokens_before"].as_u64(), update["tokens_after"].as_u64().filter(|after| *after > 0));
                // Grok often names the same number twice. What is left is asked as the turn ends, or comes with its answer.
                self.recount = true;
                self.said = None;
                let mut effects = vec![change(true, move |thread| {
                    let before = before.filter(|before| *before > 0).or(thread.tokens.as_ref().map(|count| count.context));
                    thread.compacting = None;
                    thread.notice(crate::context::compacted_from(before));
                })];
                effects.extend(after.filter(|after| before.is_none_or(|before| *after < before)).map(|after| self.counts(after)));
                effects
            }
            Some("auto_compact_failed") => {
                let why = ["reason", "error", "message"].iter().find_map(|key| update[*key].as_str()).map(|why| first_line(why, 300).to_string());
                vec![change(true, move |thread| {
                    thread.compacting = None;
                    thread.notice(match why {
                        Some(why) => format!("The conversation could not be compacted: {why}"),
                        None => "The conversation could not be compacted.".to_string(),
                    });
                })]
            }
            Some("auto_compact_cancelled") => vec![change(true, |thread| thread.compacting = None)],
            // A plan it could not ask about: the user is asked once the turn is over.
            Some("plan_kept") => {
                let text = plan_text(update["content"].as_str().unwrap_or_default());
                if !text.is_empty() {
                    self.plan = Some(PlanMade { title: HAS_A_PLAN.into(), text });
                }
                Vec::new()
            }
            Some("goal_updated") => {
                let (tokens, ms) = (update["tokens_used"].as_u64(), update["elapsed_ms"].as_u64());
                self.goal_counts(tokens, ms)
            }
            Some("turn_completed") => {
                // The turn under way, or a round of a goal, which has a name of its own here. What
                // the next round thinks and says is its own.
                let mut effects = self.thought_over();
                self.said = None;
                self.running_prompt = None;
                self.woke_to = update["stop_reason"].as_str().map(str::to_string);
                if self.ending.is_some() {
                    // It went on after the prompt's answer, which said how full the session was by then.
                    self.recount = true;
                }
                if update["stop_reason"] == "cancelled" && self.goal_goes_on() && self.stopped {
                    self.goal_on = false;
                }
                effects.extend(self.wind_up());
                effects
            }
            // The model thought before it went on. Where none of that was shown, the thread says so.
            Some("reasoning_completed") => {
                if !self.prompting || std::mem::replace(&mut self.thought, true) {
                    return Vec::new();
                }
                vec![change(true, |thread| {
                    let ms = thought_ms(thread);
                    show_thought(thread, new_id(), String::new(), ms, true);
                })]
            }
            Some(how @ ("model_changed" | "model_auto_switched")) => self.moved_to(update, how == "model_auto_switched"),
            Some("task_backgrounded") => {
                let what = ["description", "summary"].iter().find_map(|key| update[*key].as_str()).unwrap_or_default();
                let command = update["command"].as_str().filter(|command| !command.trim().is_empty());
                self.left(text_of(update, &["task_id", "taskId"]), what, command)
            }
            Some("task_completed") => {
                let task = ["task_snapshot", "taskSnapshot"].iter().map(|key| &update[*key]).find(|task| task.is_object()).unwrap_or(update);
                let ended = if task["explicitly_killed"] == true || task["signal"].is_string() {
                    BackgroundState::Stopped
                } else if task["exit_code"].as_i64().is_some_and(|code| code != 0) {
                    BackgroundState::Failed
                } else {
                    BackgroundState::Done
                };
                self.task_over(text_of(task, &["task_id", "taskId"]), ended)
            }
            // A helper works on while the turn that gave it its work goes on, or is over. One a
            // helper has asked itself is that one's.
            Some("subagent_spawned") if update["parent_session_id"].as_str().is_none_or(|parent| self.session.as_deref() == Some(parent)) => {
                let what = update["description"].as_str().unwrap_or_default();
                self.left(text_of(update, &["subagent_id", "subagentId"]), what, None)
            }
            Some("subagent_finished") => {
                let ended = match update["status"].as_str() {
                    Some("completed" | "success") => BackgroundState::Done,
                    Some("cancelled" | "killed") => BackgroundState::Stopped,
                    _ => BackgroundState::Failed,
                };
                self.task_over(text_of(update, &["subagent_id", "subagentId"]), ended)
            }
            // Something it asked was settled without the user.
            Some("interaction_resolved") => self.withdrawn(update["tool_call_id"].as_str().unwrap_or_default()),
            Some("image_dropped") => {
                let notes: Vec<String> = update["notes"].as_array().into_iter().flatten().filter_map(|note| note.as_str()).map(|note| first_line(note, 300).to_string()).collect();
                if notes.is_empty() {
                    return Vec::new();
                }
                vec![change(true, move |thread| thread.notice(notes.join("\n")))]
            }
            _ => Vec::new(),
        }
    }

    /// Grok moved the session to another model or thinking level: the user's other client did, or,
    /// `by_itself`, Grok where the one it was on could not go on.
    fn moved_to(&mut self, update: &Value, by_itself: bool) -> Vec<Effect> {
        let model = text_of(update, &["new_model_id", "newModelId", "model_id", "modelId"]);
        if !plain(model) {
            return Vec::new();
        }
        if let Some(level) = update["reasoning_effort"].as_str().filter(|level| LEVELS.contains(level)) {
            self.state.level = Some(level.to_string());
        }
        // Where Ruddy asked for it, the answer to that says what the session is on.
        let asked = self.asked.values().any(|asked| matches!(asked, Asked::Set("model")));
        if asked || self.state.model.as_deref() == Some(model) {
            return Vec::new();
        }
        self.state.model = Some(model.to_string());
        let about = noted().into_iter().find(|known| known.id == model).unwrap_or_default();
        self.state.levels = about.levels;
        self.window = ["context_window", "contextWindow"].iter().find_map(|key| update[*key].as_u64()).filter(|window| *window > 0).or(about.window).or(self.window);
        let shown = self.shown_model(model);
        // Where the user had Grok compact is a pick for each model. The process was told of the other's.
        self.ceiling = Ceiling { pick: self.picks.get(&shown).copied(), percent: crate::context::grok_config_percent(Some(&shown)) };
        self.told_pick = false;
        self.recount = true;
        let (window, ceiling) = (self.window, self.ceiling);
        let said = by_itself.then(|| format!("{NAME} switched to {}.", about.name.unwrap_or_else(|| pretty(&shown))));
        vec![change(true, move |thread| {
            thread.model = Some(shown);
            if thread.tokens.is_some() || window.is_some() {
                place_ceiling(thread, window, ceiling);
            }
            if let Some(said) = said {
                thread.notice(said);
            }
        })]
    }

    /// Something goes on in the background from here on. The thread shows it once the turn is over.
    fn left(&mut self, task: &str, what: &str, command: Option<&str>) -> Vec<Effect> {
        if !task.is_empty() {
            let left = || Left { what: first_line(what, 300), command: command.map(str::to_string), since: now_ms() };
            self.background.entry(task.to_string()).or_insert_with(left);
        }
        Vec::new()
    }

    /// Something that ran in the background has ended. Grok tells the agent in a turn it begins
    /// itself. Should none begin, its input is closed, and it goes.
    fn task_over(&mut self, task: &str, ended: BackgroundState) -> Vec<Effect> {
        if self.background.remove(task).is_none() {
            return Vec::new();
        }
        let task = task.to_string();
        let mut effects = vec![change(true, move |thread| thread.background_ended(&task, ended, now_ms()))];
        if self.waiting && self.background.is_empty() {
            effects.push(Effect::Quiet);
        }
        effects
    }

    /// Puts what the turn left running in the background in the thread, the longest running first.
    fn show_left(&self, thread: &mut Thread) {
        let mut left: Vec<(&String, &Left)> = self.background.iter().filter(|(task, _)| !thread.has_background(task)).collect();
        left.sort_by_key(|(_, left)| left.since);
        for (task, left) in left {
            let what = match left.what.as_str() {
                "" if left.command.is_some() => "A command",
                "" => "A helper",
                what => what,
            };
            thread.items.push(Item::Background {
                id: new_id(),
                at: now_ms(),
                task: task.clone(),
                what: what.to_string(),
                command: left.command.clone(),
                since: left.since,
                state: BackgroundState::Running,
                ended_at: None,
            });
        }
    }

    /// Where the goal Grok has in this session stands: `{"goal": {"status", "workedMs",
    /// "tokensUsed"}, "ended": {"end", "autoPausedAfter"}}`. Without `workedMs` Grok was only told
    /// of it, and has not taken it up yet.
    fn on_goal(&mut self, params: &Value) -> Vec<Effect> {
        let goal = &params["goal"];
        let status = goal["status"].as_str().unwrap_or_default();
        self.goal_on = status == "active" && !goal["workedMs"].is_null();
        let ended = &params["ended"];
        if self.goal_on {
            self.goal_end = None;
        } else if let Some(end) = ended["end"].as_str().or(ended.is_object().then_some(status)) {
            self.goal_end = Some(match end {
                "complete" | "completed" => GoalEnd::Met,
                "paused" | "user_paused" => GoalEnd::Paused(ended["autoPausedAfter"].as_u64()),
                other => GoalEnd::Other(other.to_string()),
            });
        }
        let mut effects = self.goal_counts(goal["tokensUsed"].as_u64(), goal["workedMs"].as_u64());
        effects.extend(self.wind_up());
        effects
    }

    /// What the thread's goal has taken so far.
    fn goal_counts(&self, tokens: Option<u64>, ms: Option<u64>) -> Vec<Effect> {
        if self.turn != Turn::Goal || !self.prompting || (tokens.is_none() && ms.is_none()) {
            return Vec::new();
        }
        vec![change(false, move |thread| {
            if let Some(goal) = thread.goal.as_mut() {
                goal.tokens = tokens.unwrap_or(goal.tokens);
                goal.secs = ms.map_or(goal.secs, |ms| ms / 1000);
            }
        })]
    }

    /// The agent's thinking, a piece at a time.
    fn thinks(&mut self, more: &str) -> Vec<Effect> {
        if !more.trim().is_empty() {
            self.said = None;
        }
        let (item, words, began) = self.thinking.get_or_insert_with(|| (new_id(), String::new(), Instant::now()));
        words.push_str(more);
        let shown = thought(item.clone(), words, *began);
        self.thought |= shown.is_some();
        shown.into_iter().collect()
    }

    /// The agent says or does something, or the turn is over: what it was thinking is done,
    /// with how long it took. Thinking after this is a thought of its own.
    fn thought_over(&mut self) -> Vec<Effect> {
        self.thinking.take().and_then(|(item, words, began)| thought(item, &words, began)).into_iter().collect()
    }

    /// Words of the agent's. They are one reply until it thinks or takes a step.
    fn says(&mut self, more: &str) -> Vec<Effect> {
        let (item, words) = self.said.get_or_insert_with(|| (new_id(), String::new()));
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

    fn step_started(&mut self, update: &Value) -> Vec<Effect> {
        let Some(id) = update["toolCallId"].as_str().filter(|id| !id.is_empty()).map(str::to_string) else { return Vec::new() };
        // A step that is still going is being told about again.
        if self.calls.contains_key(&id) {
            return self.step_changed(update, None);
        }
        self.said = None;
        self.thought = false;
        let (tool, input) = tool_of(update);
        // The checklist, a question, a plan and a goal are no steps: each has a place of its own.
        if ELSEWHERE.contains(&tool.as_str()) {
            self.calls.insert(id, Call { item: None, tool, input, over: false, so_far: String::new() });
            return Vec::new();
        }
        let item = new_id();
        if let Some(to) = browser::action(&tool).and_then(|action| browser::opens(action, &input)) {
            let before = self.browser_at.replace(to);
            self.opening_pages.insert(id.clone(), before);
        }
        let step = step(&tool, &input, update, &self.cwd, self.browser_at.as_deref());
        let run = command_in(&tool, &input).map(Ran::new);
        self.calls.insert(id, Call { item: Some(item.clone()), tool, input, over: false, so_far: String::new() });
        // A step first reported when it is over goes into the thread in its final state.
        let mut state = ToolState::Running;
        let mut effects = self.step_changed(update, Some(&mut state));
        effects.insert(
            0,
            change(false, move |thread| {
                thread.items.push(Item::Tool {
                    id: item,
                    at: now_ms(),
                    name: step.name,
                    summary: step.summary,
                    state,
                    pictures: Vec::new(),
                    sent_files: None,
                    page: step.page,
                    app: None,
                    run,
                    marks: None,
                });
                thread.last_active_at = now_ms();
            }),
        );
        effects
    }

    fn step_changed(&mut self, update: &Value, initial: Option<&mut ToolState>) -> Vec<Effect> {
        let Some(id) = update["toolCallId"].as_str() else { return Vec::new() };
        let Some(call) = self.calls.get_mut(id).filter(|call| !call.over) else { return Vec::new() };
        let mut state = match update["status"].as_str() {
            Some("completed") => ToolState::Ok,
            Some("failed") => ToolState::Error,
            _ => {
                if let Some(so_far) = update["rawOutput"]["output_for_prompt"].as_str().filter(|_| is_command(&call.tool)) {
                    call.so_far = so_far.to_string();
                }
                // Some tools are named first, and say what they were given only now.
                let (tool, input) = tool_of(update);
                let bare = call.input.as_object().is_none_or(|known| known.is_empty()) && input.as_object().is_some_and(|given| !given.is_empty());
                if let (true, true, Some(item)) = (bare, initial.is_none(), call.item.clone()) {
                    call.input = input;
                    if tool.starts_with("mcp__") {
                        call.tool = tool;
                    }
                    let step = step(&call.tool, &call.input, update, &self.cwd, self.browser_at.as_deref());
                    let run = command_in(&call.tool, &call.input).map(Ran::new);
                    return vec![change(false, move |thread| {
                        for known in &mut thread.items {
                            if let Item::Tool { id, name, summary, page, run: ran, .. } = known {
                                if *id == item {
                                    (*name, *summary, *page) = (step.name.clone(), step.summary.clone(), step.page.clone());
                                    *ran = run.clone().or(ran.take());
                                }
                            }
                        }
                    })];
                }
                return Vec::new();
            }
        };
        call.over = true;
        let Some(item) = call.item.clone() else { return Vec::new() };
        let (tool, input) = (call.tool.clone(), call.input.clone());
        let raw = &update["rawOutput"];
        // A command that ran and ended badly is a step that failed.
        if raw["exit_code"].as_i64().is_some_and(|code| code != 0) || raw["timed_out"] == true || raw["signal"].as_str().is_some() {
            state = ToolState::Error;
        }
        // What the step returned comes wrapped, a piece at a time: `{"type":"content","content":{…}}`.
        let pieces: Vec<Value> =
            update["content"].as_array().into_iter().flatten().filter(|piece| piece["type"] == "content").map(|piece| piece["content"].clone()).collect();
        let pieces = Value::Array(pieces);
        let (images, texts) = pictures::returned(&pieces);
        let mut images: Vec<String> = images.into_iter().map(str::to_string).collect();
        // A picture it made, or read from a file, is in what the step returned beside the words as
        // well. Shown once: what it was given back as goes first, then that, then its file.
        let makes = does(&tool) == Does::Picture;
        let held = if makes || does(&tool) == Does::Read { images_in(raw) } else { Vec::new() };
        let files = if makes && state == ToolState::Ok { files_in(raw, &self.cwd) } else { Vec::new() };
        let words = if held.is_empty() { returned_by(&texts, raw, &self.cwd) } else { texts.join("\n") };
        if images.is_empty() && state == ToolState::Ok {
            images = held;
        }
        // The words of a tool of a server's come with its pictures written out in them.
        let (said, drawn) = without_pictures(&words);
        // A step the user did not allow never ran: what comes back are Grok's words for that.
        let said = if update["_meta"]["toolNotRun"].is_string() { String::new() } else { said };
        images.extend(drawn);
        // A page that never opened leaves the browser where it was.
        if let Some(before) = self.opening_pages.remove(id) {
            let to = browser::action(&tool).and_then(|action| browser::opens(action, &input));
            if state == ToolState::Error && self.browser_at == to {
                self.browser_at = before;
            }
        }
        let mut effects = Vec::new();
        if let Some(initial) = initial {
            *initial = state;
        } else {
            let step = item.clone();
            effects.push(change(false, move |thread| {
                for item in &mut thread.items {
                    if let Item::Tool { id, state: was, .. } = item {
                        if *id == step {
                            *was = state;
                        }
                    }
                }
            }));
        }
        if is_command(&tool) {
            effects.push(Effect::Output { step: item.clone(), printed: printed(raw, &said) });
        } else {
            // What any other step did is kept, for when it is opened.
            let detail = step_detail(&tool, &input, update, &said, state == ToolState::Error, &self.cwd);
            effects.extend(detail.map(|(detail, marks)| Effect::Detail { step: item.clone(), detail, marks }));
        }
        // A screenshot the agent gave a file name comes back as a link to the saved file,
        // without the picture. It shows on the step all the same.
        let named = images.is_empty() && state == ToolState::Ok && browser::action(&tool) == Some("take_screenshot");
        let said = if named && !said.is_empty() { vec![said] } else { Vec::new() };
        if !images.is_empty() || !said.is_empty() || !files.is_empty() {
            effects.push(Effect::Picture { step: item, images, said, files });
        }
        effects
    }

    /// Grok's checklist as it stands now. The turn's first one is put in the thread; later
    /// ones change it where it is.
    fn steps_are(&mut self, entries: &Value) -> Vec<Effect> {
        let steps = todos(entries);
        if steps.is_empty() {
            return Vec::new();
        }
        let id = self.checklist.get_or_insert_with(new_id).clone();
        vec![change(false, move |thread| {
            let kept = thread.items.iter_mut().find_map(|item| match item {
                Item::Checklist { id: mine, steps, .. } if *mine == id => Some(steps),
                _ => None,
            });
            match kept {
                Some(kept) => *kept = steps,
                None => thread.items.push(Item::Checklist { id, at: now_ms(), steps }),
            }
            thread.last_active_at = now_ms();
        })]
    }

    /// Grok asks Ruddy for something: the user's leave for a step or a plan, or answers.
    fn on_request(&mut self, method: &str, request: &Value, params: &Value) -> Vec<Effect> {
        match method.trim_start_matches('_') {
            "session/request_permission" => self.asks_leave(request, params),
            "x.ai/ask_user_question" => match questions_of(&params["questions"]) {
                Some(ask) => {
                    let detail = ask.questions.iter().map(|question| question.question.as_str()).collect::<Vec<_>>().join("\n");
                    let title = format!("{NAME} asks");
                    self.waits_on(request, Reply::Questions, params, move |id| Item::Approval {
                        id,
                        at: now_ms(),
                        title,
                        detail,
                        tool: "AskUserQuestion".to_string(),
                        can_always: false,
                        plan: false,
                        always_label: None,
                        always_note: None,
                        note: None,
                        app: None,
                        ask: Some(ask),
                        state: ApprovalState::Pending,
                    })
                }
                // Questions Ruddy cannot show are left to the chat.
                None => {
                    let _ = self.reply(request, json!({ "outcome": "chat_about_this" }));
                    Vec::new()
                }
            },
            "x.ai/exit_plan_mode" => {
                let plan = PlanMade { title: HAS_A_PLAN.into(), text: plan_text(params["planContent"].as_str().unwrap_or_default()) };
                let mode = self.options.mode.clone();
                self.waits_on(request, Reply::Plan, params, move |id| plan_card(id, plan, mode.as_deref()))
            }
            // Asked only when the question above was refused, as an older way to ask the same. Left
            // unanswered, Grok keeps the plan and ends its turn, and the user is asked then.
            "cursor/create_plan" => {
                let text = plan_text(params["plan"].as_str().unwrap_or_default());
                if !text.is_empty() {
                    self.plan = Some(PlanMade { title: HAS_A_PLAN.into(), text });
                }
                self.refuse(request);
                Vec::new()
            }
            _ => {
                self.refuse(request);
                Vec::new()
            }
        }
    }

    fn refuse(&mut self, request: &Value) {
        let error = json!({ "code": -32601, "message": "Not supported by Ruddy." });
        let _ = self.send(&json!({ "jsonrpc": "2.0", "id": request, "error": error }));
    }

    /// Puts a card in the thread for something Grok asked, and the thread waits on it.
    fn waits_on(&mut self, request: &Value, reply: Reply, params: &Value, card: impl FnOnce(String) -> Item) -> Vec<Effect> {
        let id = new_id();
        let call = params["toolCallId"].as_str().or(params["toolCall"]["toolCallId"].as_str()).map(str::to_string);
        self.pending.insert(id.clone(), Pending { request: request.clone(), reply, call });
        let item = card(id);
        let mut effects = self.thought_over();
        effects.push(change(true, move |thread| {
            thread.status = Status::Waiting;
            thread.items.push(item);
        }));
        effects
    }

    /// Grok asks for the user's leave for a step.
    fn asks_leave(&mut self, request: &Value, params: &Value) -> Vec<Effect> {
        let asked = &params["toolCall"];
        // The step itself said what its tool is called; the request has only a title for it.
        let (mut tool, input) = tool_of(asked);
        if let Some(call) = asked["toolCallId"].as_str().and_then(|id| self.calls.get(id)).filter(|call| !call.tool.starts_with("mcp__")) {
            tool.clone_from(&call.tool);
        }
        let option = |kind: &str| {
            let offered = params["options"].as_array().into_iter().flatten();
            offered.filter(|option| option["kind"] == kind).find_map(|option| option["optionId"].as_str()).map(str::to_string)
        };
        // Ruddy's own command, which a thread it leads reaches its team with: let through unasked.
        let team = command_in(&tool, &input).is_some_and(|command| crate::team::own_call(command).is_some());
        // So is every step in Ruddy's own browser, which is signed in to nothing, in any mode
        // (the user's call for Antigravity, 2026-12-15).
        if team || browser::is_ours(&tool) {
            if let Some(allow) = option("allow_once").or_else(|| option("allow_always")) {
                let _ = self.reply(request, json!({ "outcome": { "outcome": "selected", "optionId": allow } }));
                return Vec::new();
            }
        }
        let wanted = wanted(&tool, &input, asked, &self.cwd);
        // "Always" lasts only as long as the process, which goes with the turn: it is not offered.
        let reply = Reply::Step { allow: option("allow_once").or_else(|| option("allow_always")), reject: option("reject_once").or_else(|| option("reject_always")) };
        self.waits_on(request, reply, params, move |id| Item::Approval {
            id,
            at: now_ms(),
            title: wanted.title,
            detail: wanted.detail,
            tool: wanted.tool,
            can_always: false,
            plan: false,
            always_label: None,
            always_note: None,
            note: None,
            app: None,
            ask: None,
            state: ApprovalState::Pending,
        })
    }

    /// Something Grok asked about a step is settled, and not by Ruddy's answer: nobody can answer it any more.
    fn withdrawn(&mut self, call: &str) -> Vec<Effect> {
        let gone: Vec<String> = self.pending.iter().filter(|(_, pending)| !call.is_empty() && pending.call.as_deref() == Some(call)).map(|(id, _)| id.clone()).collect();
        let mut effects = Vec::new();
        let now = self.at_work();
        for id in gone {
            self.pending.remove(&id);
            effects.push(change(true, move |thread| {
                settle_approval(thread, &id, ApprovalState::Expired);
                goes_back_to(thread, now);
            }));
        }
        self.send_held();
        effects
    }

    /// What the thread is while nothing waits on the user, if this run has a say in it.
    fn at_work(&self) -> Option<Status> {
        match (self.prompting, self.waiting) {
            (true, _) => Some(Status::Working),
            // A helper in the background had asked, with no turn under way.
            (_, true) => Some(Status::Idle),
            _ => None,
        }
    }

    /// Sends the user's answer to an approval. Grok takes yes for this one step, or no.
    fn answer(&mut self, approval: &str, answer: Answer) -> Result<(), String> {
        let pending = self.pending.remove(approval).ok_or("This request was already answered.")?;
        let yes = !matches!(answer, Answer::Deny);
        let result = match &pending.reply {
            Reply::Step { allow, reject } => match if yes { allow } else { reject } {
                Some(option) => json!({ "outcome": { "outcome": "selected", "optionId": option } }),
                // With no such answer on offer, the step is left undone.
                None => json!({ "outcome": { "outcome": "cancelled" } }),
            },
            Reply::Plan if yes => json!({ "outcome": "approved" }),
            // No leave, and no reason: Grok asks what should be different, and its turn ends there.
            Reply::Plan => json!({ "outcome": "cancelled" }),
            Reply::Questions if yes => json!({ "outcome": "skip_interview" }),
            Reply::Questions => json!({ "outcome": "cancelled" }),
        };
        // Signed in, Grok goes on after a Deny; on an API key its turn ends there.
        if !yes && matches!(pending.reply, Reply::Step { .. }) {
            self.denied = true;
        }
        self.reply(&pending.request, result)?;
        if !self.denied {
            self.send_held();
        }
        Ok(())
    }

    /// Sends the user's answers to Grok's questions, one per question in order.
    fn answer_questions(&mut self, approval: &str, ask: &Ask, answers: &[String]) -> Result<(), String> {
        if !self.pending.get(approval).is_some_and(|pending| pending.reply == Reply::Questions) {
            return Err("These questions were already answered.".into());
        }
        if ask.questions.len() != answers.len() || answers.iter().any(|answer| answer.trim().is_empty()) {
            return Err("Answer every question first.".into());
        }
        let pending = self.pending.remove(approval).ok_or("These questions were already answered.")?;
        self.reply(&pending.request, questions_answer(&ask.questions, answers))?;
        self.send_held();
        Ok(())
    }

    /// The card of the plan this run waits on, if it does.
    fn waiting_plan(&self) -> Option<&str> {
        self.pending.iter().find(|(_, pending)| pending.reply == Reply::Plan).map(|(id, _)| id.as_str())
    }

    /// Whether the run is on what `settings` ask for. One started without a pick is on Grok's own
    /// model, and the thread's next message names that one.
    fn is_on(&self, settings: &Settings) -> bool {
        let model = self.settings.model.as_ref().or(self.state.model.as_ref());
        (self.settings.mode, &self.settings.effort) == (settings.mode, &settings.effort) && (self.settings.model == settings.model || model == settings.model.as_ref())
    }

    /// Answers the plan this run waits on with what the user wrote: not yet, and what to change.
    /// Grok goes on planning in the same turn. None if it cannot, and a new run is needed.
    fn change_plan(&mut self, messages: &[Message]) -> Option<Vec<Effect>> {
        let [only] = messages else { return None };
        if !only.attachments.is_empty() || only.text.trim_start().starts_with('/') || self.stopped || self.closing || !self.prompting {
            return None;
        }
        let card = self.waiting_plan()?.to_string();
        let request = self.pending.get(&card)?.request.clone();
        self.reply(&request, json!({ "outcome": "cancelled", "feedback": only.text })).ok()?;
        self.pending.remove(&card);
        self.said = None;
        Some(vec![read_now(vec![only.id.clone()])])
    }
}

/// What a tool of Grok's does, whatever it is called. Grok has names of its own (`read_file`,
/// `search_replace`) and, for some models, Cursor's (`Delete`, `Shell`, `StrReplace`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Does {
    Read,
    Write,
    Edit,
    Delete,
    Run,
    /// Looks at, or ends, a command or an agent it left running.
    Checks,
    List,
    Search,
    SearchesWeb,
    SearchesX,
    /// Reads a thread of posts on X.
    ReadsPosts,
    Fetches,
    /// Asks a language server about the code.
    LooksUp,
    /// Leaves a command running whose every line it hears of.
    Watches,
    /// Sets work out for later, lists it, or takes it back.
    Schedules,
    /// Turns to planning, or back from it.
    Turns,
    Agent,
    /// Looks up which tools it can load.
    Tools,
    Picture,
    Video,
    Other,
}

fn does(tool: &str) -> Does {
    let plain: String = tool.chars().filter(|c| *c != '_').collect::<String>().to_lowercase();
    match plain.as_str() {
        "readfile" | "read" | "viewfile" | "hashlineread" => Does::Read,
        "write" | "writefile" | "createfile" => Does::Write,
        "searchreplace" | "strreplace" | "edit" | "editfile" | "multiedit" | "applypatch" | "hashlineedit" | "editnotebook" => Does::Edit,
        "delete" | "deletefile" => Does::Delete,
        "runterminalcommand" | "runterminalcmd" | "bash" | "shell" => Does::Run,
        "killcommandorsubagent" | "killtask" | "getcommandorsubagentoutput" | "gettaskoutput" | "taskoutput" | "waittasks" | "await" => Does::Checks,
        "listdir" | "ls" | "glob" | "globfilesearch" => Does::List,
        "grep" | "grepsearch" | "semanticsearch" | "codebasesearch" => Does::Search,
        "websearch" => Does::SearchesWeb,
        "xsearch" | "xkeywordsearch" | "xsemanticsearch" | "xusersearch" => Does::SearchesX,
        "xthreadfetch" => Does::ReadsPosts,
        "lsp" => Does::LooksUp,
        "monitor" => Does::Watches,
        "schedulercreate" | "schedulerlist" | "schedulerdelete" => Does::Schedules,
        "enterplanmode" | "switchmode" => Does::Turns,
        "webfetch" | "openpage" => Does::Fetches,
        "task" | "subagent" | "spawnsubagent" => Does::Agent,
        "searchtool" => Does::Tools,
        "generateimage" | "imagegen" | "imageedit" => Does::Picture,
        "generatevideo" | "videogen" | "imagetovideo" | "referencetovideo" => Does::Video,
        _ => Does::Other,
    }
}

/// Whether a tool runs a command, whose output is kept as a command's.
fn is_command(tool: &str) -> bool {
    does(tool) == Does::Run
}

/// The command a step runs, if it is one.
fn command_in<'a>(tool: &str, input: &'a Value) -> Option<&'a str> {
    input["command"].as_str().filter(|_| is_command(tool))
}

/// Grok's tools that are no steps in the thread: the checklist, a question, a plan and a goal
/// each have a place of their own there, and turning to a plan is no work on anything.
const ELSEWHERE: [&str; 13] = [
    "todo_write", "TodoWrite", "ask_user_question", "AskQuestion", "CreatePlan", "enter_plan_mode", "exit_plan_mode", "CreateGoal", "UpdateGoal", "create_goal",
    "update_goal", "EnterPlanMode", "SwitchMode",
];

/// How a command ended: Grok gives what it printed, both streams together, its exit code, and the
/// signal that ended it if one did.
fn printed(raw: &Value, said: &str) -> outputs::Printed {
    let output = raw["output_for_prompt"].as_str().unwrap_or(said).to_string();
    let code = raw["exit_code"].as_i64().and_then(|code| i32::try_from(code).ok());
    let stopped = raw["signal"].as_str().is_some() || raw["timed_out"] == true;
    outputs::Printed { output, code: if stopped { None } else { code }, ms: None, stopped }
}

/// The tool a step uses, and what it was given. A tool of an MCP server is named as Claude
/// Code names one, `mcp__<server>__<tool>`, so the browser's steps read as they do elsewhere.
fn tool_of(call: &Value) -> (String, Value) {
    let named = call["_meta"]["x.ai/tool"]["name"].as_str().or(call["title"].as_str()).filter(|name| !name.is_empty());
    let name = named.unwrap_or("tool").to_string();
    let input = &call["rawInput"];
    if let Some((server, tool)) = input["tool_name"].as_str().and_then(|whole| whole.split_once("__")).filter(|(server, tool)| !server.is_empty() && !tool.is_empty()) {
        return (format!("mcp__{server}__{tool}"), input["tool_input"].clone());
    }
    (name, input.clone())
}

/// The file or folder a step is about, as Grok names it.
fn path_in(input: &Value) -> &str {
    ["target_file", "file_path", "path", "target_directory", "target_notebook"].iter().find_map(|key| input[*key].as_str().filter(|path| !path.is_empty())).unwrap_or_default()
}

/// What a step returned in words: its texts, or else what its raw output holds for a reader.
fn returned_by(texts: &[&str], raw: &Value, cwd: &str) -> String {
    let said = texts.join("\n");
    if !said.trim().is_empty() {
        return said;
    }
    match raw["type"].as_str() {
        Some("GrepSearch") => {
            let mut found = Vec::new();
            for file in raw["file_matches"].as_array().into_iter().flatten() {
                let path = relative(file["path"].as_str().unwrap_or_default(), cwd);
                let lines = file["matches"].as_array().into_iter().flatten();
                let before = found.len();
                found.extend(lines.filter_map(|line| Some(format!("{path}:{}: {}", line["line_number"].as_u64()?, line["content"].as_str()?.trim_end()))));
                // A search that asked only for the files has no lines.
                if found.len() == before && !path.is_empty() {
                    found.push(path.to_string());
                }
            }
            found.join("\n")
        }
        Some("ListDir") => raw["Content"]["content"].as_str().unwrap_or_default().to_string(),
        Some("SearchReplace") => raw["EditsApplied"]["tool_output_for_prompt"].as_str().unwrap_or_default().to_string(),
        Some("Bash") => raw["output_for_prompt"].as_str().unwrap_or_default().to_string(),
        Some("SearchTool") => raw["content"].as_str().unwrap_or_default().to_string(),
        // What a server's tool returned, or what it said went wrong.
        Some("MCP") => match &raw["output"] {
            Value::Object(output) => output.values().find_map(Value::as_str).map(str::to_string).unwrap_or_else(|| crate::agy::said_by(&[], &raw["output"])),
            other => crate::agy::said_by(&[], other),
        },
        _ => crate::agy::said_by(&[], raw),
    }
}

/// Calls `each` with every object in what a step returned, the outer one first: Grok wraps what it
/// says in the kind of thing it is, or in `success`.
fn each_object<'a>(value: &'a Value, each: &mut impl FnMut(&'a serde_json::Map<String, Value>)) {
    match value {
        Value::Object(object) => {
            each(object);
            object.values().for_each(|inner| each_object(inner, each));
        }
        Value::Array(all) => all.iter().for_each(|inner| each_object(inner, each)),
        _ => {}
    }
}

/// The pictures in what a step returned beside its words, as base64: one it made
/// (`{"success": {"image_data"}}`), or a picture file it read (`{"ImageContent": {"data", "mime_type"}}`).
fn images_in(raw: &Value) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    each_object(raw, &mut |object| {
        let text = |keys: &[&str]| keys.iter().find_map(|key| object.get(*key)?.as_str()).filter(|text| !text.is_empty());
        let drawn = || text(&["mime_type", "mimeType"]).is_some_and(|kind| kind.starts_with("image/"));
        if let Some(data) = text(&["image_data", "imageData"]).or_else(|| text(&["data"]).filter(|_| drawn())) {
            let data = data.split_once(";base64,").map_or(data, |(_, data)| data);
            if !found.iter().any(|known| known == data) {
                found.push(data.to_string());
            }
        }
    });
    found
}

/// Where a step says it saved the pictures it made, each once.
fn files_in(raw: &Value, cwd: &str) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = Vec::new();
    each_object(raw, &mut |object| {
        let keys = ["file_path", "filePath", "saved_path", "savedPath", "output_path", "outputPath", "path"];
        if let Some(path) = keys.iter().find_map(|key| object.get(*key)?.as_str()).filter(|path| !path.trim().is_empty()) {
            let path = Path::new(cwd).join(path.strip_prefix("file://").unwrap_or(path));
            if !found.contains(&path) {
                found.push(path);
            }
        }
    });
    found
}

/// Takes the pictures out of a text that has them written in it, as a tool of a server's comes
/// back: `data:image/png;base64,…`. Returns what is left, and each picture as base64.
fn without_pictures(text: &str) -> (String, Vec<String>) {
    let (mut rest, mut left, mut drawn) = (text, String::new(), Vec::new());
    while let Some(at) = rest.find("data:image/") {
        let (before, from) = rest.split_at(at);
        let head = from.find(";base64,").filter(|end| from[..*end].bytes().all(|byte| byte.is_ascii_graphic()) && *end < 64);
        let Some(head) = head.map(|end| end + ";base64,".len()) else {
            left.push_str(before);
            left.push_str("data:image/");
            rest = &from["data:image/".len()..];
            continue;
        };
        let end = from[head..].find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '='))).map_or(from.len(), |end| head + end);
        left.push_str(before);
        if end > head {
            drawn.push(from[head..end].to_string());
        }
        rest = &from[end..];
    }
    left.push_str(rest);
    (left.trim_end().to_string(), drawn)
}

/// What a step changed, as one diff with the file's own line numbers. Grok shows only the text it
/// took out and what it put there, and says on which line that was.
fn edits(content: &Value, cwd: &str) -> Option<(details::Detail, Option<Marks>)> {
    let mut paths: Vec<&str> = Vec::new();
    let mut whole = String::new();
    for block in content.as_array().into_iter().flatten().filter(|block| block["type"] == "diff") {
        let path = relative(block["path"].as_str().unwrap_or_default(), cwd);
        let text = |value: &Value| value.as_str().unwrap_or_default().to_string();
        let line = |value: &Value| value.as_u64().and_then(|line| usize::try_from(line).ok()).map_or(0, |line| line.saturating_sub(1));
        let places = block["_meta"]["details"].as_array().filter(|places| !places.is_empty());
        let hunks: String = match places {
            Some(places) => places
                .iter()
                .map(|place| {
                    // A change that begins in the middle of a line is shown with that line's beginning.
                    let before = text(&place["line_prefix"]);
                    let (old, new) = (text(&place["old_string"]), text(&place["new_string"]));
                    let (old, new) = if old.is_empty() { (old, new) } else { (format!("{before}{old}"), format!("{before}{new}")) };
                    moved(&crate::agy::line_diff(&old, &new), line(&place["old_line"]), line(&place["new_line"]))
                })
                .collect(),
            None => moved(&crate::agy::line_diff(&text(&block["oldText"]), &text(&block["newText"])), line(&block["_meta"]["old_line"]), line(&block["_meta"]["new_line"])),
        };
        if hunks.is_empty() {
            continue;
        }
        if !paths.contains(&path) {
            paths.push(path);
        }
        whole.push_str(&hunks);
    }
    if whole.is_empty() {
        return None;
    }
    details::unified_diff(&paths.join(", "), &whole, cwd)
}

/// A diff of a part of a file, with so many lines of the file before it, old and new.
fn moved(hunks: &str, old: usize, new: usize) -> String {
    let on = |range: &str, by: usize| {
        let (start, count) = range.get(1..)?.split_once(',')?;
        Some(format!("{}{},{count}", &range[..1], start.parse::<usize>().ok()? + by))
    };
    let mut out = String::new();
    for line in hunks.lines() {
        let head = line.strip_prefix("@@ ").and_then(|rest| rest.strip_suffix(" @@")).and_then(|ranges| ranges.split_once(' '));
        match head.and_then(|(a, b)| Some((on(a, old)?, on(b, new)?))) {
            Some((a, b)) => out.push_str(&format!("@@ {a} {b} @@\n")),
            None => {
                out.push_str(line);
                out.push('\n');
            }
        }
    }
    out
}

/// What a step that is over did, to show when it is opened, and the marks its line carries: the
/// lines a read read, what a change changed, what any other step returned. A step that failed
/// shows what it said went wrong.
fn step_detail(tool: &str, input: &Value, update: &Value, said: &str, failed: bool, cwd: &str) -> Option<(details::Detail, Option<Marks>)> {
    let as_text = || details::text(said).map(|detail| (detail, None));
    if failed {
        return as_text();
    }
    match does(tool) {
        Does::Read => details::read_text(path_in(input), said, cwd).or_else(as_text),
        // A tool Ruddy has no name for may still say what it changed.
        _ => edits(&update["content"], cwd).or_else(as_text),
    }
}

/// The steps of Grok's checklist, as the protocol's `plan` has them: `[{"content", "status"}]`.
fn todos(entries: &Value) -> Vec<Todo> {
    let entries = entries.as_array().into_iter().flatten();
    entries
        .filter_map(|entry| {
            let title = entry["content"].as_str().map(str::trim).filter(|title| !title.is_empty())?;
            let status = match entry["status"].as_str() {
                Some("completed") => TodoState::Done,
                Some("in_progress") => TodoState::InProgress,
                _ => TodoState::Pending,
            };
            Some(Todo { title: title.to_string(), status })
        })
        .collect()
}

/// Grok's questions, as a card asks them. None for anything Ruddy could not show as they are.
fn questions_of(asked: &Value) -> Option<Ask> {
    let asked = asked.as_array().filter(|all| !all.is_empty())?;
    let text = |value: &Value| value.as_str().map(str::trim).filter(|text| !text.is_empty()).map(str::to_string);
    let mut questions = Vec::new();
    for one in asked {
        let options = one["options"].as_array().into_iter().flatten();
        let options = options
            .map(|option| {
                let preview = text(&option["preview"]);
                Some(model::Choice { label: text(&option["label"])?, description: text(&option["description"]).unwrap_or_default(), preview })
            })
            .collect::<Option<Vec<_>>>()?;
        questions.push(Question {
            question: text(&one["question"])?,
            header: text(&one["header"]).unwrap_or_default(),
            multi_select: one["multi_select"] == true || one["multiSelect"] == true,
            options,
        });
    }
    Some(Ask { questions, answers: Vec::new() })
}

/// The answers to Grok's questions in its form: to each question, by its words, the label that was
/// picked, or a list where there are several or the user wrote their own.
fn questions_answer(questions: &[Question], answers: &[String]) -> Value {
    let said: serde_json::Map<String, Value> = questions
        .iter()
        .zip(answers)
        .map(|(question, answer)| {
            let answer = answer.trim();
            let one = question.options.iter().any(|option| option.label == answer);
            let said = match one {
                true if !question.multi_select => json!(answer),
                _ if question.multi_select => json!(picked(answer, &question.options)),
                _ => json!([answer]),
            };
            (question.question.clone(), said)
        })
        .collect();
    json!({ "outcome": "accepted", "answers": said })
}

/// The labels in an answer that joins several by ", ", and the user's own words after them if
/// there are any. A label may have a comma of its own.
fn picked(answer: &str, options: &[model::Choice]) -> Vec<String> {
    let (mut rest, mut picked) = (answer, Vec::new());
    while !rest.is_empty() {
        let label = options
            .iter()
            .map(|option| option.label.as_str())
            .filter(|label| rest.strip_prefix(*label).is_some_and(|after| after.is_empty() || after.starts_with(", ")))
            .max_by_key(|label| label.len());
        let Some(label) = label else {
            picked.push(rest.to_string());
            break;
        };
        picked.push(label.to_string());
        rest = rest[label.len()..].strip_prefix(", ").unwrap_or_default();
    }
    picked
}

/// A step, before it is an item in the thread.
struct Step {
    /// The tool it stands for, under the name Claude Code has for it, so the window's icons apply.
    name: String,
    summary: String,
    page: Option<Page>,
}

/// A tool of Grok's as a step in the thread, worded as Claude Code's steps are. `call` is the
/// step as Grok told it, for its kind and title. `at` is the address the run's browser is on.
fn step(tool: &str, input: &Value, call: &Value, cwd: &str, at: Option<&str>) -> Step {
    let text = |key: &str| input[key].as_str().unwrap_or_default();
    let path = path_in(input);
    let file = || relative(path, cwd).to_string();
    let page = || pane::is_page_file(path).then(|| Page::File { path: Path::new(cwd).join(path).to_string_lossy().into_owned() });
    let title = call["title"].as_str().unwrap_or_default();
    let query = ["pattern", "glob_pattern", "query", "search_term"].iter().find_map(|key| input[*key].as_str().filter(|query| !query.is_empty()));
    let searched = || first_line(query.unwrap_or(title), WHOLE).to_string();
    let (name, summary, page) = match does(tool) {
        Does::Read => ("Read", format!("Read {}", file()), None),
        Does::Write => ("Write", format!("Wrote {}", file()), page()),
        Does::Edit => ("Edit", format!("Edited {}", file()), page()),
        Does::Delete => ("Edit", format!("Deleted {}", file()), None),
        Does::Run => ("Bash", format!("Ran {}", first_line(&crate::team::short(text("command")), WHOLE)), None),
        Does::Checks if tool.to_lowercase().starts_with("kill") => ("Bash", "Stopped something it left running".to_string(), None),
        Does::Checks => ("Bash", "Checked on something it left running".to_string(), None),
        // Grok lists a folder with `glob` too, without a pattern.
        Does::List if query.is_none() => match path {
            "" => ("Glob", "Listed the folder".to_string(), None),
            path if Path::new(path) == Path::new(cwd) => ("Glob", "Listed the folder".to_string(), None),
            _ => ("Glob", format!("Listed {}", file()), None),
        },
        Does::List | Does::Search => ("Grep", format!("Searched for {}", searched()), None),
        Does::SearchesWeb => ("WebSearch", format!("Searched the web for {}", searched()), None),
        Does::SearchesX => ("WebSearch", format!("Searched X for {}", searched()), None),
        Does::ReadsPosts => ("WebFetch", "Read a thread on X".to_string(), None),
        Does::LooksUp => ("Grep", looked_up(input, cwd), None),
        Does::Watches => ("Bash", format!("Started watching {}", first_line(if text("description").is_empty() { text("command") } else { text("description") }, WHOLE)), None),
        Does::Schedules => match tool.to_lowercase() {
            tool if tool.ends_with("create") => ("Agent", format!("Scheduled {}", first_line(if text("prompt").is_empty() { title } else { text("prompt") }, WHOLE)), None),
            tool if tool.ends_with("delete") => ("Agent", "Took something off the schedule".to_string(), None),
            _ => ("Agent", "Checked the schedule".to_string(), None),
        },
        Does::Turns => ("Plan", "Turned to planning".to_string(), None),
        Does::Fetches => ("WebFetch", format!("Fetched {}", first_line(if text("url").is_empty() { title } else { text("url") }, WHOLE)), None),
        Does::Agent => {
            let what = ["description", "title", "prompt"].iter().find_map(|key| input[*key].as_str().filter(|what| !what.trim().is_empty()));
            ("Agent", what.map_or("Gave work to a helper".to_string(), |what| first_line(what, WHOLE).to_string()), None)
        }
        Does::Tools => ("Read", format!("Looked up {}", query.map_or("its tools".to_string(), |query| first_line(query, WHOLE))), None),
        Does::Picture => ("Write", "Made a picture".to_string(), None),
        Does::Video => ("Write", "Made a video".to_string(), None),
        Does::Other => {
            // A browser's steps say what they did, as they do for the other agents.
            let summary = match browser::action(tool) {
                Some(action) => browser::summary(action, input, at),
                None => match tool.strip_prefix("mcp__").and_then(|rest| rest.split_once("__")) {
                    Some((server, tool)) => format!("Used {tool} from {server}"),
                    // A tool Ruddy has no words for goes by its kind, with the title Grok gave it.
                    None => {
                        let (name, verb) = match call["kind"].as_str() {
                            Some("read") => ("Read", "Read"),
                            Some("edit") => ("Edit", "Edited"),
                            Some("delete") => ("Edit", "Deleted"),
                            Some("execute") => ("Bash", "Ran"),
                            Some("search") => ("Grep", "Searched for"),
                            Some("fetch") => ("WebFetch", "Fetched"),
                            _ => (tool, "Used"),
                        };
                        let what = if title.is_empty() { tool } else { title };
                        return Step { name: name.to_string(), summary: format!("{verb} {}", first_line(what, WHOLE)), page: None };
                    }
                },
            };
            return Step { name: tool.to_string(), summary, page: None };
        }
    };
    Step { name: name.to_string(), summary, page }
}

/// What was asked of a language server: `{"operation": "goToDefinition", "file_path", "query"}`.
fn looked_up(input: &Value, cwd: &str) -> String {
    let what = match input["operation"].as_str().unwrap_or_default() {
        "goToDefinition" => "a definition",
        "findReferences" => "where something is used",
        "goToImplementation" => "an implementation",
        "documentSymbol" => "what is",
        "workspaceSymbol" => return format!("Looked up {}", first_line(input["query"].as_str().unwrap_or("a symbol"), WHOLE)),
        _ => "a symbol",
    };
    match path_in(input) {
        "" => "Looked something up in the code".to_string(),
        path => format!("Looked up {what} in {}", relative(path, cwd)),
    }
}

/// What an approval says: its title, what is under it, and the tool it stands for.
struct Wanted {
    title: String,
    detail: String,
    tool: String,
}

/// What the agent asks leave for.
fn wanted(tool: &str, input: &Value, call: &Value, cwd: &str) -> Wanted {
    let path = path_in(input);
    let outside = Path::new(path).is_absolute() && !Path::new(path).starts_with(cwd);
    let title = call["title"].as_str().unwrap_or(tool);
    let own = !tool.starts_with("mcp__");
    let (wants, detail, stands_for) = match (does(tool), call["kind"].as_str()) {
        (Does::Run, _) | (Does::Other, Some("execute")) if own => ("run a command".to_string(), input["command"].as_str().unwrap_or(title).to_string(), "Bash".to_string()),
        (what @ (Does::Write | Does::Edit | Does::Delete), _) | (what @ Does::Other, Some("edit" | "delete")) if own => {
            let wants = match (what == Does::Delete || call["kind"] == "delete", outside) {
                (true, true) => "delete a file outside this project",
                (true, false) => "delete a file",
                (false, true) => "change a file outside this project",
                (false, false) => "change a file",
            };
            let detail = if path.is_empty() { title } else { relative(path, cwd) };
            (wants.to_string(), detail.to_string(), if what == Does::Write { "Write" } else { "Edit" }.to_string())
        }
        (Does::Read | Does::List | Does::Search, _) => {
            let wants = if outside { "read a file outside this project" } else { "read a file" };
            let detail = if path.is_empty() { title } else { relative(path, cwd) };
            (wants.to_string(), detail.to_string(), "Read".to_string())
        }
        (Does::SearchesWeb, _) => {
            let query = ["query", "search_term"].iter().find_map(|key| input[*key].as_str());
            ("search the web".to_string(), first_line(query.unwrap_or(title), 300).to_string(), "WebSearch".to_string())
        }
        (Does::SearchesX, _) => ("search X".to_string(), first_line(input["query"].as_str().unwrap_or(title), 300).to_string(), "WebSearch".to_string()),
        (Does::ReadsPosts, _) => ("read a thread on X".to_string(), first_line(title, 300).to_string(), "WebFetch".to_string()),
        (Does::LooksUp, _) => ("look something up in the code".to_string(), if path.is_empty() { title } else { relative(path, cwd) }.to_string(), "Read".to_string()),
        (Does::Watches, _) => ("run a command in the background".to_string(), input["command"].as_str().unwrap_or(title).to_string(), "Bash".to_string()),
        (Does::Schedules, _) => {
            let wants = match tool.to_lowercase() {
                tool if tool.ends_with("create") => "schedule a task",
                tool if tool.ends_with("delete") => "take a task off the schedule",
                _ => "see the schedule",
            };
            (wants.to_string(), first_line(input["prompt"].as_str().unwrap_or(title), 300).to_string(), tool.to_string())
        }
        (Does::Turns, _) => {
            // `{"target_mode_id": "plan", "explanation"}`, or nothing at all: that is to plan.
            let to = text_of(input, &["target_mode_id", "targetModeId", "mode"]);
            let wants = if to.is_empty() || to == PLAN_MODE { "plan first".to_string() } else { format!("switch to {to} mode") };
            (wants, first_line(input["explanation"].as_str().unwrap_or_default(), 300).to_string(), "Plan".to_string())
        }
        (Does::Fetches, _) | (Does::Other, Some("fetch")) if own => ("open a web page".to_string(), first_line(input["url"].as_str().unwrap_or(title), 300).to_string(), "WebFetch".to_string()),
        _ => match tool.strip_prefix("mcp__").and_then(|rest| rest.split_once("__")) {
            Some((server, name)) => {
                let detail = match browser::action(tool) {
                    Some(action) => browser::summary(action, input, None),
                    None => first_line(&input.to_string(), 300).to_string(),
                };
                (format!("use {name} from {server}"), detail, tool.to_string())
            }
            None => (format!("use {tool}"), first_line(title, 300).to_string(), tool.to_string()),
        },
    };
    Wanted { title: format!("{NAME} wants to {wants}"), detail, tool: stands_for }
}

/// What Grok said went wrong, without what it puts in front of every such line.
pub(crate) fn why(error: &str) -> String {
    let said = error.trim();
    let said = said.strip_prefix("Internal error: ").unwrap_or(said);
    let said: String = said.chars().take(600).collect();
    if signed_out(&said) {
        format!("Grok Build is not signed in. Sign in under Settings › Grok Build, then try again. It said: {said}")
    } else {
        said
    }
}

/// Whether an error says that no one is signed in.
fn signed_out(error: &str) -> bool {
    let lower = error.to_ascii_lowercase();
    ["authentication required", "not signed in", "not logged in", "unauthenticated", "grok login", "login required"].iter().any(|words| lower.contains(words))
}

/// What an error Grok answered with says, with the reason it gives in `data` if any.
pub(crate) fn error_text(error: &Value) -> String {
    let said = error["message"].as_str().filter(|said| !said.is_empty()).unwrap_or("Grok Build reported an error.");
    let data = &error["data"];
    let more = data["message"].as_str().or(data["detail"].as_str()).or(data.as_str()).map(str::trim).filter(|more| !more.is_empty());
    match more {
        // Its own words are generic where it gives a reason: `Invalid request`, `Rate limited`.
        Some(more) if data["message"].is_string() || more.contains(said) => more.to_string(),
        Some(more) => format!("{}: {more}", said.trim_end_matches('.')),
        None => said.to_string(),
    }
}

/// Whether Grok's answer says that it has no such session any more.
fn session_gone(error: &str) -> bool {
    ["Path not found", "FS_NOT_FOUND", "Resource not found", "No session"].iter().any(|words| error.contains(words))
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

/// Something the thread waited on is settled: it waits on what is left, or is what its run is, `now`.
fn goes_back_to(thread: &mut Thread, now: Option<Status>) {
    if thread.items.iter().any(|item| matches!(item, Item::Approval { state: ApprovalState::Pending, .. })) {
        thread.status = Status::Waiting;
    } else if let Some(now) = now {
        thread.status = now;
    }
}

/// A turn that ended well on a plan leaves the thread waiting for the user's answer to it,
/// though the process goes like any other.
fn leave_plan(thread: &mut Thread, run: &mut Run, went_well: bool) {
    let plan = run.plan.take().filter(|_| went_well);
    if let (Some(plan), Some(session)) = (plan, run.session.clone().or_else(|| thread.session_id.clone())) {
        let approval = present(thread, plan, run.options.mode.as_deref());
        PLANS.lock().unwrap().insert(thread.id.clone(), Planned { approval, session, cwd: run.cwd.clone(), options: run.options.clone() });
    }
}

/// Puts the plan the turn ended on at the end of the thread, as a card that waits for the
/// user's answer, and the thread waits with it. Returns the card's id.
fn present(thread: &mut Thread, plan: PlanMade, mode: Option<&str>) -> String {
    let id = new_id();
    thread.items.push(plan_card(id.clone(), plan, mode));
    thread.status = Status::Waiting;
    id
}

/// The plan the thread waits on with no run, which stops waiting. With `approval`, only if that is its card.
fn take_plan(thread_id: &str, approval: Option<&str>) -> Option<Planned> {
    let mut plans = PLANS.lock().unwrap();
    let wanted = plans.get(thread_id).is_some_and(|planned| approval.is_none_or(|id| planned.approval == id));
    wanted.then(|| plans.remove(thread_id)).flatten()
}

/// Whether the thread waits on a plan of Grok's, in its turn or after it. A message for it is
/// the plan's answer then, and not one that steers the turn.
pub fn plan_waits(thread_id: &str) -> bool {
    PLANS.lock().unwrap().contains_key(thread_id) || RUNS.lock().unwrap().get(thread_id).is_some_and(|run| run.waiting_plan().is_some())
}

/// A message was sent to a thread that waited on a plan. That is the plan's answer: not yet, and
/// the message says what to do instead. The caller holds the thread, and `start` gives Grok the message.
pub fn set_plan_aside(thread: &mut Thread) {
    let live = RUNS.lock().unwrap().get(&thread.id).and_then(|run| run.waiting_plan().map(str::to_string));
    for card in take_plan(&thread.id, None).map(|planned| planned.approval).into_iter().chain(live) {
        settle_approval(thread, &card, ApprovalState::Denied);
    }
}

/// The user's answer to a plan that waits with no run. Approved, a run carries the thread on and
/// tells Grok to go ahead. Otherwise nothing is said to it: the thread is ready for what the user wants changed.
fn answer_plan<R: Runtime>(app: &AppHandle<R>, thread_id: &str, planned: Planned, answer: Answer) {
    let approved = !matches!(answer, Answer::Deny);
    let between = crate::runner::Between::new(thread_id);
    crate::threads::unarchive(app, thread_id);
    update_thread(app, thread_id, true, |thread| {
        settle_approval(thread, &planned.approval, if approved { ApprovalState::Allowed } else { ApprovalState::Denied });
        thread.status = if approved { Status::Working } else { Status::Idle };
        thread.last_active_at = now_ms();
    });
    if !approved {
        return;
    }
    if let Err(err) = start(app, carrying_out(thread_id, planned)) {
        update_thread(app, thread_id, true, |thread| {
            thread.status = Status::Failed;
            thread.notice(err);
        });
    }
    between.over(app);
}

/// The run that carries an approved plan out: the plan's session, told to go ahead. One
/// made in Plan goes on in Ask first, any other in the mode it was made in. What Ruddy says to
/// Grok here is not something the user wrote, so it is no message in the thread: the steps
/// follow the plan's card, in the turn it was made in.
fn carrying_out(thread_id: &str, planned: Planned) -> StartArgs {
    let mut options = planned.options;
    if options.mode.as_deref() == Some(PLAN_MODE) {
        options.mode = Some(CARRIES_OUT.into());
    }
    StartArgs {
        thread_id: thread_id.to_string(),
        cwd: planned.cwd,
        messages: vec![Message { id: new_id(), text: CARRY_OUT.into(), attachments: Vec::new() }],
        resume: Some(planned.session),
        fork: false,
        fork_at: None,
        options,
    }
}
/// Whether the thread runs on Grok Build. A thread stays on the agent it was started with.
pub fn runs<R: Runtime>(app: &AppHandle<R>, thread_id: &str) -> bool {
    let state = app.state::<AppState>();
    let store = state.store.lock().unwrap();
    store.data.threads.iter().any(|thread| thread.id == thread_id && thread.agent == ID)
}

/// Whether the thread has a run going on Grok Build.
pub fn has_run(thread_id: &str) -> bool {
    RUNS.lock().unwrap().contains_key(thread_id)
}

pub fn start<R: Runtime>(app: &AppHandle<R>, args: StartArgs) -> Result<(), String> {
    let bin = bin_in(&args.cwd)?;
    for message in &args.messages {
        check(&message.attachments)?;
    }
    let mut options = args.options.clone();
    // What the thread knows of itself. A session that is carried on without a pick stays on the
    // thread's model, and is not moved to what Grok's own default is by now.
    let (goal, context, window, saved) = {
        let state = app.state::<AppState>();
        let store = state.store.lock().unwrap();
        let thread = store.data.threads.iter().find(|thread| thread.id == args.thread_id);
        if options.model.is_none() && args.resume.is_some() {
            options.model = thread.and_then(|thread| thread.model.clone());
        }
        let count = thread.and_then(|thread| thread.tokens.clone()).unwrap_or_default();
        let goal = thread.and_then(|thread| thread.goal.as_ref()).map(|goal| goal.text.clone());
        (goal, count.context, count.window, store.data.grok_auto_compact.clone())
    };
    let settings = Settings::from(&options)?;
    // The thread waits on a plan in a turn of Grok's, and this is the answer: what to change. Grok
    // goes on planning in that turn, unless something else was picked since.
    if let (Some(_), false) = (&args.resume, args.fork) {
        let told = {
            let mut runs = RUNS.lock().unwrap();
            let run = runs.get_mut(&args.thread_id).filter(|run| run.is_on(&settings));
            run.and_then(|run| run.change_plan(&args.messages).map(|effects| (run.serial, effects)))
        };
        if let Some((serial, effects)) = told {
            for effect in effects {
                carry_out(app, &args.thread_id, serial, &args.cwd, effect);
            }
            return Ok(());
        }
    }
    let grok_args = settings.args();
    let model = options.model.clone().or_else(|| OWN_DEFAULT.lock().unwrap_or_else(|err| err.into_inner()).as_ref().map(|(model, _)| model.clone()));
    // Where the user had Grok compact on this model, from the Context card, and where it does without.
    let pick = model.as_deref().and_then(|model| saved.get(model).copied());
    let window = model.as_deref().and_then(window_of).or(window);
    let percent = pick.zip(window).and_then(|(pick, window)| crate::context::grok_percent(pick, window));
    let ceiling = Ceiling { pick, percent: crate::context::grok_config_percent(model.as_deref()) };
    let opening = match args.resume {
        Some(parent) if args.fork => {
            let upto = match args.fork_at.as_deref() {
                Some(point) => Some(prompt_at(point).ok_or("Ruddy’s note of where to fork from is not one Grok Build would know.")?),
                None => None,
            };
            Opening::Fork(parent, upto)
        }
        Some(session) => {
            // The thread's process still waits on what it left in the background: it takes the
            // message itself. A new one would end that work.
            let taken = RUNS.lock().unwrap().get_mut(&args.thread_id).and_then(|run| {
                let settings = Settings::from(&options).ok()?;
                Some((run.serial, run.takes_up(&session, settings, &args.options, ceiling, &args.messages)?))
            });
            if let Some((serial, effects)) = taken {
                for effect in effects {
                    carry_out(app, &args.thread_id, serial, &args.cwd, effect);
                }
                return Ok(());
            }
            Opening::Resume(session)
        }
        None => Opening::New,
    };
    let session = match &opening {
        Opening::Resume(session) => Some(session.clone()),
        _ => None,
    };
    let pending: Vec<String> = args.messages.iter().map(|message| message.id.clone()).collect();
    let mut run = Run::new(&args.cwd, settings, opening, args.messages, args.options);
    run.goal = goal;
    run.context = context;
    run.window = window;
    run.ceiling = ceiling;
    run.picks = saved;
    run.told_pick = percent.is_some();
    let serial = run.serial;
    // A run of this thread whose turn is over may still be on its way out. It makes room
    // first. The run gets its browser and its place in the list in one go: a run that is
    // ending removes the browser's folder, which this run uses too, while it is listed.
    let before = {
        let mut runs = RUNS.lock().unwrap();
        run.browser = app.state::<AppState>().browser.for_acp(&args.thread_id);
        let before = runs.insert(args.thread_id.clone(), run);
        // Listed as leaving before this list is let go, so that what it says is read all along.
        before.map(|before| {
            let serial = before.serial;
            let left = !before.background.is_empty();
            LEAVING.lock().unwrap().insert(serial, before);
            (serial, left)
        })
    };
    // What the one before left running goes with it.
    if before.is_some_and(|(_, left)| left) {
        update_thread(app, &args.thread_id, true, |thread| thread.background_gone(now_ms()));
    }
    let app = app.clone();
    let (thread_id, cwd) = (args.thread_id, args.cwd);
    thread::spawn(move || {
        // Two processes on one session would each write it without the other's words: the one
        // before is gone, to the last, by the time this run's asks for the session.
        if let Some((before, _)) = before {
            see_out(before, GOES_WITHIN);
        }
        // So is one that was only asked about the session, or is taking its last turn back.
        if let Some(session) = &session {
            Borrowed::wait_out(session, UNDOES_WITHIN);
        }
        let mine = |run: &&mut Run| run.serial == serial;
        let begun = (|| {
            // The phone may have the conversation open, or have gone on in it.
            if let Some(session) = &session {
                let wanted = || RUNS.lock().unwrap().get(&thread_id).is_some_and(|run| run.serial == serial && !run.stopped && !run.closing);
                phone::before_sending(&app, &cwd, &thread_id, &pending, &wanted)?;
                // Stopped meanwhile: nothing is started.
                if !wanted() {
                    return Err("Stopped.".to_string());
                }
                // Something may have asked how full the conversation is just now.
                Borrowed::wait_out(session, UNDOES_WITHIN);
            }
            let mut command = grok_command(&bin, &grok_args, &cwd, percent);
            let mut child = command.spawn().map_err(|err| format!("Could not start Grok Build: {err}"))?;
            crate::strays::started(&child, command.get_program());
            match (child.stdin.take(), child.stdout.take(), child.stderr.take()) {
                (Some(stdin), Some(stdout), Some(stderr)) => Ok((child, stdin, stdout, stderr)),
                _ => {
                    let _ = child.kill();
                    Err("Could not connect to Grok Build.".to_string())
                }
            }
        })();
        let (stdout, mut stderr) = match begun {
            Ok((mut child, stdin, stdout, stderr)) => {
                let mut runs = RUNS.lock().unwrap();
                match runs.get_mut(&thread_id).filter(mine).filter(|run| !run.stopped && !run.closing) {
                    Some(run) => run.begin(Some(child), Box::new(stdin)),
                    // Stopped, or replaced, while Grok Build was being started.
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
                    Some(true) => ended(&app, &thread_id, serial, &cwd, String::new()),
                    Some(false) => {
                        if let Some(run) = RUNS.lock().unwrap().get_mut(&thread_id).filter(mine) {
                            run.settled = true;
                        }
                        settle_thread(&app, &thread_id, |thread| {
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

/// Whether the thread's run took a message now. `None` if the thread has no run on
/// Grok Build. A turn under way takes it, and the agent steers by it. With no turn to
/// steer, the message waits in the thread and starts the next one.
pub fn follow_up(thread_id: &str, message: &Message) -> Option<bool> {
    let mut runs = RUNS.lock().unwrap();
    let run = runs.get_mut(thread_id)?;
    if run.stopped || run.closing {
        return Some(false);
    }
    Some(run.steer(message))
}

pub fn answer<R: Runtime>(app: &AppHandle<R>, thread_id: &str, approval_id: &str, answer: Answer) -> Result<(), String> {
    // A plan waits with no run going.
    if let Some(planned) = take_plan(thread_id, Some(approval_id)) {
        answer_plan(app, thread_id, planned, answer);
        return Ok(());
    }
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
        goes_back_to(thread, RUNS.lock().unwrap().get(thread_id).and_then(Run::at_work));
    });
    Ok(())
}

/// The user answered Grok's questions on a card: one answer per question, in order.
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
        goes_back_to(thread, RUNS.lock().unwrap().get(thread_id).and_then(Run::at_work));
    });
    Ok(())
}

/// Lets a run go whose place was taken, and returns once its process has gone. A turn of it that
/// is still under way is given up first, and its input stays open until Grok Build says so:
/// closed before that, Grok Build would leave without writing down where the turn ended.
fn see_out(serial: u64, patience: Duration) {
    let until = Instant::now() + patience;
    let wait_while = |on: &dyn Fn(&mut Run) -> bool| {
        while Instant::now() < until && LEAVING.lock().unwrap().get_mut(&serial).is_some_and(on) {
            thread::sleep(Duration::from_millis(50));
        }
    };
    if LEAVING.lock().unwrap().get_mut(&serial).is_some_and(Run::cancel) {
        wait_while(&|run| run.prompting && run.running());
    }
    if let Some(run) = LEAVING.lock().unwrap().get_mut(&serial) {
        run.close();
    }
    wait_while(&Run::running);
    let Some(mut run) = LEAVING.lock().unwrap().remove(&serial) else { return };
    run.kill();
    if let Some(child) = run.child.as_mut() {
        let _ = child.wait();
    }
    run.unused_copy().inspect(|copy| forget_copy(&run.cwd, copy));
}

/// Deletes a copy of a session that Ruddy had made for a fork and never worked in. The process
/// that made it is gone by now: Grok keeps one in use.
fn forget_copy(cwd: &str, copy: &str) {
    if let Ok(bin) = bin_in(cwd) {
        side::forget(&bin, copy);
    }
}

/// Ends the thread's run, if it has one on Grok Build. Grok Build is asked to stop the
/// turn, which also ends the command it is on; the reader records the outcome. Its input stays
/// open until it has answered (`turn_ended` closes it), or for `GOES_WITHIN`.
/// A plan that waits has no run to end: it is left unanswered.
pub fn stop<R: Runtime>(app: &AppHandle<R>, thread_id: &str) {
    if let Some(planned) = take_plan(thread_id, None) {
        update_thread(app, thread_id, true, |thread| {
            settle_approval(thread, &planned.approval, ApprovalState::Expired);
            thread.status = Status::Idle;
            thread.notice(STOPPED);
            thread.last_active_at = now_ms();
        });
    }
    let mut runs = RUNS.lock().unwrap();
    let Some(run) = runs.get_mut(thread_id) else { return };
    let again = run.stopped;
    run.stopped = true;
    // Asked twice, or with no turn to stop yet, the process is ended instead. What it left in the
    // background ends as its input is closed, and would outlive a process that is killed.
    if !again && run.waiting {
        run.close();
    } else if again || !run.cancel() {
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
        // Let readers apply the final chunks and cancellation replies during the
        // grace period, before the desktop saves the store and exits.
        drop(runs);
        thread::sleep(Duration::from_millis(300));
        runs = RUNS.lock().unwrap();
    }
    // What runs in the background ends as Grok's input is closed, and not when it is killed.
    let left: Vec<&mut Run> = runs.values_mut().filter(|run| !run.background.is_empty() && run.input.is_some()).collect();
    if !left.is_empty() {
        left.into_iter().for_each(Run::close);
        drop(runs);
        thread::sleep(Duration::from_millis(300));
        runs = RUNS.lock().unwrap();
    }
    for run in runs.values_mut() {
        run.stopped = true;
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

fn read_messages<R: Runtime>(app: AppHandle<R>, thread_id: String, serial: u64, cwd: String, stdout: ChildStdout, errors: JoinHandle<String>) {
    for line in BufReader::new(stdout).lines() {
        let Ok(line) = line else { break };
        let Ok(message) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        // The run is held only while the message is read. The thread is changed after,
        // because sending a message holds the thread first and the run second.
        let effects = match RUNS.lock().unwrap().get_mut(&thread_id).filter(|run| run.serial == serial) {
            Some(run) => Some(run.on_message(&message)),
            None => None,
        };
        let Some(effects) = effects else {
            // Another run took its place: the thread is that one's, and this one is only heard out.
            match LEAVING.lock().unwrap().get_mut(&serial) {
                Some(run) => drop(run.on_message(&message)),
                None => break,
            }
            continue;
        };
        for effect in effects {
            carry_out(&app, &thread_id, serial, &cwd, effect);
        }
    }
    // What Grok Build printed on its way out: only its last words say why it went.
    let errors = errors.join().unwrap_or_default();
    let last: Vec<&str> = errors.lines().map(str::trim).filter(|line| !line.is_empty()).rev().take(3).collect();
    let last: String = last.into_iter().rev().collect::<Vec<_>>().join("\n").chars().take(600).collect();
    ended(&app, &thread_id, serial, &cwd, last);
}

/// A cancellation on desktop exit leaves the thread busy for Store::settle to mark
/// as closed on reload. Settling it here would also hand its manager a report.
fn settle_thread<R: Runtime>(app: &AppHandle<R>, thread_id: &str, change: impl FnOnce(&mut Thread)) -> bool {
    crate::update_thread_if(app, thread_id, true, |store| !store.exiting, change)
}

/// The run's process has gone, or never came. If a later run of the thread took this one's
/// place, the thread is that run's now. Otherwise the thread says how the run ended, and a
/// message that was waiting starts the next one.
fn ended<R: Runtime>(app: &AppHandle<R>, thread_id: &str, serial: u64, cwd: &str, errors: String) {
    let over = match RUNS.lock().unwrap().get_mut(thread_id).filter(|run| run.serial == serial) {
        Some(run) => {
            run.closing = true;
            run.input = None;
            // The run's browser goes with the process. Done while this run is still the one
            // listed: a later run uses the same folder.
            app.state::<AppState>().browser.forget(thread_id);
            let answer = run.ending.take().map(|(error, _)| error);
            (run.stopped, run.settled, run.options.clone(), run.child.take(), std::mem::take(&mut run.turn), answer, run.unused_copy(), run.opened)
        }
        None => return,
    };
    let (stopped, settled, options, child, turn, answer, unused, opened) = over;
    if let Some(mut child) = child {
        let _ = child.wait();
    }
    if let Some(copy) = unused {
        let cwd = cwd.to_string();
        thread::spawn(move || forget_copy(&cwd, &copy));
    }
    let errors = match &answer {
        Some(Some(error)) => why(error),
        _ => errors,
    };
    let mut next = None;
    settle_thread(app, thread_id, |thread| {
        // What it left running went with it.
        thread.background_gone(now_ms());
        // A turn whose prompt was answered is over, though the process went before Ruddy had
        // heard all it asks about one.
        if !settled && answer == Some(None) && !stopped && turn != Turn::Goal {
            tidy(thread);
            thread.status = Status::Idle;
        } else if !settled {
            // A process that went without saying how its turn ended.
            tidy(thread);
            if turn == Turn::Goal {
                goal_settled(thread, None, false, !stopped);
            }
            if stopped {
                thread.status = Status::Idle;
                thread.notice(STOPPED);
            } else {
                thread.status = Status::Failed;
                thread.notice(if errors.is_empty() { "Grok Build stopped before it replied.".to_string() } else { errors });
            }
        }
        // A message sent just as the run was ending found no turn to steer. After a turn that
        // went well it starts the next one; otherwise it is kept, marked as not sent.
        let waiting = thread.settle_follow_ups(thread.status == Status::Idle && !stopped);
        if !waiting.is_empty() {
            thread.status = Status::Working;
            next = Some((waiting, thread.session_id.clone()));
        }
        thread.last_active_at = now_ms();
        // The thread has all of the conversation. A run that never got into it says nothing of that.
        if opened {
            phone::up_to_date(thread);
        }
    });
    let unlist = || {
        let mut runs = RUNS.lock().unwrap();
        if runs.get(thread_id).is_some_and(|run| run.serial == serial) {
            runs.remove(thread_id);
        }
    };
    let Some((waiting, resume)) = next else {
        unlist();
        return;
    };
    let folder = app.state::<AppState>().attachments.clone();
    let messages = waiting.into_iter().map(|(id, text)| Message { attachments: attach::load(&folder, &id).unwrap_or_default(), id, text }).collect();
    // The next run takes this one's place in the list as it starts.
    let args = StartArgs { thread_id: thread_id.to_string(), cwd: cwd.to_string(), messages, resume, fork: false, fork_at: None, options };
    if let Err(err) = start(app, args) {
        settle_thread(app, thread_id, |thread| {
            thread.status = Status::Failed;
            thread.notice(err);
            thread.settle_follow_ups(false);
        });
        unlist();
    }
}

/// What is left open when a turn is over can no longer be answered or finish.
fn tidy(thread: &mut Thread) {
    thread.compacting = None;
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
    if let Effect::TurnEnded(outcome) = effect {
        turn_ended(app, thread_id, serial, cwd, outcome);
    } else if let Effect::Quiet = effect {
        gone_once_quiet(thread_id, serial);
    } else if let Some((save, apply)) = worked_out(app, thread_id, cwd, effect) {
        update_thread(app, thread_id, save, apply);
    }
}

/// Keeps on disk what an effect brings, and returns what is left to change in the thread, with
/// whether that is saved at once. The end of a turn is its run's to settle (`turn_ended`).
fn worked_out<R: Runtime>(app: &AppHandle<R>, thread_id: &str, cwd: &str, effect: Effect) -> Option<(bool, Box<dyn FnOnce(&mut Thread) + Send>)> {
    match effect {
        Effect::Change { save, apply } => Some((save, apply)),
        Effect::Output { step, printed } => {
            let kept = outputs::keep(&app.state::<AppState>().outputs, thread_id, &step, &printed.output);
            Some((false, Box::new(move |thread| outputs::ended(&mut thread.items, &step, &printed, kept))))
        }
        Effect::Detail { step, detail, marks } => {
            details::keep(&app.state::<AppState>().outputs, thread_id, &step, &detail);
            let marks = marks?;
            Some((false, Box::new(move |thread| crate::agy::set_marks(thread, &step, marks))))
        }
        Effect::Picture { step, images, said, files } => {
            let state = app.state::<AppState>();
            let folder = state.pictures.clone();
            let images: Vec<&str> = images.iter().map(String::as_str).collect();
            let mut kept = pictures::keep(&folder, thread_id, &step, &images);
            if kept.is_empty() {
                kept = pictures::keep_files(&folder, thread_id, &step, &files);
            }
            if kept.is_empty() && !said.is_empty() {
                let said: Vec<&str> = said.iter().map(String::as_str).collect();
                let saved = state.browser.saved_pictures(thread_id, cwd, &said);
                kept = pictures::keep_files(&folder, thread_id, &step, &saved);
            }
            if kept.is_empty() {
                return None;
            }
            Some((
                false,
                Box::new(move |thread| {
                    for item in &mut thread.items {
                        if let Item::Tool { id, pictures, .. } = item {
                            if *id == step {
                                *pictures = kept.clone();
                            }
                        }
                    }
                }),
            ))
        }
        Effect::CommandsKept => {
            let _ = app.emit("ruddy:commands", ID);
            None
        }
        Effect::TurnEnded(_) | Effect::Quiet => None,
    }
}

/// Lets a process go that stayed for what ran in the background, now that all of it is over: a
/// while later, unless Grok has begun a turn about it, or the user has.
fn gone_once_quiet(thread_id: &str, serial: u64) {
    let thread_id = thread_id.to_string();
    thread::spawn(move || {
        thread::sleep(QUIET_AFTER_BACKGROUND);
        let mut runs = RUNS.lock().unwrap();
        let quiet = |run: &&mut Run| run.serial == serial && run.waiting && run.background.is_empty() && run.pending.is_empty();
        if let Some(run) = runs.get_mut(&thread_id).filter(quiet) {
            run.close();
            gone_within(&thread_id, serial, GOES_WITHIN);
        }
    });
}

/// Records how a turn ended. Messages that waited for it start the next turn, in the same
/// process; with none, Ruddy closes its end and the process goes, unless the turn left something
/// running in the background. A turn that failed or was stopped ends that too.
fn turn_ended<R: Runtime>(app: &AppHandle<R>, thread_id: &str, serial: u64, cwd: &str, outcome: Outcome) {
    let mut next = None;
    let mut stays = false;
    let recorded = settle_thread(app, thread_id, |thread| {
        // The thread is held here, and the run inside it: the same order as when a message is sent.
        let mut runs = RUNS.lock().unwrap();
        let mut run = runs.get_mut(thread_id).filter(|run| run.serial == serial);
        let stopped = run.as_ref().is_none_or(|run| run.stopped);
        tidy(thread);
        let went_well = outcome == Outcome::Completed && !stopped;
        let failed = matches!(outcome, Outcome::Failed(_));
        let (turn, goal_end) = run.as_mut().map_or((Turn::Words, None), |run| (std::mem::take(&mut run.turn), run.goal_end.take()));
        match turn {
            Turn::Goal => goal_settled(thread, goal_end, went_well, failed),
            // Grok said itself that the conversation was compacted, if it was.
            Turn::Compact | Turn::Words => {}
        }
        match outcome {
            Outcome::Failed(why) => {
                thread.status = Status::Failed;
                thread.notice(why);
            }
            _ if went_well => thread.status = Status::Idle,
            _ => {
                thread.status = Status::Idle;
                thread.notice(STOPPED);
            }
        }
        if let Some(run) = run.as_ref().filter(|_| went_well) {
            run.show_left(thread);
        }
        if run.as_ref().is_some_and(|run| run.opened) {
            phone::up_to_date(thread);
        }
        let waiting = thread.settle_follow_ups(went_well);
        if !waiting.is_empty() && run.is_some() {
            thread.status = Status::Working;
            next = Some(waiting);
        } else if let Some(run) = run.as_mut() {
            // A plan is answered in a run of its own, so nothing is left to wait for it here.
            stays = went_well && run.plan.is_none() && !run.background.is_empty() && run.input.is_some();
            run.waiting = stays;
            if !stays {
                run.close();
                leave_plan(thread, run, went_well);
            }
        }
        thread.last_active_at = now_ms();
    });
    if !recorded {
        return;
    }
    let Some(waiting) = next else {
        if !stays {
            gone_within(thread_id, serial, GOES_WITHIN);
        }
        return;
    };
    let folder = app.state::<AppState>().attachments.clone();
    let messages: Vec<Message> =
        waiting.into_iter().map(|(id, text)| Message { attachments: attach::load(&folder, &id).unwrap_or_default(), id, text }).collect();
    let effects = match RUNS.lock().unwrap().get_mut(thread_id).filter(|run| run.serial == serial) {
        Some(run) => run.next_turn(messages),
        None => vec![Effect::TurnEnded(Outcome::Failed("The run ended before the next message could be sent.".into()))],
    };
    for effect in effects {
        carry_out(app, thread_id, serial, cwd, effect);
    }
}

/// The sessions a process of Ruddy's has open that is no run: to take a turn back, or to ask how
/// full one is. A run that is to open the same one waits until that is over (`start`).
static BORROWED: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(Default::default);

/// Holds a session for such a process, for as long as it is kept.
struct Borrowed(String);

impl Borrowed {
    /// None while another has it.
    fn of(session: &str) -> Option<Self> {
        BORROWED.lock().unwrap_or_else(|err| err.into_inner()).insert(session.to_string()).then(|| Self(session.to_string()))
    }

    /// Returns once none has the session, or after `patience`.
    fn wait_out(session: &str, patience: Duration) {
        let until = Instant::now() + patience;
        while Instant::now() < until && BORROWED.lock().unwrap_or_else(|err| err.into_inner()).contains(session) {
            thread::sleep(Duration::from_millis(30));
        }
    }
}

impl Drop for Borrowed {
    fn drop(&mut self) {
        BORROWED.lock().unwrap_or_else(|err| err.into_inner()).remove(&self.0);
    }
}

/// Asks the thread's own process about its session, if it has one with the session open.
fn ask_run(thread_id: &str, session: &str, method: &str, params: Value, asked: Asked) -> bool {
    let mut runs = RUNS.lock().unwrap();
    let run = runs.get_mut(thread_id).filter(|run| run.opened && !run.closing && run.session.as_deref() == Some(session));
    run.is_some_and(|run| run.ask(method, params, asked).is_some())
}

/// Gives Grok's own record of a session the name Ruddy shows its thread under, so it is found by
/// that name in Grok's own list. The thread's run is told if it has one; if not, a process is
/// started for it, which opens no session.
pub fn rename(thread_id: &str, cwd: &str, session: &str, title: &str) -> Result<(), String> {
    const RENAME: &str = "_x.ai/session/rename";
    let named = json!({ "sessionId": session, "title": title });
    if ask_run(thread_id, session, RENAME, named.clone(), Asked::Other) {
        return Ok(());
    }
    let named = apart(&bin_in(cwd)?, Path::new(cwd), PATIENCE, |talk, greeting| {
        with_key(talk, greeting)?;
        let said = talk.ask(RENAME, named)?;
        if unwrapped(&said)["success"] == false { Err("Grok Build did not take the name.".into()) } else { Ok(()) }
    });
    phone::opened(cwd, session);
    named
}

/// What fills the session's context now, as `_x.ai/session/info` says: its `context`. The thread's
/// run is asked if it has the session open. With no run, a process of its own opens the session,
/// unless what Grok said last is of a conversation as long as the thread's, `used` tokens. No turn
/// is started, and nothing goes to a model. None where Grok does not say.
pub fn context_now(thread_id: &str, cwd: &str, session: &str, used: Option<u64>) -> Option<Value> {
    const INFO: &str = "_x.ai/session/info";
    let params = json!({ "sessionId": session });
    let before = || FILLED.lock().unwrap_or_else(|err| err.into_inner()).get(session).cloned();
    let (tell, told) = mpsc::channel();
    if ask_run(thread_id, session, INFO, params.clone(), Asked::Told(tell)) {
        let said = told.recv_timeout(Duration::from_secs(3)).ok().and_then(Result::ok);
        return said.map(|said| unwrapped(&said)["context"].clone()).filter(Value::is_object).or_else(before);
    }
    if let Some(known) = before().filter(|known| used.is_some() && known["used"].as_u64() == used) {
        return Some(known);
    }
    // Looked at once the session is held: a run that starts after this waits for it to be let go.
    let held = Borrowed::of(session)?;
    if has_run(thread_id) {
        return before();
    }
    let said = bin_in(cwd).and_then(|bin| {
        apart(&bin, Path::new(cwd), PATIENCE, |talk, greeting| {
            with_key(talk, greeting)?;
            talk.open(session, cwd)?;
            talk.ask(INFO, params)
        })
    });
    phone::opened(cwd, session);
    drop(held);
    let context = said.map(|said| unwrapped(&said)["context"].clone()).ok().filter(Value::is_object);
    if let Some(context) = &context {
        keep_filled(session, context);
    }
    context.or_else(before)
}

/// Stops one thing Grok left running in the background. Grok says when it has, and the card says
/// so. With no process left to ask, it went with the process.
pub fn stop_background<R: Runtime>(app: &AppHandle<R>, thread_id: &str, task: &str) -> Result<(), String> {
    let asked = {
        let mut runs = RUNS.lock().unwrap();
        runs.get_mut(thread_id).filter(|run| run.background.contains_key(task)).is_some_and(|run| {
            let params = json!({ "sessionId": run.session, "taskId": task });
            run.ask("_x.ai/task/kill", params, Asked::Kill(task.to_string())).is_some()
        })
    };
    if !asked {
        update_thread(app, thread_id, true, |thread| thread.background_ended(task, BackgroundState::Stopped, now_ms()));
    }
    Ok(())
}

/// The threads whose last turn is being undone.
static UNDOING: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(Default::default);

struct Undoing(String);

impl Drop for Undoing {
    fn drop(&mut self) {
        UNDOING.lock().unwrap_or_else(|err| err.into_inner()).remove(&self.0);
    }
}

/// The prompt an undo of the turn that begins at `start` goes back to before: the first of the
/// turn's in Grok's record. None where Grok never had it, and only the thread has to let it go.
fn undone_from(thread: &Thread, start: usize, points: &[Point]) -> Result<Option<u64>, String> {
    let read = |item: &Item| matches!(item, Item::User { follow_up: None, .. });
    let known: HashSet<&str> = thread.items[start..]
        .iter()
        .filter(|item| read(item))
        .flat_map(|item| match item {
            Item::User { id, turn_id, .. } => [Some(id.as_str()), turn_id.as_deref()],
            _ => [None, None],
        })
        .flatten()
        .collect();
    if let Some(point) = points.iter().find(|point| known.contains(point.message.as_str())) {
        return Ok(Some(point.index));
    }
    // Grok did not name it, as it does not where a turn failed: it came after the turn before.
    let Item::User { after, text, .. } = &thread.items[start] else { return Err("There is no turn to undo.".into()) };
    let next = match after {
        Some(after) => prompt_at(after).map(|before| before + 1),
        None => (!thread.items[..start].iter().any(read)).then_some(0),
    };
    let next = next.ok_or("Ruddy does not know where the last turn began, so nothing was undone.")?;
    match points.iter().find(|point| point.index >= next) {
        Some(point) => Ok(Some(point.index)),
        // `/compact` and the like are no prompts of the session's: what they did stays done.
        None if text.trim_start().starts_with('/') => Err("Grok Build cannot undo one of its own commands.".into()),
        None => Ok(None),
    }
}

/// Takes the thread's last turn out of the conversation, in Grok's own record
/// (`_x.ai/rewind/execute`) and in Ruddy's. Files the turn changed stay as they are. No turn is
/// started, and none of the plan is used.
pub fn undo<R: Runtime>(app: &AppHandle<R>, thread_id: &str) -> Result<(), String> {
    let (thread, cwd) = {
        let state = app.state::<AppState>();
        let store = state.store.lock().unwrap();
        let thread = store.data.threads.iter().find(|t| t.id == thread_id).cloned().ok_or("That thread is no longer there.")?;
        let cwd = store.data.projects.iter().find(|p| p.id == thread.project_id).map(|p| p.path.clone()).ok_or("That project is no longer in Ruddy.")?;
        (thread, cwd)
    };
    if matches!(thread.status, Status::Working | Status::Waiting) {
        return Err("The agent is at work in this thread. Stop it first, then undo.".into());
    }
    let start = thread.last_turn().ok_or("There is no turn to undo.")?;
    let session = thread.session_id.clone().ok_or("There is no turn to undo.")?;
    if !UNDOING.lock().unwrap_or_else(|err| err.into_inner()).insert(thread_id.to_string()) {
        return Err("The last turn is being undone already.".into());
    }
    let _undoing = Undoing(thread_id.to_string());
    // A turn made on the phone since would go as well, before the user has seen that it is there.
    if catch_up_thread(app, thread_id)? {
        return Err("A turn from your phone has just come in. Undo again to take that one back.".into());
    }

    // The thread's process goes first, as Grok lets one at a time have the session. So does what
    // it left in the background: a turn that Grok began about that would bring the undone one back.
    if let Some(run) = RUNS.lock().unwrap().get_mut(thread_id).filter(|run| run.waiting) {
        run.close();
        gone_within(thread_id, run.serial, GOES_WITHIN);
    }
    let gone_by = Instant::now() + GOES_WITHIN + Duration::from_secs(1);
    let held = loop {
        // Held before the run is looked for: one that starts after that waits.
        match Borrowed::of(&session) {
            Some(held) if !has_run(thread_id) => break held,
            _ if Instant::now() >= gone_by => return Err("Grok Build is still finishing its last turn. Try again in a moment.".into()),
            _ => thread::sleep(Duration::from_millis(40)),
        }
    };
    let undone = apart(&bin_in(&cwd)?, Path::new(&cwd), UNDOES_WITHIN, |talk, greeting| {
        with_key(talk, greeting)?;
        talk.open(&session, &cwd)?;
        let points = points_in(&talk.ask("_x.ai/rewind/points", json!({ "sessionId": session }))?);
        let from = match undone_from(&thread, start, &points) {
            Ok(from) => from,
            Err(why) => return Ok(Err(why)),
        };
        if let Some(from) = from {
            // Without `force` Grok only says what it would do.
            let back = json!({ "sessionId": session, "targetPromptIndex": from, "mode": "conversation_only", "force": true });
            let said = talk.ask("_x.ai/rewind/execute", back)?;
            let said = unwrapped(&said);
            if said["success"] != true {
                return Err(said["error"].as_str().unwrap_or("it did not say why").to_string());
            }
        }
        // How full it is now. Should Grok not say, the next turn does.
        let info = talk.ask("_x.ai/session/info", json!({ "sessionId": session })).unwrap_or_default();
        Ok(Ok(unwrapped(&info)["context"].clone()))
    });
    drop(held);
    let context = undone.map_err(|said| format!("Grok Build could not undo the turn: {}", why(&said)))??;
    FILLED.lock().unwrap_or_else(|err| err.into_inner()).remove(&session);
    keep_filled(&session, &context);

    let known: HashSet<String> = thread.items.iter().filter_map(|item| if let Item::User { id, .. } = item { Some(id.clone()) } else { None }).collect();
    let sets_goal = |item: &Item| match item {
        Item::User { id, text, attachments, follow_up: None, .. } if attachments.is_empty() => {
            matches!(command_of(&[Message { id: id.clone(), text: text.clone(), attachments: Vec::new() }]), Some(Own::Goal(_)))
        }
        _ => false,
    };
    // Grok lets go of it as well.
    let goal_goes = thread.goal.is_some() && thread.items[start..].iter().any(sets_goal);
    let first = match &thread.items[start] {
        Item::User { id, .. } => id.clone(),
        _ => return Err("There is no turn to undo.".into()),
    };
    update_thread(app, thread_id, true, move |thread| {
        let at = thread.items.iter().position(|item| matches!(item, Item::User { id, .. } if *id == first));
        thread.undo_turn(&first, &known);
        if let Some(at) = at {
            phone::undone(thread, at);
        }
        if goal_goes {
            thread.goal = None;
        }
        thread.tokens = crate::context::grok_counted(thread.tokens.take(), &context);
        if thread.status == Status::Failed {
            thread.status = Status::Idle;
        }
        thread.notice(crate::codex::UNDID);
        thread.last_active_at = now_ms();
        phone::up_to_date(thread);
    });
    Ok(())
}

/// What the strip over the composer does to the thread's goal. Grok keeps a goal it has paused
/// with its session, and takes it up again; one it no longer has is set again (`Run::answered`).
pub fn goal_do<R: Runtime>(app: &AppHandle<R>, thread_id: &str, action: &str) -> Result<(), String> {
    let (goal, project, working) = {
        let state = app.state::<AppState>();
        let store = state.store.lock().unwrap();
        let thread = store.data.threads.iter().find(|t| t.id == thread_id).ok_or("That thread is no longer there.")?;
        (thread.goal.clone(), thread.project_id.clone(), matches!(thread.status, Status::Working | Status::Waiting))
    };
    let goal = goal.ok_or("This thread has no goal.")?;
    match action {
        "goal-dismiss" | "goal-clear" => {
            // A goal at work is the turn under way, and ends with it.
            if action == "goal-clear" && working && goal.state == GoalState::Active {
                crate::runner::stop(app, thread_id);
            }
            update_thread(app, thread_id, true, |thread| thread.goal = None);
            Ok(())
        }
        "goal-resume" => {
            if working {
                return Err("The agent is at work in this thread.".into());
            }
            let again = Choice::Resume { thread_id: thread_id.to_string() };
            crate::dispatch_as(app, &project, "/goal resume", again, goal.options, Vec::new(), How::default()).map(|_| ())
        }
        _ => Err("Ruddy does not know that.".into()),
    }
}

/// What `grok` is told for one question outside any thread. The shape of the answer is asked for
/// in the question's own words: told a shape with `--json-schema`, this Grok goes on without end.
fn once_args(model: Option<&str>, effort: Option<&str>, text: &str) -> Result<Vec<String>, String> {
    let options = RunOptions { model: model.map(str::to_string), effort: effort.map(str::to_string), ..Default::default() };
    let settings = Settings::from(&options)?;
    let mut args: Vec<String> = ["-p", text, "--output-format", "json", "--no-memory", "--disallowed-tools", "run_terminal_cmd,write,search_replace"].map(str::to_string).to_vec();
    for (flag, value) in [("--model", settings.model), ("--reasoning-effort", settings.effort)] {
        args.extend(value.into_iter().flat_map(|value| [flag.to_string(), value]));
    }
    Ok(args)
}

/// The answer in what print mode printed, and the session it was given in.
fn once_answer(printed: &str) -> (Option<String>, Result<Value, String>) {
    let unread = || "Grok Build’s answer could not be read.".to_string();
    let Ok(out) = serde_json::from_str::<Value>(printed.trim()) else { return (None, Err(unread())) };
    let session = out["sessionId"].as_str().filter(|id| side::whole_id(id)).map(str::to_string);
    let said = out["text"].as_str().or(out["result"].as_str());
    let answer = if out["type"] == "error" || out["is_error"] == true {
        let words = out["message"].as_str().or(said).and_then(|words| words.lines().next()).filter(|words| !words.is_empty());
        Err(format!("{NAME}: {}", why(words.unwrap_or("it could not answer."))))
    } else {
        said.and_then(crate::assemble::json_in).ok_or_else(unread)
    };
    (session, answer)
}

/// Asks one question outside any thread, in print mode, and gives back its answer as JSON. It may
/// not run commands or write files. The session it makes for that is deleted.
pub fn once(cwd: &Path, model: Option<&str>, effort: Option<&str>, text: &str, patience: Duration) -> Result<Value, String> {
    let bin = find().ok_or("Grok Build is not installed.")?;
    let mut command = crate::sys::command(&bin);
    command.current_dir(cwd).args(once_args(model, effort, text)?);
    let (session, answer) = once_answer(&crate::assemble::run_for(command, "", NAME, patience)?);
    if let Some(session) = session {
        let _ = ask_grok(&bin, &["sessions", "delete", &session], None);
    }
    answer
}

mod phone;
pub mod side;

pub use phone::{catch_up_all, catch_up_thread, maybe_catch_up_on_open};

#[cfg(test)]
mod tests;
