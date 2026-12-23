//! Runs a thread's turns on Pi, through its RPC mode.
//!
//! A run is one `pi --mode rpc` process, started in the project folder. The two
//! sides exchange JSON, one object to a line. Ruddy asks what the session is set
//! to, brings it to the model and the thinking level that were picked, and sends
//! the prompt. Pi reports what the agent says a few words at a time, and each
//! step as it starts and ends, and says when it has nothing left to do
//! (`agent_settled`). When a turn ends with nothing waiting, Ruddy closes its end
//! and the process goes.
//!
//! What is different from the other agents:
//!
//! - Pi runs on whichever model providers the user has connected, so a model is
//!   named with its provider: `openai-codex/gpt-6.1-sol`. The providers are
//!   Pi's own (`pi/providers.rs`).
//! - Pi never asks before it acts. The asking in Ask first is Ruddy's: it loads
//!   a small extension into the run (`pi/gate.ts`), which holds a step that
//!   changes something until Ruddy has answered for the user. Read only gives
//!   Pi its reading tools alone, and the same extension refuses the rest.
//! - Ruddy picks the id of a new session, so it knows it before Pi says anything.
//! - A fork is Pi's own: the run opens the parent's session, has Pi copy it up to
//!   a message (`fork`) or whole (`clone`), and carries the copy on. Where a turn
//!   ended is the id of the last entry in Pi's record of the session.
//! - A message sent mid-turn is steered in: Pi hands it to the agent after the
//!   step it is on.
//! - Pi compacts the conversation by itself, inside a turn, and says so
//!   (`compaction_end`): the thread says it too. Compact asks Pi for one with its
//!   own `compact`, between turns; the words after `/compact` say what to keep.
//!
//! Checked against Pi 1.5.2; compaction against Pi 1.7.0.

use crate::agents::{self, AgentStatus, ModeOption, ModelOption, Options};
use crate::model::{now_ms, new_id, ApprovalState, Attachment, AttachmentKind, Item, Page, Ran, RunOptions, Status, Thread, Tokens, ToolState};
use crate::report::{McpServer, McpState};
use crate::runner::{first_line, relative, show_thought, Answer, Message, StartArgs, WHOLE};
use crate::store::expire_approvals;
use crate::{attach, browser, chrome, context, details, outputs, pane, pictures, update_thread, AppState};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, LazyLock, Mutex, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime};
use tauri::{AppHandle, Manager, Runtime};

pub mod providers;
pub mod side;

/// The id threads and picks carry for this agent: the name of its command.
pub const ID: &str = "pi";
pub const NAME: &str = "Pi";

/// What Pi may do without asking: value, name, description, risky. The values are Ruddy's
/// own: Pi has no modes.
pub const MODES: [(&str, &str, &str, bool); 3] = [
    ("read", "Read only", "reads and answers, changes nothing and runs no commands", false),
    ("ask", "Ask first", "asks before changing files or running commands", false),
    ("full", "Full access", "changes files and runs commands without asking, as Pi does by itself", true),
];

/// The mode a run gets when none was picked.
pub const USUAL_MODE: &str = "ask";

/// Pi's thinking levels, lowest first.
const LEVELS: [&str; 7] = ["off", "minimal", "low", "medium", "high", "xhigh", "max"];
/// The tools a read-only run is given.
const READS: &str = "read,grep,find,ls";
/// The extension Ruddy loads into every run.
const GATE: &str = include_str!("pi/gate.ts");
/// What the extension puts in front of a question that is Ruddy's to answer.
const MARK: &str = "ruddy-gate:";

/// How long a process may take to go once Ruddy has closed its end.
const GOES_WITHIN: Duration = Duration::from_secs(5);
/// How long Pi may take over a question that starts no turn.
const PATIENCE: Duration = Duration::from_secs(20);
/// How long what Pi listed is believed while its files have not changed.
const LISTED_FOR: Duration = Duration::from_secs(600);
/// The same, for a list with no models: it is the one that changes when a provider is added.
const UNSURE_FOR: Duration = Duration::from_secs(20);
/// How often what the agent is saying is passed on to the window while it is still coming.
const SHOWN_EVERY: Duration = Duration::from_millis(90);
/// How often what a running command has printed so far is shown again.
const PRINTED_EVERY: Duration = Duration::from_millis(250);

/// Where Ruddy keeps the little it writes for Pi. Set once, as the app starts.
static WORK: OnceLock<PathBuf> = OnceLock::new();

/// Says where Ruddy's own files for Pi go: a folder in the app data.
pub fn settle(dir: &Path) {
    let _ = WORK.set(dir.to_path_buf());
}

fn work_dir() -> PathBuf {
    WORK.get().cloned().unwrap_or_else(|| std::env::temp_dir().join("ruddy-pi"))
}

/// Writes one of Ruddy's own files for Pi into its folder, unless it is there already, and says where it is.
fn own_file(name: &str, text: &str) -> Result<PathBuf, String> {
    let folder = work_dir();
    let file = folder.join(name);
    if std::fs::read_to_string(&file).is_ok_and(|was| was == text) {
        return Ok(file);
    }
    std::fs::create_dir_all(&folder)
        .and_then(|()| std::fs::write(&file, text))
        .map_err(|err| format!("Could not write {}: {err}", file.display()))?;
    Ok(file)
}

/// Pi's command.
pub fn find() -> Option<PathBuf> {
    agents::find_bin("pi")
}

/// Pi's own folder, where it keeps its sessions, its sign-ins and its settings.
fn pi_home(env: &[(String, String)]) -> Option<PathBuf> {
    let named = env.iter().find(|(name, _)| name == "PI_CODING_AGENT_DIR").map(|(_, home)| PathBuf::from(home));
    named
        .or_else(|| std::env::var_os("PI_CODING_AGENT_DIR").filter(|home| !home.is_empty()).map(PathBuf::from))
        .or_else(|| crate::sys::home_var().map(|home| PathBuf::from(home).join(".pi").join("agent")))
}

/// Pi's own folder for the user's runs.
pub(crate) fn home() -> Option<PathBuf> {
    pi_home(&[])
}

/// A model as Pi names one: the provider it is reached through, and its id there.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Route {
    provider: String,
    model: String,
}

impl Route {
    /// From the picker's value: `openai-codex/gpt-6.1-sol`. A model's own id may have slashes in it.
    fn picked(value: &str) -> Option<Self> {
        let (provider, model) = value.split_once('/')?;
        Self::of(provider, model)
    }

    fn of(provider: &str, model: &str) -> Option<Self> {
        let plain = |text: &str, more: &str| {
            !text.is_empty() && text.len() <= 160 && text.chars().all(|c| c.is_ascii_alphanumeric() || "-._".contains(c) || more.contains(c))
        };
        (plain(provider, "") && plain(model, ":/@~[]+")).then(|| Self { provider: provider.into(), model: model.into() })
    }

    /// From a model as Pi describes one.
    fn told(model: &Value) -> Option<Self> {
        Self::of(model["provider"].as_str()?, model["id"].as_str()?)
    }

    fn value(&self) -> String {
        format!("{}/{}", self.provider, self.model)
    }
}

/// What a run asks Pi for, worked out from the pickers before anything starts.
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
            Some(model) => Some(Route::picked(&model).ok_or_else(|| format!("“{model}” is not a model of Pi."))?),
            None => None,
        };
        if let Some(effort) = &options.effort {
            if !LEVELS.contains(&effort.as_str()) {
                return Err(format!("“{effort}” is not a thinking level Pi has."));
            }
        }
        let picked = options.mode.as_deref().unwrap_or(USUAL_MODE);
        let (mode, ..) = MODES.iter().find(|(value, ..)| *value == picked).ok_or_else(|| format!("“{picked}” is not a mode Ruddy has for Pi."))?;
        match options.speed.as_deref() {
            None | Some("standard") => {}
            Some(other) => return Err(format!("Pi has no “{other}” speed.")),
        }
        Ok(Self { route, effort: options.effort.clone(), mode })
    }
}

/// Whether Pi can take these files. It reads pictures and text, not PDFs.
pub fn check(attachments: &[Attachment]) -> Result<(), String> {
    match attachments.iter().find(|file| file.kind == AttachmentKind::Pdf) {
        Some(pdf) => Err(format!("Pi cannot read PDFs. Take {} off, or send it with a Claude Code model.", pdf.name)),
        None => Ok(()),
    }
}

/// Messages as Pi takes a prompt: one text, and the pictures beside it. `images` says
/// whether the model the session is on reads pictures.
fn prompt_of(messages: &[Message], images: bool) -> Result<(String, Vec<Value>), String> {
    let mut parts: Vec<String> = Vec::new();
    let mut pictures = Vec::new();
    for message in messages {
        check(&message.attachments)?;
        for file in &message.attachments {
            match file.kind {
                AttachmentKind::Image if !images => {
                    return Err(format!("This model of Pi cannot read pictures. Take {} off, or pick another model.", file.name));
                }
                AttachmentKind::Image => pictures.push(json!({ "type": "image", "data": file.data, "mimeType": file.media_type })),
                _ => parts.push(attach::as_text(file)),
            }
        }
        if !message.text.is_empty() {
            parts.push(message.text.clone());
        }
    }
    Ok((parts.join("\n\n"), pictures))
}

/// The thinking levels a model takes, lowest first, read as Pi itself reads them: a level
/// the model maps to nothing is out, and the two highest are in only where it names them.
fn levels_of(model: &Value) -> Vec<String> {
    if model["reasoning"] != true {
        return Vec::new();
    }
    let map = &model["thinkingLevelMap"];
    LEVELS
        .iter()
        .filter(|level| match map.get(**level) {
            Some(Value::Null) => false,
            Some(_) => true,
            None => !matches!(**level, "xhigh" | "max"),
        })
        .map(|level| level.to_string())
        .collect()
}

fn reads_pictures(model: &Value) -> bool {
    model["input"].as_array().is_some_and(|kinds| kinds.iter().any(|kind| kind == "image"))
}

