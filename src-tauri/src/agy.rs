//! Runs a thread's turns on Antigravity, through the Agent Client Protocol.
//!
//! Antigravity is Google's coding agent. Its command, `agy`, comes with an installer of its
//! own and shares its sign-in with the Antigravity app. A run is one `agy acp` process,
//! started in the project folder. The two sides exchange JSON-RPC messages, one per line.
//! Ruddy says hello, opens the session (a new one, the one the thread carries on, or a copy of
//! another for a fork), sets the model, the thinking level and the mode, and sends the
//! prompt. Antigravity sends its reply a piece at a time and each step as it goes, asks with a
//! request of its own before a step the mode does not allow, and answers the prompt when the
//! turn is over. When a turn ends with nothing waiting, Ruddy closes its end and the process goes.
//!
//! What is different from DeepSeek Harness, which speaks the same protocol (`dsh.rs`):
//!
//! - A message sent while a turn runs goes to Antigravity at once, as another prompt. It
//!   steers the turn: the prompt before it is answered at once, and the turn ends with the
//!   answer to the last one. Antigravity does not repeat the message back.
//! - A step the user denies ends the turn: Antigravity says nothing more after it.
//! - A session that is carried on or forked comes back on the user's own model, level and
//!   mode in Antigravity, so every run sets all three.
//! - Antigravity forks a whole session, never from a message in it.
//! - Its questions for the user (`ask_question`) come as a form to fill in (`elicitation/create`),
//!   which it sends only to a client that says it takes one. A skipped form does not end the turn.
//! - The models and their levels come from `agy models`, which opens no session. The plan
//!   the account has comes with each session a run opens, and is kept for Settings.
//! - Signing in and out is `agy login` and `agy logout` (`signin.rs`). What is left of the
//!   plan is `agy usage`.
//!
//! Checked against agy 1.5.31, and the questions against 1.6.7.

use crate::agents::{self, AgentStatus, ModeOption, ModelOption, Options};
use crate::model::{
    self, now_ms, new_id, ApprovalState, Ask, Attachment, AttachmentKind, Goal, GoalState, Item, Marks, Page, Question, Ran, RunOptions, Status, Thread,
    Todo, TodoState, Tokens, ToolState, STOPPED,
};
use crate::report::{McpServer, McpState};
use crate::runner::{first_line, relative, show_thought, Answer, Message, StartArgs, WHOLE};
use crate::store::expire_approvals;
use crate::{attach, browser, details, find, outputs, pane, pictures, update_thread, AppState, Choice, How};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, Runtime};

/// The id threads and picks carry for this agent: the name of its command.
pub const ID: &str = "agy";
pub const NAME: &str = "Antigravity";

/// What Antigravity may do without asking: value, name, description, risky. The values are
/// Antigravity's own but for Full access, which its sessions have no mode for (see `FULL_ACCESS`).
/// Its Default is named for what it does. Auto still asks before what cannot be undone; only Full
/// access is risky.
pub const MODES: [(&str, &str, &str, bool); 5] = [
    ("default", "Ask first", "asks before edits and commands", false),
    ("accept-edits", "Accept edits", "edits files without asking, asks before commands", false),
    ("auto", "Auto", "edits and runs safe commands, asks before what can’t be undone", false),
    (PLAN_MODE, "Plan", "plans first, asks before edits and commands", false),
    (FULL_ACCESS, "Full access", "edits files and runs commands without asking, as Antigravity’s Turbo", true),
];

/// Ruddy's name for Antigravity working without asking, its Turbo. A session has no such mode
/// over ACP: the process is started with `SKIPS_ASKING`, which lets every step through but the
/// commands on Antigravity's own denylist, and the session is put in `FULL_ACCESS_IN`.
pub const FULL_ACCESS: &str = "full-access";
const SKIPS_ASKING: &str = "--dangerously-skip-permissions";
/// The session's own mode under Full access: its freest, should a step still be asked for.
const FULL_ACCESS_IN: &str = "auto";

/// The mode a run gets when none was picked: Antigravity's own.
pub const USUAL_MODE: &str = "default";

/// The mode Antigravity only plans in, until its plan is approved.
const PLAN_MODE: &str = "plan";

/// The thinking levels Antigravity names, lowest first. A model takes some of them.
const LEVELS: [&str; 7] = ["none", "minimal", "low", "medium", "high", "xhigh", "max"];

/// What the thread says when a turn ended on a step the user denied.
const ENDED_THERE: &str = "Antigravity ended the turn there.";

/// What Antigravity ends the reply of a goal's turn with, once the goal holds, and once it gave
/// the goal up. The thread shows neither: the goal's strip says it.
const GOAL_MET: &str = "<!-- GOAL_COMPLETE -->";
const GOAL_GIVEN_UP: &str = "<!-- GOAL_CANCELLED -->";
/// The words that end a goal. Claude Code and Codex take the same ones.
const GOAL_ENDS: [&str; 6] = ["clear", "stop", "off", "reset", "none", "cancel"];

/// The version of the protocol Ruddy speaks.
const PROTOCOL: u64 = 1;
/// How long a process may take to go once Ruddy has closed its end.
const GOES_WITHIN: Duration = Duration::from_secs(4);
/// How long `agy` may take over a question that starts no turn: `agy models` takes about 3 s.
const PATIENCE: Duration = Duration::from_secs(20);
/// How long what `agy models` listed is believed.
const LISTED_FOR: Duration = Duration::from_secs(600);
/// The same, for a listing that failed: it is the one that changes when the user signs in.
const UNSURE_FOR: Duration = Duration::from_secs(20);

/// Where Ruddy keeps the little it notes for Antigravity. Set once, as the app starts.
static WORK: OnceLock<PathBuf> = OnceLock::new();

/// Says where Ruddy's own notes for Antigravity go: a folder in the app data.
pub fn settle(dir: &Path) {
    let _ = WORK.set(dir.to_path_buf());
}

fn work_dir() -> PathBuf {
    WORK.get().cloned().unwrap_or_else(|| std::env::temp_dir().join("ruddy-agy"))
}

/// Antigravity's command: the one chosen in Settings, or where its installer puts it (`find.rs`).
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
    find().ok_or_else(|| "Antigravity is not installed.".to_string())
}

/// A name Antigravity gives a model or a level. It goes into JSON only, but is checked all the same.
fn plain(text: &str) -> bool {
    !text.is_empty() && text.len() <= 80 && !text.starts_with('-') && text.chars().all(|c| c.is_ascii_alphanumeric() || "-._".contains(c))
}

/// What a run asks Antigravity for, worked out from the pickers before anything starts.
#[derive(Debug, PartialEq, Eq)]
struct Settings {
    model: Option<String>,
    effort: Option<String>,
    /// The session's mode, as Antigravity names it.
    mode: &'static str,
    /// Full access: the process lets every step through without asking.
    skips_asking: bool,
}

impl Settings {
    fn from(options: &RunOptions) -> Result<Self, String> {
        if let Some(model) = options.model.as_deref().filter(|model| !plain(model)) {
            return Err(format!("“{model}” is not a model of Antigravity."));
        }
        if let Some(effort) = options.effort.as_deref().filter(|effort| !LEVELS.contains(effort)) {
            return Err(format!("“{effort}” is not a thinking level Antigravity has."));
        }
        let picked = options.mode.as_deref().unwrap_or(USUAL_MODE);
        let (mode, ..) = MODES.iter().find(|(value, ..)| *value == picked).ok_or_else(|| format!("“{picked}” is not a mode Antigravity has."))?;
        match options.speed.as_deref() {
            None | Some("standard") => {}
            Some(other) => return Err(format!("Antigravity has no “{other}” speed.")),
        }
        let skips_asking = *mode == FULL_ACCESS;
        let mode = if skips_asking { FULL_ACCESS_IN } else { *mode };
        Ok(Self { model: options.model.clone(), effort: options.effort.clone(), mode, skips_asking })
    }

    /// What `agy` is started with for the run.
    fn args(&self) -> Vec<&'static str> {
        let mut args = vec!["acp"];
        if self.skips_asking {
            args.push(SKIPS_ASKING);
        }
        args
    }
}

/// A model as `agy models` lists it, with the levels it takes, lowest first.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Listed {
    value: String,
    name: String,
    /// The first word of its name: Gemini, Claude, Orchestrator.
    group: String,
    levels: Vec<String>,
}

/// Reads what `agy models` prints: a line per model and level, its id and its name with a tab
/// between, `gemini-4-neon-high	Gemini 4 Neon (High)`. A model without levels has a line of
/// its own: `gemini-pro-orchestrator-neon	Orchestrator (Neon)`.
fn parse_models(printed: &str) -> Vec<Listed> {
    let mut models: Vec<Listed> = Vec::new();
    for line in printed.lines() {
        let Some((id, name)) = line.split_once('\t') else { continue };
        let (id, name) = (id.trim(), name.trim());
        if !plain(id) || name.is_empty() {
            continue;
        }
        let level = name
            .strip_suffix(')')
            .and_then(|rest| rest.rsplit_once(" ("))
            .map(|(base, level)| (base, level.to_ascii_lowercase()))
            .filter(|(_, level)| LEVELS.contains(&level.as_str()) && id.ends_with(&format!("-{level}")));
        let (value, name, level) = match level {
            Some((base, level)) => (id[..id.len() - level.len() - 1].to_string(), base.to_string(), Some(level)),
            None => (id.to_string(), name.to_string(), None),
        };
        match models.iter_mut().find(|model| model.value == value) {
            Some(known) => known.levels.extend(level.filter(|level| !known.levels.contains(level))),
            None => {
                let group = name.split_whitespace().next().unwrap_or_default().to_string();
                models.push(Listed { value, name, group, levels: level.into_iter().collect() });
            }
        }
    }
    for model in &mut models {
        model.levels.sort_by_key(|level| LEVELS.iter().position(|known| known == level));
    }
    // An Orchestrator hands the work to the other models, so it comes after them.
    models.sort_by_key(|model| model.group == "Orchestrator");
    models
}

/// Runs one of `agy`'s own commands that starts no turn, and returns what it printed.
fn ask_agy(bin: &Path, args: &[&str]) -> Result<(bool, String), String> {
    let mut command = Command::new(bin);
    command.args(args).env("PATH", agents::child_path());
    let (ended, said) = find::run(&mut command, PATIENCE, 256 * 1024).map_err(|why| format!("Ruddy could not run agy: {why}."))?;
    Ok((ended.success(), String::from_utf8_lossy(&said).into_owned()))
}

fn list(bin: &Path) -> Result<Vec<Listed>, String> {
    let (ok, printed) = ask_agy(bin, &["models"])?;
    let models = parse_models(&printed);
    if !ok || models.is_empty() {
        return Err("Antigravity listed no models. Sign in under Settings › Antigravity, then try again.".into());
    }
    Ok(models)
}

/// What `agy models` listed last, and what it was true of.
struct Known {
    bin: PathBuf,
    at: Instant,
    listing: Result<Vec<Listed>, String>,
}

/// Held while `agy` is asked, so two askers share one answer.
static KNOWN: LazyLock<Mutex<Option<Known>>> = LazyLock::new(Default::default);

fn listing(bin: &Path, fresh: bool) -> Result<Vec<Listed>, String> {
    let mut known = KNOWN.lock().unwrap();
    if let Some(known) = known.as_ref() {
        let keep_for = if known.listing.is_ok() { LISTED_FOR } else { UNSURE_FOR };
        if !fresh && known.at.elapsed() < keep_for && known.bin == bin {
            return known.listing.clone();
        }
    }
    let listing = list(bin);
    *known = Some(Known { bin: bin.to_path_buf(), at: Instant::now(), listing: listing.clone() });
    listing
}

/// The models, thinking levels and modes to offer, as `agy models` lists them.
pub fn options(fresh: bool) -> Result<Options, String> {
    let bin = find().ok_or("Antigravity is not installed.")?;
    let seen = OWN_DEFAULT.lock().unwrap_or_else(|err| err.into_inner()).clone();
    Ok(offered(&listing(&bin, fresh)?, seen.as_ref()))
}

/// The model and thinking level a new session last opened on, before Ruddy set either: what
/// Antigravity itself runs on when nothing is picked. Unknown until a run has opened one.
static OWN_DEFAULT: Mutex<Option<(String, Option<String>)>> = Mutex::new(None);

/// Where Default's model and level come from, when a new session has said them, and when not.
pub const OWN_DEFAULT_FROM: &str = "Antigravity\u{2019}s own default";
pub const FIRST_LISTED_FROM: &str = "first model Antigravity lists";