/// A provider's name for a heading, from its id: Pi's list of models carries only the id.
/// The names Pi itself gives are used where Ruddy has them (`providers::name_of`).
fn provider_name(id: &str) -> String {
    if let Some(known) = providers::name_of(id) {
        return known;
    }
    let known = match id {
        "openai" => "OpenAI",
        "openai-codex" => "OpenAI Codex",
        "github-copilot" => "GitHub Copilot",
        "openrouter" => "OpenRouter",
        "xai" => "xAI",
        "deepseek" => "DeepSeek",
        "zai" => "Z.AI",
        "nvidia" => "NVIDIA",
        "minimax" => "MiniMax",
        "huggingface" => "Hugging Face",
        "opencode" => "OpenCode Zen",
        "google-vertex" => "Google Vertex AI",
        _ => "",
    };
    if !known.is_empty() {
        return known.to_string();
    }
    id.split(['-', '_'])
        .filter(|word| !word.is_empty())
        .map(|word| {
            let mut letters = word.chars();
            letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// How Pi is started: its command, and what a test adds to keep it away from the user's own.
#[derive(Clone, Debug)]
pub(crate) struct Launch {
    bin: PathBuf,
    env: Vec<(String, String)>,
    /// The model for a run that picked none.
    model: Option<String>,
}

impl Launch {
    pub(crate) fn found() -> Result<Self, String> {
        let bin = find().ok_or("Pi is not installed.")?;
        // RUDDY_PI_MODEL sets the model for runs that did not pick one, e.g. a cheaper one while testing.
        let model = std::env::var("RUDDY_PI_MODEL").ok().filter(|model| !model.is_empty());
        Ok(Self { bin, env: Vec::new(), model })
    }

    pub(crate) fn bin(&self) -> &Path {
        &self.bin
    }

    pub(crate) fn env(&self) -> &[(String, String)] {
        &self.env
    }

    /// Pi in its RPC mode, in `cwd`, with pipes to talk through.
    fn command(&self, cwd: &Path) -> Command {
        let mut command = crate::sys::command(&self.bin);
        command.arg("--mode").arg("rpc").current_dir(cwd).env("PATH", agents::child_path());
        for (name, value) in &self.env {
            command.env(name, value);
        }
        command.stdin(Stdio::piped()).stdout(Stdio::piped());
        command
    }
}

/// A short exchange with Pi that starts no turn: a question at a time, each waited for.
struct Talk {
    child: Child,
    stdin: Option<ChildStdin>,
    answers: mpsc::Receiver<Value>,
    next: u64,
    deadline: Instant,
}

impl Talk {
    fn start(mut command: Command) -> Result<Self, String> {
        let mut child = command.stderr(Stdio::null()).spawn().map_err(|err| format!("Could not start Pi: {err}"))?;
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            let _ = child.kill();
            return Err("Could not connect to Pi.".into());
        };
        let (found, answers) = mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                if let Ok(message) = serde_json::from_str::<Value>(&line) {
                    if message["type"] == "response" && found.send(message).is_err() {
                        break;
                    }
                }
            }
        });
        Ok(Self { child, stdin: Some(stdin), answers, next: 1, deadline: Instant::now() + PATIENCE })
    }

    fn ask(&mut self, mut command: Value) -> Result<Value, String> {
        let id = format!("q{}", self.next);
        self.next += 1;
        command["id"] = json!(id);
        let stdin = self.stdin.as_mut().ok_or("Pi has gone.")?;
        writeln!(stdin, "{command}").and_then(|()| stdin.flush()).map_err(|err| format!("Could not reach Pi: {err}"))?;
        loop {
            let left = self.deadline.saturating_duration_since(Instant::now());
            let message = self.answers.recv_timeout(left).map_err(|_| "Pi did not answer.".to_string())?;
            if message["id"] == id.as_str() {
                return if message["success"] == true {
                    Ok(message["data"].clone())
                } else {
                    Err(message["error"].as_str().unwrap_or("Pi reported an error.").to_string())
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

/// A model in Pi's list.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Listed {
    route: Route,
    name: String,
    /// The thinking levels it takes, lowest first.
    levels: Vec<String>,
}

/// What Pi can run on, as it listed it: the models of every provider that is ready.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Listing {
    models: Vec<Listed>,
    /// The model Pi starts a new session on by itself.
    usual: Option<Route>,
    /// The thinking level it starts at, from the same answer.
    usual_level: Option<String>,
    /// The user's own prompts, skills and extension commands, each asked for with a slash.
    commands: Vec<agents::CommandOption>,
}

impl Listing {
    /// The providers the models come from, in the order Pi lists them.
    fn providers(&self) -> Vec<&str> {
        let mut seen: Vec<&str> = Vec::new();
        for model in &self.models {
            if !seen.contains(&model.route.provider.as_str()) {
                seen.push(&model.route.provider);
            }
        }
        seen
    }
}

fn read_listing(models: &Value, state: &Value) -> Listing {
    let models = models["models"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|model| {
            let route = Route::told(model)?;
            let name = model["name"].as_str().filter(|name| !name.is_empty()).unwrap_or(&route.model).to_string();
            Some(Listed { name, levels: levels_of(model), route })
        })
        .collect();
    let usual_level = state["thinkingLevel"].as_str().filter(|level| !level.is_empty()).map(str::to_string);
    Listing { models, usual: Route::told(&state["model"]), usual_level, commands: Vec::new() }
}

/// What Pi says a message can ask for by name: saved prompts, skills (`skill:name`) and the
/// commands its extensions add. Pi's own terminal commands are not among them, and would not run.
fn read_commands(answer: &Value) -> Vec<agents::CommandOption> {
    let mut seen = std::collections::HashSet::new();
    answer["commands"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|command| {
            let name = command["name"].as_str().filter(|name| agents::is_command_name(name))?;
            seen.insert(name.to_string())
                .then(|| agents::CommandOption::new(name, format!("/{name}"), command["description"].as_str().unwrap_or_default(), ""))
        })
        .collect()
}

/// Asks Pi what it can run on, in a session that is never saved and gets no prompt. This
/// uses none of the user's allowance, and nothing is fetched. Takes a moment.
fn list(launch: &Launch) -> Result<Listing, String> {
    let folder = work_dir();
    std::fs::create_dir_all(&folder).map_err(|err| format!("Could not make {}: {err}", folder.display()))?;
    let mut command = launch.command(&folder);
    // Nothing of a project's, and no servers: the models are asked for, and what the user's own
    // prompts, skills and extensions add by name.
    command.args(["--no-session", "--offline", "--no-mcp", "--no-context-files", "--no-themes"]);
    let mut talk = Talk::start(command)?;
    let listing = (|| -> Result<Listing, String> {
        let models = talk.ask(json!({ "type": "get_available_models" }))?;
        let state = talk.ask(json!({ "type": "get_state" })).unwrap_or_default();
        let mut listing = read_listing(&models, &state);
        // A Pi that does not know the question lists none.
        listing.commands = talk.ask(json!({ "type": "get_commands" })).map(|answer| read_commands(&answer)).unwrap_or_default();
        Ok(listing)
    })();
    talk.end();
    listing
}

/// What Pi listed for each project.
static IN_PROJECTS: agents::PerProject = agents::PerProject::new();

/// Whether the project in `cwd` has anything of its own that Pi would read: its `.pi` folder, or
/// skills in `.agents/skills` there or above it, up to the top of its repository.
fn has_its_own(cwd: &Path, home: Option<&Path>) -> bool {
    cwd.join(".pi").is_dir() || agents::project_folders(cwd, home).iter().any(|folder| folder.join(".agents/skills").is_dir())
}

/// The prompts, skills and extension commands Pi has in the project in `cwd`, with the user's own
/// among them. Pi itself is asked, as `list` does: it reads a project's files only where the user
/// told it to trust the project, and a run there has no more than it says here. A project with
/// nothing for Pi starts no process.
pub fn project_commands(cwd: &str) -> Result<Vec<agents::CommandOption>, String> {
    let folder = Path::new(cwd);
    if !has_its_own(folder, agents::real_home().as_deref()) {
        return Ok(Vec::new());
    }
    let launch = launch_in(cwd)?;
    let mut places: Vec<PathBuf> = [".pi/prompts", ".pi/skills", ".pi/extensions", ".pi/settings.json", ".agents/skills"].map(|place| folder.join(place)).into();
    places.extend(pi_home(&launch.env).map(|home| home.join("trust.json")));
    IN_PROJECTS.get(folder, &places, || {
        let mut command = launch.command(folder);
        command.args(["--no-session", "--offline", "--no-mcp", "--no-context-files", "--no-themes"]);
        let mut talk = Talk::start(command)?;
        let answer = talk.ask(json!({ "type": "get_commands" }));
        talk.end();
        Ok(read_commands(&answer?))
    })
}

/// When one of Pi's own files last changed, and how long it is. Ruddy opens none of them here.
fn file_mark(home: Option<&Path>, name: &str) -> Option<(SystemTime, u64)> {
    let about = home?.join(name).metadata().ok()?;
    Some((about.modified().ok()?, about.len()))
}

type Marks = [Option<(SystemTime, u64)>; 3];

/// What a listing depends on: Pi's sign-ins, the endpoints the user added, and the lists Pi fetched.
fn marks(launch: &Launch) -> Marks {
    let home = pi_home(&launch.env);
    ["auth.json", "models.json", "models-store.json"].map(|name| file_mark(home.as_deref(), name))
}

/// What Pi listed last, and what it was true of.
struct Known {
    bin: PathBuf,
    marks: Marks,
    at: Instant,
    listing: Result<Listing, String>,
}

/// Held while Pi is asked, so two askers share one answer.
static KNOWN: LazyLock<Mutex<Option<Known>>> = LazyLock::new(Default::default);

/// What Pi can run on. Check again asks it even if the list is recent and its files are unchanged.
fn listing(launch: &Launch, fresh: bool) -> Result<Listing, String> {
    let marks = marks(launch);
    let mut known = KNOWN.lock().unwrap();
    if let Some(known) = known.as_ref() {
        let sure = known.listing.as_ref().is_ok_and(|listing| !listing.models.is_empty());
        let keep_for = if sure { LISTED_FOR } else { UNSURE_FOR };
        if !fresh && known.at.elapsed() < keep_for && known.bin == launch.bin && known.marks == marks {
            return known.listing.clone();
        }
    }
    let listing = list(launch);
    *known = Some(Known { bin: launch.bin.clone(), marks, at: Instant::now(), listing: listing.clone() });
    listing
}

/// Forgets what Pi listed: a provider was added or taken away.
pub(crate) fn forget_listing() {
    *KNOWN.lock().unwrap() = None;
}

/// Whether Pi is there and has a provider to run on. Its threads are run from here.
pub fn status() -> AgentStatus {
    let mut status = AgentStatus {
        id: ID.into(),
        name: NAME.into(),
        supported: true,
        hint: Some("not installed".into()),
        // Pi signs in to model providers, several at once: Settings has a page for them.
        providers: true,
        ..Default::default()
    };
    let Ok(launch) = Launch::found() else {
        return status;
    };
    status.installed = true;
    status.version = agents::version(&launch.bin);
    status.path = Some(agents::short_path(&launch.bin));
    match listing(&launch, false) {
        Ok(listing) if !listing.models.is_empty() => {
            let from = listing.providers();
            status.signed_in = Some(true);
            status.hint = None;
            status.plan = Some(match from.as_slice() {
                [only] => provider_name(only),
                many => format!("{} providers", many.len()),
            });
        }
        Ok(_) => {
            status.signed_in = Some(false);
            status.hint = Some("add a provider".into());
        }
        Err(_) => {
            status.signed_in = None;
            status.hint = Some("sign-in unknown".into());
        }
    }
    status
}

/// The models, thinking levels and modes to offer, as Pi lists them.
pub fn options(fresh: bool) -> Result<Options, String> {
    let launch = Launch::found()?;
    Ok(offered(&listing(&launch, fresh)?))
}

/// Where Pi's own model and level are kept, for saying where Default came from.
pub const SETTINGS_FROM: &str = "~/.pi/agent/settings.json";

fn offered(listing: &Listing) -> Options {
    // The model Pi would start on by itself leads its provider, and that provider leads the rest.
    let mut models: Vec<&Listed> = listing.models.iter().collect();
    if let Some(usual) = &listing.usual {
        models.sort_by_key(|model| (model.route.provider != usual.provider, model.route != *usual));
    }
    // Default is the model and level Pi starts on: the level only where that model takes it.
    let usual = listing.usual.as_ref().and_then(|usual| listing.models.iter().find(|model| model.route == *usual));
    let default_effort = usual.and(listing.usual_level.clone()).filter(|level| usual.is_some_and(|model| model.levels.contains(level)));
    Options {
        models: models
            .into_iter()
            .map(|model| ModelOption {
                value: Some(model.route.value()),
                name: model.name.clone(),
                description: format!("{} · {}", provider_name(&model.route.provider), model.route.model),
                resolved: Some(model.route.value()),
                efforts: model.levels.clone(),
                // The picker hides a mode called auto from models that cannot take Claude Code's. None here is.
                auto_mode: true,
                fast: false,
                group: Some(provider_name(&model.route.provider)),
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
        commands: with_compact(&listing.commands),
        default_model: usual.map(|model| model.route.value()),
        default_effort,
        default_source: usual.map(|_| SETTINGS_FROM.to_string()),
    }
}

/// The session a run works in.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Opening {
    /// A new one, under an id Ruddy picked.
    New(String),
    /// Pi's own id of the session to carry on.
    Resume(String),
    /// A copy of the session `parent`: up to the entry `at` of its record, or all of it.
    Fork { parent: String, at: Option<String> },
}

/// What Ruddy asked Pi, kept until the answer comes back under the same id.
#[derive(Debug)]
enum Asked {
    /// What the session is set to.
    State,
    /// The parent's record, to find where a fork is cut.
    Record,
    /// The copy a fork works in.
    Copy,
    Model,
    Level,
    /// A turn. Pi answers as soon as it has taken the prompt.
    Prompt,
    /// A message for the turn under way, under the ids of its items in the thread.
    Steer(Vec<String>),
    /// Where the session's record stands now that a turn is over. `since` says the question
    /// named the last place Ruddy knew.
    Leaf { outcome: Outcome, since: bool },
    /// How full the context is, and what the session has used.
    Stats,
    /// A compaction the user asked for, under the ids of their message's items in the thread.
    Compact(Vec<String>),
    /// Nothing to do with the answer.
    Other,
}

/// An approval the user has not answered yet.
#[derive(Debug)]
struct Pending {
    /// The id Pi's extension asked under. The answer goes back under the same one.
    request: String,
    /// It is a step of the browser Ruddy gave the run.
    ours: bool,
}

/// A step the agent has started.
#[derive(Debug)]
struct Call {
    /// The step's item in the thread.
    item: String,
    /// The tool, as the thread names it.
    tool: String,
    input: Value,
    /// When what the step printed so far was last shown, while it runs.
    printed_at: Option<Instant>,
    /// The step has ended: what it printed in the end is what stays.
    over: bool,
}

/// What the agent is saying: its item in the thread, and its words so far.
#[derive(Debug)]
struct Saying {
    item: String,
    words: String,
    /// When the window was last told, and whether it has all the words.
    shown_at: Option<Instant>,
    whole: bool,
}

/// A block of what the agent thinks in the message under way: its item in the thread, and its words so far.
#[derive(Debug)]
struct Thinking {
    item: String,
    words: String,
    began: Instant,
    /// When it was over: its own end, or the moment the agent went on to something else.
    ended: Option<Instant>,
    /// When the window was last told, and whether it has all the words and the time.
    shown_at: Option<Instant>,
    whole: bool,
}

impl Thinking {
    fn new() -> Self {
        Self { item: new_id(), words: String::new(), began: Instant::now(), ended: None, shown_at: None, whole: true }
    }

    /// How long it has taken, or took.
    fn ms(&self) -> Option<u64> {
        let end = self.ended.unwrap_or_else(Instant::now);
        u64::try_from(end.duration_since(self.began).as_millis()).ok().filter(|ms| *ms > 0)
    }

    /// Stops its time, once. True if that changed what the window should show.
    fn stop(&mut self, now: Instant) -> bool {
        if self.ended.is_some() {
            return false;
        }
        self.ended = Some(now);
        self.whole = false;
        true
    }
}

/// Pi's place for a block in the message it belongs to.
fn content_index(event: &Value) -> u64 {
    event["contentIndex"].as_u64().unwrap_or(0)
}

/// Puts a thought in the thread, or brings the one shown under its id up to date.
fn thought(item: String, text: String, ms: Option<u64>) -> Effect {
    change(false, move |thread| {
        show_thought(thread, item, text, ms, false);
        thread.last_active_at = now_ms();
    })
}

/// How a turn ended.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Outcome {
    Completed,
    /// Stopped by the user.
    Interrupted,
    Failed(String),
}

/// What a message from Pi means for the thread. Working these out needs only the run;
/// carrying them out needs the app, and happens once the run is no longer held.
enum Effect {
    /// Change the thread. `save` writes it to disk as well.
    Change { save: bool, apply: Box<dyn FnOnce(&mut Thread) + Send> },
    /// A step returned pictures, as base64: keep copies and show them on the step. `said` is
    /// what a browser's screenshot said in words when it came back without its picture.
    Picture { step: String, images: Vec<String>, said: Vec<String> },
    /// A command is over: keep what it printed, and say on its step how it ended.
    Output { step: String, printed: outputs::Printed },
    /// What a step that is over did, kept for when it is opened, and the marks its line carries.
    Detail { step: String, detail: details::Detail, marks: Option<crate::model::Marks> },
    /// The turn is over.
    TurnEnded(Outcome),
}

fn change(save: bool, apply: impl FnOnce(&mut Thread) + Send + 'static) -> Effect {
    Effect::Change { save, apply: Box::new(apply) }
}

pub struct Run {
    /// Tells this run from a later one of the same thread.
    serial: u64,
    child: Option<Child>,
    /// Where lines for Pi go. `None` before the process is there, and once Ruddy has nothing more to say.
    input: Option<Box<dyn Write + Send>>,
    cwd: String,
    /// Pi's own folder for this run, where its settings are.
    home: Option<PathBuf>,
    settings: Settings,
    opening: Opening,
    /// The copy a fork works in has been made.
    copied: bool,
    /// The first turn's messages, held until the session is ready for them.
    first: Option<Vec<Message>>,
    /// Pi's own id of the session, once it has said it.
    session: Option<String>,
    /// What the session is on now, as Pi last said.
    model: Option<Route>,
    level: Option<String>,
    /// Pi compacts the conversation by itself when it grows too long, as it does unless told otherwise.
    auto_compact: bool,
    /// The model the session is on reads pictures.
    images: bool,
    /// The model and the thinking level were asked for, whatever came of it.
    set_model: bool,
    set_level: bool,
    /// A prompt is with Pi, and its turn is not over.
    prompting: bool,
    /// What is with Pi is a compaction the user asked for, not a prompt.
    compacting: bool,
    asked: HashMap<String, Asked>,
    next_id: u64,
    /// Approvals the user has not answered, by the id of their item in the thread.
    pending: HashMap<String, Pending>,
    /// The steps of this run, by Pi's id of each.
    calls: HashMap<String, Call>,
    /// The messages Pi has taken and the agent has not started on, oldest first: the ids of
    /// their items in the thread. Pi reports each as it hands it to the agent.
    unread: VecDeque<Vec<String>>,
    saying: Option<Saying>,
    /// What the agent is thinking in the message under way, by Pi's index of each block in it.
    thinking: BTreeMap<u64, Thinking>,
    /// The thinking blocks of the message under way that are over, by index: the item each is
    /// shown as and how long it took, so the whole message puts its words there and not in a new one.
    thought: HashMap<u64, (String, Option<u64>)>,
    /// Why the model's last answer never came, if it did not.
    failed: Option<String>,
    /// Where Pi's record of the session ended when the last turn did.
    leaf: Option<String>,
    /// The browser the run was given has leave for everything, in this project.
    browser_free: bool,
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
            home: None,
            settings,
            opening,
            copied: false,
            first: Some(first),
            session: None,
            model: None,
            level: None,
            auto_compact: true,
            images: false,
            set_model: false,
            set_level: false,
            prompting: false,
            compacting: false,
            asked: HashMap::new(),
            next_id: 1,
            pending: HashMap::new(),
            calls: HashMap::new(),
            unread: VecDeque::new(),
            saying: None,
            thinking: BTreeMap::new(),
            thought: HashMap::new(),
            failed: None,
            leaf: None,
            browser_free: false,
            browser_at: None,
            opening_pages: HashMap::new(),
            stopped: false,
            closing: false,
            settled: false,
            options,
        }
    }

    /// Whether `session` is the one this run works in: the one Pi said, or, until it has, the one it was told to carry on.
    fn is_on(&self, session: &str) -> bool {
        match (&self.session, &self.opening) {
            (Some(on), _) => on == session,
            (None, Opening::Resume(on)) => on == session,
            _ => false,
        }
    }

    fn send(&mut self, value: &Value) -> Result<(), String> {
        let input = self.input.as_mut().ok_or("This run has already ended.")?;
        writeln!(input, "{value}").and_then(|()| input.flush()).map_err(|err| format!("Could not reach Pi: {err}"))
    }

    /// Asks Pi something. False if the question could not be sent: it is never answered,
    /// and the run ends when the process does.
    fn ask(&mut self, mut command: Value, asked: Asked) -> bool {
        let id = format!("r{}", self.next_id);
        self.next_id += 1;
        command["id"] = json!(id);
        let sent = self.send(&command).is_ok();
        if sent {
            self.asked.insert(id, asked);
        }
        sent
    }

    /// The process is there: its input is where the run's lines go, and the run asks what the session is set to.
    fn begin(&mut self, child: Option<Child>, input: Box<dyn Write + Send>) {
        self.child = child;
        self.input = Some(input);
        self.ask(json!({ "type": "get_state" }), Asked::State);
    }

    /// Takes what Pi says the session is on.
    fn note_model(&mut self, model: &Value) {
        if let Some(route) = Route::told(model) {
            self.model = Some(route);
            self.images = reads_pictures(model);
        }
    }

    /// Brings the session to the model and the thinking level that were picked, one at a time,
    /// and then sends the first turn.
    fn ready(&mut self) -> Vec<Effect> {
        if let Some(route) = self.settings.route.clone().filter(|_| !self.set_model) {
            self.set_model = true;
            if self.model.as_ref() != Some(&route) {
                self.ask(json!({ "type": "set_model", "provider": route.provider, "modelId": route.model }), Asked::Model);
                return Vec::new();
            }
        }
        if let Some(effort) = self.settings.effort.clone().filter(|_| !self.set_level) {
            self.set_level = true;
            if self.level.as_deref() != Some(effort.as_str()) {
                self.ask(json!({ "type": "set_thinking_level", "level": effort }), Asked::Level);
                return Vec::new();
            }
        }
        match self.first.take() {
            Some(first) => self.prompt(&first),
            None => Vec::new(),
        }
    }

    /// Sends a turn's messages. Pi hands them to the agent, and says so.
    fn prompt(&mut self, messages: &[Message]) -> Vec<Effect> {
        if self.model.is_none() {
            return self.fail("Pi has no model to run on. Add a provider in Settings, or pick a model.".into());
        }
        if let Some(focus) = compact_asked(messages) {
            return self.compact(messages, focus);
        }
        let (text, pictures) = match prompt_of(messages, self.images) {
            Ok(prompt) => prompt,
            Err(why) => return self.fail(why),
        };
        let mut command = json!({ "type": "prompt", "message": text });
        if !pictures.is_empty() {
            command["images"] = json!(pictures);
        }
        self.settled = false;
        self.prompting = true;
        self.failed = None;
        self.saying = None;
        self.unread.push_back(messages.iter().map(|message| message.id.clone()).collect());
        if !self.ask(command, Asked::Prompt) {
            return self.fail("Pi went before the message could be sent.".into());
        }
        Vec::new()
    }

    /// Has Pi sum up the conversation so far, as its own `/compact` does. It ends as a turn does.
    fn compact(&mut self, messages: &[Message], focus: Option<String>) -> Vec<Effect> {
        let mut command = json!({ "type": "compact" });
        if let Some(focus) = focus {
            command["customInstructions"] = json!(focus);
        }
        self.settled = false;
        self.prompting = true;
        self.compacting = true;
        self.failed = None;
        self.saying = None;
        let ids = messages.iter().map(|message| message.id.clone()).collect();
        if !self.ask(command, Asked::Compact(ids)) {
            return self.fail("Pi went before the message could be sent.".into());
        }
        Vec::new()
    }

    /// Hands a message to the turn under way. False if there is none to take it: the
    /// message then waits in the thread, and starts the next turn.
    fn steer(&mut self, message: &Message) -> bool {
        // Nothing is handed over while Pi compacts, and Compact waits for the turn to end.
        if !self.prompting || self.compacting || self.stopped || self.closing || self.input.is_none() {
            return false;
        }
        if compact_asked(std::slice::from_ref(message)).is_some() {
            return false;
        }
        let Ok((text, pictures)) = prompt_of(std::slice::from_ref(message), self.images) else {
            // The next turn says why it cannot be sent.
            return false;
        };
        let mut command = json!({ "type": "steer", "message": text });
        if !pictures.is_empty() {
            command["images"] = json!(pictures);
        }
        let ids = vec![message.id.clone()];
        if !self.ask(command, Asked::Steer(ids.clone())) {
            return false;
        }
        self.unread.push_back(ids);
        true
    }

    /// Asks Pi to stop the running turn. False if there is none it could stop.
    fn cancel(&mut self) -> bool {
        if !self.prompting || self.input.is_none() {
            return false;
        }
        // A step that waits on the user would hold the turn open: it is answered first.
        for (_, pending) in std::mem::take(&mut self.pending) {
            let _ = self.send(&json!({ "type": "extension_ui_response", "id": pending.request, "cancelled": true }));
        }
        // What Pi still holds for the agent goes too, or the turn would carry on with it.
        self.ask(json!({ "type": "clear_queue" }), Asked::Other);
        self.ask(json!({ "type": "abort" }), Asked::Other)
    }

    /// Nothing more will be said to this process, which ends it.
    fn close(&mut self) {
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
        let mut effects = self.thinking_over();
        effects.push(Effect::TurnEnded(Outcome::Failed(why)));
        effects
    }

    /// Takes one line from Pi and says what it means for the thread.
    fn on_message(&mut self, message: &Value) -> Vec<Effect> {
        match message["type"].as_str() {
            Some("response") => self.on_answer(message),
            Some("extension_ui_request") => self.on_request(message),
            Some("message_start") => self.message_started(&message["message"]),
            Some("message_update") => self.words(&message["assistantMessageEvent"]),
            Some("message_end") => self.message_ended(&message["message"]),
            Some("tool_execution_start") => self.step_started(message),
            Some("tool_execution_update") => self.step_printed(message, Instant::now()),
            Some("tool_execution_end") => self.step_ended(message),
            Some("agent_settled") => self.turn_settled(message["aborted"] == true),
            Some("compaction_end") => self.compacted(message),
            _ => Vec::new(),
        }
    }

    /// Pi compacted the conversation, or tried to: by itself, or because the user asked.
    fn compacted(&mut self, event: &Value) -> Vec<Effect> {
        if event["aborted"] == true {
            return Vec::new();
        }
        let result = &event["result"];
        if result.is_object() {
            let note = context::compacted_from(result["tokensBefore"].as_u64());
            return vec![change(true, move |thread| {
                thread.notice(note);
                // Pi does not know how full the conversation is now until the next reply.
                if let Some(count) = thread.tokens.as_mut() {
                    count.context = 0;
                }
            })];
        }
        // A compaction the user asked for that did not happen is answered too, and said there.
        match event["errorMessage"].as_str().filter(|why| !why.is_empty()) {
            Some(why) if event["reason"] != "manual" => {
                let why = why.strip_prefix("Compaction failed: ").unwrap_or(why).to_string();
                vec![change(true, move |thread| thread.notice(format!("Pi could not compact the conversation: {why}")))]
            }
            _ => Vec::new(),
        }
    }

    /// Pi answered something Ruddy asked.
    fn on_answer(&mut self, message: &Value) -> Vec<Effect> {
        let Some(asked) = message["id"].as_str().and_then(|id| self.asked.remove(id)) else {
            return Vec::new();
        };
        let error = (message["success"] != true)
            .then(|| message["error"].as_str().filter(|said| !said.is_empty()).unwrap_or("Pi reported an error.").to_string());
        let data = &message["data"];
        match (asked, error) {
            (Asked::State, None) => {
                // A fork first has Pi make the copy, and then asks again what it is set to.
                if let Opening::Fork { at, .. } = &self.opening {
                    if !self.copied {
                        match at {
                            Some(_) => self.ask(json!({ "type": "get_entries" }), Asked::Record),
                            None => self.ask(json!({ "type": "clone" }), Asked::Copy),
                        };
                        return Vec::new();
                    }
                }
                let Some(session) = data["sessionId"].as_str().filter(|id| !id.is_empty()).map(str::to_string) else {
                    return self.fail("Pi did not say which session it opened.".into());
                };
                self.session = Some(session.clone());
                self.note_model(&data["model"]);
                self.level = data["thinkingLevel"].as_str().map(str::to_string);
                self.auto_compact = data["autoCompactionEnabled"] != false;
                let model = self.model.as_ref().map(Route::value);
                let mut effects = vec![change(true, move |thread| {
                    thread.session_id = Some(session);
                    if model.is_some() {
                        thread.model = model;
                    }
                })];
                effects.extend(self.ready());
                effects
            }
            (Asked::State, Some(error)) => self.fail(format!("Pi did not start: {error}")),
            (Asked::Record, None) => {
                let Opening::Fork { at: Some(at), .. } = &self.opening else { return Vec::new() };
                // Pi cuts a copy before a message of the user's: the first one after the place the copy ends.
                match message_after(data, at) {
                    Ok(Some(entry)) => self.ask(json!({ "type": "fork", "entryId": entry }), Asked::Copy),
                    Ok(None) => self.ask(json!({ "type": "clone" }), Asked::Copy),
                    Err(why) => return self.fail(why),
                };
                Vec::new()
            }
            (Asked::Record, Some(error)) => self.fail(format!("Pi could not read the conversation to fork: {error}")),
            (Asked::Copy, None) => {
                if data["cancelled"] == true {
                    return self.fail("Pi did not make the fork: one of its extensions held it back.".into());
                }
                self.copied = true;
                self.ask(json!({ "type": "get_state" }), Asked::State);
                Vec::new()
            }
            (Asked::Copy, Some(error)) => self.fail(format!("Pi could not fork this conversation: {error}")),
            (Asked::Model, None) => {
                self.note_model(data);
                let model = self.model.as_ref().map(Route::value);
                let mut effects = vec![change(true, move |thread| {
                    if model.is_some() {
                        thread.model = model;
                    }
                })];
                effects.extend(self.ready());
                effects
            }
            (Asked::Model, Some(error)) => self.fail(format!(
                "Pi would not take the model that was picked. Its provider may no longer be connected: see Settings. Pi said: {error}"
            )),
            (Asked::Level, None) => self.ready(),
            (Asked::Level, Some(error)) => self.fail(format!("Pi would not take the thinking level that was picked: {error}")),
            (Asked::Prompt, None) => {
                // An extension of the user's took the message for itself: no turn follows.
                if data["disposition"] == "handled" && self.prompting {
                    let ids = self.unread.pop_back().unwrap_or_default();
                    let mut effects = vec![read(ids)];
                    effects.extend(self.turn_settled(false));
                    return effects;
                }
                Vec::new()
            }
            (Asked::Prompt, Some(error)) => {
                self.unread.pop_back();
                self.fail(why(&error))
            }
            (Asked::Compact(ids), None) => {
                self.compacting = false;
                let mut effects = vec![read(ids)];
                effects.extend(self.turn_settled(false));
                effects
            }
            (Asked::Compact(ids), Some(error)) => {
                self.compacting = false;
                let mut effects = vec![read(ids)];
                let said = if self.stopped {
                    None
                } else if error.contains("Nothing to compact") {
                    Some("There is nothing to shorten yet.")
                } else if error.contains("Already compacted") {
                    Some("Nothing new to shorten since the last compaction.")
                } else {
                    effects.extend(self.fail(format!("Pi could not compact the conversation: {error}")));
                    return effects;
                };
                if let Some(said) = said {
                    effects.push(change(true, move |thread| thread.notice(said)));
                }
                effects.extend(self.turn_settled(self.stopped));
                effects
            }
            (Asked::Steer(_), None) => Vec::new(),
            (Asked::Steer(ids), Some(_)) => {
                // Pi did not take it: it stays in the thread, and starts the next turn.
                self.unread.retain(|waiting| *waiting != ids);
                Vec::new()
            }
            (Asked::Leaf { outcome, since }, answer) => {
                // The place Ruddy named is not in this record: asked again, for all of it.
                if answer.is_some() && since && self.ask(json!({ "type": "get_entries" }), Asked::Leaf { outcome: outcome.clone(), since: false }) {
                    return Vec::new();
                }
                let mut effects = Vec::new();
                if let Some(leaf) = data["leafId"].as_str().filter(|leaf| !leaf.is_empty()) {
                    self.leaf = Some(leaf.to_string());
                    let leaf = leaf.to_string();
                    effects.push(change(false, move |thread| thread.leaf = Some(leaf)));
                }
                effects.push(Effect::TurnEnded(outcome));
                effects
            }
            (Asked::Stats, None) => {
                let usage = &data["contextUsage"];
                let Some(window) = usage["contextWindow"].as_u64().filter(|window| *window > 0) else { return Vec::new() };
                // Just after compacting, Pi does not know how full it is until the next reply.
                let used = usage["tokens"].as_u64().unwrap_or(0);
                let model = self.model.as_ref().map(Route::value);
                let compacts_at =
                    if self.auto_compact { context::pi_compacts_at(window, context::pi_reserve(&self.cwd, self.home.as_deref(), model.as_deref())) } else { None };
                let spent = &data["tokens"];
                let read: u64 = ["input", "cacheRead", "cacheWrite"].iter().filter_map(|part| spent[*part].as_u64()).sum();
                let (cached, written) = (spent["cacheRead"].as_u64().unwrap_or(0), spent["output"].as_u64().unwrap_or(0));
                vec![change(true, move |thread| {
                    thread.tokens = Some(Tokens { input: read, cached, output: written, context: used, window: Some(window), compacts_at });
                })]
            }
            (Asked::Stats, Some(_)) => Vec::new(),
            (Asked::Other, _) => Vec::new(),
        }
    }

    /// A message has reached the agent: one of the user's, or the start of what the agent says.
    fn message_started(&mut self, message: &Value) -> Vec<Effect> {
        match message["role"].as_str() {
            Some("user") => match self.unread.pop_front() {
                Some(ids) => vec![read(ids)],
                None => Vec::new(),
            },
            Some("assistant") => {
                let mut effects = self.thinking_over();
                effects.extend(self.show(true));
                self.saying = None;
                self.thinking.clear();
                self.thought.clear();
                effects
            }
            _ => Vec::new(),
        }
    }

    /// What the agent says arrives a few words at a time. The window is told now and then, and at the end.
    fn words(&mut self, event: &Value) -> Vec<Effect> {
        match event["type"].as_str() {
            Some("thinking_start") => {
                // What the agent said before it thinks stands above the thought.
                let effects = self.show(true);
                self.thinking.entry(content_index(event)).or_insert_with(Thinking::new);
                effects
            }
            Some("thinking_delta") => {
                let Some(more) = event["delta"].as_str() else { return Vec::new() };
                let thinking = self.thinking.entry(content_index(event)).or_insert_with(Thinking::new);
                thinking.words.push_str(more);
                thinking.whole = false;
                self.show_thinking(false)
            }
            Some("thinking_end") => {
                let index = content_index(event);
                let thinking = self.thinking.entry(index).or_insert_with(Thinking::new);
                if let Some(content) = event["content"].as_str() {
                    if thinking.words != content {
                        thinking.words = content.to_string();
                        thinking.whole = false;
                    }
                }
                thinking.stop(Instant::now());
                let effects = self.show_thinking(true);
                if let Some(done) = self.thinking.remove(&index) {
                    let ms = done.ms();
                    self.thought.insert(index, (done.item, ms));
                }
                effects
            }
            Some("text_start") => {
                // The thought comes before what the agent says after it.
                let mut effects = self.thinking_over();
                effects.extend(self.show(true));
                self.saying = None;
                effects
            }
            Some("text_delta") => {
                let Some(more) = event["delta"].as_str() else { return Vec::new() };
                let mut effects = if self.saying.is_none() { self.thinking_over() } else { Vec::new() };
                let saying = self.saying.get_or_insert_with(|| Saying { item: new_id(), words: String::new(), shown_at: None, whole: true });
                saying.words.push_str(more);
                saying.whole = false;
                effects.extend(self.show(false));
                effects
            }
            Some("text_end") => {
                if let Some(content) = event["content"].as_str() {
                    let saying = self.saying.get_or_insert_with(|| Saying { item: new_id(), words: String::new(), shown_at: None, whole: true });
                    if saying.words != content {
                        saying.words = content.to_string();
                        saying.whole = false;
                    }
                }
                self.show(true)
            }
            _ => Vec::new(),
        }
    }

    /// Puts what the agent has thought so far in the thread, each block where it was. Without
    /// `now`, only the blocks the window was not told of a moment ago.
    fn show_thinking(&mut self, now: bool) -> Vec<Effect> {
        let mut effects = Vec::new();
        for thinking in self.thinking.values_mut() {
            if thinking.whole || (!now && thinking.shown_at.is_some_and(|at| at.elapsed() < SHOWN_EVERY)) {
                continue;
            }
            let text = thinking.words.trim().to_string();
            if text.is_empty() {
                continue;
            }
            thinking.shown_at = Some(Instant::now());
            thinking.whole = true;
            effects.push(thought(thinking.item.clone(), text, thinking.ms()));
        }
        effects
    }

    /// The agent has gone on to something else: what it thought stands above that, and the
    /// time it thought for stops.
    fn thinking_over(&mut self) -> Vec<Effect> {
        let now = Instant::now();
        for thinking in self.thinking.values_mut() {
            thinking.stop(now);
        }
        self.show_thinking(true)
    }

    /// Puts what the agent has said so far in the thread. Without `now`, only if the window
    /// was not told a moment ago.
    fn show(&mut self, now: bool) -> Vec<Effect> {
        let Some(saying) = self.saying.as_mut().filter(|saying| !saying.whole) else { return Vec::new() };
        if !now && saying.shown_at.is_some_and(|at| at.elapsed() < SHOWN_EVERY) {
            return Vec::new();
        }
        let (id, text) = (saying.item.clone(), saying.words.trim().to_string());
        if text.is_empty() {
            return Vec::new();
        }
        saying.shown_at = Some(Instant::now());
        saying.whole = true;
        vec![change(false, move |thread| {
            let known = thread.items.iter_mut().find_map(|item| match item {
                Item::Text { id: mine, text, .. } if *mine == id => Some(text),
                _ => None,
            });
            match known {
                Some(shown) => *shown = text,
                None => thread.items.push(Item::Text { id, at: now_ms(), text }),
            }
            thread.last_active_at = now_ms();
        })]
    }

    /// A message is whole. The agent's says which model wrote it, and why it stopped.
    fn message_ended(&mut self, message: &Value) -> Vec<Effect> {
        if message["role"] != "assistant" {
            return Vec::new();
        }
        let mut effects = self.thinking_over();
        // The whole message's thinking takes the place of what was shown of it. Its signature
        // is the provider's, never shown.
        for (index, block) in message["content"].as_array().into_iter().flatten().enumerate() {
            if block["type"] != "thinking" || block["redacted"] == true {
                continue;
            }
            let text = block["thinking"].as_str().unwrap_or_default().trim().to_string();
            if text.is_empty() {
                continue;
            }
            let index = index as u64;
            if let Some(thinking) = self.thinking.get_mut(&index) {
                if thinking.words.trim() != text {
                    thinking.words = text;
                    thinking.whole = false;
                }
                continue;
            }
            let (item, ms) = self.thought.entry(index).or_insert_with(|| (new_id(), None)).clone();
            effects.push(thought(item, text, ms));
        }
        effects.extend(self.show_thinking(true));
        self.thinking.clear();
        self.thought.clear();
        effects.extend(self.show(true));
        self.saying = None;
        self.failed = match message["stopReason"].as_str() {
            Some("error") => Some(message["errorMessage"].as_str().filter(|said| !said.is_empty()).unwrap_or("The model did not answer.").to_string()),
            _ => None,
        };
        // How full the context is, by Pi's measure: all of this reply. One that broke off says nothing.
        let used = context::pi_used(&message["usage"]).filter(|_| self.failed.is_none() && message["stopReason"] != "aborted");
        if let Some(used) = used {
            effects.push(change(false, move |thread| thread.tokens.get_or_insert_with(Tokens::default).context = used));
        }
        if let Some(route) = Route::told(&json!({ "provider": message["provider"], "id": message["model"] })) {
            let model = route.value();
            effects.push(change(false, move |thread| thread.model = Some(model)));
        }
        effects
    }

    fn step_started(&mut self, event: &Value) -> Vec<Effect> {
        let Some(id) = event["toolCallId"].as_str().filter(|id| !id.is_empty()) else { return Vec::new() };
        if self.calls.contains_key(id) {
            return Vec::new();
        }
        let tool = known_as(event["toolName"].as_str().unwrap_or("tool"));
        let input = event["args"].clone();
        let item = new_id();
        if let Some(to) = browser::action(&tool).and_then(|action| browser::opens(action, &input)) {
            let before = self.browser_at.replace(to);
            self.opening_pages.insert(id.to_string(), before);
        }
        let step = step(&tool, &input, &self.cwd, self.browser_at.as_deref());
        let run = input["command"].as_str().filter(|_| tool == "bash").map(Ran::new);
        self.calls.insert(id.to_string(), Call { item: item.clone(), tool, input, printed_at: None, over: false });
        // What the agent thought and said before the step stands above it.
        let mut effects = self.thinking_over();
        effects.extend(self.show(true));
        effects.push(change(false, move |thread| {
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
        }));
        effects
    }

    /// What a running command has printed so far, shown on its step as it comes. Its end says it
    /// all again, and that is what stays.
    fn step_printed(&mut self, event: &Value, now: Instant) -> Vec<Effect> {
        let Some(id) = event["toolCallId"].as_str() else { return Vec::new() };
        let Some(call) = self.calls.get_mut(id).filter(|call| call.tool == "bash" && !call.over) else { return Vec::new() };
        let (_, texts) = pictures::returned(&event["partialResult"]["content"]);
        let output = texts.join("\n");
        if output.trim().is_empty() || call.printed_at.is_some_and(|at| now.duration_since(at) < PRINTED_EVERY) {
            return Vec::new();
        }
        call.printed_at = Some(now);
        vec![Effect::Output { step: call.item.clone(), printed: outputs::Printed { output, code: None, ms: None, stopped: false } }]
    }

    fn step_ended(&mut self, event: &Value) -> Vec<Effect> {
        let Some(id) = event["toolCallId"].as_str() else { return Vec::new() };
        if let Some(call) = self.calls.get_mut(id) {
            call.over = true;
        }
        let Some(call) = self.calls.get(id) else { return Vec::new() };
        let state = if event["isError"] == true { ToolState::Error } else { ToolState::Ok };
        let (item, tool, input) = (call.item.clone(), call.tool.clone(), call.input.clone());
        let (images, texts) = pictures::returned(&event["result"]["content"]);
        let ran = (tool == "bash").then(|| Effect::Output { step: item.clone(), printed: printed(event, &texts, state) });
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
            let detail = step_detail(&tool, &input, &event["result"], &texts, !images.is_empty(), state == ToolState::Error, &self.cwd);
            effects.extend(detail.map(|(detail, marks)| Effect::Detail { step: item.clone(), detail, marks }));
        }
        // A screenshot the agent gave a file name comes back as a link to the saved file,
        // without the picture. It shows on the step all the same.
        let named = images.is_empty() && state == ToolState::Ok && browser::action(&tool) == Some("take_screenshot");
        let said: Vec<String> = if named { texts.iter().map(|text| text.to_string()).collect() } else { Vec::new() };
        if !images.is_empty() || !said.is_empty() {
            let images = images.iter().map(|image| image.to_string()).collect();
            effects.push(Effect::Picture { step: item, images, said });
        }
        effects
    }

    /// Pi passes on a question from an extension. Ruddy's own asks the user's leave for a
    /// step; any other is one Ruddy has no place to show yet, and is left unanswered.
    fn on_request(&mut self, message: &Value) -> Vec<Effect> {
        let Some(request) = message["id"].as_str().map(str::to_string) else { return Vec::new() };
        let dialog = matches!(message["method"].as_str(), Some("select" | "confirm" | "input" | "editor"));
        let ours = message["method"] == "select";
        let asked = message["title"].as_str().and_then(|title| title.strip_prefix(MARK)).filter(|_| ours);
        let Some(asked) = asked.and_then(|asked| serde_json::from_str::<Value>(asked).ok()) else {
            // Notes for a status line need no answer. A question does, or its extension waits for ever.
            if dialog {
                let _ = self.send(&json!({ "type": "extension_ui_response", "id": request, "cancelled": true }));
            }
            return Vec::new();
        };
        let tool = known_as(asked["tool"].as_str().unwrap_or("tool"));
        let input = &asked["input"];
        let browsers = browser::is_ours(&tool);
        // "Always" was given for the browser earlier in this run.
        if browsers && self.browser_free {
            let _ = self.send(&json!({ "type": "extension_ui_response", "id": request, "value": "allow" }));
            return Vec::new();
        }
        let wanted = wanted(&tool, input, &self.cwd, self.browser_at.as_deref());
        let id = new_id();
        self.pending.insert(id.clone(), Pending { request, ours: browsers });
        let item = Item::Approval {
            id,
            at: now_ms(),
            title: wanted.title,
            detail: wanted.detail,
            tool: wanted.tool,
            // "Always" covers the whole browser in this project, and only the browser Ruddy gave.
            can_always: browsers,
            plan: false,
            always_label: None,
            always_note: None,
            note: (!browsers).then(|| "Pi does not ask by itself: Ruddy asks for it, a step at a time.".to_string()),
            app: None,
            ask: None,
            state: ApprovalState::Pending,
        };
        // What the agent thought and said before it asked stands above the question.
        let mut effects = self.thinking_over();
        effects.extend(self.show(true));
        effects.push(change(true, move |thread| {
            thread.status = Status::Waiting;
            thread.items.push(item);
        }));
        effects
    }

    /// Sends the user's answer to an approval. True if it was an "always" for the run's
    /// browser, which the caller keeps for the project.
    fn answer(&mut self, approval: &str, answer: Answer) -> Result<bool, String> {
        let pending = self.pending.remove(approval).ok_or("This request was already answered.")?;
        let value = if matches!(answer, Answer::Deny) { "deny" } else { "allow" };
        self.send(&json!({ "type": "extension_ui_response", "id": pending.request, "value": value }))?;
        let always = matches!(answer, Answer::Always) && pending.ours;
        if always {
            self.browser_free = true;
        }
        Ok(always)
    }

    /// Pi has nothing left to do for this turn. Ruddy asks where the session's record stands,
    /// for a later fork, and the turn ends with the answer.
    fn turn_settled(&mut self, aborted: bool) -> Vec<Effect> {
        if !self.prompting {
            return Vec::new();
        }
        self.prompting = false;
        self.settled = true;
        self.pending.clear();
        let mut effects = self.thinking_over();
        effects.extend(self.show(true));
        self.saying = None;
        let outcome = match self.failed.take() {
            _ if aborted || self.stopped => Outcome::Interrupted,
            Some(error) => Outcome::Failed(why(&error)),
            None => Outcome::Completed,
        };
        // A message Pi still holds would be handed to the next turn as well as by Ruddy.
        if !self.unread.is_empty() {
            self.unread.clear();
            self.ask(json!({ "type": "clear_queue" }), Asked::Other);
        }
        // How full the context is now, which Pi works out as its own footer does. Asked first, so it is
        // answered before the turn ends with the answer below.
        self.ask(json!({ "type": "get_session_stats" }), Asked::Stats);
        let mut command = json!({ "type": "get_entries" });
        if let Some(leaf) = &self.leaf {
            command["since"] = json!(leaf);
        }
        let since = self.leaf.is_some();
        if !self.ask(command, Asked::Leaf { outcome: outcome.clone(), since }) {
            effects.push(Effect::TurnEnded(outcome));
        }
        effects
    }
}

/// A lone `/compact`, with what to keep in mind after it if anything: Pi's own command, which
/// it does not take in a prompt.
fn compact_asked(messages: &[Message]) -> Option<Option<String>> {
    let [only] = messages else { return None };
    let rest = only.text.trim().strip_prefix("/compact")?;
    if !only.attachments.is_empty() || !(rest.is_empty() || rest.starts_with(char::is_whitespace)) {
        return None;
    }
    Some(Some(rest.trim().to_string()).filter(|rest| !rest.is_empty()))
}

/// Pi's own Compact, ahead of what Pi lists by name. Ruddy asks for it with Pi's `compact`.
fn with_compact(listed: &[agents::CommandOption]) -> Vec<agents::CommandOption> {
    let mut commands = listed.to_vec();
    if !commands.iter().any(|command| command.name == "compact") {
        let compact = agents::CommandOption::new("compact", "/compact".to_string(), "Sum up the conversation so far to make room", "[what to keep]");
        commands.insert(0, compact);
    }
    commands
}

/// Marks messages as read by the agent, each by the id of its item in the thread.
fn read(ids: Vec<String>) -> Effect {
    change(true, move |thread| {
        for id in &ids {
            thread.mark_read(id);
        }
    })
}

/// The first message of the user's that follows the entry `at` in Pi's record of a session,
/// by its id there. `None` if nothing of the user's follows it. An error if the record has no such entry.
fn message_after(record: &Value, at: &str) -> Result<Option<String>, String> {
    let none = Vec::new();
    let entries = record["entries"].as_array().unwrap_or(&none);
    let by_id: HashMap<&str, &Value> = entries.iter().filter_map(|entry| Some((entry["id"].as_str()?, entry))).collect();
    // The conversation as it stands: from the last entry back to the first.
    let mut path: Vec<&Value> = Vec::new();
    let mut next = record["leafId"].as_str();
    while let Some(entry) = next.and_then(|id| by_id.get(id)) {
        path.push(entry);
        next = entry["parentId"].as_str();
        if path.len() > entries.len() {
            break;
        }
    }
    path.reverse();
    let Some(place) = path.iter().position(|entry| entry["id"] == at) else {
        return Err("Pi’s record of this conversation no longer has the place to fork from. Fork the whole thread instead.".into());
    };
    let after = path[place + 1..].iter().find(|entry| entry["type"] == "message" && entry["message"]["role"] == "user");
    Ok(after.and_then(|entry| entry["id"].as_str()).map(str::to_string))
}