fn offered(models: &[Listed], seen: Option<&(String, Option<String>)>) -> Options {
    // A new session says what it opened on; until one has, the first model listed stands in.
    let known = seen.and_then(|(model, level)| models.iter().find(|m| &m.value == model).map(|m| (m, level)));
    let (default_model, default_effort, default_source) = match known {
        Some((model, level)) => (
            Some(model.value.clone()),
            level.clone().filter(|level| model.levels.contains(level)),
            Some(OWN_DEFAULT_FROM.to_string()),
        ),
        None => (models.first().map(|m| m.value.clone()), None, models.first().map(|_| FIRST_LISTED_FROM.to_string())),
    };
    Options {
        models: models
            .iter()
            .map(|model| ModelOption {
                value: Some(model.value.clone()),
                name: model.name.clone(),
                description: String::new(),
                resolved: Some(model.value.clone()),
                efforts: model.levels.clone(),
                // The picker hides a mode called auto from models that cannot take Claude Code's. None here is.
                auto_mode: true,
                fast: false,
                group: Some(model.group.clone()),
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

/// Antigravity's own commands as 1.5.31 listed them, for before a run has said which there are.
const COMMANDS: [(&str, &str); 11] = [
    ("goal", "Run until the specified goal is completely finished."),
    ("compact", "Compact the conversation now (summarize history to free up the context window)."),
    ("schedule", "Run an instruction on a recurring schedule or as a one-time timer."),
    ("browser", "Invoke a browser agent for web tasks."),
    ("plan", "Plan carefully before executing a task."),
    ("grill-me", "Interview me to align on a plan."),
    ("teamwork", "Invoke a team of agents to autonomously tackle large projects."),
    ("learn", "Reflect on recent successes or corrections to capture reusable skills or rules."),
    ("boost", "Invoke the Boost multi-agent orchestrator for complex tasks."),
    ("swarm", "Run a swarm: several agents working in parallel on one task, each in its own conversation."),
    ("usage", "Show session token usage and account quota"),
];

/// Commands Ruddy does not offer. Plan is a mode in the Mode menu, and Usage is Ruddy's own.
/// A schedule needs Antigravity to stay, and Ruddy closes it once a turn is over: Loop does that.
const NOT_OFFERED: [&str; 3] = ["plan", "usage", "schedule"];

/// The file the commands a run was last told of are kept in, skills included.
fn commands_file() -> PathBuf {
    work_dir().join("commands.json")
}

/// The file the commands a run in the project in `cwd` was last told of are kept in: one for
/// each project, by its path (FNV-1a, which stays the same from one Ruddy to the next).
fn project_commands_file(cwd: &str) -> PathBuf {
    let hash = cwd.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3));
    work_dir().join("commands").join(format!("{hash:016x}.json"))
}

/// The commands kept in `file`, by name and what is said of each.
fn kept_in(file: &Path) -> Option<Vec<(String, String)>> {
    std::fs::read(file).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok())
}

/// Antigravity's own commands and the user's skills, as the last run was told of them.
fn own_commands() -> Vec<agents::CommandOption> {
    let kept = kept_in(&commands_file());
    offered_of(kept.unwrap_or_else(|| COMMANDS.iter().map(|(name, about)| (name.to_string(), about.to_string())).collect()))
}

/// All the commands there are in the project in `cwd`, its own skills included, as the last run
/// there was told of them. Before a run there, the ones every project has.
pub fn project_commands(cwd: &str) -> Vec<agents::CommandOption> {
    kept_in(&project_commands_file(cwd)).map_or_else(own_commands, offered_of)
}

/// The ones of `listed` that the "/" list offers.
fn offered_of(listed: Vec<(String, String)>) -> Vec<agents::CommandOption> {
    listed
        .iter()
        .filter(|(name, _)| agents::is_command_name(name) && !NOT_OFFERED.contains(&name.as_str()))
        .map(|(name, about)| {
            let hint = if name == "goal" { "<what must be true>" } else { "" };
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

/// `listed` without the skills and workflows that are the project's own, which no other project has.
fn shared_commands(cwd: &str, listed: &Value) -> Value {
    let mut its_own: Vec<String> = Vec::new();
    for folder in agents::project_folders(Path::new(cwd), agents::real_home().as_deref()) {
        for place in [".agents/skills", ".agent/skills", ".agents/workflows", ".agent/workflows"] {
            for path in agents::inside(&folder.join(place)) {
                its_own.extend(path.file_stem().and_then(|name| name.to_str()).map(str::to_string));
                its_own.extend(agents::Written::read(&path.join("SKILL.md")).and_then(|written| written.field("name").map(str::to_string)));
            }
        }
    }
    let listed = listed.as_array().into_iter().flatten();
    listed.filter(|command| !command["name"].as_str().is_some_and(|name| its_own.iter().any(|own| own == name))).cloned().collect()
}

/// Writes the commands `listed` names to `file`, in one step: another run, or the window's list,
/// may read it meanwhile. False if there are none, or the file has them already.
fn keep_in(file: &Path, listed: &Value) -> bool {
    let Some(listed) = listed.as_array() else { return false };
    let named: Vec<(String, String)> = listed
        .iter()
        .filter_map(|command| Some((command["name"].as_str()?.to_string(), command["description"].as_str().unwrap_or_default().to_string())))
        .collect();
    if named.is_empty() {
        return false;
    }
    let Ok(bytes) = serde_json::to_vec(&named) else { return false };
    if std::fs::read(file).is_ok_and(|was| was == bytes) {
        return false;
    }
    // A name of its own: two runs may write the same list at once.
    let part = file.with_extension(format!("{}.part", new_id()));
    let kept = std::fs::create_dir_all(file.parent().unwrap_or(file))
        .and_then(|()| std::fs::write(&part, bytes))
        .and_then(|()| std::fs::rename(&part, file));
    if kept.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    kept.is_ok()
}

/// The file the plan's name is kept in. It names no one.
fn plan_file() -> PathBuf {
    work_dir().join("plan.txt")
}

/// The plan the account has, as the last session a run opened said: `Google AI Ultra`.
fn plan() -> Option<String> {
    let kept = std::fs::read_to_string(plan_file()).ok()?;
    Some(kept.trim().to_string()).filter(|plan| !plan.is_empty())
}

/// Keeps the plan a session said the account has, for Settings.
fn keep_plan(plan: &str) {
    let plan: String = plan.trim().chars().take(60).collect();
    if plan.is_empty() || self::plan().as_deref() == Some(plan.as_str()) {
        return;
    }
    let _ = std::fs::create_dir_all(work_dir()).and_then(|()| std::fs::write(plan_file(), plan));
}

/// Forgets the plan: no one is signed in, or someone else may be next.
pub fn forget_plan() {
    let _ = std::fs::remove_file(plan_file());
}

/// Who `agy login --status` says is signed in: `Signed in as someone@gmail.com (Google OAuth).`
fn signed_in_as(printed: &str) -> Option<String> {
    let rest = printed.lines().find_map(|line| line.trim().strip_prefix("Signed in as "))?;
    let who = rest.split_once(" (").map_or(rest, |(who, _)| who).trim_end_matches('.').trim();
    (!who.is_empty() && !who.contains(char::is_whitespace)).then(|| who.to_string())
}

/// Whether Antigravity is there and signed in. Its threads are run from here.
pub fn status() -> AgentStatus {
    let mut status = AgentStatus {
        id: ID.into(),
        name: NAME.into(),
        supported: true,
        hint: Some("not installed".into()),
        ..Default::default()
    };
    let Some(bin) = find() else {
        return status;
    };
    status.installed = true;
    status.version = agents::version(&bin);
    status.path = Some(agents::short_path(&bin));
    // It answers 0 when someone is signed in, and 1 when no one is.
    let (signed_in, email) = match ask_agy(&bin, &["login", "--status"]) {
        Ok((true, printed)) => (Some(true), signed_in_as(&printed)),
        Ok((false, _)) => (Some(false), None),
        Err(_) => (None, None),
    };
    if signed_in == Some(false) {
        forget_plan();
    }
    status.hint = match signed_in {
        Some(true) => None,
        Some(false) => Some("sign in".into()),
        None => Some("sign-in unknown".into()),
    };
    status.signed_in = signed_in;
    status.email = email;
    status.plan = signed_in.filter(|yes| *yes).map(|_| plan().unwrap_or_else(|| "Google".into()));
    status
}

/// What is left of one family of models, as `agy usage` says: in percent, and when each refills.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Quota {
    /// Gemini, or Claude and GPT.
    pub name: String,
    pub week: Option<u8>,
    pub hours: Option<u8>,
    /// When each is full again, in milliseconds since 1970. A full one has none.
    pub week_resets_at: Option<u64>,
    pub hours_resets_at: Option<u64>,
}

/// Reads what `agy usage` prints: a line per limit, tab-separated, `Gemini Models	Weekly
/// Limit Remaining	99%	2026-12-22T07:21:38Z`. A limit that is full has no refill time.
fn parse_usage(printed: &str) -> Vec<Quota> {
    let mut quotas: Vec<Quota> = Vec::new();
    for line in printed.lines() {
        let cells: Vec<&str> = line.split('\t').map(str::trim).collect();
        let [family, limit, left, rest @ ..] = cells.as_slice() else { continue };
        let Some(left) = left.strip_suffix('%').and_then(|left| left.parse::<u8>().ok()) else { continue };
        let resets = rest.first().and_then(|at| ms_of(at));
        let name = family.strip_suffix(" Models").or_else(|| family.strip_suffix(" models")).unwrap_or(family).to_string();
        let index = match quotas.iter().position(|quota| quota.name == name) {
            Some(index) => index,
            None => {
                quotas.push(Quota { name, ..Default::default() });
                quotas.len() - 1
            }
        };
        let quota = &mut quotas[index];
        let limit = limit.to_ascii_lowercase();
        if limit.contains("week") {
            (quota.week, quota.week_resets_at) = (Some(left), resets);
        } else if limit.contains("hour") {
            (quota.hours, quota.hours_resets_at) = (Some(left), resets);
        }
    }
    quotas
}

/// A time as `agy usage` writes one, `2026-12-22T07:21:38Z`, in milliseconds since 1970.
fn ms_of(at: &str) -> Option<u64> {
    let at = at.trim().strip_suffix('Z')?;
    let (date, time) = at.split_once('T')?;
    let numbers = |text: &str, sep: char| -> Option<Vec<i64>> { text.split(sep).map(|part| part.parse().ok()).collect() };
    let (date, time) = (numbers(date, '-')?, numbers(time.split('.').next()?, ':')?);
    let ([year, month, day], [hour, minute, second]) = (date.as_slice(), time.as_slice()) else { return None };
    if !(1..=12).contains(month) || !(1..=31).contains(day) || *hour > 23 || *minute > 59 || *second > 60 {
        return None;
    }
    // Days since 1970 for a date of the Gregorian calendar (Howard Hinnant's way).
    let year = if *month <= 2 { year - 1 } else { *year };
    let era = year.div_euclid(400);
    let of_era = year - era * 400;
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let of_era_days = of_era * 365 + of_era / 4 - of_era / 100 + of_year;
    let days = era * 146_097 + of_era_days - 719_468;
    u64::try_from(((days * 24 + hour) * 60 + minute) * 60 + second).ok().map(|secs| secs * 1000)
}

/// What is left of the plan, for Settings. Threads in the Antigravity app count against it too.
#[tauri::command(async)]
pub fn agy_usage() -> Result<Vec<Quota>, String> {
    let bin = find().ok_or("Antigravity is not installed.")?;
    let (ok, printed) = ask_agy(&bin, &["usage"])?;
    let quotas = parse_usage(&printed);
    if !ok || quotas.is_empty() {
        return Err("Antigravity did not say what is left.".into());
    }
    Ok(quotas)
}

/// The MCP servers Antigravity is set up with. It says which are on; it starts them only for a
/// conversation, so whether they connect it does not say here.
pub(crate) fn mcp_servers(cwd: &str) -> Result<Vec<McpServer>, String> {
    let mut command = Command::new(bin_in(cwd)?);
    command.args(["mcp", "list"]).current_dir(cwd).env("PATH", agents::child_path());
    let (ended, said) = find::run(&mut command, PATIENCE, 256 * 1024).map_err(|why| format!("Ruddy could not run agy: {why}."))?;
    if !ended.success() {
        return Err("Antigravity did not list its MCP servers.".into());
    }
    Ok(parse_mcp(&String::from_utf8_lossy(&said)))
}

/// Reads `agy mcp list`: a table of NAME, TYPE, STATUS and COMMAND/URL with two spaces or more
/// between them, or a sentence that there are none. The command and the address are left out:
/// either can hold a key.
fn parse_mcp(printed: &str) -> Vec<McpServer> {
    printed
        .lines()
        .skip_while(|line| !line.starts_with("NAME "))
        .skip(1)
        .filter_map(|line| {
            let mut cells = line.split("  ").map(str::trim).filter(|cell| !cell.is_empty());
            let (name, _, status) = (cells.next()?, cells.next()?, cells.next()?);
            let state = match status {
                "enabled" => McpState::On,
                "disabled" => McpState::Off,
                other => McpState::Other(other.to_string()),
            };
            Some(McpServer { name: name.to_string(), state, tools: None, why: None })
        })
        .collect()
}

/// Whether Antigravity can take these files. It reads pictures and text. PDFs are not sent.
pub fn check(attachments: &[Attachment]) -> Result<(), String> {
    match attachments.iter().find(|file| file.kind == AttachmentKind::Pdf) {
        Some(pdf) => Err(format!("Ruddy cannot send PDFs to Antigravity. Take {} off, or send it with Claude Code.", pdf.name)),
        None => Ok(()),
    }
}

/// Messages as Antigravity takes a prompt: pictures, attached text, then what was written.
/// `images` says whether this Antigravity said it reads pictures.
fn blocks(messages: &[Message], images: bool) -> Result<Vec<Value>, String> {
    let mut prompt = Vec::new();
    for message in messages {
        check(&message.attachments)?;
        for file in &message.attachments {
            match file.kind {
                AttachmentKind::Image if !images => {
                    return Err(format!("This Antigravity cannot read pictures. Take {} off.", file.name));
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

/// What Antigravity says a session is set to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct State {
    model: Option<String>,
    level: Option<String>,
    /// The levels the model takes. Empty when it takes none, as an Orchestrator.
    levels: Vec<String>,
    mode: Option<String>,
}

/// Reads the `configOptions` of an answer: the model, the thinking level and the mode.
fn state(options: &Value) -> State {
    let mut state = State::default();
    for option in options.as_array().into_iter().flatten() {
        let current = option["currentValue"].as_str().map(str::to_string);
        match option["id"].as_str() {
            Some("model") => state.model = current,
            Some("thought_level") => {
                state.level = current;
                state.levels = option["options"].as_array().into_iter().flatten().filter_map(|choice| choice["value"].as_str()).map(str::to_string).collect();
            }
            Some("mode") => state.mode = current,
            _ => {}
        }
    }
    state
}

/// What a client says first.
fn hello() -> Value {
    json!({
        "protocolVersion": PROTOCOL,
        // Ruddy reads no files and runs no terminals for the agent: Antigravity has its own tools.
        // It does put a form to the user, which is how Antigravity asks its questions.
        "clientCapabilities": { "fs": { "readTextFile": false, "writeTextFile": false }, "terminal": false, "elicitation": { "form": {} } },
        "clientInfo": { "name": "ruddy", "title": "Ruddy", "version": env!("CARGO_PKG_VERSION") },
    })
}

/// The session a run works in.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Opening {
    New,
    /// Antigravity's own id of the session to carry on.
    Resume(String),
    /// The session a copy is made of, for a fork.
    Fork(String),
}

/// What Ruddy asked Antigravity, kept until the answer comes back under the same id.
#[derive(Debug)]
enum Asked {
    Hello,
    /// The session to work in.
    Session,
    /// A change to the session's model, thinking level or mode, as the thread words it.
    Set(&'static str),
    /// A turn, or a message that steers it.
    Prompt,
    /// Nothing to do with the answer.
    Other,
}

/// An approval the user has not answered yet.
#[derive(Debug)]
struct Pending {
    /// The id Antigravity asked under. The answer goes back under the same one.
    request: Value,
    reply: Reply,
    /// The step that asks, by Antigravity's id of it. Once the step is over nobody can answer.
    tool_call_id: Option<String>,
}

/// What an answer is made of, by what Antigravity asked.
#[derive(Debug)]
enum Reply {
    /// Leave for a step: Antigravity's own names for yes, this once, and for no.
    Step { allow: Option<String>, reject: Option<String> },
    /// Questions, in the order the card asks them.
    Questions(Vec<QuestionField>),
}

impl Pending {
    fn new(request: &Value, reply: Reply, params: &Value) -> Self {
        let tool_call_id = params["toolCallId"].as_str().or(params["toolCall"]["toolCallId"].as_str()).filter(|id| !id.is_empty());
        Self { request: request.clone(), reply, tool_call_id: tool_call_id.map(str::to_string) }
    }

    /// The answer that says nobody answered: the run stopped.
    fn unanswered(&self) -> Value {
        match self.reply {
            Reply::Step { .. } => json!({ "outcome": { "outcome": "cancelled" } }),
            Reply::Questions(_) => json!({ "action": "cancel" }),
        }
    }
}

/// Where the answer to one question goes in Antigravity's form.
#[derive(Debug, PartialEq, Eq)]
struct QuestionField {
    /// The question's own field: `q1`.
    key: String,
    /// The field for the user's own words beside it, if the form has one: `q1_other`.
    other_key: Option<String>,
    multi_select: bool,
    /// The options, each with the value Antigravity knows it by and its words on the card.
    choices: Vec<(String, String)>,
}

impl QuestionField {
    /// Puts the user's answer, as the card gives it, into the form.
    fn fill(&self, answer: &str, content: &mut serde_json::Map<String, Value>) {
        let answer = answer.trim();
        if self.multi_select {
            let (mut values, own) = self.picked(answer);
            if !own.is_empty() {
                match &self.other_key {
                    Some(other) => drop(content.insert(other.clone(), json!(own))),
                    // With no field for them, the user's words go along with what was picked.
                    None => values.push(own),
                }
            }
            if !values.is_empty() {
                content.insert(self.key.clone(), json!(values));
            }
            return;
        }
        let value = self.choices.iter().find(|(_, label)| label == answer).map(|(value, _)| value.as_str());
        let key = match &self.other_key {
            Some(other) if value.is_none() && !self.choices.is_empty() => other,
            _ => &self.key,
        };
        content.insert(key.clone(), json!(value.unwrap_or(answer)));
    }

    /// The options in an answer that joins several by ", ", by their values, and the user's own
    /// words after them, if any. An option may have a comma of its own.
    fn picked<'a>(&self, answer: &'a str) -> (Vec<&str>, &'a str) {
        let (mut rest, mut values) = (answer, Vec::new());
        while !rest.is_empty() {
            let longest = self
                .choices
                .iter()
                .filter(|(_, label)| rest.strip_prefix(label.as_str()).is_some_and(|after| after.is_empty() || after.starts_with(", ")))
                .max_by_key(|(_, label)| label.len());
            let Some((value, label)) = longest else { break };
            if !values.contains(&value.as_str()) {
                values.push(value.as_str());
            }
            rest = rest[label.len()..].strip_prefix(", ").unwrap_or_default();
        }
        (values, rest.trim())
    }
}

/// The number of a question's field in Antigravity's form: 2 for `q2`.
fn question_number(key: &str) -> Option<usize> {
    let number = key.strip_prefix('q').filter(|number| number.bytes().all(|digit| digit.is_ascii_digit()))?;
    number.parse().ok().filter(|number| *number > 0)
}

/// The questions in a form of Antigravity's, as a card asks them, and where each answer goes:
/// `q1`, `q2` and so on, each with `q1_other` beside it for the user's own words. None for a form
/// that is anything else, or that has more in it than Ruddy could show.
fn questions_of(params: &Value) -> Option<(Vec<QuestionField>, Ask)> {
    let properties = params["requestedSchema"]["properties"].as_object().filter(|_| params["mode"] == "form")?;
    let mut numbered: Vec<(usize, &String, &Value)> = Vec::new();
    for (key, asked) in properties {
        if let Some(number) = question_number(key) {
            numbered.push((number, key, asked));
            continue;
        }
        let beside = key.strip_suffix("_other").filter(|question| question_number(question).is_some() && properties.contains_key(*question));
        if beside.is_none() || asked["type"] != "string" {
            return None;
        }
    }
    if numbered.is_empty() {
        return None;
    }
    // By number: the form's fields come by name, `q10` before `q2`.
    numbered.sort_by_key(|(number, ..)| *number);
    let (mut fields, mut questions) = (Vec::new(), Vec::new());
    for (_, key, asked) in numbered {
        let question = words_in(&asked["title"]).or_else(|| words_in(&asked["description"]))?;
        let (multi_select, offered) = match asked["type"].as_str()? {
            "string" => (false, offered_in(asked)?),
            "array" => (true, offered_in(&asked["items"]).filter(|offered| !offered.is_empty())?),
            _ => return None,
        };
        let (values, options): (Vec<String>, Vec<model::Choice>) = offered.into_iter().unzip();
        let choices = values.into_iter().zip(options.iter().map(|option| option.label.clone())).collect();
        let other_key = Some(format!("{key}_other")).filter(|other| properties.contains_key(other));
        fields.push(QuestionField { key: key.clone(), other_key, multi_select, choices });
        questions.push(Question { question, header: String::new(), multi_select, options });
    }
    Some((fields, Ask { questions, answers: Vec::new() }))
}

/// The options a field of a form offers, each with the value it goes by. Empty for a field that
/// takes any words; None when they do not read as options.
fn offered_in(field: &Value) -> Option<Vec<(String, model::Choice)>> {
    let Some(listed) = ["oneOf", "anyOf", "enum"].iter().map(|way| &field[*way]).find(|listed| !listed.is_null()) else {
        return Some(Vec::new());
    };
    let listed = listed.as_array().filter(|listed| !listed.is_empty())?;
    listed
        .iter()
        .map(|option| {
            // `enum` lists the values alone, the others each value with its words.
            let value = option.as_str().or(option["const"].as_str())?;
            let label = words_in(&option["title"]).or_else(|| Some(value.trim().to_string()).filter(|value| !value.is_empty()))?;
            let description = words_in(&option["description"]).unwrap_or_default();
            Some((value.to_string(), model::Choice { label, description, preview: None }))
        })
        .collect()
}

/// The words a value holds, if there are any.
fn words_in(value: &Value) -> Option<String> {
    value.as_str().map(str::trim).filter(|words| !words.is_empty()).map(str::to_string)
}

/// A step the agent has started.
#[derive(Debug)]
struct Call {
    /// The step's item in the thread.
    item: String,
    /// The tool as Antigravity names it, or the server's own name for one of a server's tools.
    tool: String,
    input: Value,
    over: bool,
    /// The command's actual output arrived. It can follow an earlier stop notification.
    told: bool,
    /// The step already showed that this command stopped before its output arrived.
    stopped: bool,
}

/// How a turn ended.
#[derive(Debug, PartialEq, Eq)]
enum Outcome {
    Completed,
    /// Stopped by the user.
    Interrupted,
    Failed(String),
}

/// What a message from Antigravity means for the thread. Working these out needs only the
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
    /// The project has other commands than it had: the window's "/" list is read again.
    CommandsKept,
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

/// Messages Antigravity took into the turn under way, which they steered.
fn steered_now(ids: Vec<String>) -> Effect {
    change(true, move |thread| {
        for id in &ids {
            thread.mark_steered(id);
        }
    })
}

/// What sets where a run's process compacts, apart from its model: the user's pick, passed to
/// it, or else Ruddy's own `AGY_CLI_AUTO_COMPACT_OVERRIDE`, which it has too.
#[derive(Clone, Debug, Default)]
struct Ceiling {
    saved: Option<u64>,
    env: Option<String>,
}

/// Puts the thread's window where the run's process compacts on the thread's model: `raw` is
/// the model's whole window, when Antigravity has said it.
fn place_ceiling(thread: &mut Thread, raw: Option<u64>, ceiling: &Ceiling) {
    let model = thread.model.clone();
    let count = thread.tokens.get_or_insert_with(Tokens::default);
    let Some(raw) = crate::context::agy_raw_window(model.as_deref(), raw.or(count.window)) else { return };
    let (window, compacts_at, _) = crate::context::agy_resolve(model.as_deref(), raw, ceiling.saved, ceiling.env.as_deref());
    count.window = Some(window);
    count.compacts_at = compacts_at;
}

/// How `agy acp` is started for a run: with `saved`, where it compacts (`context::agy_spawn_override`), if anything.
fn agy_command(bin: &Path, args: &[&str], cwd: &str, saved: Option<u64>) -> Command {
    let mut command = Command::new(bin);
    command.args(args).current_dir(cwd).env("PATH", agents::child_path()).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    if let Some(saved) = saved {
        command.env(crate::context::AGY_OVERRIDE_ENV, saved.to_string());
    }
    command
}

pub struct Run {
    /// Tells this run from a later one of the same thread.
    serial: u64,
    child: Option<Child>,
    /// Where lines for Antigravity go. `None` before the process is there, and once Ruddy has nothing more to say.
    input: Option<Box<dyn Write + Send>>,
    cwd: String,
    settings: Settings,
    opening: Opening,
    /// The first turn's messages, held until the session is ready for them.
    first: Option<Vec<Message>>,
    /// Antigravity's own id of the session, once it has one.
    session: Option<String>,
    /// This Antigravity takes pictures in a prompt.
    images: bool,
    /// The model, the thinking level and the mode were asked for, whatever came of it.
    set_model: bool,
    set_effort: bool,
    set_mode: bool,
    /// A prompt is with Antigravity, and its turn is not over.
    prompting: bool,
    /// The id of the last prompt sent: the turn ends with its answer.
    last_prompt: Option<u64>,
    /// Messages that steer the turn and that Antigravity has not taken yet.
    steering: Vec<String>,
    /// The prompts that steer the turn, by their id: each one's message, its words, and whether it
    /// was sent again after Antigravity refused it once.
    steers: HashMap<u64, (String, Vec<Value>, bool)>,
    /// Messages sent while a step waits on the user's answer, each with its words. Antigravity
    /// takes no message then: they steer the turn once every step is allowed. After a Deny the
    /// turn ends there, and they start the next one.
    held: Vec<(String, Vec<Value>)>,
    asked: HashMap<u64, Asked>,
    next_id: u64,
    /// Approvals the user has not answered, by the id of their item in the thread.
    pending: HashMap<String, Pending>,
    /// The steps of this run, by Antigravity's id of each.
    calls: HashMap<String, Call>,
    /// Replies being streamed, by message id (empty for an unnamed reply). An id can be
    /// reused after a step, a steer or another turn in the same process.
    said: HashMap<String, (String, String)>,
    /// What the agent is thinking, by Antigravity's id of each message: its item in the thread, its
    /// words, and when it began. Apart from `said`, as a step's thinking and its reply share an id.
    thoughts: HashMap<String, (String, String, Instant)>,
    /// The key of thinking that came without an id, until the agent says or does something.
    unnamed_thought: Option<String>,
    /// The user denied a step, and Antigravity has done nothing since: the turn ends there.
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
    /// What the turn under way is: one of Antigravity's own commands, or plain words.
    turn: Turn,
    /// How the reply of a goal's turn said the goal ended, if it did.
    goal_end: Option<GoalEnd>,
    /// The turn's checklist in the thread, by the id of its item, once Antigravity has set one out.
    checklist: Option<String>,
    /// A document Antigravity wrote this turn and asked the user to review: its plan.
    plan: Option<PlanMade>,
    /// The model's whole window, as Antigravity last said it. A thread keeps where it compacts
    /// instead, which may be smaller (`context::agy_resolve`).
    raw_window: Option<u64>,
    /// Where the user had Antigravity compact on the run's model, passed to the process as
    /// `AGY_CLI_AUTO_COMPACT_OVERRIDE`.
    saved_compact: Option<u64>,
    /// `AGY_CLI_AUTO_COMPACT_OVERRIDE` as Ruddy has it, which the process has too when the user picked none.
    env_compact: Option<String>,
}

/// What a turn is, for what Ruddy does around it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Turn {
    #[default]
    Words,
    /// `/goal <what must be true>`: Antigravity works on it for the whole turn.
    Goal,
    /// `/compact`: Antigravity sums the conversation up and says nothing. What it says of how
    /// full the conversation is meanwhile is how it was before, so the thread keeps that.
    Compact,
}

/// How a goal's turn said the goal ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GoalEnd {
    Met,
    GivenUp,
}

/// What a turn's messages ask of Antigravity's own commands, if they are one and nothing else.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Own {
    Goal(String),
    /// `/goal clear` and the like. Antigravity keeps no goal past its turn, so this is Ruddy's.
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
    Some(if GOAL_ENDS.contains(&goal.to_lowercase().as_str()) { Own::GoalEnds } else { Own::Goal(goal.to_string()) })
}

/// A reply as the thread shows it: in a goal's turn, the mark it ends with is taken out, and so
/// is the start of one still coming. Says how the goal ended, if the reply has said so.
fn unmarked(words: &str, goal: bool) -> (String, Option<GoalEnd>) {
    if !goal {
        return (words.to_string(), None);
    }
    let mut text = words.to_string();
    let mut end = None;
    for (mark, said) in [(GOAL_MET, GoalEnd::Met), (GOAL_GIVEN_UP, GoalEnd::GivenUp)] {
        if text.contains(mark) {
            text = text.replace(mark, "");
            end = Some(said);
        }
    }
    if let Some(at) = text.rfind("<!--") {
        let tail = text[at..].trim_end();
        if [GOAL_MET, GOAL_GIVEN_UP].iter().any(|mark| mark.starts_with(tail)) {
            text.truncate(at);
        }
    }
    (text, end)
}

/// Where a thread's goal stands once its turn is over.
fn goal_settled(thread: &mut Thread, end: Option<GoalEnd>, went_well: bool, failed: bool) {
    let Some(goal) = thread.goal.as_mut() else { return };
    let (state, note) = match end {
        Some(GoalEnd::Met) => (GoalState::Met, None),
        Some(GoalEnd::GivenUp) => (GoalState::Stuck, Some("Antigravity gave it up.")),
        None if failed => (GoalState::Paused, Some("The turn failed.")),
        None if went_well => (GoalState::Paused, Some("The turn ended before it was met.")),
        None => (GoalState::Paused, Some("Stopped.")),
    };
    goal.state = state;
    goal.note = note.map(str::to_string);
    goal.secs = now_ms().saturating_sub(goal.since) / 1000;
}

/// Live runs, by thread id. A thread has at most one.
static RUNS: LazyLock<Mutex<HashMap<String, Run>>> = LazyLock::new(Default::default);

/// What Antigravity is told once its plan is approved. Over ACP it asks for no answer to a
/// plan: it ends its turn, and approving is the next message.
const CARRY_OUT: &str = "Approved. Go ahead.";

/// The mode a plan made in `PLAN_MODE` is carried out in once approved. The picker says Plan
/// then, so it cannot say this as well: the plan's answer does. Antigravity may stop on a plan in
/// any other mode too, and that one is carried out in the mode it was made in.
const CARRIES_OUT: &str = "default";
const CARRIES_OUT_NOTE: &str = "Approved, Antigravity carries it out in Ask first.";

/// A plan that waits for its answer. Antigravity's turn is over and its process gone, so the
/// answer starts the next run.
#[derive(Debug)]
struct Planned {
    /// The plan's card in the thread, by the id of its item.
    approval: String,
    /// Antigravity's own id of the session the plan was made in.
    session: String,
    cwd: String,
    /// What the run that planned was started with. The run that carries the plan out gets the
    /// same, but for the mode of one made in `PLAN_MODE`.
    options: RunOptions,
}

/// The plans that wait, by thread id. A thread has at most one. Held only for a moment, and
/// never while asking for the thread itself.
static PLANS: LazyLock<Mutex<HashMap<String, Planned>>> = LazyLock::new(Default::default);

/// Runs whose place another run of the thread took while their turn was still under way. Each is
/// listened to until Antigravity says that the turn is over, by its own number.
static LEAVING: LazyLock<Mutex<HashMap<u64, Run>>> = LazyLock::new(Default::default);

/// A plan Antigravity wrote in this turn, for the user to approve once the turn is over.
#[derive(Debug, Clone, PartialEq, Eq)]
struct PlanMade {
    title: String,
    text: String,
}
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
            set_mode: false,
            prompting: false,
            last_prompt: None,
            steering: Vec::new(),
            steers: HashMap::new(),
            held: Vec::new(),
            asked: HashMap::new(),
            next_id: 1,
            pending: HashMap::new(),
            calls: HashMap::new(),
            said: HashMap::new(),
            thoughts: HashMap::new(),
            unnamed_thought: None,
            denied: false,
            browser: None,
            browser_at: None,
            opening_pages: HashMap::new(),
            stopped: false,
            closing: false,
            settled: false,
            options,
            turn: Turn::Words,
            goal_end: None,
            checklist: None,
            plan: None,
            raw_window: None,
            saved_compact: None,
            env_compact: None,
        }
    }

    fn send(&mut self, value: &Value) -> Result<(), String> {
        let input = self.input.as_mut().ok_or("This run has already ended.")?;
        writeln!(input, "{value}").and_then(|()| input.flush()).map_err(|err| format!("Could not reach Antigravity: {err}"))
    }

    /// Asks Antigravity something, and returns the question's id. A question that cannot be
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

    /// The process is there: its input is where the run's lines go, and the run says hello.
    fn begin(&mut self, child: Option<Child>, input: Box<dyn Write + Send>) {
        self.child = child;
        self.input = Some(input);
        self.ask("initialize", hello(), Asked::Hello);
    }

    /// Asks for the session: a new one, the one this run carries on, or a copy of one.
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
            Opening::Fork(parent) => {
                params["sessionId"] = json!(parent);
                "session/fork"
            }
        };
        self.ask(method, params, Asked::Session);
    }

    /// Brings the session to the model, the thinking level and the mode that were picked, one
    /// at a time, and then sends the first turn. `now` is what Antigravity last said the
    /// session is set to. A model is set first: setting one puts its level back to the model's own.
    fn ready(&mut self, now: &State) -> Vec<Effect> {
        let Some(session) = self.session.clone() else { return Vec::new() };
        if let Some(model) = self.settings.model.clone().filter(|_| !self.set_model) {
            self.set_model = true;
            if now.model.as_deref() != Some(model.as_str()) {
                self.ask("session/set_config_option", json!({ "sessionId": session, "configId": "model", "value": model }), Asked::Set("model"));
                return Vec::new();
            }
        }
        if let Some(level) = self.settings.effort.clone().filter(|_| !self.set_effort) {
            self.set_effort = true;
            // A model without levels takes none: the picker offers none for it either.
            if now.levels.contains(&level) && now.level.as_deref() != Some(level.as_str()) {
                let params = json!({ "sessionId": session, "configId": "thought_level", "value": level });
                self.ask("session/set_config_option", params, Asked::Set("thinking level"));
                return Vec::new();
            }
        }
        if !self.set_mode {
            self.set_mode = true;
            if now.mode.as_deref() != Some(self.settings.mode) {
                let params = json!({ "sessionId": session, "configId": "mode", "value": self.settings.mode });
                self.ask("session/set_config_option", params, Asked::Set("mode"));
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
        // Each turn sets out its own steps, and has its own plan.
        self.checklist = None;
        self.plan = None;
        self.said.clear();
        let ids: Vec<String> = messages.iter().map(|message| message.id.clone()).collect();
        let command = command_of(messages);
        // Thinking from before is over: the next turn's is its own.
        let mut effects = self.thought_over();
        // Antigravity keeps no goal past the turn it works on it in, so there is none of its own to end.
        if command == Some(Own::GoalEnds) {
            self.settled = true;
            effects.extend([read_now(ids), change(true, |thread| thread.goal = None), Effect::TurnEnded(Outcome::Completed)]);
            return effects;
        }
        let prompt = match blocks(messages, self.images) {
            Ok(prompt) => prompt,
            Err(why) => return self.fail(why),
        };
        let Some(id) = self.ask("session/prompt", json!({ "sessionId": session, "prompt": prompt }), Asked::Prompt) else {
            return self.fail("The message could not be sent to Antigravity.".into());
        };
        self.last_prompt = Some(id);
        self.settled = false;
        self.prompting = true;
        self.denied = false;
        self.goal_end = None;
        effects.push(read_now(ids));
        self.turn = match command {
            Some(Own::Goal(text)) => {
                let options = self.options.clone();
                effects.push(change(true, move |thread| {
                    let since = now_ms();
                    thread.goal = Some(Goal { text, state: GoalState::Active, since, tokens: 0, secs: 0, note: None, options });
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

    /// Hands a message to the turn under way, which it steers. False if there is no turn to
    /// steer: the message then waits in the thread, and starts the next turn.
    fn steer(&mut self, message: &Message) -> bool {
        let Some(session) = self.session.clone() else { return false };
        if !self.prompting || self.settled || self.closing || self.input.is_none() || self.first.is_some() {
            return false;
        }
        // A command is read only where a turn begins. It waits, and starts the next one.
        if message.text.trim_start().starts_with('/') {
            return false;
        }
        let Ok(prompt) = blocks(std::slice::from_ref(message), self.images) else { return false };
        // While a step waits on the user Antigravity refuses a message. It waits for the answer.
        if !self.pending.is_empty() {
            self.held.push((message.id.clone(), prompt));
            return true;
        }
        self.send_steer(session, message.id.clone(), prompt, false)
    }

    fn send_steer(&mut self, session: String, message: String, prompt: Vec<Value>, again: bool) -> bool {
        // A failed write must leave the message queued and the previous prompt in charge.
        let Some(id) = self.ask("session/prompt", json!({ "sessionId": session, "prompt": prompt }), Asked::Prompt) else {
            return false;
        };
        self.last_prompt = Some(id);
        self.steering.push(message.clone());
        self.steers.insert(id, (message, prompt, again));
        // The agent goes on with the turn.
        self.denied = false;
        true
    }

    /// Sends what waited for the user's answers, once none is left to give.
    fn send_held(&mut self) {
        let Some(session) = self.session.clone() else { return };
        if !self.pending.is_empty() || !self.prompting || self.settled || self.closing || self.input.is_none() {
            return;
        }
        for (message, prompt) in std::mem::take(&mut self.held) {
            self.send_steer(session.clone(), message, prompt, false);
        }
    }

    /// Antigravity refused a message that was to steer the turn: a step of it was waiting on the
    /// user. The turn goes on as it was, under the prompt before it.
    fn steer_refused(&mut self, id: u64, error: &str) -> Vec<Effect> {
        let Some((message, prompt, again)) = self.steers.remove(&id) else { return Vec::new() };
        let mut effects = Vec::new();
        if let Some(at) = self.steering.iter().position(|sent| *sent == message) {
            self.steering.remove(at);
        } else {
            // The previous prompt finished just as this one was sent. Its answer
            // looked like an acknowledgment, but this message still needs sending.
            let refused = message.clone();
            effects.push(change(true, move |thread| {
                for item in &mut thread.items {
                    if let Item::User { id, follow_up, steered, after, .. } = item {
                        if *id == refused && *steered {
                            *follow_up = Some(crate::model::FollowUp::Queued);
                            *steered = false;
                            *after = None;
                            break;
                        }
                    }
                }
            }));
        }
        if self.last_prompt == Some(id) {
            self.last_prompt = self.asked.iter().filter(|(_, asked)| matches!(asked, Asked::Prompt)).map(|(id, _)| *id).max();
        }
        if self.last_prompt.is_none() {
            // No prompt of the turn is left to answer: the turn is over, and the message starts the next one.
            effects.extend(self.turn_over(None, &json!({ "stopReason": "end_turn" })));
            return effects;
        }
        if !self.pending.is_empty() {
            self.held.push((message, prompt));
            return effects;
        }
        // The step was answered meanwhile (one that Ruddy answers by itself): sent once more.
        if let (false, Some(session)) = (again, self.session.clone()) {
            self.send_steer(session, message, prompt, true);
            return effects;
        }
        // It waits in the thread, and starts the next turn.
        let said = first_line(&why(error), 300).to_string();
        effects.push(change(false, move |thread| thread.notice(said)));
        effects
    }

    /// The answer to the turn's last prompt: the turn is over.
    fn turn_over(&mut self, answer: Option<String>, result: &Value) -> Vec<Effect> {
        if !self.prompting {
            return Vec::new();
        }
        self.prompting = false;
        self.settled = true;
        self.pending.clear();
        // What waited for an answer was never sent: it starts the next turn.
        self.held.clear();
        self.steers.clear();
        let mut effects = self.thought_over();
        effects.push(steered_now(std::mem::take(&mut self.steering)));
        let (outcome, note) = match answer {
            Some(error) => (Outcome::Failed(why(&error)), None),
            None => match result["stopReason"].as_str() {
                Some("cancelled") => (Outcome::Interrupted, None),
                Some("max_tokens") => (Outcome::Completed, Some("The reply was cut short: it reached the model’s limit.")),
                Some("max_turn_requests") => (Outcome::Completed, Some("Antigravity stopped: the turn had taken as many steps as it allows.")),
                Some("refusal") => (Outcome::Completed, Some("The model declined to go on.")),
                _ if self.denied => (Outcome::Completed, Some(ENDED_THERE)),
                _ => (Outcome::Completed, None),
            },
        };
        if let Some(note) = note {
            effects.push(change(false, move |thread| thread.notice(note)));
        }
        effects.push(Effect::TurnEnded(outcome));
        effects
    }

    /// Asks Antigravity to stop the running turn. False if there is none it could stop.
    fn cancel(&mut self) -> bool {
        let Some(session) = self.session.clone().filter(|_| self.prompting && self.input.is_some()) else {
            return false;
        };
        self.tell("session/cancel", json!({ "sessionId": session }));
        // What waited for an answer is not sent: it stays in the thread, marked so.
        self.held.clear();
        // What Antigravity was waiting on is answered too, as the protocol asks.
        for (_, pending) in std::mem::take(&mut self.pending) {
            let _ = self.send(&json!({ "jsonrpc": "2.0", "id": pending.request, "result": pending.unanswered() }));
        }
        true
    }

    /// Nothing more will be said to this process, which ends it.
    fn close(&mut self) {
        if !self.closing && self.input.is_some() {
            if let Some(session) = self.session.clone() {
                self.ask("session/close", json!({ "sessionId": session }), Asked::Other);
            }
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
        self.pending.clear();
        self.held.clear();
        self.steers.clear();
        vec![Effect::TurnEnded(Outcome::Failed(why))]
    }

    /// Takes one message from Antigravity and says what it means for the thread.
    fn on_message(&mut self, message: &Value) -> Vec<Effect> {
        let asks = !message["id"].is_null();
        match message["method"].as_str() {
            Some(method) if asks => self.on_request(method, &message["id"], &message["params"]),
            Some(method) => self.on_note(method, &message["params"]),
            None if asks => self.on_answer(message),
            None => Vec::new(),
        }
    }

    /// Antigravity answered something Ruddy asked.
    fn on_answer(&mut self, message: &Value) -> Vec<Effect> {
        let Some(id) = message["id"].as_u64() else { return Vec::new() };
        let Some(asked) = self.asked.remove(&id) else { return Vec::new() };
        let error = message.get("error").filter(|error| !error.is_null()).map(error_text);
        let result = &message["result"];
        match (asked, error) {
            (Asked::Hello, None) => {
                if result["protocolVersion"].as_u64().is_some_and(|version| version != PROTOCOL) {
                    return self.fail("This Antigravity speaks a newer protocol than Ruddy knows.".into());
                }
                self.images = result["agentCapabilities"]["promptCapabilities"]["image"] == true;
                self.open();
                Vec::new()
            }
            (Asked::Hello, Some(error)) => self.fail(format!("Antigravity did not start: {}", why(&error))),
            (Asked::Session, None) => {
                let session = match &self.opening {
                    Opening::Resume(session) => Some(session.clone()),
                    Opening::New | Opening::Fork(_) => result["sessionId"].as_str().map(str::to_string),
                };
                let Some(session) = session else {
                    return self.fail("Antigravity did not say which session it opened.".into());
                };
                if let Some(plan) = result["_meta"]["antigravity"]["tier"]["name"].as_str() {
                    keep_plan(plan);
                }
                self.session = Some(session.clone());
                let now = state(&result["configOptions"]);
                // A new session opens on Antigravity's own default, before anything picked is set.
                if let (Opening::New, Some(model)) = (&self.opening, now.model.clone()) {
                    *OWN_DEFAULT.lock().unwrap_or_else(|err| err.into_inner()) = Some((model, now.level.clone()));
                }
                let model = now.model.clone();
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
                // Signed in again it may carry the session on. Whatever else it says of a session it
                // was asked to open, it would say again: the thread can go on in a new one.
                let lost = matches!(self.opening, Opening::Resume(_)) && !signed_out(&error);
                let mut effects = Vec::new();
                if lost {
                    effects.push(change(true, |thread| thread.marks.session_lost = true));
                }
                effects.extend(self.fail(match &self.opening {
                    Opening::New => format!("Antigravity could not start: {}", why(&error)),
                    Opening::Resume(_) => format!("Antigravity could not carry on this conversation: {}", why(&error)),
                    Opening::Fork(_) => format!("Antigravity could not copy the conversation: {}", why(&error)),
                }));
                effects
            }
            (Asked::Set(_), None) => {
                let now = state(&result["configOptions"]);
                let model = now.model.clone();
                let mut effects = vec![change(true, move |thread| {
                    if model.is_some() {
                        thread.model = model;
                    }
                })];
                effects.extend(self.ready(&now));
                effects
            }
            (Asked::Set(what), Some(error)) => self.fail(format!("Antigravity would not take the {what} that was picked: {}", why(&error))),
            (Asked::Prompt, Some(error)) if self.steers.contains_key(&id) => self.steer_refused(id, &error),
            (Asked::Prompt, answer) => {
                self.steers.remove(&id);
                if self.last_prompt != Some(id) {
                    // A message that steers the turn took this prompt's place: the turn goes on, and
                    // the agent has the message. A prompt that failed has its reason said.
                    self.said.clear();
                    let mut effects = self.thought_over();
                    // A single answer confirms only the next prompt. A later message
                    // sent in the same burst can still be refused.
                    if !self.steering.is_empty() {
                        effects.push(steered_now(vec![self.steering.remove(0)]));
                    }
                    if let Some(said) = answer {
                        let said = first_line(&why(&said), 300).to_string();
                        effects.push(change(false, move |thread| thread.notice(said)));
                    }
                    return effects;
                }
                self.turn_over(answer, result)
            }
            (Asked::Other, _) => Vec::new(),
        }
    }

    /// Antigravity tells Ruddy something: what the agent said, or a step it took.
    fn on_note(&mut self, method: &str, params: &Value) -> Vec<Effect> {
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
            // The reply, a piece at a time, under the id of the step that wrote it.
            Some("agent_message_chunk") => {
                let Some(more) = update["content"]["text"].as_str().filter(|_| update["content"]["type"] == "text") else {
                    return Vec::new();
                };
                self.denied = false;
                let key = update["messageId"].as_str().unwrap_or_default().to_string();
                let mut effects = self.thought_over();
                effects.extend(self.says(key, more));
                effects
            }
            // What the agent thinks, a piece at a time. Its id is often the reply's own.
            Some("agent_thought_chunk") => {
                let Some(more) = update["content"]["text"].as_str().filter(|_| update["content"]["type"] == "text") else {
                    return Vec::new();
                };
                if !more.trim().is_empty() {
                    self.said.clear();
                }
                self.thinks(update["messageId"].as_str(), more)
            }
            Some("tool_call") => {
                self.denied = false;
                let mut effects = self.thought_over();
                effects.extend(self.step_started(update));
                effects
            }
            Some("tool_call_update") => self.step_changed(update, None),
            Some("available_commands_update") => {
                let listed = &update["availableCommands"];
                keep_commands(&shared_commands(&self.cwd, listed));
                if keep_project_commands(&self.cwd, listed) {
                    vec![Effect::CommandsKept]
                } else {
                    Vec::new()
                }
            }
            // Antigravity changed the session's settings itself, as when it moves to another model.
            // The new model has its own window, which its next count says.
            Some("config_option_update") => match state(&update["configOptions"]).model {
                Some(model) => {
                    self.raw_window = None;
                    let ceiling = self.ceiling();
                    vec![change(true, move |thread| {
                        if thread.model.as_deref() != Some(model.as_str()) {
                            thread.model = Some(model);
                            if thread.tokens.is_some() {
                                place_ceiling(thread, None, &ceiling);
                            }
                        }
                    })]
                }
                None => Vec::new(),
            },
            // How full the context is, said during each turn. Antigravity names the model's whole
            // window: the thread is measured against where it compacts in it, as its `/context` is.
            Some("usage_update") => {
                let (Some(used), window) = (update["used"].as_u64(), update["size"].as_u64()) else { return Vec::new() };
                if self.turn == Turn::Compact {
                    return Vec::new();
                }
                if let Some(window) = window.filter(|window| *window > 0) {
                    self.raw_window = Some(window);
                }
                let (raw, ceiling) = (self.raw_window, self.ceiling());
                vec![change(false, move |thread| {
                    thread.tokens.get_or_insert_with(Tokens::default).context = used;
                    place_ceiling(thread, raw, &ceiling);
                })]
            }
            _ => Vec::new(),
        }
    }

    /// What sets where this run's process compacts, apart from its model.
    fn ceiling(&self) -> Ceiling {
        Ceiling { saved: self.saved_compact, env: self.env_compact.clone() }
    }

    /// The agent's thinking, a piece at a time, under Antigravity's id of the message it belongs to.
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

    /// Words of the agent's, under Antigravity's id of the message they belong to.
    fn says(&mut self, key: String, more: &str) -> Vec<Effect> {
        if !key.is_empty() {
            self.said.remove("");
        }
        let (item, words) = self.said.entry(key).or_insert_with(|| (new_id(), String::new()));
        words.push_str(more);
        let (text, end) = unmarked(words, self.turn == Turn::Goal);
        let (id, text) = (item.clone(), text.trim().to_string());
        if end.is_some() {
            self.goal_end = end;
        }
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
        let Some(id) = update["toolCallId"].as_str().filter(|id| !id.is_empty()) else { return Vec::new() };
        // A step that is still going is being told about again.
        if self.calls.contains_key(id) {
            return self.step_changed(update, None);
        }
        self.said.clear();
        let (tool, input) = tool_of(update);
        // Antigravity's checklist is no step: it is kept up to date, in one place.
        if tool == STEPS_TOOL {
            let effects = self.steps_are(&input);
            self.calls.insert(id.to_string(), Call { item: String::new(), tool, input, over: false, told: false, stopped: false });
            return effects;
        }
        let item = new_id();
        if let Some(to) = browser::action(&tool).and_then(|action| browser::opens(action, &input)) {
            let before = self.browser_at.replace(to);
            self.opening_pages.insert(id.to_string(), before);
        }
        // A document it writes for the user opens in the Page tab. One it asks the user to
        // review is its plan, which waits for the user's answer once the turn is over.
        let step = match written(&tool, &input) {
            Some(doc) => {
                if doc.review {
                    self.plan = Some(PlanMade { title: review_title(&doc.title), text: doc.text.clone() });
                }
                Step {
                    name: "Write".into(),
                    summary: format!("Wrote the {}", doc.title.to_lowercase()),
                    page: Some(Page::Doc { title: doc.title, path: doc.path, text: doc.text }),
                }
            }
            None => step(&tool, &input, update, &self.cwd, self.browser_at.as_deref()),
        };
        let run = input["CommandLine"].as_str().filter(|_| tool == "run_command").map(Ran::new);
        self.calls.insert(id.to_string(), Call { item: item.clone(), tool, input, over: false, told: false, stopped: false });
        // A step first reported when it is over goes into the thread in its final state.
        let mut state = ToolState::Running;
        let mut effects = self.step_changed(update, Some(&mut state));
        effects.insert(0, change(false, move |thread| {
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
        }));
        effects
    }

    fn step_changed(&mut self, update: &Value, initial: Option<&mut ToolState>) -> Vec<Effect> {
        let Some(id) = update["toolCallId"].as_str() else { return Vec::new() };
        let state = match update["status"].as_str() {
            Some("completed") => ToolState::Ok,
            Some("failed") => ToolState::Error,
            _ => return Vec::new(),
        };
        let mut effects = self.withdrawn(id);
        effects.extend(self.step_over(id, state, update, initial));
        effects
    }

    /// A step is over without the answer it asked for: nobody can give it any more.
    fn withdrawn(&mut self, call: &str) -> Vec<Effect> {
        let asked_by = |pending: &Pending| pending.tool_call_id.as_deref() == Some(call);
        let gone: Vec<String> = self.pending.iter().filter(|(_, pending)| asked_by(pending)).map(|(id, _)| id.clone()).collect();
        if gone.is_empty() {
            return Vec::new();
        }
        self.pending.retain(|id, _| !gone.contains(id));
        self.send_held();
        let working = self.prompting;
        vec![change(true, move |thread| {
            for id in &gone {
                settle_approval(thread, id, ApprovalState::Expired);
            }
            goes_on(thread, working);
        })]
    }

    fn step_over(&mut self, id: &str, mut state: ToolState, update: &Value, initial: Option<&mut ToolState>) -> Vec<Effect> {
        let stopped = self.stopped;
        let Some(call) = self.calls.get_mut(id) else { return Vec::new() };
        // What a stopped command printed comes once the turn is over, in a step that already is.
        if call.over {
            if call.tool == "run_command" && !call.told && !update["rawOutput"].is_null() {
                call.told = true;
                let mut printed = printed(&update["rawOutput"]);
                printed.stopped |= call.stopped;
                return vec![Effect::Output { step: call.item.clone(), printed }];
            }
            return Vec::new();
        }
        call.over = true;
        if call.tool == STEPS_TOOL {
            let (_, input) = tool_of(update);
            return if input["steps"].is_array() { self.steps_are(&input) } else { Vec::new() };
        }
        // A command that was stopped says so at once; what it printed may come later.
        call.told = call.tool == "run_command" && !update["rawOutput"].is_null();
        call.stopped = call.tool == "run_command" && stopped && !call.told;
        let (item, tool, input) = (call.item.clone(), call.tool.clone(), call.input.clone());
        // A command that ran and ended badly is a step that failed.
        if update["rawOutput"]["exit_code"].as_i64().is_some_and(|code| code != 0) {
            state = ToolState::Error;
        }
        // What the step returned comes wrapped, a piece at a time: `{"type":"content","content":{…}}`.
        let pieces: Vec<Value> =
            update["content"].as_array().into_iter().flatten().filter(|piece| piece["type"] == "content").map(|piece| piece["content"].clone()).collect();
        let pieces = Value::Array(pieces);
        let (images, texts) = pictures::returned(&pieces);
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
        if call.told || call.stopped {
            let mut printed = printed(&update["rawOutput"]);
            printed.stopped |= call.stopped;
            effects.push(Effect::Output { step: item.clone(), printed });
        }
        // A screenshot the agent gave a file name comes back as a link to the saved file,
        // without the picture. It shows on the step all the same.
        let named = images.is_empty() && state == ToolState::Ok && browser::action(&tool) == Some("take_screenshot");
        let said: Vec<String> = if named { texts.iter().map(|text| text.to_string()).collect() } else { Vec::new() };
        // What any other step did is kept, for when it is opened.
        if tool != "run_command" {
            let detail = step_detail(&tool, &input, update, &texts, state == ToolState::Error, &self.cwd);
            effects.extend(detail.map(|(detail, marks)| Effect::Detail { step: item.clone(), detail, marks }));
        }
        if !images.is_empty() || !said.is_empty() {
            let images = images.iter().map(|image| image.to_string()).collect();
            effects.push(Effect::Picture { step: item, images, said });
        }
        effects
    }

    /// Antigravity's checklist as it stands now. The turn's first one is put in the thread; later
    /// ones change it where it is.
    fn steps_are(&mut self, input: &Value) -> Vec<Effect> {
        let steps = todos(input);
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

    /// Antigravity asks Ruddy for something: the user's leave for a step, or answers to its questions.
    fn on_request(&mut self, method: &str, request: &Value, params: &Value) -> Vec<Effect> {
        match method {
            "session/request_permission" => return self.asks_leave(request, params),
            "elicitation/create" => {
                if let Some((fields, ask)) = questions_of(params) {
                    return self.asks_questions(request, params, fields, ask);
                }
            }
            _ => {}
        }
        // Told so, Antigravity goes on without it.
        let error = json!({ "code": -32601, "message": "Not supported by Ruddy." });
        let _ = self.send(&json!({ "jsonrpc": "2.0", "id": request, "error": error }));
        Vec::new()
    }

    /// Antigravity has questions for the user: a card in the thread, which waits on it.
    fn asks_questions(&mut self, request: &Value, params: &Value, fields: Vec<QuestionField>, ask: Ask) -> Vec<Effect> {
        let id = new_id();
        self.pending.insert(id.clone(), Pending::new(request, Reply::Questions(fields), params));
        let item = Item::Approval {
            id,
            at: now_ms(),
            title: "Antigravity asks".into(),
            detail: ask.questions.iter().map(|question| question.question.as_str()).collect::<Vec<_>>().join("\n"),
            tool: "AskUserQuestion".into(),
            can_always: false,
            plan: false,
            always_label: None,
            always_note: None,
            note: None,
            app: None,
            ask: Some(ask),
            state: ApprovalState::Pending,
        };
        let mut effects = self.thought_over();
        effects.push(change(true, move |thread| {
            thread.status = Status::Waiting;
            thread.items.push(item);
        }));
        effects
    }

    /// Antigravity asks for the user's leave for a step.
    fn asks_leave(&mut self, request: &Value, params: &Value) -> Vec<Effect> {
        let asked = &params["toolCall"];
        let (tool, input) = tool_of(asked);
        let option = |kind: &str| {
            let offered = params["options"].as_array().into_iter().flatten();
            offered.filter(|option| option["kind"] == kind).find_map(|option| option["optionId"].as_str()).map(str::to_string)
        };
        // Ruddy's own command, which a thread it leads reaches its team with: let through unasked.
        let team = tool == "run_command" && input["CommandLine"].as_str().is_some_and(|command| crate::team::own_call(command).is_some());
        // So is every step in Ruddy's own browser, which is signed in to nothing, in any mode
        // (the user's call, 2026-12-15).
        if team || browser::is_ours(&tool) {
            if let Some(allow) = option("allow_once").or_else(|| option("allow_always")) {
                let outcome = json!({ "outcome": "selected", "optionId": allow });
                let _ = self.send(&json!({ "jsonrpc": "2.0", "id": request, "result": { "outcome": outcome } }));
                return Vec::new();
            }
        }
        let wanted = wanted(&tool, &input, asked, &self.cwd);
        let reply = Reply::Step {
            allow: option("allow_once").or_else(|| option("allow_always")),
            reject: option("reject_once").or_else(|| option("reject_always")),
        };
        let id = new_id();
        self.pending.insert(id.clone(), Pending::new(request, reply, params));
        let item = Item::Approval {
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
        };
        vec![change(true, move |thread| {
            thread.status = Status::Waiting;
            thread.items.push(item);
        })]
    }

    /// Sends the user's answer to an approval. Antigravity takes yes for this one step, or no.
    fn answer(&mut self, approval: &str, answer: Answer) -> Result<(), String> {
        let pending = self.pending.remove(approval).ok_or("This request was already answered.")?;
        let (allow, reject) = match pending.reply {
            Reply::Step { allow, reject } => (allow, reject),
            // Questions are answered with `answer_questions`: this skips them. The turn goes on all
            // the same, unlike after a step that was denied, and takes what was sent meanwhile.
            Reply::Questions(_) => {
                self.send(&json!({ "jsonrpc": "2.0", "id": pending.request, "result": { "action": "decline" } }))?;
                self.send_held();
                return Ok(());
            }
        };
        let yes = !matches!(answer, Answer::Deny);
        let outcome = match if yes { allow } else { reject } {
            Some(option) => json!({ "outcome": "selected", "optionId": option }),
            // With no such answer on offer, the step is left undone.
            None => json!({ "outcome": "cancelled" }),
        };
        if !yes {
            self.denied = true;
        }
        self.send(&json!({ "jsonrpc": "2.0", "id": pending.request, "result": { "outcome": outcome } }))?;
        if yes {
            self.send_held();
        } else {
            // Antigravity ends the turn at a Deny: what waited starts the next one.
            self.held.clear();
        }
        Ok(())
    }

    /// Sends the user's answers to Antigravity's questions, one per question in order.
    fn answer_questions(&mut self, approval: &str, answers: &[String]) -> Result<(), String> {
        let answered = || "These questions were already answered.".to_string();
        let Some(Pending { reply: Reply::Questions(fields), .. }) = self.pending.get(approval) else {
            return Err(answered());
        };
        if fields.len() != answers.len() || answers.iter().any(|answer| answer.trim().is_empty()) {
            return Err("Answer every question first.".into());
        }
        let mut content = serde_json::Map::new();
        for (field, answer) in fields.iter().zip(answers) {
            field.fill(answer, &mut content);
        }
        let pending = self.pending.remove(approval).ok_or_else(answered)?;
        self.send(&json!({ "jsonrpc": "2.0", "id": pending.request, "result": { "action": "accept", "content": content } }))?;
        self.send_held();
        Ok(())
    }
}

/// How a command Antigravity ran ended. It says so in words before what the command printed:
/// `Command exited with code 0.`, or `Command was terminated by signal or canceled.`, then a
/// blank line and `Command output:` with the output under it, or `No output from the command.`
/// A denied command never ran, and comes back as words alone.
fn printed(raw: &Value) -> outputs::Printed {
    let Some(said) = raw["output"].as_str() else { return outputs::Printed::default() };
    let code = raw["exit_code"].as_i64().and_then(|code| i32::try_from(code).ok());
    let stopped = said.starts_with("Command was terminated by signal or canceled.");
    let body = match said.split_once("\n\n") {
        Some((first, rest)) if first.starts_with("Command ") => rest,
        _ => said,
    };
    let body = body.strip_prefix("Command output:\n").unwrap_or(body);
    let output = if body.trim() == "No output from the command." { String::new() } else { body.to_string() };
    outputs::Printed { output, code: if stopped { None } else { code }, ms: None, stopped }
}

/// The tool a step uses, and what it was given. A tool of an MCP server is named as Claude
/// Code names one, `mcp__<server>__<tool>`, so the browser's steps read as they do elsewhere.
fn tool_of(call: &Value) -> (String, Value) {
    let name = call["name"].as_str().filter(|name| !name.is_empty()).or(call["title"].as_str()).unwrap_or("tool").to_string();
    let input = if call["rawInput"].is_object() { call["rawInput"].clone() } else { call["args"].clone() };
    if name == "call_mcp_tool" {
        let (server, tool) = (input["ServerName"].as_str().unwrap_or_default(), input["ToolName"].as_str().unwrap_or_default());
        if !server.is_empty() && !tool.is_empty() {
            return (format!("mcp__{server}__{tool}"), input["Arguments"].clone());
        }
    }
    (name, input)
}

/// The file a step is about, as Antigravity names it.
fn path_in(input: &Value) -> &str {
    ["Path", "AbsolutePath", "TargetFile", "File", "FilePath", "DirectoryPath", "SearchPath"]
        .iter()
        .find_map(|key| input[*key].as_str().filter(|path| !path.is_empty()))
        .unwrap_or_default()
}

/// What a step that is over did, to show when it is opened, and the marks its line carries: the
/// lines a read read, what a change changed, what any other step returned. A step that failed
/// shows what it said went wrong.
fn step_detail(tool: &str, input: &Value, update: &Value, texts: &[&str], failed: bool, cwd: &str) -> Option<(details::Detail, Option<Marks>)> {
    let said = said_by(texts, &update["rawOutput"]);
    let as_text = || details::text(&said).map(|detail| (detail, None));
    if failed {
        return as_text();
    }
    let path = path_in(input);
    match tool {
        "read_file" | "view_file" | "view_file_outline" | "view_code_item" => details::read_text(path, &said, cwd).or_else(as_text),
        "write_file" | "write_to_file" | "edit_file" | "replace_file_content" | "multi_replace_file_content" | "delete_file" => {
            acp_diffs(&update["content"], cwd).or_else(|| details::unified_diff(path, &said, cwd)).or_else(as_text)
        }
        // A tool Ruddy has no name for may still say what it changed.
        _ => acp_diffs(&update["content"], cwd).or_else(as_text),
    }
}

/// What a step returned in words: its texts, or else its raw output.
pub(crate) fn said_by(texts: &[&str], raw: &Value) -> String {
    let said = texts.join("\n");
    if !said.trim().is_empty() {
        return said;
    }
    match raw {
        Value::Null => String::new(),
        Value::String(raw) => raw.clone(),
        raw => serde_json::to_string_pretty(raw).unwrap_or_default(),
    }
}

/// Lines of context around each change, as `diff -u` keeps.
const AROUND: usize = 3;
/// Past this many pairs of lines to weigh, a change is shown as one block, not line by line.
const WEIGHED: usize = 1_000_000;

/// What the ACP `{"type": "diff", "path", "oldText", "newText"}` blocks of a step's content
/// changed, as one diff. None when there are none, or they change nothing. Used by every agent
/// that speaks ACP.
pub(crate) fn acp_diffs(content: &Value, cwd: &str) -> Option<(details::Detail, Option<Marks>)> {
    let mut paths: Vec<&str> = Vec::new();
    let mut whole = String::new();
    for block in content.as_array().into_iter().flatten().filter(|block| block["type"] == "diff") {
        let path = relative(block["path"].as_str().unwrap_or_default(), cwd);
        let (old, new) = (block["oldText"].as_str().unwrap_or_default(), block["newText"].as_str().unwrap_or_default());
        let hunks = line_diff(old, new);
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

/// A change from one text to another as unified diff hunks, line by line. Empty when they are the same.
pub(crate) fn line_diff(old: &str, new: &str) -> String {
    let (old, new): (Vec<&str>, Vec<&str>) = (old.lines().collect(), new.lines().collect());
    // The lines both start and end with are the same; only those between are weighed.
    let start = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let end = old[start..].iter().rev().zip(new[start..].iter().rev()).take_while(|(a, b)| a == b).count();
    let (a, b) = (&old[start..old.len() - end], &new[start..new.len() - end]);
    // Each line in turn: ' ' kept, '-' gone, '+' new.
    let mut ops: Vec<(char, &str)> = old[..start].iter().map(|line| (' ', *line)).collect();
    if a.len().saturating_mul(b.len()) > WEIGHED {
        ops.extend(a.iter().map(|line| ('-', *line)));
        ops.extend(b.iter().map(|line| ('+', *line)));
    } else {
        // The longest run of lines both keep, from each pair of places on.
        let width = b.len() + 1;
        let mut kept = vec![0u32; (a.len() + 1) * width];
        for i in (0..a.len()).rev() {
            for j in (0..b.len()).rev() {
                kept[i * width + j] = if a[i] == b[j] { kept[(i + 1) * width + j + 1] + 1 } else { kept[(i + 1) * width + j].max(kept[i * width + j + 1]) };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < a.len() || j < b.len() {
            if i < a.len() && j < b.len() && a[i] == b[j] {
                ops.push((' ', a[i]));
                (i, j) = (i + 1, j + 1);
            } else if i < a.len() && (j == b.len() || kept[(i + 1) * width + j] >= kept[i * width + j + 1]) {
                ops.push(('-', a[i]));
                i += 1;
            } else {
                ops.push(('+', b[j]));
                j += 1;
            }
        }
    }
    ops.extend(old[old.len() - end..].iter().map(|line| (' ', *line)));
    // Changes closer than twice the context go in one hunk.
    let changed: Vec<usize> = ops.iter().enumerate().filter(|(_, (sign, _))| *sign != ' ').map(|(at, _)| at).collect();
    let mut groups: Vec<(usize, usize)> = Vec::new();
    for at in changed {
        match groups.last_mut() {
            Some((_, last)) if at - *last <= 2 * AROUND + 1 => *last = at,
            _ => groups.push((at, at)),
        }
    }
    // How many old and new lines come before each place.
    let mut before = Vec::with_capacity(ops.len() + 1);
    let (mut olds, mut news) = (0usize, 0usize);
    for (sign, _) in &ops {
        before.push((olds, news));
        olds += usize::from(*sign != '+');
        news += usize::from(*sign != '-');
    }
    let mut out = String::new();
    for (first, last) in groups {
        let (from, to) = (first.saturating_sub(AROUND), (last + AROUND).min(ops.len() - 1));
        let lines = &ops[from..=to];
        let old_count = lines.iter().filter(|(sign, _)| *sign != '+').count();
        let new_count = lines.iter().filter(|(sign, _)| *sign != '-').count();
        let (olds, news) = before[from];
        let old_start = if old_count == 0 { olds } else { olds + 1 };
        let new_start = if new_count == 0 { news } else { news + 1 };
        out.push_str(&format!("@@ -{old_start},{old_count} +{new_start},{new_count} @@\n"));
        for (sign, line) in lines {
            out.push(*sign);
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

/// The tool Antigravity sets out and ticks off the steps of its work with.
const STEPS_TOOL: &str = "update_steps";

/// The steps of Antigravity's checklist: `{"steps": [{"title", "status"}]}`, where a status is
/// pending, in_progress or done.
fn todos(input: &Value) -> Vec<Todo> {
    let steps = input["steps"].as_array().into_iter().flatten();
    steps
        .filter_map(|step| {
            let title = step["title"].as_str().map(str::trim).filter(|title| !title.is_empty())?;
            let status = match step["status"].as_str() {
                Some("done" | "completed") => TodoState::Done,
                Some("in_progress") => TodoState::InProgress,
                _ => TodoState::Pending,
            };
            Some(Todo { title: title.to_string(), status })
        })
        .collect()
}

/// A document Antigravity wrote for the user to read (`ArtifactMetadata.UserFacing`): its plan,
/// its walkthrough. It asks the user to review it with `RequestFeedback`.
#[derive(Debug, PartialEq, Eq)]
struct Written {
    title: String,
    path: String,
    text: String,
    review: bool,
}

fn written(tool: &str, input: &Value) -> Option<Written> {
    if !matches!(tool, "write_file" | "write_to_file") || input["ArtifactMetadata"]["UserFacing"] != true {
        return None;
    }
    let path = path_in(input);
    let text = input["Content"].as_str()?;
    if path.is_empty() {
        return None;
    }
    let review = input["ArtifactMetadata"]["RequestFeedback"] == true;
    Some(Written { title: doc_title(path), path: path.to_string(), text: text.to_string(), review })
}

/// What a document of Antigravity's is called, by its file: `implementation_plan.md` is its plan.
fn doc_title(path: &str) -> String {
    let stem = Path::new(path).file_stem().and_then(|stem| stem.to_str()).unwrap_or_default();
    match stem {
        "implementation_plan" => "Plan".into(),
        "" => "Document".into(),
        other => {
            let words = other.replace(['_', '-'], " ");
            let mut letters = words.chars();
            letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or_default()
        }
    }
}

/// The title of the card a document waits for the user's answer under.
fn review_title(title: &str) -> String {
    if title == "Plan" {
        "Antigravity has a plan".into()
    } else {
        format!("Antigravity asks you to review the {}", title.to_lowercase())
    }
}

/// The server and tool whose description Antigravity reads before it uses one: it writes
/// each server's tools as files of its own, `~/.gemini/antigravity-cli/mcp/<server>/<tool>.json`.
fn tool_described(path: &str) -> Option<(&str, &str)> {
    let (_, rest) = path.split_once("/antigravity-cli/mcp/")?;
    let (server, file) = rest.split_once('/')?;
    Some((server, file.strip_suffix(".json")?))
}

/// A step, before it is an item in the thread.
struct Step {
    /// The tool it stands for, under the name Claude Code has for it, so the window's icons apply.
    name: String,
    summary: String,
    page: Option<Page>,
}

/// A tool of Antigravity's as a step in the thread, worded as Claude Code's steps are.
/// `call` is the step as Antigravity told it, for its kind and title. `at` is the address
/// the run's browser is on.
fn step(tool: &str, input: &Value, call: &Value, cwd: &str, at: Option<&str>) -> Step {
    let text = |key: &str| input[key].as_str().unwrap_or_default();
    let path = path_in(input);
    let file = || relative(path, cwd).to_string();
    let page = || pane::is_page_file(path).then(|| Page::File { path: Path::new(cwd).join(path).to_string_lossy().into_owned() });
    let title = call["title"].as_str().unwrap_or_default();
    let query = ["Query", "Pattern", "SearchTerm", "query"].iter().find_map(|key| input[*key].as_str().filter(|q| !q.is_empty())).unwrap_or(title);
    let (name, summary, page) = match tool {
        "read_file" | "view_file" | "view_file_outline" | "view_code_item" => match tool_described(path) {
            Some((server, tool)) => ("Read", format!("Looked up {tool} from {server}"), None),
            None => ("Read", format!("Read {}", file()), None),
        },
        "write_file" | "write_to_file" => ("Write", format!("Wrote {}", file()), page()),
        "edit_file" | "replace_file_content" | "multi_replace_file_content" => ("Edit", format!("Edited {}", file()), page()),
        "delete_file" => ("Edit", format!("Deleted {}", file()), None),
        "run_command" => ("Bash", format!("Ran {}", first_line(&crate::team::short(text("CommandLine")), WHOLE)), None),
        "command_status" | "send_command_input" | "read_terminal" => ("Bash", "Checked a command it left running".to_string(), None),
        "list_dir" => ("Glob", format!("Listed {}", file()), None),
        "find_by_name" | "grep_search" | "codebase_search" | "search_files" => ("Grep", format!("Searched for {}", first_line(query, WHOLE)), None),
        "search_web" => ("WebSearch", format!("Searched the web for {}", first_line(query, WHOLE)), None),
        "read_url_content" => ("WebFetch", format!("Fetched {}", first_line(text("Url"), WHOLE)), None),
        "browser_subagent" => ("Agent", "Worked in its browser".to_string(), None),
        "generate_image" => ("Write", "Made a picture".to_string(), None),
        "ask_question" => ("AskUserQuestion", "Asked you".to_string(), None),
        other => {
            // A browser's steps say what they did, as they do for the other agents.
            let summary = match browser::action(other) {
                Some(action) => browser::summary(action, input, at),
                None => match other.strip_prefix("mcp__").and_then(|rest| rest.split_once("__")) {
                    Some((server, tool)) => format!("Used {tool} from {server}"),
                    // A tool Ruddy has no words for goes by its kind, with the title Antigravity gave it.
                    None => {
                        let (name, verb) = match call["kind"].as_str() {
                            Some("read") => ("Read", "Read"),
                            Some("edit") => ("Edit", "Edited"),
                            Some("delete") => ("Edit", "Deleted"),
                            Some("execute") => ("Bash", "Ran"),
                            Some("search") => ("Grep", "Searched for"),
                            Some("fetch") => ("WebFetch", "Fetched"),
                            _ => (other, "Used"),
                        };
                        let what = if title.is_empty() { other } else { title };
                        return Step { name: name.to_string(), summary: format!("{verb} {}", first_line(what, WHOLE)), page: None };
                    }
                },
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

/// What the agent asks leave for.
fn wanted(tool: &str, input: &Value, call: &Value, cwd: &str) -> Wanted {
    let path = path_in(input);
    let outside = Path::new(path).is_absolute() && !Path::new(path).starts_with(cwd);
    let (wants, detail, stands_for) = match (tool, call["kind"].as_str()) {
        ("run_command", _) | (_, Some("execute")) if !tool.starts_with("mcp__") => {
            let command = input["CommandLine"].as_str().or(call["title"].as_str()).unwrap_or_default();
            ("run a command".to_string(), command.to_string(), "Bash".to_string())
        }
        (_, Some("edit" | "delete")) | ("write_file" | "write_to_file" | "edit_file" | "replace_file_content" | "multi_replace_file_content" | "delete_file", _) => {
            let wants = match (call["kind"].as_str() == Some("delete") || tool == "delete_file", outside) {
                (true, true) => "delete a file outside this project",
                (true, false) => "delete a file",
                (false, true) => "change a file outside this project",
                (false, false) => "change a file",
            };
            let stands_for = if matches!(tool, "write_file" | "write_to_file") { "Write" } else { "Edit" };
            (wants.to_string(), relative(path, cwd).to_string(), stands_for.to_string())
        }
        _ => match tool.strip_prefix("mcp__").and_then(|rest| rest.split_once("__")) {
            Some((server, name)) => {
                let detail = match browser::action(tool) {
                    Some(action) => browser::summary(action, input, None),
                    None => first_line(&input.to_string(), 300).to_string(),
                };
                (format!("use {name} from {server}"), detail, tool.to_string())
            }
            None => {
                let title = call["title"].as_str().unwrap_or(tool);
                (format!("use {tool}"), first_line(title, 300).to_string(), tool.to_string())
            }
        },
    };
    Wanted { title: format!("Antigravity wants to {wants}"), detail, tool: stands_for }
}

/// What Antigravity said went wrong, without what it puts in front of every such line.
fn why(error: &str) -> String {
    let said = error.trim();
    let said = said.strip_prefix("Internal error: ").unwrap_or(said);
    let said = said.strip_prefix("Invalid params: ").unwrap_or(said);
    let said: String = said.chars().take(600).collect();
    if signed_out(&said) {
        format!("Antigravity is not signed in. Sign in under Settings › Antigravity, then try again. It said: {said}")
    } else {
        said
    }
}

/// Whether an error says that no one is signed in.
fn signed_out(error: &str) -> bool {
    let lower = error.to_ascii_lowercase();
    ["not signed in", "not logged in", "unauthenticated", "sign in", "login required", "authentication required"].iter().any(|words| lower.contains(words))
}

/// What an error Antigravity answered with says, with the reason it gives in `data` if any.
fn error_text(error: &Value) -> String {
    let said = error["message"].as_str().filter(|said| !said.is_empty()).unwrap_or("Antigravity reported an error.");
    let more = error["data"]["details"].as_str().or(error["data"].as_str()).filter(|more| !more.is_empty() && !said.contains(*more));
    match more {
        Some(more) => format!("{said}: {more}"),
        None => said.to_string(),
    }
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

/// Something the thread waited on is settled: it waits on what is left, or else goes on with the
/// turn, if one is under way.
fn goes_on(thread: &mut Thread, working: bool) {
    if thread.items.iter().any(|item| matches!(item, Item::Approval { state: ApprovalState::Pending, .. })) {
        thread.status = Status::Waiting;
    } else if working {
        thread.status = Status::Working;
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
/// user's answer, and the thread waits with it. The card says which mode the plan is carried out
/// in only where that is not the `mode` it was made in. Returns the card's id.
fn present(thread: &mut Thread, plan: PlanMade, mode: Option<&str>) -> String {
    let id = new_id();
    thread.items.push(Item::Approval {
        id: id.clone(),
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
    });
    thread.status = Status::Waiting;
    id
}

/// The plan the thread waits on, which stops waiting. With `approval`, only if that is its card.
fn take_plan(thread_id: &str, approval: Option<&str>) -> Option<Planned> {
    let mut plans = PLANS.lock().unwrap();
    let wanted = plans.get(thread_id).is_some_and(|planned| approval.is_none_or(|id| planned.approval == id));
    wanted.then(|| plans.remove(thread_id)).flatten()
}

/// Whether the thread waits on a plan of Antigravity's. It has no run then: a message for it
/// starts the next turn.
pub fn plan_waits(thread_id: &str) -> bool {
    PLANS.lock().unwrap().contains_key(thread_id)
}

/// A message was sent to a thread that waited on a plan. That is the plan's answer: not yet,
/// and the message says what to do instead. The caller holds the thread, and starts the turn.
pub fn set_plan_aside(thread: &mut Thread) {
    if let Some(planned) = take_plan(&thread.id, None) {
        settle_approval(thread, &planned.approval, ApprovalState::Denied);
    }
}

/// The user's answer to a plan. Approved, a run carries the thread on and tells Antigravity
/// to go ahead. Otherwise nothing is said to it: the thread is ready for what the user wants changed.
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
/// Antigravity here is not something the user wrote, so it is no message in the thread: the steps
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

/// Whether the thread runs on Antigravity. A thread stays on the agent it was started with.
pub fn runs<R: Runtime>(app: &AppHandle<R>, thread_id: &str) -> bool {
    let state = app.state::<AppState>();
    let store = state.store.lock().unwrap();
    store.data.threads.iter().any(|thread| thread.id == thread_id && thread.agent == ID)
}

/// Whether the thread has a run going on Antigravity.
pub fn has_run(thread_id: &str) -> bool {
    RUNS.lock().unwrap().contains_key(thread_id)
}

pub fn start<R: Runtime>(app: &AppHandle<R>, args: StartArgs) -> Result<(), String> {
    let bin = bin_in(&args.cwd)?;
    let mut options = args.options.clone();
    // A session that is carried on comes back on the model the user last picked in
    // Antigravity itself. A run that picked none stays on the thread's.
    if options.model.is_none() && args.resume.is_some() {
        let state = app.state::<AppState>();
        let store = state.store.lock().unwrap();
        options.model = store.data.threads.iter().find(|thread| thread.id == args.thread_id).and_then(|thread| thread.model.clone());
    }
    // Where the user had Antigravity compact on this model, from the Context card.
    let saved_compact = options.model.as_deref().and_then(|model| {
        let state = app.state::<AppState>();
        let store = state.store.lock().unwrap();
        store.data.agy_auto_compact.get(model).copied()
    });
    let settings = Settings::from(&options)?;
    let agy_args = settings.args();
    for message in &args.messages {
        check(&message.attachments)?;
    }
    let opening = match args.resume {
        Some(parent) if args.fork => Opening::Fork(parent),
        Some(session) => Opening::Resume(session),
        None => Opening::New,
    };
    // For the phone: the conversation carried on, and the messages that go out in it.
    let carried_on = if let Opening::Resume(session) = &opening { Some(session.clone()) } else { None };
    let pending: Vec<String> = args.messages.iter().map(|message| message.id.clone()).collect();
    let mut run = Run::new(&args.cwd, settings, opening, args.messages, args.options);
    // On Auto the run keeps no pick, so the card stays on Auto; a Claude model is still started
    // to compact at 400k, as Claude Code's auto, not at Antigravity's own 840k.
    run.saved_compact = saved_compact;
    run.env_compact = crate::context::agy_env_override();
    let spawn_compact = crate::context::agy_spawn_override(options.model.as_deref(), saved_compact, run.env_compact.as_deref());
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
            LEAVING.lock().unwrap().insert(serial, before);
            serial
        })
    };
    let app = app.clone();
    let (thread_id, cwd) = (args.thread_id, args.cwd);
    thread::spawn(move || {
        // Two processes on one session would each write it without the other's words: the one
        // before is gone, to the last, by the time this run's asks for the session.
        if let Some(before) = before {
            see_out(before, GOES_WITHIN);
        }
        let mine = |run: &&mut Run| run.serial == serial;
        let begun = (|| {
            // The phone may have the conversation open, or have gone on in it.
            if let Some(session) = &carried_on {
                let wanted = || RUNS.lock().unwrap().get(&thread_id).is_some_and(|run| run.serial == serial && !run.stopped && !run.closing);
                phone::before_sending(&app, &bin, &cwd, &thread_id, session, &pending, &wanted)?;
                // Stopped meanwhile: nothing is started.
                if !wanted() {
                    return Err("Stopped.".to_string());
                }
            }
            let mut command = agy_command(&bin, &agy_args, &cwd, spawn_compact);
            let mut child = command.spawn().map_err(|err| format!("Could not start Antigravity: {err}"))?;
            crate::strays::started(&child, command.get_program());
            match (child.stdin.take(), child.stdout.take(), child.stderr.take()) {
                (Some(stdin), Some(stdout), Some(stderr)) => Ok((child, stdin, stdout, stderr)),
                _ => {
                    let _ = child.kill();
                    Err("Could not connect to Antigravity.".to_string())
                }
            }
        })();
        let (stdout, mut stderr) = match begun {
            Ok((mut child, stdin, stdout, stderr)) => {
                let mut runs = RUNS.lock().unwrap();
                match runs.get_mut(&thread_id).filter(mine).filter(|run| !run.stopped && !run.closing) {
                    Some(run) => run.begin(Some(child), Box::new(stdin)),
                    // Stopped, or replaced, while Antigravity was being started.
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
/// Antigravity. A turn under way takes it, and the agent steers by it. With no turn to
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
        goes_on(thread, RUNS.lock().unwrap().get(thread_id).is_some_and(|run| run.prompting));
    });
    Ok(())
}

/// The user answered Antigravity's questions on a card: one answer per question, in order.
pub fn answer_questions<R: Runtime>(app: &AppHandle<R>, thread_id: &str, approval_id: &str, answers: Vec<String>) -> Result<(), String> {
    let asked = {
        let state = app.state::<AppState>();
        let store = state.store.lock().unwrap();
        let thread = store.data.threads.iter().find(|thread| thread.id == thread_id);
        thread.is_some_and(|thread| {
            thread.items.iter().any(|item| matches!(item, Item::Approval { id, ask: Some(_), state: ApprovalState::Pending, .. } if id == approval_id))
        })
    };
    if !asked {
        return Err("These questions were already answered.".into());
    }
    {
        let mut runs = RUNS.lock().unwrap();
        let run = runs.get_mut(thread_id).ok_or("This run has already ended.")?;
        run.answer_questions(approval_id, &answers)?;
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
        goes_on(thread, RUNS.lock().unwrap().get(thread_id).is_some_and(|run| run.prompting));
    });
    Ok(())
}

/// Lets a run go whose place was taken, and returns once its process has gone. A turn of it that
/// is still under way is given up first, and its input stays open until Antigravity says so:
/// closed before that, Antigravity would leave without writing down where the turn ended.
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
}

/// Ends the thread's run, if it has one on Antigravity. Antigravity is asked to stop the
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
        // Let readers apply the final chunks and cancellation replies during the
        // grace period, before the desktop saves the store and exits.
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
    // What Antigravity printed on its way out: only its last words say why it went.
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
            (run.stopped, run.settled, run.options.clone(), run.child.take(), run.session.is_some())
        }
        None => return,
    };
    let (stopped, settled, options, child, opened) = over;
    if let Some(mut child) = child {
        let _ = child.wait();
    }
    let mut next = None;
    settle_thread(app, thread_id, |thread| {
        // A process that went without saying how its turn ended.
        if !settled {
            tidy(thread);
            if stopped {
                thread.status = Status::Idle;
                thread.notice(STOPPED);
            } else {
                thread.status = Status::Failed;
                thread.notice(if errors.is_empty() { "Antigravity stopped before it replied.".to_string() } else { errors });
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
            thread.phone.get_or_insert_with(Default::default).seen = now_ms();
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
    expire_approvals(thread);
    for item in &mut thread.items {
        if let Item::Tool { state, .. } = item {
            if *state == ToolState::Running {
                *state = ToolState::Error;
            }
        }
    }
}

/// Puts the marks on a step's line.
pub(crate) fn set_marks(thread: &mut Thread, step: &str, marks: Marks) {
    for item in &mut thread.items {
        if let Item::Tool { id, marks: shown, .. } = item {
            if id == step {
                *shown = Some(marks.clone());
            }
        }
    }
}

fn carry_out<R: Runtime>(app: &AppHandle<R>, thread_id: &str, serial: u64, cwd: &str, effect: Effect) {
    if let Effect::TurnEnded(outcome) = effect {
        turn_ended(app, thread_id, serial, cwd, outcome);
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
            Some((false, Box::new(move |thread| set_marks(thread, &step, marks))))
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
        Effect::TurnEnded(_) => None,
    }
}

/// Records how a turn ended. Messages that waited for it start the next turn, in the same
/// process; with none, Ruddy closes its end and the process goes.
fn turn_ended<R: Runtime>(app: &AppHandle<R>, thread_id: &str, serial: u64, cwd: &str, outcome: Outcome) {
    let mut next = None;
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
            Turn::Compact => {
                thread.compacting = None;
                if went_well {
                    let before = thread.tokens.as_ref().map(|count| count.context);
                    thread.notice(crate::context::compacted_from(before));
                    // How full it is now comes with the next reply.
                    if let Some(count) = thread.tokens.as_mut() {
                        count.context = 0;
                    }
                }
            }
            Turn::Words => {}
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
        let waiting = thread.settle_follow_ups(went_well);
        if !waiting.is_empty() && run.is_some() {
            thread.status = Status::Working;
            next = Some(waiting);
        } else if let Some(run) = run.as_mut() {
            run.close();
            leave_plan(thread, run, went_well);
        }
        thread.last_active_at = now_ms();
        thread.phone.get_or_insert_with(Default::default).seen = now_ms();
    });
    if !recorded {
        return;
    }
    let Some(waiting) = next else {
        gone_within(thread_id, serial, GOES_WITHIN);
        return;
    };
    let folder = app.state::<AppState>().attachments.clone();
    let messages: Vec<Message> =
        waiting.into_iter().map(|(id, text)| Message { attachments: attach::load(&folder, &id).unwrap_or_default(), id, text }).collect();
    let effects = match RUNS.lock().unwrap().get_mut(thread_id).filter(|run| run.serial == serial) {
        Some(run) => run.prompt(&messages),
        None => vec![Effect::TurnEnded(Outcome::Failed("The run ended before the next message could be sent.".into()))],
    };
    for effect in effects {
        carry_out(app, thread_id, serial, cwd, effect);
    }
}

/// What the strip over the composer does to the thread's goal. Antigravity works on a goal for
/// the turn it is set in, so carrying it on sets it again in a new turn.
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
            crate::dispatch_as(app, &project, &format!("/goal {}", goal.text), again, goal.options, Vec::new(), How::default()).map(|_| ())
        }
        _ => Err("Ruddy does not know that.".into()),
    }
}

/// What `agy` is told for one question outside any thread. A level goes only where one was picked:
/// a model that takes none refuses the flag.
fn once_args(model: Option<&str>, effort: Option<&str>, schema: &str, text: &str) -> Result<Vec<String>, String> {
    let options = RunOptions { model: model.map(str::to_string), effort: effort.map(str::to_string), ..Default::default() };
    let settings = Settings::from(&options)?;
    let mut args: Vec<String> = ["--output-format", "json", "--disable-slash-commands", "--json-schema", schema].map(str::to_string).to_vec();
    for (flag, value) in [("--model", settings.model), ("--effort", settings.effort)] {
        args.extend(value.into_iter().flat_map(|value| [flag.to_string(), value]));
    }
    // Print mode takes the words here alone: with none it reads nothing from its input.
    args.extend(["-p".to_string(), text.to_string()]);
    Ok(args)
}

/// The answer in what print mode printed, and the conversation it was given in.
fn once_answer(printed: &str) -> (Option<String>, Result<Value, String>) {
    let Ok(out) = serde_json::from_str::<Value>(printed.trim()) else {
        return (None, Err("Antigravity’s answer could not be read.".into()));
    };
    let conversation = out["conversation_id"].as_str().filter(|id| side::whole_id(id)).map(str::to_string);
    let answer = match out["error"].as_str().and_then(|why| why.lines().next()).filter(|why| !why.is_empty()) {
        Some(why) => Err(format!("Antigravity: {why}")),
        None if out["structured_output"].is_object() => Ok(out["structured_output"].clone()),
        None => out["response"].as_str().and_then(crate::assemble::json_in).ok_or_else(|| "Antigravity’s answer could not be read.".into()),
    };
    (conversation, answer)
}

/// Asks one question outside any thread, in print mode, and gives back its answer as JSON of the
/// shape `schema`. A step it wants to take is refused, as nobody is there to allow it. The
/// conversation it makes for that is deleted.
pub fn once(cwd: &Path, model: Option<&str>, effort: Option<&str>, schema: &str, text: &str, patience: Duration) -> Result<Value, String> {
    let bin = find().ok_or("Antigravity is not installed.")?;
    let mut command = crate::sys::command(&bin);
    command.current_dir(cwd).args(once_args(model, effort, schema, text)?);
    let (conversation, answer) = once_answer(&crate::assemble::run_for(command, "", NAME, patience)?);
    if let Some(conversation) = conversation {
        let _ = ask_agy(&bin, &["conversations", "clean", "--yes", &conversation]);
    }
    answer
}

#[cfg(test)]
mod once_tests {
    use super::*;

    #[test]
    fn a_question_outside_a_thread_goes_on_the_model_and_level_picked() {
        let args = once_args(Some("gemini-4-neon"), Some("high"), "{}", "Say so.").unwrap();
        assert_eq!(args[args.len() - 6..], ["--model", "gemini-4-neon", "--effort", "high", "-p", "Say so."]);
        let own = once_args(None, None, "{}", "Say so.").unwrap();
        assert!(!own.iter().any(|arg| arg == "--model" || arg == "--effort"));
        assert!(!args.iter().any(|arg| arg == SKIPS_ASKING));
        assert!(once_args(Some("--model"), None, "{}", "x").is_err() && once_args(None, Some("warp"), "{}", "x").is_err());
    }

    /// As agy 1.5.31 printed them.
    #[test]
    fn print_mode_s_answer_is_read() {
        let id = "36915c6c-9ca0-4f29-b84d-f5d9a61633a8";
        let ok = json!({ "conversation_id": id, "status": "SUCCESS", "response": "{\"prompts\":[1]}\n", "structured_output": { "prompts": [] } });
        assert_eq!(once_answer(&ok.to_string()), (Some(id.to_string()), Ok(json!({ "prompts": [] }))));
        let loose = json!({ "conversation_id": "", "response": "{\"prompts\":[1]}\n" });
        assert_eq!(once_answer(&loose.to_string()), (None, Ok(json!({ "prompts": [1] }))));
        let bad = json!({ "conversation_id": "", "status": "ERROR", "error": "invalid model selection\nAvailable models:" });
        assert_eq!(once_answer(&bad.to_string()), (None, Err("Antigravity: invalid model selection".into())));
        assert!(once_answer("oops").1.is_err());
    }
}

pub mod phone;
pub mod side;

pub use phone::{catch_up_all, catch_up_thread, maybe_catch_up_on_open};

#[cfg(test)]
mod tests;