/// A tool's name as the thread keeps it. Pi writes a server's name into its tools' names
/// with `_` for every `-`, so the browser Ruddy gave the run gets its own name back.
/// What a step that is over did, to show when it is opened, and the marks its line carries: the
/// lines a read read, what an edit or a write changed, what any other step returned. A step that
/// failed shows what it said went wrong; a read of a picture, what it said besides the picture.
fn step_detail(tool: &str, input: &Value, result: &Value, texts: &[&str], pictured: bool, failed: bool, cwd: &str) -> Option<(details::Detail, Option<crate::model::Marks>)> {
    let said = texts.join("\n");
    let as_text = || details::text(&said).map(|detail| (detail, None));
    if failed {
        return as_text();
    }
    let path = input["path"].as_str().unwrap_or_default();
    match tool {
        "read" if !pictured => details::read_text(path, &read_as_shown(&said, input["offset"].as_u64()), cwd).or_else(as_text),
        "edit" | "write" => {
            let made = &result["details"];
            // Pi keeps the edit as a unified patch, and as a diff of its own with each line's number.
            let patch = made["patch"].as_str().and_then(|patch| details::unified_diff(path, patch, cwd));
            let diff = || made["diff"].as_str().and_then(|diff| details::unified_diff(path, &unified(diff), cwd));
            // A write keeps neither: all it wrote is new.
            let written = || {
                let content = input["content"].as_str().filter(|_| tool == "write")?;
                let count = content.lines().count();
                let lines: String = content.lines().map(|line| format!("+{line}\n")).collect();
                details::unified_diff(path, &format!("@@ -0,0 +1,{count} @@\n{lines}"), cwd)
            };
            patch.or_else(diff).or_else(written).or_else(as_text)
        }
        _ => as_text(),
    }
}

/// What Pi's read returned, with the note it ends with when there is more of the file
/// ("[Showing lines 1-2000 of 4000. Use offset=2001 to continue.]", "[12 more lines in file. …]")
/// put as a "Showing lines" line first, where the lines start and how long the file is.
fn read_as_shown(said: &str, offset: Option<u64>) -> String {
    let from = offset.filter(|offset| *offset > 1).unwrap_or(1);
    let (body, note) = match said.trim_end().rsplit_once("\n\n[") {
        Some((body, note)) if note.ends_with(']') && (note.starts_with("Showing lines ") || note.contains(" more lines in file")) => (body, Some(note.trim_end_matches(']'))),
        _ => (said, None),
    };
    let count = body.lines().count() as u64;
    if count == 0 {
        return said.to_string();
    }
    let to = from + count - 1;
    let shown = match note {
        Some(note) if note.starts_with("Showing lines ") => {
            let end = [note.find(" ("), note.find(". ")].into_iter().flatten().min().unwrap_or(note.len());
            note[..end].to_string()
        }
        Some(note) => match note.split_whitespace().next().and_then(|more| more.parse::<u64>().ok()) {
            Some(more) => format!("Showing lines {from}-{to} of {}", to + more),
            None => format!("Showing lines {from}-{to}"),
        },
        None if from > 1 => format!("Showing lines {from}-{to}"),
        None => return body.to_string(),
    };
    format!("{shown}\n{body}")
}

/// Pi's own diff, each line after its sign and number (`+12 new`, `-12 old`, ` 12 same`, and
/// `   ...` where lines are skipped), as unified diff hunks. A diff that is unified already stays.
fn unified(diff: &str) -> String {
    if diff.lines().any(|line| line.starts_with("@@ ")) {
        return diff.to_string();
    }
    // Each hunk: where it starts in the old file and the new, and its lines.
    let mut hunks: Vec<(u64, u64, Vec<String>)> = Vec::new();
    let mut open = false;
    // Lines added less lines removed so far: a line of the old file is this many on in the new.
    let mut shift: i64 = 0;
    for line in diff.lines() {
        let Some(sign) = line.chars().next().filter(|sign| matches!(sign, '+' | '-' | ' ')) else { continue };
        let rest = line[1..].trim_start();
        let digits = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
        let Ok(number) = rest[..digits].parse::<u64>() else {
            // The mark of skipped lines ends a hunk.
            open = false;
            continue;
        };
        let text = rest[digits..].strip_prefix(' ').unwrap_or(&rest[digits..]);
        if !open {
            // `+` lines are numbered in the new file; the others in the old.
            let (old, new) = if sign == '+' { ((number as i64 - shift).max(0) as u64, number) } else { (number, (number as i64 + shift).max(0) as u64) };
            hunks.push((old, new, Vec::new()));
            open = true;
        }
        shift += match sign {
            '+' => 1,
            '-' => -1,
            _ => 0,
        };
        if let Some((_, _, lines)) = hunks.last_mut() {
            lines.push(format!("{sign}{text}"));
        }
    }
    let mut out = String::new();
    for (old, new, lines) in hunks {
        let olds = lines.iter().filter(|line| !line.starts_with('+')).count();
        let news = lines.iter().filter(|line| !line.starts_with('-')).count();
        out.push_str(&format!("@@ -{old},{olds} +{new},{news} @@\n"));
        for line in lines {
            out.push_str(&line);
            out.push('\n');
        }
    }
    out
}

fn known_as(tool: &str) -> String {
    if let Some(chromes) = chrome::from_pi(tool) {
        return chromes;
    }
    let pis = format!("mcp__{}__", browser::SERVER.replace('-', "_"));
    match tool.strip_prefix(&pis) {
        Some(rest) => format!("mcp__{}__{rest}", browser::SERVER),
        None => tool.to_string(),
    }
}

/// What went wrong, as Pi's provider put it, with a pointer where the sign-in is the trouble.
fn why(error: &str) -> String {
    let said: String = error.trim().chars().take(600).collect();
    let low = said.to_ascii_lowercase();
    let sign_in = said.starts_with("401") || said.starts_with("403") || low.contains("api key") || low.contains("unauthorized") || low.contains("no credentials");
    if sign_in {
        format!("The model’s provider did not accept Pi’s sign-in. Check it in Settings, under Pi’s providers. It said: {said}")
    } else {
        said
    }
}

/// A step, before it is an item in the thread.
struct Step {
    /// The tool it stands for, under the name Claude Code has for it, so the window's icons apply.
    name: String,
    summary: String,
    page: Option<Page>,
}

/// A tool of Pi's as a step in the thread, worded as Claude Code's steps are.
/// `at` is the address the run's browser is on.
/// How a command Pi ran ended. Its bash tool says it twice: in words for the model, which end
/// with "Command exited with code 1" where it failed, and in fields of its own.
fn printed(event: &Value, texts: &[&str], state: ToolState) -> outputs::Printed {
    let fields = &event["result"]["structuredContent"];
    let ms = event["durationMs"].as_u64();
    if let Some(output) = fields["output"].as_str() {
        let code = fields["exit_code"].as_i64().and_then(|code| i32::try_from(code).ok());
        return outputs::Printed { output: output.to_string(), code: code.or((state == ToolState::Ok).then_some(0)), ms, stopped: false };
    }
    let text = texts.join("\n");
    let said = text.rsplit_once("Command exited with code ").and_then(|(before, code)| Some((before.trim_end(), code.trim().parse::<i32>().ok()?)));
    match said {
        Some((before, code)) => outputs::Printed { output: before.to_string(), code: Some(code), ms, stopped: false },
        None => outputs::Printed { output: text, code: (state == ToolState::Ok).then_some(0), ms, stopped: false },
    }
}

fn step(tool: &str, input: &Value, cwd: &str, at: Option<&str>) -> Step {
    let text = |key: &str| input[key].as_str().unwrap_or_default();
    let file = || relative(text("path"), cwd).to_string();
    let page = || {
        let file = input["path"].as_str().filter(|file| pane::is_page_file(file))?;
        Some(Page::File { path: Path::new(cwd).join(file).to_string_lossy().into_owned() })
    };
    let (name, summary, page) = match tool {
        // The browser answers some steps with a file it wrote, which the agent then reads.
        "read" => ("Read", browser::wrote(text("path")).map_or_else(|| format!("Read {}", file()), str::to_string), None),
        "write" => ("Write", format!("Wrote {}", file()), page()),
        "edit" => ("Edit", format!("Edited {}", file()), page()),
        "bash" => ("Bash", format!("Ran {}", first_line(&crate::team::short(text("command")), WHOLE)), None),
        "grep" | "find" => ("Grep", format!("Searched for {}", first_line(text("pattern"), WHOLE)), None),
        "ls" if text("path").is_empty() => ("Grep", "Listed the project folder".to_string(), None),
        "ls" => ("Grep", format!("Listed {}", file()), None),
        "tool_search" => ("ToolSearch", "Looked up tools".to_string(), None),
        "codemode" => ("Bash", "Ran a script of its own".to_string(), None),
        other => {
            // A browser's steps say what they did, as they do for the other agents.
            let summary = match (chrome::step(other), browser::action(other)) {
                (Some(step), _) => chrome::summary(step, input),
                (None, Some(action)) => browser::summary(action, input, at),
                (None, None) if other.to_ascii_lowercase().contains("screenshot") => "Took a screenshot".to_string(),
                (None, None) => format!("Used {other}"),
            };
            return Step { name: other.to_string(), summary, page: None };
        }
    };
    Step { name: name.to_string(), summary, page }
}

/// What an approval says: its title, what is under it, and the tool it stands for.
struct Wanted {
    title: String,
    detail: String,
    tool: String,
}

/// What the agent is held at, for the user to allow or not.
fn wanted(tool: &str, input: &Value, cwd: &str, at: Option<&str>) -> Wanted {
    let text = |key: &str| input[key].as_str().map(str::trim).unwrap_or_default();
    let file = || {
        let path = text("path");
        let outside = Path::new(path).is_absolute() && !Path::new(path).starts_with(cwd);
        (relative(path, cwd).to_string(), outside)
    };
    let (wants, detail, stands_for) = match tool {
        "bash" => ("run a command".to_string(), text("command").to_string(), "Bash".to_string()),
        "write" => {
            let (file, outside) = file();
            (if outside { "write a file outside this project" } else { "write a file" }.to_string(), file, "Write".to_string())
        }
        "edit" => {
            let (file, outside) = file();
            (if outside { "change a file outside this project" } else { "change a file" }.to_string(), file, "Edit".to_string())
        }
        "codemode" => ("run a script of its own".to_string(), first_line(&input.to_string(), 300), "Bash".to_string()),
        other => match (chrome::step(other), browser::action(other)) {
            (Some(step), _) => {
                let (wants, detail) = chrome::approval(step, input);
                (wants, detail, other.to_string())
            }
            (None, Some(action)) => {
                let (wants, detail) = browser::approval(action, input, at);
                (wants, detail, other.to_string())
            }
            (None, None) => (format!("use {other}"), if input.is_null() { String::new() } else { first_line(&input.to_string(), 300) }, other.to_string()),
        },
    };
    Wanted { title: format!("Pi wants to {wants}"), detail: detail.trim().to_string(), tool: stands_for }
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

/// Whether the thread runs on Pi. A thread stays on the agent it was started with.
pub fn runs<R: Runtime>(app: &AppHandle<R>, thread_id: &str) -> bool {
    let state = app.state::<AppState>();
    let store = state.store.lock().unwrap();
    store.data.threads.iter().any(|thread| thread.id == thread_id && thread.agent == ID)
}

/// Whether the thread has a run going on Pi.
pub fn has_run(thread_id: &str) -> bool {
    RUNS.lock().unwrap().contains_key(thread_id)
}

pub fn start<R: Runtime>(app: &AppHandle<R>, args: StartArgs) -> Result<(), String> {
    let launch = launch_in(&args.cwd)?;
    start_with(app, args, launch)
}

/// The MCP servers Pi has in the project in `cwd`, which it starts to see, and what it says of its
/// own settings: a file it could not read, or a project's it leaves out.
pub(crate) fn mcp_servers(cwd: &str) -> Result<(Vec<McpServer>, Vec<String>), String> {
    let launch = launch_in(cwd)?;
    let mut command = crate::sys::command(&launch.bin);
    command.args(["mcp", "list", "--json"]).current_dir(cwd).env("PATH", agents::child_path());
    for (name, value) in &launch.env {
        command.env(name, value);
    }
    // It ends with 1 when a server failed, and lists them all the same.
    let (_, said) = crate::find::run(&mut command, PATIENCE, 1024 * 1024).map_err(|why| format!("Ruddy could not run Pi: {why}."))?;
    serde_json::from_slice(&said).map(|listed| parse_mcp(&listed)).map_err(|_| "Pi did not list its MCP servers.".into())
}

/// Reads `pi mcp list --json`.
fn parse_mcp(listed: &Value) -> (Vec<McpServer>, Vec<String>) {
    let servers = listed["servers"].as_array().into_iter().flatten().filter_map(|server| {
        let state = match server["state"].as_str().unwrap_or_default() {
            "connected" => McpState::Connected,
            "connecting" => McpState::Connecting,
            "needs-auth" => McpState::SignIn,
            "failed" => McpState::Failed,
            "disabled" => McpState::Off,
            "" => McpState::On,
            other => McpState::Other(other.to_string()),
        };
        Some(McpServer {
            name: server["name"].as_str()?.to_string(),
            // Only one that connected has said what tools it has.
            tools: server["tools"].as_array().map(Vec::len).filter(|_| state == McpState::Connected),
            state,
            why: server["error"].as_str().map(str::to_string),
        })
    });
    let said = listed["errors"].as_array().into_iter().flatten().chain([&listed["note"]]).filter_map(|said| said.as_str().map(str::to_string));
    (servers.collect(), said.collect())
}

/// The Pi that runs in `cwd`: the one on this machine, unless a test set one up for the folder.
fn launch_in(cwd: &str) -> Result<Launch, String> {
    // The tests give some projects a Pi of their own, away from the user's.
    #[cfg(test)]
    if let Some(launch) = tests::launch_for(cwd) {
        return Ok(launch);
    }
    let _ = cwd;
    Launch::found()
}

fn start_with<R: Runtime>(app: &AppHandle<R>, args: StartArgs, launch: Launch) -> Result<(), String> {
    let settings = Settings::from(&args.options, launch.model.clone())?;
    for message in &args.messages {
        check(&message.attachments)?;
    }
    let opening = match args.resume {
        Some(parent) if args.fork => Opening::Fork { parent, at: args.fork_at.clone() },
        Some(session) => Opening::Resume(session),
        None => Opening::New(new_id()),
    };
    let gate = own_file("gate.ts", GATE)?;
    let mode = settings.mode;

    let mut command = launch.command(Path::new(&args.cwd));
    match &opening {
        Opening::New(session) => command.arg("--session-id").arg(session),
        // A session that is not there any more ends the run, where the other flag would start an empty one.
        Opening::Resume(session) | Opening::Fork { parent: session, .. } => command.arg("--session").arg(session),
    };
    command.arg("-e").arg(&gate).env("RUDDY_GATE_MODE", mode);
    if mode == "read" {
        command.arg("--tools").arg(READS);
    }

    let mut run = Run::new(&args.cwd, settings, opening, args.messages, args.options);
    run.home = pi_home(&launch.env);
    let serial = run.serial;
    // A run of this thread whose turn is over may still be on its way out. It makes room,
    // and is left a moment to finish what it was writing down. The run gets its browser and
    // its place in the list in one go: a run that is ending removes the browser's folder,
    // which this run uses too, while it is listed.
    let (before, given) = {
        let mut runs = RUNS.lock().unwrap();
        let given = app.state::<AppState>().browser.for_pi(&args.thread_id, &args.cwd, mode == "ask");
        run.browser_free = given.as_ref().is_some_and(|given| given.allowed);
        (runs.insert(args.thread_id.clone(), run), given)
    };
    if let Some(mut before) = before {
        before.close();
        thread::spawn(move || {
            let patience = Instant::now() + GOES_WITHIN;
            while Instant::now() < patience && before.child.as_mut().is_some_and(|child| matches!(child.try_wait(), Ok(None))) {
                thread::sleep(Duration::from_millis(50));
            }
            before.kill();
            if let Some(child) = before.child.as_mut() {
                let _ = child.wait();
            }
        });
    }
    let mut free: Vec<String> = Vec::new();
    if let Some(given) = &given {
        command.env("RUDDY_GATE_BROWSER", json!({ "name": browser::SERVER, "config": given.server }).to_string());
        free.extend(given.free.iter().cloned());
    }
    // The user's own Chrome, through Claude Code's server for it (`chrome.rs`). A read-only run
    // could do nothing with it: the gate refuses every step of a server there.
    if let Some(chromes) = (mode != "read").then(|| chrome::for_pi(given.is_some())).flatten() {
        command.env("RUDDY_GATE_CHROME", json!({ "name": chrome::SERVER, "config": chromes.server }).to_string());
        free.extend(chromes.free);
    }
    if !free.is_empty() {
        command.env("RUDDY_GATE_FREE", free.join(","));
    }

    let mine = |run: &&mut Run| run.serial == serial;
    let unlist = || {
        let mut runs = RUNS.lock().unwrap();
        if runs.get(&args.thread_id).is_some_and(|run| run.serial == serial) {
            runs.remove(&args.thread_id);
        }
    };
    let mut child = match command.stderr(Stdio::piped()).spawn() {
        Ok(child) => child,
        Err(err) => {
            unlist();
            return Err(format!("Could not start Pi: {err}"));
        }
    };
    crate::strays::started(&child, command.get_program());
    let (Some(stdin), Some(stdout), Some(mut stderr)) = (child.stdin.take(), child.stdout.take(), child.stderr.take()) else {
        let _ = child.kill();
        unlist();
        return Err("Could not connect to Pi.".into());
    };
    {
        let mut runs = RUNS.lock().unwrap();
        match runs.get_mut(&args.thread_id).filter(mine).filter(|run| !run.stopped && !run.closing) {
            Some(run) => run.begin(Some(child), Box::new(stdin)),
            // Stopped, or replaced, while Pi was being started.
            None => {
                let _ = child.kill();
                let _ = child.wait();
                let stopped = runs.get(&args.thread_id).is_some_and(|run| run.serial == serial);
                drop(runs);
                if stopped {
                    ended(app, &args.thread_id, serial, &args.cwd, String::new());
                }
                return Ok(());
            }
        }
    }
    let errors = thread::spawn(move || {
        let mut text = String::new();
        let _ = stderr.read_to_string(&mut text);
        text
    });
    let app = app.clone();
    let (thread_id, cwd) = (args.thread_id, args.cwd);
    thread::spawn(move || read_messages(app, thread_id, serial, cwd, stdout, errors));
    Ok(())
}

/// Hands a message to the thread's running turn. `None` if the thread has no run on Pi;
/// false if its run is between turns or ending, and the message waits to start the next one.
pub fn follow_up(thread_id: &str, message: &Message) -> Option<bool> {
    let mut runs = RUNS.lock().unwrap();
    let run = runs.get_mut(thread_id)?;
    Some(run.steer(message))
}

/// Gives Pi's own record of a session the name Ruddy shows its thread under, so it is found by
/// that name in Pi's own list of sessions. The thread's run is told if it has one; if not, a
/// process is started for it, which gets no prompt.
pub fn rename(thread_id: &str, cwd: &str, session: &str, name: &str) -> Result<(), String> {
    let named = json!({ "type": "set_session_name", "name": name });
    let told = RUNS
        .lock()
        .unwrap()
        .get_mut(thread_id)
        .filter(|run| run.is_on(session) && !run.closing && !run.stopped && run.input.is_some())
        .is_some_and(|run| run.ask(named.clone(), Asked::Other));
    if told {
        return Ok(());
    }
    let mut command = launch_in(cwd)?.command(Path::new(cwd));
    command.arg("--session").arg(session).args(["--offline", "--no-mcp", "--no-context-files", "--no-themes"]);
    let mut talk = Talk::start(command)?;
    let answer = talk.ask(named);
    talk.end();
    answer.map(|_| ())
}

pub fn answer<R: Runtime>(app: &AppHandle<R>, thread_id: &str, approval_id: &str, answer: Answer) -> Result<(), String> {
    let kept_for = {
        let mut runs = RUNS.lock().unwrap();
        let run = runs.get_mut(thread_id).ok_or("This run has already ended.")?;
        run.answer(approval_id, answer)?.then(|| run.cwd.clone())
    };
    // "Always" for the run's browser covers the browser in this project. Pi has nowhere to
    // keep that, so Ruddy keeps it, and tells the next runs there.
    if let Some(project) = &kept_for {
        if let Err(err) = app.state::<AppState>().browser.allow_always(ID, project) {
            eprintln!("ruddy: could not keep “always” for the browser in {project}: {err}");
        }
    }
    update_thread(app, thread_id, true, |thread| {
        settle_approval(
            thread,
            approval_id,
            match answer {
                Answer::Always if kept_for.is_some() => ApprovalState::AlwaysAllowed,
                Answer::Once | Answer::Always => ApprovalState::Allowed,
                Answer::Deny => ApprovalState::Denied,
            },
        );
        // What Pi did with the answer may be in the thread already.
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

/// Ends the thread's run, if it has one on Pi. Pi is asked to stop the turn, which also
/// ends the command it is on; the reader records the outcome.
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

/// The threads running on Pi whose model comes from `provider`: a sign-out there ends them.
pub(crate) fn running_on(provider: &str) -> Vec<String> {
    let runs = RUNS.lock().unwrap();
    runs.iter()
        .filter(|(_, run)| run.model.as_ref().or(run.settings.route.as_ref()).is_some_and(|route| route.provider == provider))
        .map(|(thread, _)| thread.clone())
        .collect()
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
            Some(run) => run.on_message(&message),
            None => break,
        };
        for effect in effects {
            carry_out(&app, &thread_id, serial, &cwd, effect);
        }
    }
    // What Pi printed on its way out: its last words say why it went.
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
            (run.stopped, run.settled, run.options.clone(), run.child.take())
        }
        None => return,
    };
    let (stopped, settled, options, child) = over;
    if let Some(mut child) = child {
        let _ = child.wait();
    }

    let mut next = None;
    update_thread(app, thread_id, true, |thread| {
        // A process that went without saying how its turn ended.
        if !settled {
            tidy(thread);
            if stopped {
                thread.status = Status::Idle;
                thread.notice("Stopped.");
            } else {
                thread.status = Status::Failed;
                thread.notice(if errors.is_empty() {
                    "Pi stopped before it replied.".to_string()
                } else if errors.contains("No session found matching") {
                    "Pi no longer has this conversation, so it cannot be carried on. Start a new thread.".to_string()
                } else {
                    errors
                });
            }
        }
        // A message sent just as the run was ending found no turn to join. After a turn
        // that went well it starts the next one; otherwise it is kept, marked as not sent.
        let waiting = thread.settle_follow_ups(thread.status == Status::Idle && !stopped);
        if !waiting.is_empty() {
            thread.status = Status::Working;
            next = Some((waiting, thread.session_id.clone()));
        }
        thread.last_active_at = now_ms();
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
    let messages = waiting
        .into_iter()
        .map(|(id, text)| Message { attachments: attach::load(&folder, &id).unwrap_or_default(), id, text })
        .collect();
    // The next run takes this one's place in the list as it starts.
    let args = StartArgs { thread_id: thread_id.to_string(), cwd: cwd.to_string(), messages, resume, fork: false, fork_at: None, options };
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

/// Records how a turn ended. Messages that waited for it start the next turn, in the same
/// process; with none, Ruddy closes its end and the process goes.
fn turn_ended<R: Runtime>(app: &AppHandle<R>, thread_id: &str, serial: u64, cwd: &str, outcome: Outcome) {
    let mut next = None;
    update_thread(app, thread_id, true, |thread| {
        // The thread is held here, and the run inside it: the same order as when a message is sent.
        let mut runs = RUNS.lock().unwrap();
        let mut run = runs.get_mut(thread_id).filter(|run| run.serial == serial);
        let stopped = run.as_ref().is_none_or(|run| run.stopped);
        let open = run.as_ref().is_some_and(|run| run.input.is_some());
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
        // With the process on its way out, a waiting message is left for the run after it.
        let waiting = if open || !went_well { thread.settle_follow_ups(went_well) } else { Vec::new() };
        if waiting.is_empty() {
            if let Some(run) = run.as_mut() {
                run.close();
            }
        } else {
            thread.status = Status::Working;
            next = Some(waiting);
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

#[cfg(test)]
mod tests;
