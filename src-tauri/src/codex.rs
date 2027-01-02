//! Runs a thread's turns on Codex, through its app-server.
//!
//! One `codex app-server` process per run, started in the project folder. The
//! two sides exchange JSON objects, one per line. Ruddy says hello, asks for a
//! thread (new, resumed or branched) and for a turn in it. Codex reports each
//! thing the agent does as an item, and asks, with a request of its own,
//! before a command or a file change that needs approval. A message sent
//! while the agent works is added to the running turn. When a turn ends with
//! nothing waiting, Ruddy closes its end and the process goes.
//!
//! A run is given the browser Claude Code's runs get (`browser.rs`), as a
//! server named in the thread's settings. Codex reports each thing that
//! server does as an item too, with what it returned, pictures included, and
//! asks before the ones that act on a page.
//!
//! In Plan, Codex reads and proposes a plan, and its turn ends there: it does
//! not wait for a yes, as Claude Code does. Ruddy shows the plan as a card that
//! waits all the same, with no process behind it. Approving starts a run that
//! carries the thread on, out of plan mode, and has the plan carried out.
//!
//! With the phone on (`phone.rs`), a run talks to Codex's shared background server over its
//! socket instead of starting a process, and stays connected after its turn: the phone's turns in
//! the thread come to it as they go, and the next message goes on the same connection. A run
//! opened on the server first brings in the turns the thread had there without Ruddy.
//!
//! Codex calls this interface experimental, so everything here reads loosely:
//! a message Ruddy does not know is passed over. Checked against Codex 0.171.0.

use crate::model::{
    now_ms, new_id, ApprovalState, Ask, Attachment, AttachmentKind, Choice, Goal, GoalState, Item, Marks, Page, Question, Ran, RunOptions, Status, Thread,
    Todo, TodoState, Tokens, ToolState,
};
use crate::report::{McpServer, McpState};
use crate::runner::{first_line, is_model_name, relative, show_checklist, show_thought, Answer, Message, StartArgs, WHOLE};
use crate::store::expire_approvals;
use crate::{agents, apps, attach, browser, details, outputs, pane, phone, pictures, update_thread, AppState};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, LazyLock, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager, Runtime};

/// What Codex may do without asking: value, name, description, risky, then
/// Codex's own approval policy and sandbox for it. Read only, Auto and Full
/// access are named as Codex names its three presets, and Auto and Full access
/// are those presets.
///
/// Read only is stricter than Codex's: its preset leaves asking to the agent
/// (`on-request`), and an agent told it may not write can simply say so and
/// stop, as GPT-6-Luna did when tried. Under `untrusted` Codex itself asks
/// before every command it does not know to be a plain read.
///
/// Plan is not a preset of Codex's but its plan mode, a way of working that is
/// said with each turn: the agent is told to read, ask and propose, and to
/// change nothing. Ruddy runs it where nothing can be written, so that holds
/// whatever the agent makes of what it was told.
pub const MODES: [(&str, &str, &str, bool, &str, &str); 4] = [
    (
        "read-only",
        "Read only",
        "reads and answers, asks before it changes a file or runs any other command",
        false,
        "untrusted",
        "read-only",
    ),
    (
        PLAN_MODE,
        "Plan",
        "reads and proposes a plan, changes nothing until you approve it",
        false,
        "on-request",
        "read-only",
    ),
    (
        "auto",
        "Auto",
        "works inside this project, asks before going outside it or online",
        false,
        "on-request",
        "workspace-write",
    ),
    (
        "full-access",
        "Full access",
        "unrestricted file and network access. Risky commands and computer use may still ask",
        true,
        "never",
        "danger-full-access",
    ),
];

/// The mode a run gets when none was picked: Codex's own for a project it trusts.
pub const USUAL_MODE: &str = "auto";

/// The mode in which Codex plans, which is also what Codex calls that way of working.
const PLAN_MODE: &str = "plan";

/// The mode an approved plan is carried out in. While a plan is made the picker
/// says Plan, so it cannot say this as well: the plan's card does.
const CARRIES_OUT: &str = "auto";
const CARRIES_OUT_NOTE: &str =
    "Approved, Codex carries the plan out in Auto: it works inside this project and asks before going outside it or online.";

/// What Codex is told once a plan is approved. Its own app says the same.
const CARRY_OUT: &str = "Implement the plan.";

/// The service tier Codex calls Fast.
const FAST_TIER: &str = "priority";

/// How long a process may take to go once Ruddy has closed its end.
const GOES_WITHIN: Duration = Duration::from_secs(4);

/// What Codex is sent for a mode's approval policy. Full access uses granular approvals so
/// computer use and other MCP tools can ask when they require approval. Codex can also ask
/// before executing commands it flags as dangerous, even with sandbox approvals disabled.
fn policy_value(policy: &str) -> Value {
    match policy {
        "never" => json!({ "granular": {
            "sandbox_approval": false,
            "rules": false,
            "skill_approval": false,
            "request_permissions": false,
            "mcp_elicitations": true,
        } }),
        other => json!(other),
    }
}

/// What a run asks Codex for, worked out from the pickers before anything starts.
#[derive(Debug, PartialEq, Eq)]
struct Settings {
    model: Option<String>,
    effort: Option<String>,
    policy: &'static str,
    sandbox: &'static str,
    tier: Option<&'static str>,
    /// The run is for a plan: the agent proposes, and changes nothing.
    plans: bool,
}

impl Settings {
    /// `fallback_model` is used when no model was picked.
    fn from(options: &RunOptions, fallback_model: Option<String>) -> Result<Self, String> {
        let model = options.model.clone().or(fallback_model);
        if let Some(model) = &model {
            if !is_model_name(model) {
                return Err(format!("“{model}” is not a model name Ruddy can pass on."));
            }
        }
        if let Some(effort) = &options.effort {
            // Codex names its own levels, and adds to them; it refuses one it does not know.
            let plain = !effort.is_empty() && effort.len() <= 24 && effort.chars().all(|c| c.is_ascii_lowercase());
            if !plain {
                return Err(format!("“{effort}” is not a thinking level Ruddy can pass on."));
            }
        }
        let picked = options.mode.as_deref().unwrap_or(USUAL_MODE);
        let (.., policy, sandbox) = MODES
            .iter()
            .find(|(value, ..)| *value == picked)
            .ok_or_else(|| format!("“{picked}” is not a mode Codex has."))?;
        let tier = match options.speed.as_deref() {
            None | Some("standard") => None,
            Some("fast") => Some(FAST_TIER),
            Some(other) => return Err(format!("“{other}” is not a speed Ruddy knows.")),
        };
        Ok(Self { model, effort: options.effort.clone(), policy, sandbox, tier, plans: picked == PLAN_MODE })
    }
}

/// The thread a run works in.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Opening {
    New,
    /// Codex's own id of the thread to carry on.
    Resume(String),
    /// Carry on in a copy, leaving the original as it is. The copy has every turn,
    /// or the turns up to and with the one named.
    Fork(String, Option<String>),
}

/// Messages made ready for Codex: the ids of their items in the thread, and what they say.
#[derive(Clone, Debug)]
struct Prepared {
    ids: Vec<String>,
    input: Vec<Value>,
}

impl Prepared {
    fn from(messages: &[Message]) -> Result<Self, String> {
        let mut input = Vec::new();
        for message in messages {
            check(&message.attachments)?;
            for file in &message.attachments {
                input.push(match file.kind {
                    AttachmentKind::Image => {
                        json!({ "type": "image", "url": format!("data:{};base64,{}", file.media_type, file.data) })
                    }
                    _ => text_input(&attach::as_text(file)),
                });
            }
            if !message.text.is_empty() {
                input.push(text_input(&as_said(&message.text)));
            }
        }
        Ok(Self { ids: messages.iter().map(|message| message.id.clone()).collect(), input })
    }
}

fn text_input(text: &str) -> Value {
    json!({ "type": "text", "text": text, "text_elements": [] })
}

/// What `/init` asks of Codex, in Codex's own words (0.171): its terminal sends them as a message.
const INIT: &str = include_str!("codex/init.md");

/// A message as Codex is to read it. `/init` stands for Codex's instruction to write an
/// AGENTS.md, and what follows it is added to that.
fn as_said(text: &str) -> std::borrow::Cow<'_, str> {
    match text.trim().strip_prefix("/init") {
        Some("") => INIT.trim_end().into(),
        Some(more) if more.starts_with(char::is_whitespace) => format!("{}\n\n{}", INIT.trim_end(), more.trim()).into(),
        _ => text.into(),
    }
}

/// Whether Codex can take these files. It reads images and text, not PDFs.
pub fn check(attachments: &[Attachment]) -> Result<(), String> {
    match attachments.iter().find(|file| file.kind == AttachmentKind::Pdf) {
        Some(pdf) => Err(format!(
            "Codex cannot read PDFs. Take {} off, or send it with a Claude Code model.",
            pdf.name
        )),
        None => Ok(()),
    }
}

/// What Ruddy asked Codex, kept until the answer comes back under the same id.
#[derive(Debug)]
enum Asked {
    Hello,
    /// The user's own settings, read before the thread is asked for.
    Settings,
    /// The thread to work in.
    Thread,
    /// A thread Codex had archived, being brought back so it can be resumed.
    Unarchive,
    /// A turn, started with these messages.
    Turn(Vec<String>),
    /// A message for the running turn.
    Steer(String),
    /// A goal set or carried on, by these messages. Codex starts the turn itself.
    Goal(Vec<String>),
    /// The goal taken away, by these messages.
    GoalCleared(Vec<String>),
    /// The goal paused before the thread is opened, so Codex does not carry it on by itself.
    Paused,
    /// One of Codex's own commands, asked for by these messages, and what it was to do, for
    /// saying that it could not. Codex starts the turn itself.
    Own(Vec<String>, &'static str),
    /// A copy of the thread that is not kept, for a question on the side (`side_asks`).
    SideFork(u64),
    /// The thread's latest turns on Codex's server, for what was done there without Ruddy.
    CatchUp,
    /// Nothing to do with the answer.
    Other,
}

/// What a message that is a goal command asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
enum GoalOp {
    /// Work until this is true.
    Set(String),
    /// Carry on with the goal the thread has.
    CarryOn,
    /// The thread has no goal any more.
    Clear,
}

/// A message that is one of Codex's own commands. Codex has a request for each, and reads
/// none of them as a command when it comes as words in a turn.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Own {
    /// Sum up the conversation so far and carry on from the summary.
    Compact,
    /// Review the changes that are not committed, or what the words say to look at (`review_target`).
    Review(Option<String>),
}

/// Reads a message as `/compact`, or as `/review` with or without what to review.
fn own_command(text: &str) -> Option<Own> {
    let text = text.trim();
    let (word, rest) = text.split_once(char::is_whitespace).map_or((text, ""), |(word, rest)| (word, rest.trim()));
    match word {
        "/compact" => Some(Own::Compact),
        "/review" => Some(Own::Review(Some(rest.to_string()).filter(|rest| !rest.is_empty()))),
        _ => None,
    }
}

/// What `/review` is to look at, as Codex names it: nothing said is what is not committed, a
/// branch is what changed since it, a commit is what that one changed, and anything else is an
/// instruction in the user's own words. `subject` finds a commit's first line, if it can.
///
/// A name is one word: "branch out the parser" is an instruction. After a plain `commit` it must
/// also look like one, so that "commit messages" still is what it was.
fn review_target(about: Option<&str>, subject: impl Fn(&str) -> Option<String>) -> Value {
    let Some(about) = about else { return json!({ "type": "uncommittedChanges" }) };
    let words: Vec<&str> = about.split_whitespace().collect();
    match words[..] {
        ["branch" | "base" | "--base", name] if !name.starts_with('-') => json!({ "type": "baseBranch", "branch": name }),
        [word @ ("commit" | "--commit"), sha] if !sha.starts_with('-') && (word == "--commit" || is_revision(sha)) => {
            json!({ "type": "commit", "sha": sha, "title": subject(sha) })
        }
        _ => json!({ "type": "custom", "instructions": about }),
    }
}

/// Whether a word reads as a commit: its id, whole or cut short, or a place counted from HEAD.
fn is_revision(word: &str) -> bool {
    let id = (4..=64).contains(&word.len()) && word.chars().all(|c| c.is_ascii_hexdigit());
    id || word.strip_prefix("HEAD").is_some_and(|rest| rest.is_empty() || rest.starts_with(['~', '^', '@']))
}

/// The first line of a commit's message. `None` where git does not know the commit.
fn commit_subject(cwd: &str, sha: &str) -> Option<String> {
    let said = crate::git::git(cwd, &["log", "-1", "--format=%s", "--end-of-options", sha, "--"])?;
    Some(said.trim().to_string()).filter(|said| !said.is_empty())
}

/// A lone message that is one of Codex's own commands.
fn own_of(messages: &[Message]) -> Option<Own> {
    match messages {
        [only] if only.attachments.is_empty() => own_command(&only.text),
        _ => None,
    }
}

/// How the thread's note begins once Codex has shortened the conversation.
const COMPACTED: &str = "Conversation compacted";

/// The conversation was shortened: by `/compact`, or by Codex itself when it grew too long.
/// Codex has said so in two ways, and the thread says it once, with how full the conversation
/// was by Codex's last count. Codex counts again after its next reply.
fn compacted() -> Effect {
    change(true, |thread| {
        let said = matches!(thread.items.last(), Some(Item::Notice { text, .. }) if text.starts_with(COMPACTED));
        if !said {
            thread.notice(crate::context::compacted_from(thread.tokens.as_ref().map(|count| count.context)));
            if let Some(count) = thread.tokens.as_mut() {
                count.context = 0;
            }
        }
    })
}

/// How much a thread has used, from what Codex says after each reply and when a thread is
/// opened again. The totals are the thread's own, and carry on from one process to the next.
fn tokens_from(usage: &Value) -> Option<Tokens> {
    let total = &usage["total"];
    let window = usage["modelContextWindow"].as_u64();
    Some(Tokens {
        input: total["inputTokens"].as_u64()?,
        cached: total["cachedInputTokens"].as_u64().unwrap_or(0),
        output: total["outputTokens"].as_u64().unwrap_or(0),
        context: usage["last"]["totalTokens"].as_u64().unwrap_or(0),
        window,
        compacts_at: window.filter(|window| *window > 0).map(crate::context::codex_compacts_at),
    })
}

/// The words that end a goal. Claude Code takes the same ones.
const GOAL_ENDS: [&str; 6] = ["clear", "stop", "off", "reset", "none", "cancel"];

/// If Codex starts no turn for a goal it is working towards, the run ends after this long.
const GOAL_TURN_WITHIN: Duration = Duration::from_secs(20);

/// Reads a message as a goal command: `/goal <what must be true>`, or `/goal clear`.
fn goal_command(text: &str) -> Option<GoalOp> {
    let rest = text.trim().strip_prefix("/goal")?;
    if rest.chars().next().is_some_and(|next| !next.is_whitespace()) {
        return None;
    }
    let words = rest.trim();
    if words.is_empty() {
        return None;
    }
    Some(if GOAL_ENDS.contains(&words.to_lowercase().as_str()) { GoalOp::Clear } else { GoalOp::Set(words.to_string()) })
}

/// Ruddy's record of a goal, from what Codex says of it. `was` is the record before, and `why`
/// is what paused it, when this run did.
fn goal_from(goal: &Value, options: &RunOptions, was: Option<&Goal>, why: Option<&str>) -> Option<Goal> {
    let text = goal["objective"].as_str().map(str::trim).filter(|text| !text.is_empty())?.to_string();
    let same = was.filter(|was| was.text == text);
    let (state, note) = match goal["status"].as_str().unwrap_or_default() {
        "active" => (GoalState::Active, None),
        // Why it was paused is Ruddy's to say: Stop, or Ruddy closing.
        "paused" => (GoalState::Paused, why.map(str::to_string).or_else(|| same.and_then(|was| was.note.clone()))),
        "complete" => (GoalState::Met, None),
        "blocked" => (GoalState::Stuck, Some("Codex cannot go on with it by itself.".to_string())),
        "usageLimited" => (GoalState::Stuck, Some("Your Codex usage limit was reached.".to_string())),
        "budgetLimited" => (GoalState::Stuck, Some("The goal used up the tokens it was given.".to_string())),
        _ => (GoalState::Stuck, None),
    };
    Some(Goal {
        text,
        state,
        since: goal["createdAt"].as_u64().map(|secs| secs * 1000).or(same.map(|was| was.since)).unwrap_or_else(now_ms),
        tokens: goal["tokensUsed"].as_u64().unwrap_or(0),
        secs: goal["timeUsedSeconds"].as_u64().unwrap_or(0),
        note,
        options: same.map_or_else(|| options.clone(), |was| was.options.clone()),
    })
}

/// A question on the side, on its way: asked in a copy of the thread that Codex does not keep.
struct SideAsk {
    tell: mpsc::Sender<Result<String, String>>,
    question: String,
    /// The last thing the copy's agent said.
    said: String,
}

/// The copy a question on the side is asked in. It may read, and nothing else.
fn side_fork(thread: &str) -> Value {
    json!({ "threadId": thread, "ephemeral": true, "excludeTurns": true, "sandbox": "read-only", "approvalPolicy": "never" })
}

/// What an approval was for, and so what its answer looks like.
#[derive(Debug)]
enum Wanted {
    /// A command. `always` is the answer that also saves the rule Codex proposed.
    Command { always: Option<Value> },
    /// A change to files.
    Change,
    /// More access than the mode gives. What was asked for is what is granted.
    Access { permissions: Value },
    /// A tool of another server. `ours` is the browser Ruddy gave the run.
    Tool { ours: bool },
    /// A step in an app on the computer. Yes lets the thread use the app from then on.
    App { app: apps::App },
    /// Questions for the user (`item/tool/requestUserInput`), by Codex's id for each, in order.
    Ask(Vec<String>),
}

/// What "always" means for an approval.
enum Always {
    /// It is not offered.
    No,
    /// Kept for this project, as Claude Code keeps its own. The window names the project on the button.
    InProject,
    /// Kept by Codex itself: what the button says, and a line on where it is kept.
    InCodex { label: String, note: String },
    /// An app on the computer, kept by Ruddy for every thread. The window names the app on the button.
    App,
}

/// An approval the user has not answered yet.
#[derive(Debug)]
struct Pending {
    /// The id Codex asked under. The answer goes back under the same one.
    request: Value,
    wanted: Wanted,
}

/// A plan that waits for its answer. Codex's turn is over and its process gone,
/// so there is no request of Codex's to answer: the answer starts the next run.
#[derive(Debug)]
struct Planned {
    /// The plan's card in the thread, by the id of its item.
    approval: String,
    /// Codex's own id of the thread the plan was made in.
    codex_thread: String,
    cwd: String,
    /// What the run that planned was started with. The run that carries the plan
    /// out gets the same, but for its mode.
    options: RunOptions,
}

/// The plans that wait, by thread id. A thread has at most one. Held only for a
/// moment, and never while asking for the thread itself.
static PLANS: LazyLock<Mutex<HashMap<String, Planned>>> = LazyLock::new(Default::default);

/// How a turn ended.
#[derive(Debug, PartialEq, Eq)]
enum Outcome {
    Completed,
    /// Stopped, by the user or by Codex.
    Interrupted,
    Failed(String),
}

/// What a message from Codex means for the thread. Working these out needs
/// only the run; carrying them out needs the app, and happens once the run is
/// no longer held.
enum Effect {
    /// Change the thread. `save` writes it to disk as well.
    Change { save: bool, apply: Box<dyn FnOnce(&mut Thread) + Send> },
    /// A step has pictures: keep copies and show them on the step.
    Picture { step: String, shown: Shown },
    /// A command is over: keep what it printed, and say on its step how it ended.
    Output { step: String, printed: outputs::Printed },
    /// What a step that is over did, kept for when it is opened, and the marks its line carries.
    Detail { step: String, detail: details::Detail, marks: Option<Marks> },
    /// The turn is over.
    TurnEnded(Outcome),
    /// A turn of a goal is over and Codex starts the next by itself. If it has started none
    /// since the run had seen this many, the run ends.
    GoalTurn(u64),
}

/// Where a step's pictures are.
#[derive(Debug, PartialEq, Eq)]
enum Shown {
    /// A picture file the step looked at.
    File(PathBuf),
    /// Handed back in the step's result, as base64. `said` is what a browser's screenshot
    /// said in words when it came back without its picture: it names the file it saved.
    Returned { images: Vec<String>, said: Vec<String> },
}

fn change(save: bool, apply: impl FnOnce(&mut Thread) + Send + 'static) -> Effect {
    Effect::Change { save, apply: Box::new(apply) }
}

pub struct Run {
    /// Tells this run from a later one of the same thread.
    serial: u64,
    child: Option<Child>,
    /// Where lines for Codex go. `None` once Ruddy has nothing more to say.
    input: Option<Box<dyn Write + Send>>,
    cwd: String,
    settings: Settings,
    opening: Opening,
    /// The first turn's messages, held until the thread is there.
    first: Option<Prepared>,
    /// Codex's own id of the thread, once it has one.
    codex_thread: Option<String>,
    /// The running turn.
    turn: Option<String>,
    asked: HashMap<u64, Asked>,
    next_id: u64,
    /// Approvals the user has not answered, by the id of their item in the thread.
    pending: HashMap<String, Pending>,
    /// Follow-ups that arrived before there was a turn to add them to.
    held: Vec<Prepared>,
    /// Messages Codex begins a turn for by itself (a goal, a compaction), until that turn starts.
    begins: Vec<String>,
    /// What each file change says it changes, for the approval that may follow it.
    changes: HashMap<String, String>,
    /// The browser the run was given, if one was ready when it started.
    browser: Option<browser::ForCodex>,
    /// Codex can use this Mac's apps itself, the user's Chrome among them (`apps.rs`), and is told so.
    codex_cua: bool,
    /// The thread has said that Codex's computer use did not start.
    codex_cua_failed: bool,
    /// The user's own standing instructions to Codex, which Ruddy's are sent after: empty when
    /// they have none, and `None` until they are read. What Ruddy sends takes their place, so
    /// where they could not be read it sends nothing.
    own_instructions: Option<String>,
    /// The address the run's browser is on, as the thread shows it. `None` until a step opens one.
    browser_at: Option<String>,
    /// The steps that are opening an address, each with where the browser was before.
    opening_pages: HashMap<String, Option<String>>,
    /// Nothing the run's browser does asks any more: the mode never asks, or the user said "always".
    browser_allowed: bool,
    /// The apps on the computer the thread may use without asking: its own and the ones always allowed.
    apps: Vec<apps::App>,
    /// An app the user just allowed, whether for every thread, and the requests for it that
    /// were answered along with it: for `answer` to keep and to settle in the thread.
    kept_app: Option<(apps::App, bool, Vec<String>)>,
    /// The thread has said that the run's browser did not start.
    browser_failed: bool,
    /// An archived thread was brought back once already.
    unarchived: bool,
    /// The model and the thinking level Codex said the thread runs on, for a turn that has to name them.
    thread_model: Option<String>,
    thread_effort: Option<String>,
    /// An earlier run left the thread in plan mode, and this one does not plan.
    leaves_plan: bool,
    /// The plan the turn has made, in a run that plans: the id of its item in the thread.
    plan: Option<String>,
    stopped: bool,
    /// Nothing more will be asked of this process.
    closing: bool,
    /// How the run ended is already in the thread.
    settled: bool,
    /// What the run was started with, for follow-ups that start the next run.
    options: RunOptions,
    /// A goal to set, carry on or clear once the thread is open, in place of a first turn.
    goal_first: Option<GoalOp>,
    /// One of Codex's own commands to ask for once the thread is open, in place of a first turn.
    own_first: Option<Own>,
    /// Codex works towards a goal in this thread: when a turn ends it starts the next by itself.
    goal_live: bool,
    /// What Codex last said the goal's state is, so only a change of it is written to disk.
    goal_status: String,
    /// Why this run paused the goal. Codex still reports on the stopped turn after that, so the
    /// reason is kept here and not only in the thread.
    pause_why: Option<String>,
    /// The thread's goal is paused before the thread is opened: opened with an active goal,
    /// Codex would carry it on by itself.
    pause_first: bool,
    /// How many turns the run has seen start.
    turns: u64,
    /// Questions on the side whose copy of the thread is being made, and those being answered,
    /// by the copy's id.
    side_asks: HashMap<u64, SideAsk>,
    sides: HashMap<String, SideAsk>,
    /// The run talks to Codex's shared server (`phone.rs`), not to a process of its own. Its
    /// connection stays open between turns, so the phone's turns in the thread show as they go.
    served: Option<phone::ws::Sender>,
    /// Attached to a thread that began working without Ruddy: it opens the thread as it is,
    /// and starts no turn.
    watching: bool,
    /// The thread's settings may not be the run's: the next turn says them.
    restate: bool,
    /// What the agent is saying as Codex writes it, by Codex's id for the message: the item it
    /// is shown as and the words so far. Its whole message takes the place of what was shown.
    writing: HashMap<String, (String, String)>,
    /// When the thread was last told of new words.
    told: Option<Instant>,
    /// What the agent is reasoning as Codex writes it, by Codex's id for the item.
    reasoning: HashMap<String, Reasoning>,
    /// The notice that says Codex is trying again, in the turn under way: later tries change it.
    retrying: Option<String>,
    /// Where the user had Codex compact on the run's model, from the Context card: passed to
    /// Codex as `model_auto_compact_token_limit` when the thread is opened.
    saved_compact: Option<u64>,
    /// Where Codex's own `config.toml` has it compact, which Ruddy leaves alone.
    config_compact: Option<u64>,
}

/// A reasoning item Codex is writing: the item it is shown as, and its words so far.
#[derive(Debug)]
struct Reasoning {
    item: String,
    /// The summary Codex writes of the reasoning, a part at a time.
    summary_parts: Vec<String>,
    /// The reasoning itself, from a model that gives it out.
    content_parts: Vec<String>,
    began: Instant,
    /// When the thread was last told of it.
    told: Option<Instant>,
}

impl Reasoning {
    fn new(item: String) -> Self {
        Self { item, summary_parts: Vec::new(), content_parts: Vec::new(), began: Instant::now(), told: None }
    }

    /// Its words so far: the summary, or the reasoning itself when there is none.
    fn readable(&self) -> String {
        let summary = paragraphs(self.summary_parts.iter().map(String::as_str));
        if summary.is_empty() { paragraphs(self.content_parts.iter().map(String::as_str)) } else { summary }
    }

    fn ms(&self) -> Option<u64> {
        u64::try_from(self.began.elapsed().as_millis()).ok().filter(|ms| *ms > 0)
    }
}

/// Parts of a reasoning item as paragraphs: blank ones left out.
fn paragraphs<'a>(parts: impl Iterator<Item = &'a str>) -> String {
    parts.map(str::trim).filter(|part| !part.is_empty()).collect::<Vec<_>>().join("\n\n")
}

/// The words of a finished reasoning item's `summary` or `content`: strings, or parts with a `text`.
fn reasoning_words(parts: &Value) -> String {
    paragraphs(parts.as_array().into_iter().flatten().filter_map(|part| part.as_str().or_else(|| part["text"].as_str())))
}

/// How long Codex says a reasoning item took, when it says so.
fn reasoning_ms(item: &Value) -> Option<u64> {
    let (began, ended) = (item["startedAtMs"].as_u64()?, item["completedAtMs"].as_u64()?);
    ended.checked_sub(began).filter(|ms| *ms > 0)
}

/// What a finished reasoning item shows: its words, or, when Codex keeps them to itself, that
/// the agent thought, if it thought for a second or more. Codex ends most turns with an empty
/// stub that took no time, which shows nothing.
fn reasoning_shown(text: String, ms: Option<u64>) -> Option<(String, bool)> {
    if !text.is_empty() {
        Some((text, false))
    } else if ms >= Some(1000) {
        Some((String::new(), true))
    } else {
        None
    }
}

/// How often at most the thread is told of new words: the window paces them out itself.
const WRITING_EVERY: Duration = Duration::from_millis(80);

/// Live runs, by thread id. A thread has at most one. They are kept here and
/// not with the app's state, as sign-ins are.
static RUNS: LazyLock<Mutex<HashMap<String, Run>>> = LazyLock::new(Default::default);
static SERIAL: AtomicU64 = AtomicU64::new(1);

impl Run {
    fn new(
        child: Option<Child>,
        input: Box<dyn Write + Send>,
        cwd: &str,
        settings: Settings,
        opening: Opening,
        first: Prepared,
        options: RunOptions,
    ) -> Self {
        Self {
            serial: SERIAL.fetch_add(1, Ordering::Relaxed),
            child,
            input: Some(input),
            cwd: cwd.to_string(),
            settings,
            opening,
            first: Some(first),
            codex_thread: None,
            turn: None,
            asked: HashMap::new(),
            next_id: 1,
            pending: HashMap::new(),
            held: Vec::new(),
            begins: Vec::new(),
            changes: HashMap::new(),
            browser: None,
            codex_cua: false,
            codex_cua_failed: false,
            own_instructions: None,
            browser_at: None,
            opening_pages: HashMap::new(),
            browser_allowed: false,
            apps: Vec::new(),
            kept_app: None,
            browser_failed: false,
            unarchived: false,
            thread_model: None,
            thread_effort: None,
            leaves_plan: false,
            plan: None,
            stopped: false,
            closing: false,
            settled: false,
            options,
            goal_first: None,
            own_first: None,
            goal_live: false,
            goal_status: String::new(),
            pause_why: None,
            pause_first: false,
            turns: 0,
            side_asks: HashMap::new(),
            sides: HashMap::new(),
            served: None,
            watching: false,
            restate: false,
            writing: HashMap::new(),
            told: None,
            reasoning: HashMap::new(),
            retrying: None,
            saved_compact: None,
            config_compact: None,
        }
    }

    /// On Codex's server, connected, and between turns: the next message can go on this connection.
    fn idle_on_server(&self) -> bool {
        self.served.is_some() && self.input.is_some() && !self.closing && self.settled && self.turn.is_none() && self.codex_thread.is_some()
    }

    /// Takes up the next message in a run that waits on Codex's server. Settings picked since are
    /// said with the turn.
    fn take_up(&mut self, settings: Settings, options: RunOptions, goal: Option<GoalOp>, own: Option<Own>, first: Prepared) {
        if self.settings.plans && !settings.plans {
            self.leaves_plan = true;
        }
        if settings != self.settings {
            self.restate = true;
            self.settings = settings;
        }
        self.options = options;
        self.stopped = false;
        self.settled = false;
        self.watching = false;
        self.goal_first = goal;
        self.own_first = own;
        self.first = Some(first);
        self.begin();
    }

    /// Does what the run was started for, once the thread is open: a goal, one of Codex's own
    /// commands, or a turn. A turn that is already under way takes the messages instead.
    fn begin(&mut self) {
        if let Some(op) = self.goal_first.take() {
            // A goal in place of a first turn: Codex starts the turn itself.
            let ids = self.first.take().map(|first| first.ids).unwrap_or_default();
            self.goal_op(op, ids);
        } else if let Some(own) = self.own_first.take() {
            let ids = self.first.take().map(|first| first.ids).unwrap_or_default();
            self.own(own, ids);
        } else if let Some(first) = self.first.take() {
            if self.turn.is_some() {
                self.steer(first);
            } else {
                self.start_turn(first);
            }
        }
    }

    /// Sets, carries on or clears the thread's goal. `ids` are the messages that asked for it.
    fn goal_op(&mut self, op: GoalOp, ids: Vec<String>) {
        let Some(thread) = self.codex_thread.clone() else { return };
        if op != GoalOp::Clear {
            self.pause_why = None;
        }
        match op {
            GoalOp::Set(objective) => {
                let params = json!({ "threadId": thread, "objective": objective, "status": "active", "origin": "user" });
                self.ask("thread/goal/set", params, Asked::Goal(ids));
            }
            GoalOp::CarryOn => {
                self.ask("thread/goal/set", json!({ "threadId": thread, "status": "active", "origin": "user" }), Asked::Goal(ids));
            }
            GoalOp::Clear => self.ask("thread/goal/clear", json!({ "threadId": thread, "origin": "user" }), Asked::GoalCleared(ids)),
        }
    }

    /// Asks Codex for one of its own commands. `ids` are the messages that asked for it.
    fn own(&mut self, what: Own, ids: Vec<String>) {
        let Some(thread) = self.codex_thread.clone() else { return };
        // A plan belongs to the turn that made it.
        self.plan = None;
        match what {
            Own::Compact => self.ask("thread/compact/start", json!({ "threadId": thread }), Asked::Own(ids, "shorten the conversation")),
            Own::Review(about) => {
                let target = review_target(about.as_deref(), |sha| commit_subject(&self.cwd, sha));
                self.ask("review/start", json!({ "threadId": thread, "target": target }), Asked::Own(ids, "start the review"));
            }
        }
    }

    /// Pauses the goal Codex is working towards. Left active, Codex would carry it on by
    /// itself the next time the thread is opened.
    fn pause_goal(&mut self) {
        if !self.goal_live {
            return;
        }
        self.goal_live = false;
        self.pause_why = Some("You pressed Stop.".to_string());
        if let Some(thread) = self.codex_thread.clone() {
            self.ask("thread/goal/set", json!({ "threadId": thread, "status": "paused", "origin": "user" }), Asked::Other);
        }
    }

    /// Asks a question on the side, in a copy of the thread that is not kept. `None` if the
    /// run can no longer be asked anything.
    fn ask_aside(&mut self, question: &str) -> Option<mpsc::Receiver<Result<String, String>>> {
        let thread = self.codex_thread.clone()?;
        if self.closing || self.stopped || self.input.is_none() {
            return None;
        }
        let key = self.next_id;
        let (tell, answer) = mpsc::channel();
        self.ask("thread/fork", side_fork(&thread), Asked::SideFork(key));
        // Only a question that went out is waited for.
        if !self.asked.contains_key(&key) {
            return None;
        }
        self.side_asks.insert(key, SideAsk { tell, question: question.to_string(), said: String::new() });
        Some(answer)
    }

    /// What Codex says in a copy that answers a question on the side. None of it is the thread's.
    fn on_side(&mut self, side: &str, method: &str, params: &Value) {
        match method {
            "item/completed" if params["item"]["type"] == "agentMessage" => {
                let said = params["item"]["text"].as_str().map(str::trim).filter(|said| !said.is_empty());
                if let (Some(ask), Some(said)) = (self.sides.get_mut(side), said) {
                    ask.said = said.to_string();
                }
            }
            "turn/completed" => {
                if let Some(ask) = self.sides.remove(side) {
                    let turn = &params["turn"];
                    let answer = if turn["status"] != "failed" && !ask.said.is_empty() {
                        Ok(ask.said)
                    } else {
                        Err(turn["error"]["message"].as_str().map(str::trim).filter(|why| !why.is_empty()).unwrap_or("Codex had no answer.").to_string())
                    };
                    let _ = ask.tell.send(answer);
                }
            }
            _ => {}
        }
    }

    fn send(&mut self, value: &Value) -> Result<(), String> {
        let input = self.input.as_mut().ok_or("This run has already ended.")?;
        writeln!(input, "{value}")
            .and_then(|()| input.flush())
            .map_err(|err| format!("Could not reach Codex: {err}"))
    }

    /// Asks Codex something. A question that cannot be sent is never answered,
    /// and the run ends when the process does.
    fn ask(&mut self, method: &str, params: Value, asked: Asked) {
        let id = self.next_id;
        self.next_id += 1;
        if self.send(&json!({ "id": id, "method": method, "params": params })).is_ok() {
            self.asked.insert(id, asked);
        }
    }

    /// Gives the run its browser. Done before the run says hello.
    fn give(&mut self, browser: Option<browser::ForCodex>) {
        self.browser_allowed = browser.as_ref().is_some_and(|given| given.allowed);
        self.browser = browser;
    }

    /// Codex wants each client to say what it is before anything else. Saying how a turn is to
    /// go about its work, which a plan needs, is among the things Codex only takes from a client
    /// that asked for them here. It refuses the turn otherwise.
    fn hello(&mut self) {
        let params = json!({
            "clientInfo": { "name": "ruddy", "title": "Ruddy", "version": env!("CARGO_PKG_VERSION") },
            "capabilities": { "experimentalApi": true },
        });
        self.ask("initialize", params, Asked::Hello);
    }

    /// Asks for the thread: a new one, or the one this run carries on.
    fn open(&mut self) {
        // A goal Ruddy holds as paused may still be active in Codex's own record, if Ruddy was
        // closed while it ran. Codex takes the pause for a thread it has not opened yet.
        if std::mem::take(&mut self.pause_first) {
            if let Opening::Resume(thread) = &self.opening {
                let params = json!({ "threadId": thread, "status": "paused", "origin": "user" });
                self.ask("thread/goal/set", params, Asked::Paused);
                return;
            }
        }
        // A thread that began working without Ruddy is opened as it is.
        if self.watching {
            if let Opening::Resume(thread) = &self.opening {
                let params = json!({ "threadId": thread, "excludeTurns": true });
                self.ask("thread/resume", params, Asked::Thread);
                return;
            }
        }
        let mut params = json!({
            "cwd": self.cwd,
            "approvalPolicy": policy_value(self.settings.policy),
            "sandbox": self.settings.sandbox,
        });
        if let Some(model) = &self.settings.model {
            params["model"] = json!(model);
        }
        if let Some(tier) = self.settings.tier {
            params["serviceTier"] = json!(tier);
        }
        // The browser is the thread's for as long as this process lasts, so a thread that is
        // carried on is given it again.
        let mut config = serde_json::Map::new();
        if let Some(given) = &self.browser {
            config.insert(format!("mcp_servers.{}", browser::SERVER), given.server.clone());
        }
        // Where the user had Codex compact, from the Context card. Codex takes it per thread.
        if let Some(limit) = self.saved_compact {
            config.insert("model_auto_compact_token_limit".into(), json!(limit));
        }
        if !config.is_empty() {
            params["config"] = Value::Object(config);
        }
        // Codex's computer use is its own plugin's: there is nothing to give, only to say. The
        // instructions take the place of the user's own, so those go ahead in them, and nothing
        // is sent where they could not be read.
        if let Some(own) = self.own_instructions.as_deref().filter(|_| self.codex_cua) {
            let note = apps::codex_note(self.browser.is_some());
            params["developerInstructions"] = json!(if own.is_empty() { note.to_string() } else { format!("{own}\n\n{note}") });
        }
        let method = match &self.opening {
            Opening::New => "thread/start",
            Opening::Resume(thread) | Opening::Fork(thread, _) => {
                params["threadId"] = json!(thread);
                // Ruddy keeps the conversation itself and has no use for a copy.
                params["excludeTurns"] = json!(true);
                match &self.opening {
                    Opening::Fork(_, through) => {
                        if let Some(turn) = through {
                            params["lastTurnId"] = json!(turn);
                        }
                        "thread/fork"
                    }
                    _ => "thread/resume",
                }
            }
        };
        self.ask(method, params, Asked::Thread);
    }

    fn start_turn(&mut self, turn: Prepared) {
        let Some(thread) = self.codex_thread.clone() else { return };
        // A message that starts this turn is not also added to it once it is under way.
        self.held.retain(|held| !held.ids.iter().any(|id| turn.ids.contains(id)));
        let mut params = json!({ "threadId": thread, "input": turn.input });
        if let Some(first) = turn.ids.first() {
            params["clientUserMessageId"] = json!(first);
        }
        if let Some(effort) = &self.settings.effort {
            params["effort"] = json!(effort);
        }
        // What the agent reasons comes as a summary in words, shown as a thought.
        params["summary"] = json!("detailed");
        // On Codex's server the thread may have been opened with other settings, or by the phone.
        if std::mem::take(&mut self.restate) {
            params["approvalPolicy"] = policy_value(self.settings.policy);
            params["sandboxPolicy"] = sandbox_policy(self.settings.sandbox);
            if let Some(model) = &self.settings.model {
                params["model"] = json!(model);
            }
            if let Some(tier) = self.settings.tier {
                params["serviceTier"] = json!(tier);
            }
        }
        if let Some(way) = self.way() {
            params["collaborationMode"] = way;
        }
        // A plan belongs to the turn that made it.
        self.plan = None;
        self.ask("turn/start", params, Asked::Turn(turn.ids));
    }

    /// How the agent is to go about the next turn, when that has to be said: planning, or
    /// no longer planning. Codex keeps the way with the thread, and tells the agent that
    /// nothing the user writes ends plan mode. So a run that plans says so with every turn,
    /// and a run that does not says so once, in a thread that was left planning.
    fn way(&mut self) -> Option<Value> {
        let mode = if self.settings.plans {
            PLAN_MODE
        } else if std::mem::take(&mut self.leaves_plan) {
            "default"
        } else {
            return None;
        };
        // Codex wants the model named here. The thinking level named here becomes the thread's,
        // and with none named the thread falls back to the model's own.
        let model = self.settings.model.clone().or_else(|| self.thread_model.clone())?;
        let effort = self.settings.effort.clone().or_else(|| self.thread_effort.clone());
        Some(json!({
            "mode": mode,
            "settings": { "model": model, "reasoning_effort": effort, "developer_instructions": null },
        }))
    }

    /// The plan the turn that just ended made, as something that can wait for its answer.
    fn planned(&mut self) -> Option<Planned> {
        let approval = self.plan.take()?;
        let codex_thread = self.codex_thread.clone()?;
        Some(Planned { approval, codex_thread, cwd: self.cwd.clone(), options: self.options.clone() })
    }

    /// Adds a message to the running turn. Codex takes it at the agent's next step.
    fn steer(&mut self, message: Prepared) {
        let (Some(thread), Some(turn)) = (self.codex_thread.clone(), self.turn.clone()) else {
            self.held.push(message);
            return;
        };
        let id = message.ids.first().cloned().unwrap_or_default();
        let params = json!({
            "threadId": thread,
            "expectedTurnId": turn,
            "clientUserMessageId": id,
            "input": message.input,
        });
        self.ask("turn/steer", params, Asked::Steer(id));
    }

    /// The turn has an id now, so the follow-ups that were waiting for one can go.
    fn turn_known(&mut self, turn: &str) {
        self.turn = Some(turn.to_string());
        for message in std::mem::take(&mut self.held) {
            self.steer(message);
        }
    }

    /// Codex has read these messages. Those that are in a turn are noted as being in it.
    fn read_here(&self, ids: Vec<String>) -> Effect {
        let Some(turn) = self.turn.clone() else { return read(ids) };
        change(true, move |thread| {
            for id in &ids {
                thread.mark_read(id);
                thread.in_turn(id, &turn);
            }
        })
    }

    /// As `read_here`, of messages Codex begins a turn for by itself, which may still be to come.
    fn took(&mut self, ids: Vec<String>) -> Effect {
        if self.turn.is_none() {
            self.begins.extend(ids.iter().cloned());
        }
        self.read_here(ids)
    }

    /// Asks Codex to stop the running turn. False if there is none it could stop.
    fn interrupt(&mut self) -> bool {
        let (Some(thread), Some(turn)) = (self.codex_thread.clone(), self.turn.clone()) else {
            return false;
        };
        let before = self.asked.len();
        self.ask("turn/interrupt", json!({ "threadId": thread, "turnId": turn }), Asked::Other);
        self.asked.len() > before
    }

    /// Nothing more will be said to this process, which ends it.
    fn close(&mut self) {
        self.closing = true;
        self.input = None;
    }

    fn kill(&mut self) {
        self.close();
        if let Some(child) = self.child.as_mut() {
            let _ = child.kill();
        }
        if let Some(served) = &self.served {
            served.close();
        }
    }

    /// Marks the thread when Codex no longer has the one it was to carry on.
    fn session_lost(&self, error: &str) -> Vec<Effect> {
        let lost = matches!(self.opening, Opening::Resume(_)) && crate::retention::session_is_gone(error);
        lost.then(|| change(true, |thread| thread.marks.session_lost = true)).into_iter().collect()
    }

    /// The run cannot go on: say why in the thread, and end.
    fn fail(&mut self, why: String) -> Vec<Effect> {
        self.close();
        self.settled = true;
        self.turn = None;
        self.pending.clear();
        vec![Effect::TurnEnded(Outcome::Failed(why))]
    }

    /// Takes one message from Codex and says what it means for the thread.
    fn on_message(&mut self, message: &Value) -> Vec<Effect> {
        let asks = !message["id"].is_null();
        match message["method"].as_str() {
            Some(method) if asks => self.on_request(method, &message["id"], &message["params"]),
            Some(method) => self.on_note(method, &message["params"]),
            None if asks => self.on_answer(message),
            None => Vec::new(),
        }
    }

    /// Codex answered something Ruddy asked.
    fn on_answer(&mut self, message: &Value) -> Vec<Effect> {
        let Some(asked) = message["id"].as_u64().and_then(|id| self.asked.remove(&id)) else {
            return Vec::new();
        };
        let error = message.get("error").filter(|error| !error.is_null()).map(|error| {
            error["message"].as_str().filter(|said| !said.is_empty()).unwrap_or("Codex reported an error.").to_string()
        });
        let result = &message["result"];
        match (asked, error) {
            (Asked::Hello, None) => {
                let _ = self.send(&json!({ "method": "initialized" }));
                // What Codex is told about the Mac's apps goes in the place of the user's own
                // standing instructions to it, so those are read first and sent along.
                if self.codex_cua {
                    self.ask("config/read", json!({ "cwd": self.cwd, "includeLayers": false }), Asked::Settings);
                } else {
                    self.open();
                }
                Vec::new()
            }
            // Without the settings the thread starts all the same, on the user's own instructions.
            (Asked::Settings, error) => {
                self.own_instructions = match (&result["config"], &result["config"]["developer_instructions"]) {
                    _ if error.is_some() => None,
                    (Value::Object(_), Value::Null) => Some(String::new()),
                    (_, own) => own.as_str().map(|own| own.trim().to_string()),
                };
                self.open();
                Vec::new()
            }
            (Asked::Hello, Some(error)) => self.fail(format!("Codex did not start: {error}")),
            (Asked::Thread, None) => {
                let Some(thread) = result["thread"]["id"].as_str().map(str::to_string) else {
                    return self.fail("Codex did not say which conversation it opened.".into());
                };
                self.codex_thread = Some(thread.clone());
                let model = result["model"].as_str().map(str::to_string);
                self.thread_model = model.clone();
                self.thread_effort = result["reasoningEffort"].as_str().map(str::to_string);
                // Only a thread that is carried on says how it was left. A new one, and a
                // branch, start out of plan mode.
                self.leaves_plan = !self.settings.plans && result["collaborationMode"]["mode"] == PLAN_MODE;
                let opened = thread.clone();
                let mut effects = vec![change(true, move |ruddy| {
                    ruddy.session_id = Some(thread);
                    if model.is_some() {
                        ruddy.model = model;
                    }
                })];
                if self.settings.plans && self.settings.model.is_none() && self.thread_model.is_none() && !self.watching {
                    let why = "Codex did not say which model this thread runs on, so it cannot be asked for a plan.";
                    effects.extend(self.fail(why.into()));
                    return effects;
                }
                // On Codex's server the thread may have had turns without Ruddy: they come in first.
                if self.served.is_some() && matches!(self.opening, Opening::Resume(_)) {
                    let params = json!({ "threadId": opened, "limit": CATCH_UP, "sortDirection": "desc", "itemsView": "full" });
                    self.ask("thread/turns/list", params, Asked::CatchUp);
                    return effects;
                }
                self.begin();
                effects
            }
            // Paused or not, and whether or not there was a goal to pause, the thread is opened.
            (Asked::Paused, _) => {
                self.open();
                Vec::new()
            }
            (Asked::Goal(ids), None) => {
                let goal = result["goal"].clone();
                self.goal_live = goal["status"] == "active";
                self.goal_status = goal["status"].as_str().unwrap_or_default().to_string();
                let options = self.options.clone();
                let mut effects = vec![
                    self.took(ids),
                    change(true, move |thread| thread.goal = goal_from(&goal, &options, thread.goal.as_ref(), None)),
                ];
                if self.turn.is_none() {
                    if self.goal_live {
                        // Codex starts the turn itself, at once. If it does not, the run ends.
                        effects.push(Effect::GoalTurn(self.turns));
                    } else {
                        // Nothing to work towards after all: a goal that is already met, say.
                        self.settled = true;
                        effects.push(Effect::TurnEnded(Outcome::Completed));
                    }
                }
                effects
            }
            (Asked::Goal(ids), Some(error)) => {
                let mut effects = vec![self.read_here(ids)];
                if self.turn.is_some() {
                    effects.push(change(true, move |thread| thread.notice(format!("Codex did not take the goal: {error}"))));
                } else {
                    effects.extend(self.fail(format!("Codex did not take the goal: {error}")));
                }
                effects
            }
            // With no goal to clear the thread has none all the same.
            (Asked::GoalCleared(ids), _) => {
                self.goal_live = false;
                self.goal_status.clear();
                let mut effects = vec![self.read_here(ids), change(true, |thread| thread.goal = None)];
                if self.turn.is_none() {
                    self.settled = true;
                    effects.push(Effect::TurnEnded(Outcome::Completed));
                }
                effects
            }
            (Asked::Own(ids, _), None) => {
                // A review ends under the id its request is answered with, not the one its turn
                // starts under. A compaction is answered with none, and says when it starts.
                if let Some(turn) = result["turn"]["id"].as_str() {
                    self.turn_known(turn);
                }
                let mut effects = vec![self.took(ids)];
                if self.turn.is_none() {
                    // Codex starts the turn itself. If it does not, the run ends.
                    effects.push(Effect::GoalTurn(self.turns));
                }
                effects
            }
            (Asked::Own(ids, what), Some(error)) => {
                let mut effects = vec![read(ids)];
                effects.extend(self.fail(format!("Codex could not {what}: {error}")));
                effects
            }
            // Without the turns the run goes on all the same.
            (Asked::CatchUp, error) => {
                let effects = if error.is_none() { self.caught_up(result) } else { Vec::new() };
                if self.watching && self.turn.is_none() {
                    // Nothing under way: the run waits on the server for what comes next.
                    self.settled = true;
                }
                self.begin();
                effects
            }
            (Asked::SideFork(key), error) => {
                let Some(ask) = self.side_asks.remove(&key) else {
                    return Vec::new();
                };
                match (error, result["thread"]["id"].as_str()) {
                    (None, Some(side)) => {
                        let params = json!({ "threadId": side, "input": [text_input(&crate::side::prompt(&ask.question))] });
                        self.sides.insert(side.to_string(), ask);
                        self.ask("turn/start", params, Asked::Other);
                    }
                    (error, _) => {
                        let _ = ask.tell.send(Err(error.unwrap_or_else(|| "Codex could not copy the conversation.".to_string())));
                    }
                }
                Vec::new()
            }
            // A thread archived in Codex's own app can still be carried on, once it is brought back.
            (Asked::Thread, Some(error)) if !self.unarchived && is_archived(&error) => match self.opening.clone() {
                Opening::Resume(thread) | Opening::Fork(thread, _) => {
                    self.unarchived = true;
                    self.ask("thread/unarchive", json!({ "threadId": thread }), Asked::Unarchive);
                    Vec::new()
                }
                Opening::New => self.fail(error),
            },
            // Codex refuses the whole thread over a setting it cannot read, and a later Codex may
            // read the browser's differently. The thread is then asked for once more, without the
            // browser, and says so.
            (Asked::Thread, Some(error)) if self.browser.is_some() && error.to_lowercase().contains("config") => {
                self.give(None);
                self.open();
                let why = first_line(&error, 240);
                vec![change(true, move |thread| {
                    thread.notice(format!("Codex would not take the browser’s settings, so this run goes without it. {why}"));
                })]
            }
            (Asked::Thread, Some(error)) => {
                let mut effects = self.session_lost(&error);
                effects.extend(self.fail(match self.opening {
                    Opening::New => format!("Codex could not start: {error}"),
                    _ => format!("Codex could not carry on this conversation: {error}"),
                }));
                effects
            }
            (Asked::Unarchive, None) => {
                self.open();
                Vec::new()
            }
            (Asked::Unarchive, Some(error)) => {
                let mut effects = self.session_lost(&error);
                effects.extend(self.fail(format!("Codex could not carry on this conversation: {error}")));
                effects
            }
            (Asked::Turn(messages), None) => {
                // `turn/started` may have said so already.
                if self.turn.is_none() {
                    if let Some(turn) = result["turn"]["id"].as_str() {
                        self.turn_known(turn);
                    }
                }
                vec![self.read_here(messages)]
            }
            (Asked::Turn(_), Some(error)) => self.fail(error),
            (Asked::Steer(message), None) => {
                let turn = self.turn.clone();
                vec![change(true, move |thread| {
                    thread.mark_steered(&message);
                    if let Some(turn) = turn {
                        thread.in_turn(&message, &turn);
                    }
                })]
            }
            // A message the turn could not take stays queued, and starts the next turn.
            (Asked::Steer(_), Some(_)) | (Asked::Other, _) => Vec::new(),
        }
    }

    /// Codex tells Ruddy something.
    fn on_note(&mut self, method: &str, params: &Value) -> Vec<Effect> {
        // A copy that answers a question on the side says nothing to the thread.
        if let Some(side) = params["threadId"].as_str().filter(|id| self.sides.contains_key(*id)).map(str::to_string) {
            self.on_side(&side, method, params);
            return Vec::new();
        }
        // Helpers work in threads of their own. Only the thread Ruddy asked for is shown.
        let ours = match (&self.codex_thread, params["threadId"].as_str()) {
            (Some(mine), Some(theirs)) => mine == theirs,
            _ => true,
        };
        if !ours {
            return Vec::new();
        }
        match method {
            "turn/started" => {
                // Also a turn Ruddy did not ask for: Codex starts a goal's turns itself.
                self.turns += 1;
                self.settled = false;
                self.retrying = None;
                let turn = &params["turn"];
                // A review works in a turn inside the one its request named, and ends under
                // that one's id. The turn Ruddy follows stays the outer one.
                let inner = turn["rootTurnId"].as_str().is_some_and(|root| self.turn.as_deref() == Some(root) && turn["id"] != root);
                if let Some(turn) = turn["id"].as_str().filter(|_| !inner) {
                    self.turn_known(turn);
                    let begun = std::mem::take(&mut self.begins);
                    if !begun.is_empty() {
                        return vec![self.read_here(begun)];
                    }
                }
                Vec::new()
            }
            "thread/tokenUsage/updated" => match tokens_from(&params["tokenUsage"]) {
                Some(mut tokens) => {
                    // Where it compacts is the point this run was opened with, or Codex's own.
                    if let Some(window) = tokens.window {
                        tokens.compacts_at = crate::context::codex_resolve(window, self.saved_compact, self.config_compact).0;
                    }
                    vec![change(false, move |thread| thread.tokens = Some(tokens))]
                }
                None => Vec::new(),
            },
            // What Codex says of the thread's goal, as it works towards it and when it stops.
            "thread/goal/updated" => {
                let goal = params["goal"].clone();
                let status = goal["status"].as_str().unwrap_or_default().to_string();
                self.goal_live = status == "active";
                let changed = status != self.goal_status;
                self.goal_status = status;
                let options = self.options.clone();
                let why = self.pause_why.clone();
                vec![change(changed, move |thread| thread.goal = goal_from(&goal, &options, thread.goal.as_ref(), why.as_deref()))]
            }
            "thread/goal/cleared" => {
                self.goal_live = false;
                self.goal_status.clear();
                vec![change(true, |thread| thread.goal = None)]
            }
            "item/started" => self.item_started(&params["item"]),
            "item/agentMessage/delta" | "item/plan/delta" => self.writes(params, Instant::now()),
            // The turn's plan as Codex keeps it, step by step: one checklist for the turn.
            "turn/plan/updated" => {
                let steps = plan_steps(&params["plan"]);
                if steps.is_empty() {
                    return Vec::new();
                }
                vec![change(false, move |thread| show_checklist(thread, steps))]
            }
            // Codex tells the user something about its settings or itself. Each is said once in a thread.
            "warning" | "configWarning" | "deprecationNotice" => match warning(params) {
                Some(said) => vec![change(true, move |thread| {
                    if !thread.items.iter().any(|item| matches!(item, Item::Notice { text, .. } if *text == said)) {
                        thread.notice(said);
                    }
                })],
                None => Vec::new(),
            },
            // The model could not be reached, and Codex tries again: one notice says so, however many tries.
            "error" if params["willRetry"] == true => {
                let why = first_line(params["error"]["message"].as_str().map(str::trim).unwrap_or_default(), 240);
                let said = if why.is_empty() { "Retrying…".to_string() } else { format!("Retrying… {why}") };
                let known = self.retrying.clone();
                let id = self.retrying.get_or_insert_with(new_id).clone();
                vec![change(true, move |thread| {
                    let kept = known.and_then(|known| {
                        thread.items.iter_mut().find_map(|item| match item {
                            Item::Notice { id, text, .. } if *id == known => Some(text),
                            _ => None,
                        })
                    });
                    match kept {
                        Some(text) => *text = said,
                        None => thread.items.push(Item::Notice { id, at: now_ms(), text: said, halt: None }),
                    }
                    thread.last_active_at = now_ms();
                })]
            }
            "item/reasoning/summaryPartAdded" => {
                if let Some(reasoning) = self.reasoning_of(params) {
                    let at = params["summaryIndex"].as_u64().and_then(|at| usize::try_from(at).ok()).unwrap_or(reasoning.summary_parts.len());
                    if at >= reasoning.summary_parts.len() {
                        reasoning.summary_parts.push(String::new());
                    }
                }
                Vec::new()
            }
            "item/reasoning/summaryTextDelta" => self.reasons(params, true, Instant::now()),
            "item/reasoning/textDelta" => self.reasons(params, false, Instant::now()),
            "item/completed" => self.item_completed(&params["item"]),
            "turn/completed" => {
                let turn = &params["turn"];
                // A turn Ruddy did not start, or one it has already seen end.
                if self.turn.is_none() || turn["id"].as_str().is_some_and(|id| Some(id) != self.turn.as_deref()) {
                    return Vec::new();
                }
                // Codex can copy a thread up to and with any turn that has ended.
                let ended = self.turn.take();
                self.settled = true;
                self.pending.clear();
                let outcome = match turn["status"].as_str() {
                    Some("failed") => Outcome::Failed(
                        turn["error"]["message"]
                            .as_str()
                            .map(str::trim)
                            .filter(|said| !said.is_empty())
                            .unwrap_or("Codex reported an error.")
                            .to_string(),
                    ),
                    Some("interrupted") => Outcome::Interrupted,
                    _ => Outcome::Completed,
                };
                // A goal Codex still works towards: the thread stays at work, and the next
                // turn starts by itself.
                if self.goal_live && outcome == Outcome::Completed && !self.stopped {
                    self.settled = false;
                    let seen = self.turns;
                    return vec![
                        change(true, move |thread| {
                            tidy(thread);
                            thread.leaf = ended;
                            thread.last_active_at = now_ms();
                        }),
                        Effect::GoalTurn(seen),
                    ];
                }
                vec![change(false, move |thread| thread.leaf = ended), Effect::TurnEnded(outcome)]
            }
            // Codex settled a request without Ruddy, as when the turn was stopped while it waited.
            "serverRequest/resolved" => {
                let asked = &params["requestId"];
                let Some(item) = self.pending.iter().find(|(_, pending)| &pending.request == asked).map(|(id, _)| id.clone())
                else {
                    return Vec::new();
                };
                self.pending.remove(&item);
                let waiting = !self.pending.is_empty();
                // On Codex's server the phone was asked as well, and answered first.
                let now = if self.served.is_some() && !self.stopped { ApprovalState::Elsewhere } else { ApprovalState::Expired };
                vec![change(true, move |thread| {
                    settle_approval(thread, &item, now);
                    if thread.status == Status::Waiting && !waiting {
                        thread.status = Status::Working;
                    }
                })]
            }
            "model/rerouted" => match params["toModel"].as_str().map(str::to_string) {
                Some(model) => vec![change(true, move |thread| thread.model = Some(model))],
                None => Vec::new(),
            },
            "thread/compacted" => vec![compacted()],
            // If the server of Codex's computer use, or the browser's, could not start, the run has
            // none, and the thread says so. Codex tries a server more than once.
            "mcpServer/startupStatus/updated" if params["name"] == "cua_repl" => {
                if params["status"] != "failed" || !self.codex_cua || self.codex_cua_failed {
                    return Vec::new();
                }
                self.codex_cua_failed = true;
                let why = first_line(params["error"].as_str().unwrap_or_default(), 240);
                vec![change(true, move |thread| {
                    thread.notice(format!("Codex computer use did not start, so this run cannot control Mac apps. {why}").trim_end().to_string());
                })]
            }
            "mcpServer/startupStatus/updated" => {
                let failed = params["name"] == browser::SERVER && params["status"] == "failed";
                if !failed || self.browser.is_none() || self.browser_failed {
                    return Vec::new();
                }
                self.browser_failed = true;
                let why = first_line(params["error"].as_str().unwrap_or_default(), 240);
                vec![change(true, move |thread| {
                    thread.notice(format!("The browser did not start, so this run goes without it. {why}").trim_end().to_string());
                })]
            }
            _ => Vec::new(),
        }
    }

    /// A message in the running turn. Ruddy's own carry its id, and are only marked as read. On
    /// Codex's server one can also come from the phone: it is added to the thread, marked so, and
    /// the thread is at work.
    fn user_message(&mut self, item: &Value) -> Vec<Effect> {
        let Some(client) = item["clientId"].as_str().map(str::to_string) else { return Vec::new() };
        let id = item["id"].as_str().unwrap_or_default().to_string();
        let text = user_text(item);
        let turn = self.turn.clone();
        // The user message can arrive before the reply to turn/steer.
        let steered = self.asked.values().any(|request| matches!(request, Asked::Steer(id) if *id == client));
        let device = self.served.is_some().then(phone::codex_device);
        vec![change(true, move |thread| {
            if thread.items.iter().any(|item| matches!(item, Item::User { id, .. } if *id == client)) {
                if steered {
                    thread.mark_steered(&client);
                } else {
                    thread.mark_read(&client);
                }
                if let Some(turn) = &turn {
                    thread.in_turn(&client, turn);
                }
                return;
            }
            let Some(device) = device.filter(|_| !id.is_empty()) else { return };
            if !holds(thread, &id) {
                thread.items.push(outside_message(id, now_ms(), text, device, turn.clone()));
            }
            if let Some(turn) = turn {
                thread.phone.get_or_insert_with(Default::default).took(&turn);
            }
            if matches!(thread.status, Status::Idle | Status::Failed) {
                thread.status = Status::Working;
            }
            thread.last_active_at = now_ms();
            crate::threads::bring_back(thread);
        })]
    }

    /// Brings in the turns the thread had on Codex's server without Ruddy (`thread/turns/list`,
    /// newest first): the messages from the phone, what the agent said, the steps it took. A turn
    /// still under way is followed from here on.
    fn caught_up(&mut self, listed: &Value) -> Vec<Effect> {
        let mut turns: Vec<&Value> = listed["data"].as_array().map(|all| all.iter().collect()).unwrap_or_default();
        turns.reverse();
        let running = turns.last().filter(|turn| turn["status"] == "inProgress").and_then(|turn| turn["id"].as_str()).map(str::to_string);
        let mut outside = Vec::new();
        for turn in &turns {
            let Some(id) = turn["id"].as_str() else { continue };
            let started = turn["startedAt"].as_u64().map_or(0, |secs| secs * 1000);
            let mut messages = Vec::new();
            let mut steps = Vec::new();
            for item in turn["items"].as_array().into_iter().flatten() {
                match item["type"].as_str().unwrap_or_default() {
                    "userMessage" => {
                        // A turn's messages are put above its steps, so one that came after a question
                        // would not show as its answer: the question stays as words.
                        for step in &mut steps {
                            if let Item::Text { ask, .. } = step {
                                *ask = None;
                            }
                        }
                        messages.push(Said {
                            id: item["id"].as_str().unwrap_or_default().to_string(),
                            client: item["clientId"].as_str().map(str::to_string),
                            text: user_text(item),
                        });
                    }
                    "agentMessage" | "plan" => {
                        let (text, ask) = said_in(item);
                        if let Some(said) = item["id"].as_str().filter(|said| !said.is_empty() && !text.is_empty()) {
                            steps.push(Item::Text { id: said.to_string(), at: started, text, ask });
                        }
                    }
                    "reasoning" => {
                        let mut text = reasoning_words(&item["summary"]);
                        if text.is_empty() {
                            text = reasoning_words(&item["content"]);
                        }
                        let ms = reasoning_ms(item);
                        let id = item["id"].as_str().filter(|id| !id.is_empty());
                        if let (Some(id), Some((text, redacted))) = (id, reasoning_shown(text, ms)) {
                            steps.push(Item::Thought { id: id.to_string(), at: started, text, ms, redacted });
                        }
                    }
                    _ => {
                        if let Some(mut step) = self.step(item) {
                            step.command = None;
                            let state = match item["status"].as_str() {
                                Some("inProgress") => ToolState::Running,
                                _ if ended_well(item) => ToolState::Ok,
                                _ => ToolState::Error,
                            };
                            steps.push(step.item(state));
                        }
                    }
                }
            }
            outside.push(Outside { turn: id.to_string(), started, messages, steps });
        }
        if let Some(turn) = &running {
            self.settled = false;
            self.turn_known(turn);
        }
        let device = phone::codex_device();
        vec![change(true, move |thread| bring_in(thread, outside, &device, running.as_deref()))]
    }

    fn item_started(&mut self, item: &Value) -> Vec<Effect> {
        if item["type"] == "userMessage" {
            return self.user_message(item);
        }
        // Reasoning shows once it has words, or once it is over.
        if item["type"] == "reasoning" {
            self.reasoning_of(&json!({ "itemId": item["id"] }));
            return Vec::new();
        }
        self.follow_browser(item, false);
        let Some(step) = self.step(item) else { return Vec::new() };
        vec![change(false, move |thread| {
            if !has_step(thread, &step.id) {
                thread.items.push(step.item(ToolState::Running));
                thread.last_active_at = now_ms();
            }
        })]
    }

    /// Keeps track of the address the run's browser is on, for the steps that say where they looked.
    fn follow_browser(&mut self, item: &Value, over: bool) {
        let Some(id) = item["id"].as_str().filter(|_| item["type"] == "mcpToolCall") else { return };
        let Some(to) = browser::action(&tool_name(item)).and_then(|action| browser::opens(action, &item["arguments"])) else {
            return;
        };
        if !over {
            let before = self.browser_at.replace(to);
            self.opening_pages.insert(id.to_string(), before);
            return;
        }
        match (ended_well(item), self.opening_pages.remove(id)) {
            // A page that never opened, as when the user said no, leaves the browser where it was.
            (false, Some(before)) if self.browser_at.as_deref() == Some(to.as_str()) => self.browser_at = before,
            // Codex reported the step only once it was over.
            (true, None) => self.browser_at = Some(to),
            _ => {}
        }
    }

    /// Words of a message Codex is writing, shown as they come.
    fn writes(&mut self, params: &Value, now: Instant) -> Vec<Effect> {
        let (Some(message), Some(more)) = (params["itemId"].as_str().filter(|id| !id.is_empty()), params["delta"].as_str()) else {
            return Vec::new();
        };
        let served = self.served.is_some();
        let (id, words) = self.writing.entry(message.to_string()).or_insert_with(|| (if served { message.to_string() } else { new_id() }, String::new()));
        words.push_str(more);
        let said = words.trim().to_string();
        if said.is_empty() || self.told.is_some_and(|told| now.duration_since(told) < WRITING_EVERY) {
            return Vec::new();
        }
        self.told = Some(now);
        let id = id.clone();
        vec![change(false, move |thread| {
            show_words(thread, id, said, None);
            thread.last_active_at = now_ms();
        })]
    }

    /// The reasoning item a note is about, kept from its first note on.
    fn reasoning_of(&mut self, params: &Value) -> Option<&mut Reasoning> {
        let codex = params["itemId"].as_str().filter(|id| !id.is_empty())?;
        let served = self.served.is_some();
        Some(self.reasoning.entry(codex.to_string()).or_insert_with(|| Reasoning::new(if served { codex.to_string() } else { new_id() })))
    }

    /// Words of the agent's reasoning, shown as they come: of its summary, or of the reasoning itself.
    fn reasons(&mut self, params: &Value, summary: bool, now: Instant) -> Vec<Effect> {
        let Some(more) = params["delta"].as_str() else { return Vec::new() };
        let at = params[if summary { "summaryIndex" } else { "contentIndex" }].as_u64().and_then(|at| usize::try_from(at).ok());
        let Some(reasoning) = self.reasoning_of(params) else { return Vec::new() };
        let parts = if summary { &mut reasoning.summary_parts } else { &mut reasoning.content_parts };
        let at = at.unwrap_or(parts.len().saturating_sub(1)).min(parts.len());
        if at == parts.len() {
            parts.push(String::new());
        }
        parts[at].push_str(more);
        let text = reasoning.readable();
        if text.is_empty() || reasoning.told.is_some_and(|told| now.duration_since(told) < WRITING_EVERY) {
            return Vec::new();
        }
        reasoning.told = Some(now);
        let (id, ms) = (reasoning.item.clone(), reasoning.ms());
        vec![change(false, move |thread| {
            show_thought(thread, id, text, ms, false);
            thread.last_active_at = now_ms();
        })]
    }

    fn item_completed(&mut self, item: &Value) -> Vec<Effect> {
        match item["type"].as_str().unwrap_or_default() {
            "userMessage" => self.user_message(item),
            // What the agent reasoned: its summary, or the reasoning itself, or what streamed of them.
            "reasoning" => {
                let codex = item["id"].as_str().filter(|id| !id.is_empty());
                let live = codex.and_then(|id| self.reasoning.remove(id));
                let mut text = reasoning_words(&item["summary"]);
                if text.is_empty() {
                    text = reasoning_words(&item["content"]);
                }
                if text.is_empty() {
                    text = live.as_ref().map(Reasoning::readable).unwrap_or_default();
                }
                let ms = reasoning_ms(item).or_else(|| live.as_ref().and_then(Reasoning::ms));
                let Some((text, redacted)) = reasoning_shown(text, ms) else { return Vec::new() };
                let served = self.served.is_some();
                let id = match live {
                    Some(live) => live.item,
                    None => codex.filter(|_| served).map_or_else(new_id, str::to_string),
                };
                vec![change(false, move |thread| {
                    show_thought(thread, id, text, ms, redacted);
                    thread.last_active_at = now_ms();
                })]
            }
            // What the agent says: a note while it works, its reply, or a plan.
            kind @ ("agentMessage" | "plan") => {
                // Shown as it was written, the message's whole words take the place of what was.
                let written = item["id"].as_str().and_then(|id| self.writing.remove(id)).map(|(id, _)| id);
                let (text, ask) = said_in(item);
                if text.is_empty() {
                    return Vec::new();
                }
                // A question is saved at once: the thread that asked for this one is told of it (`team.rs`).
                let asks = ask.is_some();
                if let Some(id) = written {
                    // A plan that streamed in is the turn's plan all the same.
                    if kind == "plan" && self.settings.plans {
                        self.plan = Some(id.clone());
                    }
                    return vec![change(asks, move |thread| {
                        show_words(thread, id, text, ask);
                        thread.last_active_at = now_ms();
                    })];
                }
                // On Codex's server a turn's items can come in twice: as they go, and with the turns
                // brought in when the run opened the thread. Codex's own id tells them apart.
                let served = self.served.is_some();
                let id = item["id"].as_str().filter(|id| served && !id.is_empty()).map_or_else(new_id, str::to_string);
                // In a run that plans, the plan is what the turn is for. It shows as it was
                // said, and becomes a card to approve once the turn has ended well.
                if kind == "plan" && self.settings.plans {
                    self.plan = Some(id.clone());
                }
                vec![change(asks, move |thread| {
                    if !holds(thread, &id) {
                        thread.items.push(Item::Text { id, at: now_ms(), text, ask });
                    }
                    thread.last_active_at = now_ms();
                })]
            }
            "contextCompaction" => vec![compacted()],
            _ => {
                self.follow_browser(item, true);
                let Some(step) = self.step(item) else { return Vec::new() };
                let state = if ended_well(item) { ToolState::Ok } else { ToolState::Error };
                let id = step.id.clone();
                let ran = step.command.is_some().then(|| Effect::Output { step: id.clone(), printed: printed(item) });
                // What any other step did is kept, for when it is opened.
                let detailed = step
                    .command
                    .is_none()
                    .then(|| step_detail(item, &self.cwd))
                    .flatten()
                    .map(|(detail, marks)| Effect::Detail { step: id.clone(), detail, marks });
                let mut effects = vec![change(false, move |thread| {
                    // A step Codex reports only once it is over still gets its row.
                    if !has_step(thread, &step.id) {
                        thread.items.push(step.item(state));
                        return;
                    }
                    for item in &mut thread.items {
                        if let Item::Tool { id, state: was, .. } = item {
                            if *id == step.id {
                                *was = state;
                            }
                        }
                    }
                })];
                effects.extend(ran);
                match item["type"].as_str() {
                    Some("imageView") => {
                        if let Some(file) = item["path"].as_str() {
                            effects.push(Effect::Picture { step: id, shown: Shown::File(PathBuf::from(file)) });
                        }
                    }
                    // A picture Codex made, once it is saved to a file.
                    Some("imageGeneration") => {
                        if let Some(file) = item["savedPath"].as_str().map(str::trim).filter(|file| !file.is_empty()) {
                            effects.push(Effect::Picture { step: id, shown: Shown::File(PathBuf::from(file)) });
                        }
                    }
                    // What another server's tool returned comes with the item, pictures included.
                    Some("mcpToolCall") => {
                        let (images, texts) = pictures::returned(&item["result"]["content"]);
                        // A screenshot the agent gave a file name comes back as a link to the
                        // saved file, without the picture. It shows on the step all the same.
                        let named = images.is_empty()
                            && state == ToolState::Ok
                            && browser::action(&tool_name(item)) == Some("take_screenshot");
                        let said: Vec<String> = if named { texts.iter().map(|text| text.to_string()).collect() } else { Vec::new() };
                        if !images.is_empty() || !said.is_empty() {
                            let images = images.iter().map(|image| image.to_string()).collect();
                            effects.push(Effect::Picture { step: id, shown: Shown::Returned { images, said } });
                        }
                    }
                    _ => {}
                }
                effects.extend(detailed);
                effects
            }
        }
    }

    /// An item as a step in the thread, worded as Claude Code's steps are. `None` for an item that is not one.
    fn step(&mut self, item: &Value) -> Option<Step> {
        let id = item["id"].as_str().filter(|id| !id.is_empty())?.to_string();
        let text = |key: &str| item[key].as_str().unwrap_or_default();
        let command = (item["type"] == "commandExecution").then(|| bare_command(item));
        let (name, summary, page) = match item["type"].as_str()? {
            "commandExecution" => {
                let (name, summary) = command_step(item, &self.cwd);
                (name.to_string(), summary, None)
            }
            "fileChange" => {
                let changed = Changed::from(item, &self.cwd);
                self.changes.insert(id.clone(), changed.detail.clone());
                (changed.name.to_string(), changed.summary, changed.page)
            }
            "mcpToolCall" => {
                let name = tool_name(item);
                // Codex titles its steps on the computer, which are scripts, by what they are for.
                let title = item["arguments"]["title"].as_str().map(str::trim).filter(|title| !title.is_empty() && apps::is_computer(text("server")));
                // A browser's steps say what they did, as they do for Claude Code.
                let summary = match (title, browser::action(&name)) {
                    (Some(title), _) => first_line(title, 140),
                    (None, Some(action)) => browser::summary(action, &item["arguments"], self.browser_at.as_deref()),
                    (None, None) => other_tool(&name),
                };
                (name, summary, None)
            }
            "dynamicToolCall" => (text("tool").to_string(), other_tool(text("tool")), None),
            "webSearch" => {
                let action = &item["action"];
                let asked = |key: &str| action[key].as_str().filter(|said| !said.is_empty());
                match action["type"].as_str() {
                    Some("openPage") | Some("findInPage") if asked("url").is_some() => {
                        ("WebFetch".to_string(), format!("Fetched {}", first_line(asked("url").unwrap_or_default(), WHOLE)), None)
                    }
                    _ => {
                        let first = action["queries"].as_array().and_then(|all| all.first()).and_then(Value::as_str);
                        let query = asked("query").or(first).unwrap_or(text("query"));
                        ("WebSearch".to_string(), format!("Searched the web for {}", first_line(query, 60)), None)
                    }
                }
            }
            "imageView" => ("Read".to_string(), read_step(text("path"), &self.cwd), None),
            "collabAgentToolCall" => {
                let helpers = item["receiverThreadIds"].as_array().map_or(1, Vec::len).max(1);
                let a_helper = if helpers > 1 { format!("{helpers} helpers") } else { "a helper".to_string() };
                let summary = match text("tool") {
                    "spawnAgent" => format!("Started a helper: {}", first_line(text("prompt"), 60)),
                    "sendInput" if !text("prompt").trim().is_empty() => format!("Told {a_helper}: {}", first_line(text("prompt"), 60)),
                    "sendInput" => format!("Wrote to {a_helper}"),
                    "wait" => format!("Waited for {a_helper}"),
                    "closeAgent" => format!("Closed {a_helper}"),
                    "resumeAgent" => format!("Resumed {a_helper}"),
                    _ => return None,
                };
                ("Agent".to_string(), summary, None)
            }
            "imageGeneration" => ("ImageGeneration".to_string(), "Made a picture".to_string(), None),
            _ => return None,
        };
        Some(Step { id, name, summary, page, command })
    }

    /// Codex asks Ruddy for something: nearly always the user's approval.
    fn on_request(&mut self, method: &str, request: &Value, params: &Value) -> Vec<Effect> {
        // A copy that answers a question on the side is allowed nothing.
        if params["threadId"].as_str().is_some_and(|id| self.sides.contains_key(id)) {
            let _ = self.send(&json!({ "id": request, "result": { "decision": "decline" } }));
            return Vec::new();
        }
        let text = |key: &str| params[key].as_str().map(str::trim).filter(|said| !said.is_empty());
        let (title, detail, tool, wanted, always) = match method {
            "item/commandExecution/requestApproval" => {
                let command = bare_command(params);
                // Ruddy's own command, which a thread it leads reaches its team with: let through unasked.
                if crate::team::own_call(&command).is_some() {
                    let _ = self.send(&json!({ "id": request, "result": { "decision": "accept" } }));
                    return Vec::new();
                }
                let rule = Rule::from(params);
                let title = match params["networkApprovalContext"]["host"].as_str() {
                    Some(host) => format!("Codex wants to reach {host}"),
                    None => "Codex wants to run a command".to_string(),
                };
                let detail = match text("reason") {
                    Some(reason) if !command.is_empty() => format!("{command}\n\n{reason}"),
                    Some(reason) => reason.to_string(),
                    None => command,
                };
                let always = match &rule {
                    Some(rule) => Always::InCodex { label: rule.label(), note: rule.note() },
                    None => Always::No,
                };
                (title, detail, "Bash".to_string(), Wanted::Command { always: rule.map(|rule| rule.answer) }, always)
            }
            "item/fileChange/requestApproval" => {
                let files = params["itemId"].as_str().and_then(|item| self.changes.get(item)).cloned().unwrap_or_default();
                let title = if files.lines().count() > 1 { "Codex wants to change files" } else { "Codex wants to change a file" };
                let detail = match (files.is_empty(), text("reason")) {
                    (false, Some(reason)) => format!("{files}\n\n{reason}"),
                    (false, None) => files,
                    (true, reason) => reason.unwrap_or("A change to the project’s files").to_string(),
                };
                (title.to_string(), detail, "Edit".to_string(), Wanted::Change, Always::No)
            }
            "item/permissions/requestApproval" => {
                let permissions = params["permissions"].clone();
                let detail = match text("reason") {
                    Some(reason) => format!("{reason}\n\n{}", access_wanted(&permissions, &self.cwd)),
                    None => access_wanted(&permissions, &self.cwd),
                };
                ("Codex wants more access".to_string(), detail, "Access".to_string(), Wanted::Access { permissions }, Always::No)
            }
            // A step in an app on the computer. Codex asks before each one: each look, click and
            // key. Ruddy asks once for the app, and answers its later steps itself once allowed.
            "mcpServer/elicitation/request"
                if params["_meta"]["codex_approval_kind"] == "mcp_tool_call"
                    && apps::is_computer(text("serverName").unwrap_or_default())
                    && params["_meta"]["tool_params"]["app"].as_str().is_some_and(|app| !app.trim().is_empty()) =>
            {
                let wanted = apps::App::named(params["_meta"]["tool_params"]["app"].as_str().unwrap_or_default());
                let step = params["_meta"]["tool_name"].as_str().unwrap_or_default().to_string();
                if self.apps.iter().any(|allowed| allowed.same(&wanted)) {
                    let _ = self.send(&json!({ "id": request, "result": tool_answer(true) }));
                    let done = Item::Tool {
                        id: new_id(),
                        at: now_ms(),
                        name: "App".into(),
                        summary: apps::step(&step, &wanted.name),
                        state: ToolState::Ok,
                        pictures: Vec::new(),
                        sent_files: None,
                        page: None,
                        app: Some(wanted.name.clone()),
                        run: None,
                        marks: None,
                    };
                    return vec![change(false, move |thread| thread.items.push(done))];
                }
                let tool = format!("mcp__{}__{step}", text("serverName").unwrap_or_default());
                (format!("Codex wants to use {}", wanted.name), apps::first_step(&step), tool, Wanted::App { app: wanted }, Always::App)
            }
            // Where every app is allowed (full control), a step on the computer that names no app,
            // such as listing the apps, goes ahead as well.
            "mcpServer/elicitation/request"
                if params["_meta"]["codex_approval_kind"] == "mcp_tool_call"
                    && apps::is_computer(text("serverName").unwrap_or_default())
                    && self.apps.iter().any(|allowed| allowed.id == apps::EVERY) =>
            {
                let step = params["_meta"]["tool_name"].as_str().unwrap_or_default().to_string();
                let _ = self.send(&json!({ "id": request, "result": tool_answer(true) }));
                let done = Item::Tool {
                    id: new_id(),
                    at: now_ms(),
                    name: "App".into(),
                    summary: apps::first_step(&step),
                    state: ToolState::Ok,
                    pictures: Vec::new(),
                    sent_files: None,
                    page: None,
                    app: None,
                    run: None,
                    marks: None,
                };
                return vec![change(false, move |thread| thread.items.push(done))];
            }
            // Codex asks leave for a tool of another server in the form such a server would
            // use to ask the user something, and says in a note that this is what it is.
            "mcpServer/elicitation/request" if params["_meta"]["codex_approval_kind"] == "mcp_tool_call" => {
                let meta = &params["_meta"];
                let name = format!("mcp__{}__{}", text("serverName").unwrap_or_default(), meta["tool_name"].as_str().unwrap_or_default());
                let ours = self.browser.is_some() && browser::is_ours(&name);
                // The user said "always" to the run's browser earlier in this run: it has its answer.
                if ours && self.browser_allowed {
                    let _ = self.send(&json!({ "id": request, "result": tool_answer(true) }));
                    return Vec::new();
                }
                let input = &meta["tool_params"];
                let (title, detail) = match browser::action(&name) {
                    Some(action) => {
                        let (wants, detail) = browser::approval(action, input, self.browser_at.as_deref());
                        (format!("Codex wants to {wants}"), detail)
                    }
                    None => (format!("Codex wants to use {name}"), String::new()),
                };
                let detail = match (detail.is_empty(), input.is_null()) {
                    (false, _) => detail,
                    (true, false) => first_line(&input.to_string(), 300),
                    (true, true) => text("message").unwrap_or_default().to_string(),
                };
                // "Always" covers the whole browser in this project, and only the browser Ruddy gave.
                (title, detail, name, Wanted::Tool { ours }, if ours { Always::InProject } else { Always::No })
            }
            // Questions for the user: a card to answer. Ones that do not read as questions are
            // answered with no answers, which leaves the agent free to carry on.
            "item/tool/requestUserInput" => {
                let Some((ids, ask)) = questions_of(&params["questions"]) else {
                    let _ = self.send(&json!({ "id": request, "result": { "answers": {} } }));
                    return Vec::new();
                };
                let id = new_id();
                self.pending.insert(id.clone(), Pending { request: request.clone(), wanted: Wanted::Ask(ids) });
                let item = Item::Approval {
                    id,
                    at: now_ms(),
                    title: "Codex asks".to_string(),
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
                return vec![change(true, move |thread| {
                    thread.status = Status::Waiting;
                    thread.items.push(item);
                })];
            }
            "mcpServer/elicitation/request" => {
                let _ = self.send(&json!({ "id": request, "result": tool_answer(false) }));
                return Vec::new();
            }
            _ => {
                let error = json!({ "code": -32601, "message": "Not supported by Ruddy." });
                let _ = self.send(&json!({ "id": request, "error": error }));
                return Vec::new();
            }
        };
        // Codex numbers its requests from nought in every process, so the item gets an id of its own.
        let id = new_id();
        let app = match &wanted {
            Wanted::App { app } => Some(app.name.clone()),
            _ => None,
        };
        self.pending.insert(id.clone(), Pending { request: request.clone(), wanted });
        let (can_always, always_label, always_note) = match always {
            Always::No => (false, None, None),
            Always::InProject | Always::App => (true, None, None),
            Always::InCodex { label, note } => (true, Some(label), Some(note)),
        };
        let item = Item::Approval {
            id,
            at: now_ms(),
            title,
            detail: detail.trim().to_string(),
            tool,
            can_always,
            plan: false,
            always_label,
            always_note,
            note: None,
            app,
            ask: None,
            state: ApprovalState::Pending,
        };
        vec![change(true, move |thread| {
            thread.status = Status::Waiting;
            thread.items.push(item);
        })]
    }

    /// Sends the user's answer to an approval, in the form Codex takes for what was asked.
    /// True if the answer was "always" for the run's browser, which is Ruddy's to keep:
    /// Codex is told yes, now and whenever the browser asks again in this run.
    fn answer(&mut self, approval: &str, answer: Answer) -> Result<bool, String> {
        let pending = self.pending.remove(approval).ok_or("This request was already answered.")?;
        let keeps = matches!((&pending.wanted, answer), (Wanted::Tool { ours: true }, Answer::Always));
        let allowed_app = match (&pending.wanted, answer) {
            (Wanted::App { app }, Answer::Once | Answer::Always) => Some((app.clone(), matches!(answer, Answer::Always))),
            _ => None,
        };
        let result = match (pending.wanted, answer) {
            (Wanted::Command { always: Some(always) }, Answer::Always) => json!({ "decision": always }),
            (Wanted::Command { .. } | Wanted::Change, Answer::Once | Answer::Always) => json!({ "decision": "accept" }),
            // Declined, the agent is told so and carries on with something else.
            (Wanted::Command { .. } | Wanted::Change, Answer::Deny) => json!({ "decision": "decline" }),
            (Wanted::Access { permissions }, Answer::Once | Answer::Always) => {
                json!({ "permissions": permissions, "scope": "turn" })
            }
            (Wanted::Access { .. }, Answer::Deny) => json!({ "permissions": {}, "scope": "turn" }),
            (Wanted::Tool { .. } | Wanted::App { .. }, Answer::Once | Answer::Always) => tool_answer(true),
            // Refused, the step fails, and the agent is told the user said no.
            (Wanted::Tool { .. } | Wanted::App { .. }, Answer::Deny) => tool_answer(false),
            // Questions skipped, or allowed without answers: the agent gets none, and goes on.
            (Wanted::Ask(_), _) => json!({ "answers": {} }),
        };
        self.send(&json!({ "id": pending.request, "result": result }))?;
        self.browser_allowed |= keeps;
        if let Some((app, always)) = allowed_app {
            if !self.apps.iter().any(|one| one.same(&app)) {
                self.apps.push(app.clone());
            }
            // Other steps in the same app that asked meanwhile go ahead with it.
            let mut also: Vec<String> = self
                .pending
                .iter()
                .filter(|(_, other)| matches!(&other.wanted, Wanted::App { app: wanted } if wanted.same(&app)))
                .map(|(id, _)| id.clone())
                .collect();
            also.retain(|id| match self.pending.remove(id) {
                Some(other) => self.send(&json!({ "id": other.request, "result": tool_answer(true) })).is_ok(),
                None => false,
            });
            self.kept_app = Some((app, always, also));
        }
        Ok(keeps)
    }

    /// Sends the user's answers to Codex's questions, one per question in order.
    fn answer_questions(&mut self, approval: &str, answers: &[String]) -> Result<(), String> {
        let Some(Pending { wanted: Wanted::Ask(ids), .. }) = self.pending.get(approval) else {
            return Err("These questions were already answered.".into());
        };
        if ids.len() != answers.len() || answers.iter().any(|answer| answer.trim().is_empty()) {
            return Err("Answer every question first.".into());
        }
        let said = questions_answer(ids, answers);
        let pending = self.pending.remove(approval).ok_or("These questions were already answered.")?;
        self.send(&json!({ "id": pending.request, "result": said }))
    }
}

/// Codex's questions as a card asks them, with Codex's id for each. None when there are none, when
/// one has no words, or when one is secret: what the user types on a card stays in the thread.
fn questions_of(asked: &Value) -> Option<(Vec<String>, Ask)> {
    let asked = asked.as_array().filter(|all| !all.is_empty())?;
    let mut ids = Vec::new();
    let mut questions = Vec::new();
    for one in asked {
        let id = one["id"].as_str().map(str::trim).filter(|id| !id.is_empty())?;
        let question = one["question"].as_str().map(str::trim).filter(|said| !said.is_empty())?;
        if one["isSecret"] == true {
            return None;
        }
        let options = one["options"]
            .as_array()
            .map(|all| {
                all.iter()
                    .filter_map(|option| {
                        let label = option["label"].as_str().map(str::trim).filter(|label| !label.is_empty())?;
                        let description = option["description"].as_str().unwrap_or_default().trim().to_string();
                        Some(Choice { label: label.to_string(), description, preview: None })
                    })
                    .collect()
            })
            .unwrap_or_default();
        ids.push(id.to_string());
        questions.push(Question {
            question: question.to_string(),
            header: one["header"].as_str().unwrap_or_default().trim().to_string(),
            multi_select: false,
            options,
        });
    }
    Some((ids, Ask { questions, answers: Vec::new() }))
}

/// What Codex says in a message or a plan, and the questions it asks in it, if any.
fn said_in(item: &Value) -> (String, Option<Ask>) {
    let text = item["text"].as_str().unwrap_or_default().trim().to_string();
    let ask = (item["type"] == "agentMessage").then(|| asked_in_passing(item)).flatten();
    match &ask {
        Some(ask) if text.is_empty() => (in_words(ask), Some(ask.clone())),
        _ => (text, ask),
    }
}

/// The questions of a message Codex sent with `request_user_input_async`: it goes on without the
/// answer, and takes it as the user's next message. None when any of them has no words: the
/// message's own text, which has them all, is shown then.
fn asked_in_passing(item: &Value) -> Option<Ask> {
    if item["delivery"].as_str().is_some_and(|delivery| delivery != "async") {
        return None;
    }
    let asked = item["questions"].as_array().filter(|all| !all.is_empty())?;
    let words = |said: &Value| said.as_str().map(str::trim).filter(|said| !said.is_empty()).map(str::to_string);
    let questions = asked
        .iter()
        .map(|one| {
            let options = one["options"].as_array().into_iter().flatten().filter_map(words);
            Some(Question {
                question: words(&one["title"])?,
                options: options.map(|label| Choice { label, ..Default::default() }).collect(),
                ..Default::default()
            })
        })
        .collect::<Option<Vec<_>>>()?;
    Some(Ask { questions, answers: Vec::new() })
}

/// Questions as Codex writes them out: each with its options listed under it.
fn in_words(ask: &Ask) -> String {
    let one = |question: &Question| {
        let options = question.options.iter().map(|option| format!("\n- {}", option.label));
        format!("{}{}", question.question, options.collect::<String>())
    };
    ask.questions.iter().map(one).collect::<Vec<_>>().join("\n\n")
}

/// The answers to Codex's questions, in the form Codex takes them (`ToolRequestUserInputResponse`).
fn questions_answer(ids: &[String], answers: &[String]) -> Value {
    let said: serde_json::Map<String, Value> = ids.iter().zip(answers).map(|(id, answer)| (id.clone(), json!({ "answers": [answer] }))).collect();
    json!({ "answers": said })
}

/// The steps of a turn's plan as Codex keeps it.
fn plan_steps(plan: &Value) -> Vec<Todo> {
    plan.as_array()
        .into_iter()
        .flatten()
        .filter_map(|step| {
            let title = step["step"].as_str().map(str::trim).filter(|title| !title.is_empty())?;
            let status = match step["status"].as_str()? {
                "completed" => TodoState::Done,
                "inProgress" => TodoState::InProgress,
                "pending" => TodoState::Pending,
                _ => return None,
            };
            Some(Todo { title: title.to_string(), status })
        })
        .collect()
}

/// What a warning, a settings warning or a notice of something going away says, in a line or two.
fn warning(params: &Value) -> Option<String> {
    let said = |key: &str| params[key].as_str().map(str::trim).filter(|said| !said.is_empty());
    let first = said("message").or_else(|| said("summary"))?;
    Some(match said("details") {
        Some(details) => format!("{} {}", first_line(first, 240), first_line(details, 240)),
        None => first_line(first, 240),
    })
}

/// A tool of another server, named as Claude Code names them, so both agents' steps read alike.
fn tool_name(item: &Value) -> String {
    let text = |key: &str| item[key].as_str().unwrap_or_default();
    format!("mcp__{}__{}", text("server"), text("tool"))
}

/// The answer to Codex asking leave for a tool of another server, which is also how such a
/// server's own question to the user is turned down.
fn tool_answer(allowed: bool) -> Value {
    if allowed {
        json!({ "action": "accept", "content": {}, "_meta": null })
    } else {
        json!({ "action": "decline", "content": null, "_meta": null })
    }
}

/// What a step that read a file says. The browser answers some steps with a file it wrote,
/// which the agent then reads: that one is named for what it holds.
fn read_step(file: &str, cwd: &str) -> String {
    browser::wrote(file).map_or_else(|| format!("Read {}", relative(file, cwd)), str::to_string)
}

/// A step, before it is an item in the thread.
struct Step {
    id: String,
    name: String,
    summary: String,
    page: Option<Page>,
    /// What a command step runs.
    command: Option<String>,
}

impl Step {
    fn item(&self, state: ToolState) -> Item {
        Item::Tool {
            id: self.id.clone(),
            at: now_ms(),
            name: self.name.clone(),
            summary: self.summary.clone(),
            state,
            pictures: Vec::new(),
            sent_files: None,
            page: self.page.clone(),
            app: None,
            run: self.command.as_deref().map(Ran::new),
            marks: None,
        }
    }
}

/// How many of a thread's latest turns a run opened on Codex's server looks at.
const CATCH_UP: u32 = 10;

/// A message in a turn on Codex's server: its item id, the client's id for it, what it says.
struct Said {
    id: String,
    client: Option<String>,
    text: String,
}

/// A turn on Codex's server, as the thread would show it.
struct Outside {
    turn: String,
    started: u64,
    messages: Vec<Said>,
    /// What the agent said and the steps it took, in order.
    steps: Vec<Item>,
}

/// Adds the turns that came from outside Ruddy: ones with a message from a client that is not
/// Ruddy, begun since Ruddy last had the thread, and not brought in before. A turn of Ruddy's
/// carries the ids of Ruddy's messages; one Codex began itself carries no message.
fn bring_in(thread: &mut Thread, outside: Vec<Outside>, device: &str, running: Option<&str>) {
    let mut kept = thread.phone.take().unwrap_or_default();
    let since = if kept.seen > 0 { kept.seen } else { thread.last_active_at };
    let ours: std::collections::HashSet<String> =
        thread.items.iter().filter_map(|item| if let Item::User { id, .. } = item { Some(id.clone()) } else { None }).collect();
    let mut added = false;
    let mut noticed = false;
    for turn in outside {
        let from = |ruddy: bool| turn.messages.iter().any(|said| said.client.as_deref().is_some_and(|client| ours.contains(client) == ruddy));
        if !from(false) || from(true) || kept.turns.contains(&turn.turn) || turn.started + 2000 < since {
            continue;
        }
        // The line goes above turns that were over before Ruddy saw them. One still under way is
        // followed live from here, as when the phone has just begun it.
        if !noticed && running != Some(turn.turn.as_str()) {
            thread.notice(AWAY);
            noticed = true;
        }
        added = true;
        kept.took(&turn.turn);
        for said in turn.messages.into_iter().filter(|said| !said.id.is_empty()) {
            if !holds(thread, &said.id) {
                thread.items.push(outside_message(said.id, turn.started, said.text, device.to_string(), Some(turn.turn.clone())));
            }
        }
        for step in turn.steps {
            if !holds(thread, item_id(&step)) {
                thread.items.push(step);
            }
        }
    }
    if running.is_some() && matches!(thread.status, Status::Idle | Status::Failed) {
        thread.status = Status::Working;
    }
    if added {
        thread.last_active_at = now_ms();
    }
    if added || running.is_some() {
        crate::threads::bring_back(thread);
    }
    kept.seen = now_ms();
    thread.phone = Some(kept);
}

/// The line above turns brought in from Codex's server.
const AWAY: &str = "While Ruddy was away";

/// A message the user sent from their phone.
fn outside_message(id: String, at: u64, text: String, device: String, turn_id: Option<String>) -> Item {
    Item::User {
        id,
        at,
        text,
        attachments: Vec::new(),
        follow_up: None,
        steered: false,
        after: None,
        turn_id,
        lead: None,
        by: Some("phone".into()),
        device: Some(device),
        about: Vec::new(),
        team_note: Vec::new(),
        team_shown: Vec::new(),
    }
}

/// What a message to Codex says, in words. A picture in it is named.
fn user_text(item: &Value) -> String {
    let parts: Vec<String> = item["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|part| match part["type"].as_str() {
            Some("text") => part["text"].as_str().map(str::to_string),
            Some("image" | "localImage") => Some("[picture]".to_string()),
            _ => None,
        })
        .collect();
    parts.join("\n").trim().to_string()
}

fn item_id(item: &Item) -> &str {
    match item {
        Item::User { id, .. } | Item::Text { id, .. } | Item::Tool { id, .. } | Item::Thought { id, .. } => id,
        _ => "",
    }
}

/// The thread has an item under this id already.
/// Puts what the agent says in the thread: in the item that shows it, or a new one.
fn show_words(thread: &mut Thread, id: String, words: String, asks: Option<Ask>) {
    let known = thread.items.iter_mut().find_map(|item| match item {
        Item::Text { id: mine, text, ask, .. } if *mine == id => Some((text, ask)),
        _ => None,
    });
    match known {
        Some((text, ask)) => (*text, *ask) = (words, asks),
        None => thread.items.push(Item::Text { id, at: now_ms(), text: words, ask: asks }),
    }
}

fn holds(thread: &Thread, id: &str) -> bool {
    !id.is_empty() && thread.items.iter().any(|item| item_id(item) == id)
}

/// A sandbox as a turn names it, from the name a thread is opened with.
fn sandbox_policy(sandbox: &str) -> Value {
    match sandbox {
        "read-only" => json!({ "type": "readOnly" }),
        "workspace-write" => json!({ "type": "workspaceWrite" }),
        _ => json!({ "type": "dangerFullAccess" }),
    }
}

fn has_step(thread: &Thread, step: &str) -> bool {
    thread.items.iter().any(|item| matches!(item, Item::Tool { id, .. } if id == step))
}

/// The agent has these messages: one that was waiting takes its place in the thread.
fn read(messages: Vec<String>) -> Effect {
    change(true, move |thread| {
        for message in &messages {
            thread.mark_read(message);
        }
    })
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

/// Makes a card to approve of the plan the agent ended its turn on, where the plan stands
/// in the thread. False if the plan is not there.
fn present(thread: &mut Thread, plan: &str) -> bool {
    for item in &mut thread.items {
        if let Item::Text { id, at, text, .. } = item {
            if id == plan {
                *item = Item::Approval {
                    id: std::mem::take(id),
                    at: *at,
                    tool: "Plan".into(),
                    title: "Codex has a plan".into(),
                    detail: std::mem::take(text),
                    can_always: false,
                    plan: true,
                    always_label: None,
                    always_note: None,
                    note: Some(CARRIES_OUT_NOTE.into()),
                    app: None,
                    ask: None,
                    state: ApprovalState::Pending,
                };
                return true;
            }
        }
    }
    false
}

/// The plan the thread waits on, which stops waiting. With `approval`, only if that is its card.
fn take_plan(thread_id: &str, approval: Option<&str>) -> Option<Planned> {
    let mut plans = PLANS.lock().unwrap();
    let wanted = plans.get(thread_id).is_some_and(|planned| approval.is_none_or(|id| planned.approval == id));
    wanted.then(|| plans.remove(thread_id)).flatten()
}

/// Whether the thread waits on a plan of Codex's. It has no run then: a message for it starts
/// the next turn.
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

/// The user's answer to a plan. Approved, a run carries the thread on, out of plan mode, and
/// tells the agent to carry the plan out. Otherwise nothing is said to Codex: the thread is
/// ready for what the user wants changed.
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
    // The agent's steps follow the card, in the turn the plan was made in. What Ruddy says
    // to Codex here is not something the user wrote, so it is no message in the thread.
    let args = StartArgs {
        thread_id: thread_id.to_string(),
        cwd: planned.cwd,
        messages: vec![Message { id: new_id(), text: CARRY_OUT.into(), attachments: Vec::new() }],
        resume: Some(planned.codex_thread),
        fork: false,
        fork_at: None,
        options: RunOptions { mode: Some(CARRIES_OUT.into()), ..planned.options },
    };
    if let Err(err) = start(app, args) {
        update_thread(app, thread_id, true, |thread| {
            thread.status = Status::Failed;
            thread.notice(err);
        });
    }
    between.over(app);
}

/// How a command Codex ran ended: all it printed, its code, how long it took.
fn printed(item: &Value) -> outputs::Printed {
    outputs::Printed {
        output: item["aggregatedOutput"].as_str().unwrap_or_default().to_string(),
        code: item["exitCode"].as_i64().and_then(|code| i32::try_from(code).ok()),
        ms: item["durationMs"].as_u64(),
        stopped: false,
    }
}

/// Whether an item that is over did what it set out to do.
fn ended_well(item: &Value) -> bool {
    let status = item["status"].as_str().unwrap_or("completed");
    if status != "completed" {
        return false;
    }
    match item["type"].as_str() {
        // A command that ran and reported a failure did not do it either.
        Some("commandExecution") => item["exitCode"].as_i64().is_none_or(|code| code == 0),
        Some("mcpToolCall") => item["error"].is_null() && item["result"]["isError"] != true,
        Some("dynamicToolCall") => item["success"] != false,
        _ => true,
    }
}

/// What a step that is over did, to show when it is opened: what a file change changed, what
/// a tool returned, what a search found, what a helper was told and how it is doing.
fn step_detail(item: &Value, cwd: &str) -> Option<(details::Detail, Option<Marks>)> {
    let text = |key: &str| item[key].as_str().map(str::trim).filter(|said| !said.is_empty());
    let said = match item["type"].as_str()? {
        "fileChange" => {
            let files = item["changes"].as_array()?;
            let mut paths = Vec::new();
            let mut whole = String::new();
            for file in files {
                paths.push(relative(file["path"].as_str().unwrap_or_default(), cwd));
                let diff = file["diff"].as_str().unwrap_or_default();
                // A new or deleted file comes as its whole text; an edit as a diff.
                let sign = match file["kind"]["type"].as_str() {
                    Some("add") => Some('+'),
                    Some("delete") => Some('-'),
                    _ => None,
                };
                match sign.filter(|_| !diff.lines().any(|line| line.starts_with("@@ "))) {
                    Some(sign) => {
                        let count = diff.lines().count();
                        whole.push_str(&if sign == '+' { format!("@@ -0,0 +1,{count} @@\n") } else { format!("@@ -1,{count} +0,0 @@\n") });
                        for line in diff.lines() {
                            whole.push(sign);
                            whole.push_str(line);
                            whole.push('\n');
                        }
                    }
                    None => {
                        whole.push_str(diff);
                        if !diff.ends_with('\n') {
                            whole.push('\n');
                        }
                    }
                }
            }
            return details::unified_diff(&paths.join(", "), &whole, cwd);
        }
        "mcpToolCall" => match item["error"]["message"].as_str().or(item["error"].as_str()) {
            Some(error) => error.to_string(),
            None => {
                let (_, texts) = pictures::returned(&item["result"]["content"]);
                let texts = texts.join("\n\n");
                let structured = &item["result"]["structuredContent"];
                if texts.trim().is_empty() && !structured.is_null() {
                    serde_json::to_string_pretty(structured).unwrap_or_default()
                } else {
                    texts
                }
            }
        },
        "dynamicToolCall" => item["contentItems"]
            .as_array()?
            .iter()
            .filter_map(|part| part["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n\n"),
        "webSearch" => {
            let found: Vec<String> = item["results"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|result| {
                    let field = |key: &str| result[key].as_str().map(str::trim).filter(|said| !said.is_empty());
                    match (field("title"), field("url")) {
                        (Some(title), Some(url)) => Some(format!("{title}\n{url}")),
                        (title, url) => title.or(url).map(str::to_string),
                    }
                })
                .collect();
            if !found.is_empty() {
                found.join("\n\n")
            } else {
                let action = &item["action"];
                let asked = |key: &str| action[key].as_str().map(str::trim).filter(|said| !said.is_empty());
                let queries: Vec<&str> = action["queries"].as_array().into_iter().flatten().filter_map(Value::as_str).filter(|query| !query.trim().is_empty()).collect();
                match action["type"].as_str() {
                    Some("openPage" | "findInPage") if asked("url").is_some() => [asked("url"), asked("pattern")].into_iter().flatten().collect::<Vec<_>>().join("\n"),
                    _ if !queries.is_empty() => queries.join("\n"),
                    _ => asked("query").or(text("query")).unwrap_or_default().to_string(),
                }
            }
        }
        "collabAgentToolCall" => {
            let states = item["agentsStates"].as_object();
            // The helpers it was for first, in their order, then any other the states name.
            let mut helpers: Vec<&str> = item["receiverThreadIds"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
            for helper in states.into_iter().flat_map(|states| states.keys()) {
                if !helpers.contains(&helper.as_str()) {
                    helpers.push(helper);
                }
            }
            let mut parts: Vec<String> = text("prompt").map(str::to_string).into_iter().collect();
            let many = helpers.len() > 1;
            for (n, helper) in helpers.iter().enumerate() {
                let Some(state) = states.and_then(|states| states.get(*helper)) else { continue };
                let status = match state["status"].as_str().unwrap_or_default() {
                    "pendingInit" => "Starting",
                    "running" => "Working",
                    "interrupted" => "Stopped",
                    "completed" => "Done",
                    "errored" => "Failed",
                    "shutdown" => "Closed",
                    "notFound" => "Not found",
                    other => other,
                };
                let head = if many { format!("Helper {} · {status}", n + 1) } else { status.to_string() };
                match state["message"].as_str().map(str::trim).filter(|said| !said.is_empty()) {
                    Some(message) => parts.push(format!("{head}\n{message}")),
                    None => parts.push(head),
                }
            }
            parts.join("\n\n")
        }
        _ => return None,
    };
    details::text(&said).map(|detail| (detail, None))
}

/// A tool Ruddy has no words of its own for.
fn other_tool(name: &str) -> String {
    if name.to_ascii_lowercase().contains("screenshot") {
        "Took a screenshot".to_string()
    } else {
        format!("Used {name}")
    }
}

/// The command the agent asked for, without the shell Codex runs it in:
/// `mkdir out` for `/bin/zsh -lc 'mkdir out'`.
fn bare_command(item: &Value) -> String {
    let whole = item["command"].as_str().unwrap_or_default();
    let actions: Vec<&str> = item["commandActions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|action| action["command"].as_str())
        .collect();
    match actions.as_slice() {
        // Codex names the parts of a pipeline one by one; a single part is the whole command.
        [only] if !only.is_empty() => only.to_string(),
        _ => unwrap_shell(whole),
    }
}

fn unwrap_shell(command: &str) -> String {
    if let Some(script) = unwrap_powershell(command) {
        return script;
    }
    for flag in [" -lc ", " -c "] {
        if let Some((shell, script)) = command.split_once(flag) {
            if shell.ends_with("sh") && !shell.contains(' ') {
                let script = script.trim();
                let quoted = |mark: char| script.len() >= 2 && script.starts_with(mark) && script.ends_with(mark);
                return if quoted('\'') {
                    script[1..script.len() - 1].replace("'\\''", "'")
                } else if quoted('"') {
                    script[1..script.len() - 1].replace("\\\"", "\"")
                } else {
                    script.to_string()
                };
            }
        }
    }
    command.to_string()
}

/// The script in a PowerShell command line, as Codex runs commands on Windows:
/// `"C:\\…\\pwsh.exe" -NoProfile -Command "<script>"`. None for anything else.
fn unwrap_powershell(command: &str) -> Option<String> {
    let command = command.trim();
    let (program, rest) = match command.strip_prefix('"') {
        Some(quoted) => quoted.split_once('"')?,
        None => command.split_once(' ')?,
    };
    let name = program.rsplit(['\\', '/']).next()?.to_ascii_lowercase();
    if !matches!(name.as_str(), "pwsh" | "pwsh.exe" | "powershell" | "powershell.exe") {
        return None;
    }
    let mut rest = rest.trim_start();
    loop {
        let (flag, after) = rest.split_once(' ').unwrap_or((rest, ""));
        match flag.to_ascii_lowercase().as_str() {
            "-noprofile" | "-nologo" | "-noninteractive" => rest = after.trim_start(),
            "-executionpolicy" => rest = after.trim_start().split_once(' ').map_or("", |(_, more)| more).trim_start(),
            "-command" | "-c" => {
                let script = after.trim();
                let quoted = script.len() >= 2 && script.starts_with('"') && script.ends_with('"');
                return Some(if quoted { script[1..script.len() - 1].replace("\\\"", "\"") } else { script.to_string() });
            }
            _ => return None,
        }
    }
}

/// A command as a step: the tool it stands for, and what the step says.
fn command_step(item: &Value, cwd: &str) -> (&'static str, String) {
    if let Some([only]) = item["commandActions"].as_array().map(Vec::as_slice) {
        let said = |key: &str| only[key].as_str().filter(|said| !said.is_empty());
        match only["type"].as_str() {
            Some("read") => {
                if let Some(file) = said("path").or(said("name")) {
                    return ("Read", read_step(file, cwd));
                }
            }
            Some("search") => {
                if let Some(query) = said("query") {
                    return ("Grep", format!("Searched for {}", first_line(query, WHOLE)));
                }
            }
            _ => {}
        }
    }
    ("Bash", format!("Ran {}", first_line(&crate::team::short(&bare_command(item)), WHOLE)))
}

/// What a file change changes, in the words of a step and of an approval.
struct Changed {
    name: &'static str,
    summary: String,
    /// One line for each file: its path, and the lines added and removed.
    detail: String,
    page: Option<Page>,
}

impl Changed {
    fn from(item: &Value, cwd: &str) -> Self {
        let files: Vec<(&str, &str, usize, usize)> = item["changes"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|file| {
                let kind = file["kind"]["type"].as_str().unwrap_or("update");
                let diff = file["diff"].as_str().unwrap_or_default();
                // A new or deleted file comes as its whole text; an edit as a diff.
                let (added, removed) = match kind {
                    "add" => (diff.lines().count(), 0),
                    "delete" => (0, diff.lines().count()),
                    _ => (
                        diff.lines().filter(|line| line.starts_with('+') && !line.starts_with("+++")).count(),
                        diff.lines().filter(|line| line.starts_with('-') && !line.starts_with("---")).count(),
                    ),
                };
                (file["path"].as_str().unwrap_or_default(), kind, added, removed)
            })
            .collect();
        let detail = files
            .iter()
            .map(|(path, _, added, removed)| format!("{}   +{added} −{removed}", relative(path, cwd)))
            .collect::<Vec<_>>()
            .join("\n");
        let all = |kind: &str| !files.is_empty() && files.iter().all(|file| file.1 == kind);
        let verb = if all("add") { "Wrote" } else if all("delete") { "Deleted" } else { "Edited" };
        let summary = match files.as_slice() {
            [] => format!("{verb} files"),
            [(path, ..)] => format!("{verb} {}", relative(path, cwd)),
            [(path, ..), rest @ ..] => format!("{verb} {} and {} more", relative(path, cwd), rest.len()),
        };
        let page = match files.as_slice() {
            [(path, kind, ..)] if *kind != "delete" && pane::is_page_file(path) => {
                Some(Page::File { path: Path::new(cwd).join(path).to_string_lossy().into_owned() })
            }
            _ => None,
        };
        Self { name: if all("add") { "Write" } else { "Edit" }, summary, detail, page }
    }
}

/// The rule Codex offers to keep with a command's approval: commands that
/// start the same way stop asking. Codex keeps it in its own rules, for every
/// project, so the thread says so.
struct Rule {
    /// How the commands it covers start, e.g. `npm run build`.
    start: String,
    /// The answer that saves it, as Codex spelled it.
    answer: Value,
}

impl Rule {
    fn from(params: &Value) -> Option<Self> {
        let words = |list: &Value| -> Option<String> {
            let words: Vec<&str> = list.as_array()?.iter().filter_map(Value::as_str).collect();
            (!words.is_empty()).then(|| words.join(" "))
        };
        // Codex lists the answers it will take. Only a rule on that list can be saved.
        let offered = params["availableDecisions"].as_array().map(|answers| {
            answers.iter().find(|answer| answer["acceptWithExecpolicyAmendment"].is_object()).cloned()
        });
        match offered {
            Some(Some(answer)) => {
                let start = words(&answer["acceptWithExecpolicyAmendment"]["execpolicy_amendment"])?;
                Some(Self { start, answer })
            }
            Some(None) => None,
            // An older Codex does not list them, and takes the rule it proposed.
            None => {
                let proposed = &params["proposedExecpolicyAmendment"];
                let start = words(proposed)?;
                Some(Self {
                    start,
                    answer: json!({ "acceptWithExecpolicyAmendment": { "execpolicy_amendment": proposed } }),
                })
            }
        }
    }

    fn label(&self) -> String {
        format!("Always allow {}", first_line(&self.start, 48))
    }

    fn note(&self) -> String {
        format!(
            "Always is kept in Codex’s own rules, not in this project: commands that start with `{}` stop asking \
             wherever you use Codex, your terminal included.",
            first_line(&self.start, 80)
        )
    }
}

/// What extra access Codex asked for, one thing to a line.
fn access_wanted(permissions: &Value, cwd: &str) -> String {
    let mut lines = Vec::new();
    if permissions["network"]["enabled"] == true {
        lines.push("Use the network".to_string());
    }
    for (key, verb) in [("write", "Change"), ("read", "Read")] {
        for path in permissions["fileSystem"][key].as_array().into_iter().flatten().filter_map(Value::as_str) {
            lines.push(format!("{verb} {}", relative(path, cwd)));
        }
    }
    for entry in permissions["fileSystem"]["entries"].as_array().into_iter().flatten() {
        let verb = if entry["access"] == "write" { "Change" } else { "Read" };
        if let Some(path) = entry["path"].as_str() {
            lines.push(format!("{verb} {}", relative(path, cwd)));
        }
    }
    if lines.is_empty() {
        first_line(&permissions.to_string(), 300)
    } else {
        lines.join("\n")
    }
}

/// Codex refuses to resume a thread it has archived, and says how to bring it back.
fn is_archived(error: &str) -> bool {
    let said = error.to_lowercase();
    said.contains("archived") || said.contains("unarchive")
}

/// Whether the thread runs on Codex. A thread stays on the agent it was started with.
pub fn runs<R: Runtime>(app: &AppHandle<R>, thread_id: &str) -> bool {
    let state = app.state::<AppState>();
    let store = state.store.lock().unwrap();
    store.data.threads.iter().any(|thread| thread.id == thread_id && thread.agent == "codex")
}

/// Whether the thread has a run going on Codex.
/// For tests: the thread's run is on Codex's server.
#[cfg(test)]
pub(crate) fn on_server(thread_id: &str) -> bool {
    RUNS.lock().unwrap().get(thread_id).is_some_and(|run| run.served.is_some())
}

pub fn has_run(thread_id: &str) -> bool {
    RUNS.lock().unwrap().contains_key(thread_id)
}

pub fn start<R: Runtime>(app: &AppHandle<R>, args: StartArgs) -> Result<(), String> {
    // The tests give some projects a stand-in, so they need no Codex and spend nothing.
    #[cfg(test)]
    if let Some(stand_in) = tests::stand_in_for(&args.cwd) {
        return start_with(app, args, &stand_in);
    }
    let bin = agents::find_bin("codex").ok_or("Codex is not installed.")?;
    start_with(app, args, &bin)
}

/// Starts a run with the Codex at `bin`.
fn start_with<R: Runtime>(app: &AppHandle<R>, args: StartArgs, bin: &Path) -> Result<(), String> {
    // RUDDY_CODEX_MODEL sets the model for runs that did not pick one, e.g. a cheaper one while testing.
    let fallback_model = std::env::var("RUDDY_CODEX_MODEL").ok().filter(|model| !model.is_empty());
    start_as(app, args, bin, fallback_model, None)
}

/// As `start_with`. With `op`, the run sets, carries on or clears the thread's goal in place
/// of a first turn; a first message that is a goal command does the same.
fn start_as<R: Runtime>(
    app: &AppHandle<R>,
    args: StartArgs,
    bin: &Path,
    fallback_model: Option<String>,
    op: Option<GoalOp>,
) -> Result<(), String> {
    let settings = Settings::from(&args.options, fallback_model)?;
    let goal_first = op.or_else(|| match args.messages.as_slice() {
        [only] if only.attachments.is_empty() => goal_command(&only.text),
        _ => None,
    });
    // A goal Ruddy holds as paused: Codex is told so before the thread is opened. Where the
    // user had Codex compact is looked up for the model the run asks for, or the thread's.
    let (held, saved_compact) = {
        let state = app.state::<AppState>();
        let store = state.store.lock().unwrap();
        let thread = store.data.threads.iter().find(|thread| thread.id == args.thread_id);
        let held = thread.and_then(|thread| thread.goal.as_ref()).is_some_and(|goal| goal.state == GoalState::Paused);
        let model = settings.model.clone().or_else(|| thread.and_then(|thread| thread.model.clone()));
        (held, model.and_then(|model| store.data.codex_auto_compact.get(&model).copied()))
    };
    let config_compact = crate::context::codex_config_compact_limit();
    let own_first = if goal_first.is_none() { own_of(&args.messages) } else { None };
    let first = Prepared::from(&args.messages)?;
    let resume = args.resume.clone();
    let opening = match args.resume {
        Some(thread) if args.fork => Opening::Fork(thread, args.fork_at.clone()),
        Some(thread) => Opening::Resume(thread),
        None => Opening::New,
    };

    let allowed = apps::allowed(app, &args.thread_id);
    // With the phone on, a run that waits on Codex's server takes the messages itself.
    if phone::serving() && !args.fork {
        let mut runs = RUNS.lock().unwrap();
        let waiting = runs.get_mut(&args.thread_id).filter(|run| run.idle_on_server() && run.codex_thread == resume);
        if let Some(run) = waiting {
            run.apps = allowed;
            run.pause_first = false;
            run.take_up(settings, args.options, goal_first, own_first, first);
            return Ok(());
        }
    }

    // With the phone on, the run talks to Codex's shared server, where the phone reaches the
    // thread too. A server that cannot be reached leaves the run to a process of its own.
    let served = connect_to_worker_server();
    let (child, input, output, errors, served): (Option<Child>, Box<dyn Write + Send>, Box<dyn Read + Send>, JoinHandle<String>, _) =
        match served {
            Some((to, from)) => {
                (None, Box::new(phone::ws::Lines::new(to.clone())), Box::new(from), thread::spawn(String::new), Some(to))
            }
            None => {
                let mut child = crate::sys::command(bin)
                    .arg("app-server")
                    .current_dir(&args.cwd)
                    .env("PATH", agents::child_path())
                    .stdin(Stdio::piped())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::piped())
                    .spawn()
                    .map_err(|err| format!("Could not start Codex: {err}"))?;
                crate::strays::started(&child, bin.as_os_str());
                let (Some(stdin), Some(stdout), Some(mut stderr)) = (child.stdin.take(), child.stdout.take(), child.stderr.take())
                else {
                    let _ = child.kill();
                    return Err("Could not connect to Codex.".into());
                };
                let errors = thread::spawn(move || {
                    let mut text = String::new();
                    let _ = stderr.read_to_string(&mut text);
                    text
                });
                (Some(child), Box::new(stdin), Box::new(stdout), errors, None)
            }
        };

    let mut run = Run::new(child, input, &args.cwd, settings, opening, first, args.options);
    run.saved_compact = saved_compact;
    run.config_compact = config_compact;
    run.served = served;
    run.apps = allowed;
    run.pause_first = held && goal_first.is_none();
    run.goal_first = goal_first;
    run.own_first = own_first;
    let serial = run.serial;
    // A run of this thread whose turn is over may still be on its way out. It
    // makes room, and is left a moment to finish what it was writing down.
    // The run gets its browser and its place in the list in one go: a run that is
    // ending removes the browser's folder, which this run uses too, while it is listed.
    let before = {
        let mut runs = RUNS.lock().unwrap();
        // In a mode that never asks, the browser's steps do not ask either. Codex 0.171.0 would
        // not have asked there whatever the browser's settings said. They say so all the same.
        let asks = run.settings.policy != "never";
        run.give(app.state::<AppState>().browser.for_codex(&args.thread_id, &args.cwd, asks));
        run.codex_cua = apps::codex_computer_use().ready;
        run.hello();
        runs.insert(args.thread_id.clone(), run)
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

    let app = app.clone();
    thread::spawn(move || read_messages(app, args.thread_id, serial, args.cwd, output, errors));
    Ok(())
}

/// Attaches a run to one of Ruddy's threads that began working on Codex's server without Ruddy:
/// by the phone, or while Ruddy was closed. The run opens the thread as it is, brings in what was
/// done there, follows a turn that is under way, and then waits on the server.
pub fn attach<R: Runtime>(app: &AppHandle<R>, codex_thread: &str) {
    if !phone::codex_on() {
        return;
    }
    let found = {
        let state = app.state::<AppState>();
        let store = state.store.lock().unwrap();
        store
            .data
            .threads
            .iter()
            .find(|thread| thread.agent == "codex" && !thread.marks.archived && thread.session_id.as_deref() == Some(codex_thread))
            .and_then(|thread| {
                let project = store.data.projects.iter().find(|project| project.id == thread.project_id)?;
                Some((thread.id.clone(), project.path.clone()))
            })
    };
    let Some((thread_id, cwd)) = found else { return };
    if has_run(&thread_id) {
        return;
    }
    let Some((to, from)) = phone::socket().and_then(|socket| phone::ws::connect(&socket).ok()) else { return };
    let Ok(settings) = Settings::from(&RunOptions::default(), None) else { return };
    let nothing = Prepared { ids: Vec::new(), input: Vec::new() };
    let opening = Opening::Resume(codex_thread.to_string());
    let mut run = Run::new(None, Box::new(phone::ws::Lines::new(to.clone())), &cwd, settings, opening, nothing, RunOptions::default());
    run.first = None;
    run.watching = true;
    // What the thread runs with is not known here: Ruddy's next turn says it.
    run.restate = true;
    run.served = Some(to);
    run.apps = apps::allowed(app, &thread_id);
    let serial = run.serial;
    {
        let mut runs = RUNS.lock().unwrap();
        // A run started meanwhile has the thread.
        if runs.contains_key(&thread_id) {
            run.kill();
            return;
        }
        run.hello();
        runs.insert(thread_id.clone(), run);
    }
    let app = app.clone();
    thread::spawn(move || read_messages(app, thread_id, serial, cwd, Box::new(from), thread::spawn(String::new)));
}

/// The phone was turned off for Codex: runs that wait on its server between turns go. One at
/// work goes once its turn is over.
pub fn leave_server() {
    for run in RUNS.lock().unwrap().values_mut() {
        if run.idle_on_server() || (run.served.is_some() && run.watching && run.turn.is_none()) {
            run.close();
        }
    }
}

/// Hands a message to the thread's running agent. `None` if the thread has no
/// run on Codex. False if the run cannot take it any more: it is ending, and
/// the message waits to start the next turn.
pub fn follow_up(thread_id: &str, message: &Message) -> Option<bool> {
    let mut runs = RUNS.lock().unwrap();
    let run = runs.get_mut(thread_id)?;
    // A run that waits on Codex's server between turns has no turn to add it to: it starts one.
    if run.stopped || run.closing || run.idle_on_server() {
        return Some(false);
    }
    // Codex takes none of its own commands in the middle of a turn: one waits for the turn to
    // end, and is asked for then.
    if own_of(std::slice::from_ref(message)).is_some() {
        return Some(false);
    }
    // A goal command is done, not said: it sets or ends the goal while the turn goes on.
    if message.attachments.is_empty() {
        if let Some(op) = goal_command(&message.text) {
            if run.codex_thread.is_none() {
                return Some(false);
            }
            run.goal_op(op, vec![message.id.clone()]);
            return Some(true);
        }
    }
    let Ok(prepared) = Prepared::from(std::slice::from_ref(message)) else {
        return Some(false);
    };
    run.steer(prepared);
    Some(true)
}

/// Asks the thread's Codex a question on the side: in a copy of the thread that Codex does not
/// keep, by the run that is at work if there is one, or else by a process started for it.
pub fn side(thread_id: &str, cwd: &str, codex_thread: &str, question: &str) -> Result<String, String> {
    let waiting = RUNS.lock().unwrap().get_mut(thread_id).and_then(|run| run.ask_aside(question));
    if let Some(answer) = waiting {
        match answer.recv_timeout(crate::side::PATIENCE) {
            Ok(answer) => return answer,
            Err(mpsc::RecvTimeoutError::Timeout) => return Err("Codex did not answer in time.".into()),
            // The run ended before the copy answered. The thread is idle now, and is asked as one.
            Err(mpsc::RecvTimeoutError::Disconnected) => {}
        }
    }
    let bin = agents::find_bin("codex").ok_or("Codex is not installed.")?;
    side_once(&bin, cwd, codex_thread, question)
}

/// Asks an idle thread a question on the side, in a process that goes once it has answered.
fn side_once(bin: &Path, cwd: &str, codex_thread: &str, question: &str) -> Result<String, String> {
    let mut child = crate::sys::command(bin)
        .arg("app-server")
        .current_dir(cwd)
        .env("PATH", agents::child_path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|err| format!("Could not start Codex: {err}"))?;
    let (Some(mut stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
        let _ = child.kill();
        return Err("Could not connect to Codex.".into());
    };
    let (found, said) = mpsc::channel();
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
    let deadline = Instant::now() + crate::side::PATIENCE;
    let mut talk = || -> Result<String, String> {
        let unreachable = |err: std::io::Error| format!("Could not reach Codex: {err}");
        let next = || said.recv_timeout(deadline.saturating_duration_since(Instant::now())).map_err(|_| "Codex did not answer.".to_string());
        // The answer to the request with this id; what Codex says meanwhile is passed over.
        let answer_to = |id: u64| -> Result<Value, String> {
            loop {
                let message = next()?;
                if message["method"].is_null() && message["id"].as_u64() == Some(id) {
                    return match message["error"]["message"].as_str() {
                        Some(error) => Err(error.to_string()),
                        None => Ok(message["result"].clone()),
                    };
                }
            }
        };
        let hello = json!({ "id": 1, "method": "initialize", "params": {
            "clientInfo": { "name": "ruddy", "title": "Ruddy", "version": env!("CARGO_PKG_VERSION") },
            "capabilities": { "experimentalApi": true },
        } });
        writeln!(stdin, "{hello}").map_err(unreachable)?;
        answer_to(1)?;
        writeln!(stdin, "{}", json!({ "method": "initialized" })).map_err(unreachable)?;
        writeln!(stdin, "{}", json!({ "id": 2, "method": "thread/fork", "params": side_fork(codex_thread) })).map_err(unreachable)?;
        let copy = answer_to(2)?;
        let side = copy["thread"]["id"].as_str().ok_or("Codex could not copy the conversation.")?.to_string();
        let ask = json!({ "id": 3, "method": "turn/start", "params": { "threadId": side, "input": [text_input(&crate::side::prompt(question))] } });
        writeln!(stdin, "{ask}").map_err(unreachable)?;
        let mut last = String::new();
        loop {
            let message = next()?;
            if message["id"].as_u64() == Some(3) && message["method"].is_null() {
                if let Some(error) = message["error"]["message"].as_str() {
                    return Err(error.to_string());
                }
                continue;
            }
            let params = &message["params"];
            if params["threadId"] != side.as_str() {
                continue;
            }
            match message["method"].as_str() {
                Some("item/completed") if params["item"]["type"] == "agentMessage" => {
                    if let Some(text) = params["item"]["text"].as_str().map(str::trim).filter(|text| !text.is_empty()) {
                        last = text.to_string();
                    }
                }
                Some("turn/completed") => {
                    return if last.is_empty() { Err("Codex had no answer.".into()) } else { Ok(last) };
                }
                _ => {}
            }
        }
    };
    let answer = talk();
    drop(stdin);
    let _ = child.kill();
    let _ = child.wait();
    answer
}

/// What the strip over the composer does to the thread's goal: clear it, carry it on, or put
/// away one that is met or stuck.
pub fn goal_do<R: Runtime>(app: &AppHandle<R>, thread_id: &str, action: &str) -> Result<(), String> {
    let (thread, cwd) = {
        let state = app.state::<AppState>();
        let store = state.store.lock().unwrap();
        let thread = store.data.threads.iter().find(|t| t.id == thread_id).cloned().ok_or("That thread is no longer there.")?;
        let cwd = store.data.projects.iter().find(|p| p.id == thread.project_id).map(|p| p.path.clone()).ok_or("That project is no longer in Ruddy.")?;
        (thread, cwd)
    };
    let goal = thread.goal.clone().ok_or("This thread has no goal.")?;
    #[cfg(test)]
    let stand_in = tests::stand_in_for(&cwd);
    #[cfg(not(test))]
    let stand_in: Option<PathBuf> = None;
    let bin = || stand_in.clone().or_else(|| agents::find_bin("codex")).ok_or_else(|| "Codex is not installed.".to_string());
    match action {
        "goal-dismiss" => {
            update_thread(app, thread_id, true, |thread| thread.goal = None);
            Ok(())
        }
        "goal-clear" => {
            // A run that is at work clears it itself, and its turn goes on to its end.
            let live = RUNS.lock().unwrap().get_mut(thread_id).filter(|run| !run.closing && run.codex_thread.is_some()).map(|run| run.goal_op(GoalOp::Clear, Vec::new())).is_some();
            if !live {
                if let Some(session) = &thread.session_id {
                    // Codex may have no goal for the thread any more. Ruddy then has none either.
                    let _ = ask(&bin()?, Path::new(&cwd), &[("thread/goal/clear", json!({ "threadId": session, "origin": "user" }))], Duration::from_secs(20));
                }
            }
            update_thread(app, thread_id, true, |thread| thread.goal = None);
            Ok(())
        }
        "goal-resume" => {
            if matches!(thread.status, Status::Working | Status::Waiting) {
                return Err("The agent is at work in this thread.".into());
            }
            let session = thread.session_id.clone().ok_or("This thread has nothing to carry on.")?;
            let bin = bin()?;
            update_thread(app, thread_id, true, |thread| {
                thread.status = Status::Working;
                thread.last_active_at = now_ms();
                if let Some(goal) = thread.goal.as_mut() {
                    goal.state = GoalState::Active;
                    goal.note = None;
                }
            });
            let args = StartArgs { thread_id: thread_id.to_string(), cwd, messages: Vec::new(), resume: Some(session), fork: false, fork_at: None, options: goal.options };
            let fallback_model = std::env::var("RUDDY_CODEX_MODEL").ok().filter(|model| !model.is_empty());
            start_as(app, args, &bin, fallback_model, Some(GoalOp::CarryOn)).inspect_err(|err| {
                let err = err.clone();
                update_thread(app, thread_id, true, |thread| {
                    thread.status = Status::Failed;
                    thread.notice(err);
                });
            })
        }
        _ => Err("Ruddy does not know that.".into()),
    }
}

pub fn answer<R: Runtime>(app: &AppHandle<R>, thread_id: &str, approval_id: &str, answer: Answer) -> Result<(), String> {
    // A plan waits with no run behind it.
    if let Some(planned) = take_plan(thread_id, Some(approval_id)) {
        answer_plan(app, thread_id, planned, answer);
        return Ok(());
    }
    let (kept_for, kept_app) = {
        let mut runs = RUNS.lock().unwrap();
        let run = runs.get_mut(thread_id).ok_or("This run has already ended.")?;
        let browser = run.answer(approval_id, answer)?.then(|| run.cwd.clone());
        (browser, run.kept_app.take())
    };
    // An app allowed is kept by Ruddy: with the thread, or for every thread. Runs on other
    // threads learn of one allowed for every thread at once.
    let also = match kept_app {
        Some((allowed, always, also)) => {
            if always {
                if let Err(err) = apps::allow_always(app, allowed) {
                    eprintln!("ruddy: could not keep an app allowed for every thread: {err}");
                }
            } else {
                apps::allow_in_thread(app, thread_id, allowed);
            }
            apps_changed(app);
            also
        }
        None => Vec::new(),
    };
    // "Always" for the run's browser covers the browser in this project. Codex has nowhere
    // to keep that for one project, so Ruddy keeps it, and tells the next runs there.
    if let Some(project) = kept_for {
        if let Err(err) = app.state::<AppState>().browser.allow_always("codex", &project) {
            eprintln!("ruddy: could not keep “always” for the browser in {project}: {err}");
        }
    }
    update_thread(app, thread_id, true, |thread| {
        let state = match answer {
            Answer::Once => ApprovalState::Allowed,
            Answer::Always => ApprovalState::AlwaysAllowed,
            Answer::Deny => ApprovalState::Denied,
        };
        settle_approval(thread, approval_id, state);
        for other in &also {
            settle_approval(thread, other, state);
        }
        // What Codex did with the answer may be in the thread already: it may have asked for
        // the next thing, as a browser does step after step, or ended the turn.
        let waiting = thread.items.iter().any(|item| matches!(item, Item::Approval { state: ApprovalState::Pending, .. }));
        let working = RUNS.lock().unwrap().get(thread_id).is_some_and(|run| run.turn.is_some());
        if waiting {
            thread.status = Status::Waiting;
        } else if working {
            thread.status = Status::Working;
        }
    });
    Ok(())
}

/// The user answered Codex's questions on a card: one answer per question, in order.
pub fn answer_questions<R: Runtime>(app: &AppHandle<R>, thread_id: &str, approval_id: &str, answers: Vec<String>) -> Result<(), String> {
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
        let waiting = thread.items.iter().any(|item| matches!(item, Item::Approval { state: ApprovalState::Pending, .. }));
        let working = RUNS.lock().unwrap().get(thread_id).is_some_and(|run| run.turn.is_some());
        if waiting {
            thread.status = Status::Waiting;
        } else if working {
            thread.status = Status::Working;
        }
    });
    Ok(())
}

/// The apps on the computer that threads may use changed: each running thread learns
/// what it may use now. The threads are read before the runs are locked again, as
/// changing a thread can lock the runs.
pub fn apps_changed<R: Runtime>(app: &AppHandle<R>) {
    let ids: Vec<String> = RUNS.lock().unwrap().keys().cloned().collect();
    let lists: Vec<(String, Vec<apps::App>)> = ids
        .into_iter()
        .map(|id| {
            let list = apps::allowed(app, &id);
            (id, list)
        })
        .collect();
    let mut runs = RUNS.lock().unwrap();
    for (id, list) in lists {
        if let Some(run) = runs.get_mut(&id) {
            run.apps = list;
        }
    }
}

/// Ends the thread's run, if it has one on Codex. Codex is asked to stop the
/// turn, which also ends the command it is on; the reader records the outcome.
/// A plan that waits has no run to end: it is left unanswered.
pub fn stop<R: Runtime>(app: &AppHandle<R>, thread_id: &str) {
    // Stop means stop: a goal that was being worked towards is paused, and says why. The thread
    // is changed before the run is held, the order a message is sent in.
    if RUNS.lock().unwrap().get(thread_id).is_some_and(|run| run.goal_live) {
        update_thread(app, thread_id, true, |thread| {
            if let Some(goal) = thread.goal.as_mut().filter(|goal| goal.state == GoalState::Active) {
                goal.state = GoalState::Paused;
                goal.note = Some("You pressed Stop.".into());
            }
        });
    }
    if let Some(planned) = take_plan(thread_id, None) {
        update_thread(app, thread_id, true, |thread| {
            settle_approval(thread, &planned.approval, ApprovalState::Expired);
            thread.status = Status::Idle;
            thread.notice("Stopped.");
            thread.last_active_at = now_ms();
        });
    }
    let mut runs = RUNS.lock().unwrap();
    let Some(run) = runs.get_mut(thread_id) else { return };
    let again = run.stopped;
    run.stopped = true;
    // Left active, the goal would have Codex carry on by itself when the thread is next opened.
    run.pause_goal();
    // Asked twice, or with no turn to stop yet, the process is ended instead.
    if again || !run.interrupt() {
        run.kill();
        return;
    }
    gone_within(thread_id, run.serial, GOES_WITHIN);
}

/// Ends every run, as Ruddy closes. Each is asked to stop first, so the
/// commands they are on end with them.
pub fn stop_all() {
    let mut runs = RUNS.lock().unwrap();
    let mut asked = false;
    // With the phone on, Codex may be left to go on in its server: the run only lets go of it.
    let keep_going = phone::prefs().keep_going;
    for run in runs.values_mut() {
        run.stopped = true;
        if keep_going && run.served.is_some() {
            continue;
        }
        run.pause_goal();
        asked |= run.interrupt();
    }
    // A moment for Codex to end what its turns were running, before it goes itself.
    if asked {
        thread::sleep(Duration::from_millis(500));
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
    stdout: Box<dyn Read + Send>,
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

    // The process has closed its output. If a later run of the thread took this
    // one's place, the thread is that run's now. Otherwise the run stays listed,
    // taking nothing more, until the thread says how it ended.
    let ended = match RUNS.lock().unwrap().get_mut(&thread_id).filter(|run| run.serial == serial) {
        Some(run) => {
            run.close();
            // The run's browser goes with the process, and what it wrote for the agent can go
            // too. Done while this run is still the one listed: a later run uses the same folder.
            app.state::<AppState>().browser.forget(&thread_id);
            (run.stopped, run.settled, run.options.clone(), run.child.take())
        }
        None => return,
    };
    let (stopped, settled, options, child) = ended;
    if let Some(mut child) = child {
        let _ = child.wait();
    }
    let errors = errors.join().unwrap_or_default();
    let errors: String = errors.trim().chars().take(600).collect();

    let mut next = None;
    update_thread(&app, &thread_id, true, |thread| {
        // A process that went without saying how its turn ended.
        if !settled {
            tidy(thread);
            if stopped {
                thread.status = Status::Idle;
                thread.notice("Stopped.");
            } else {
                thread.status = Status::Failed;
                thread.notice(if errors.is_empty() { "Codex stopped before it replied.".to_string() } else { errors });
            }
        }
        // A message sent just as the run was ending never reached the agent.
        // After a turn that went well it starts the next one; otherwise it is
        // kept, marked as not sent.
        let waiting = thread.settle_follow_ups(thread.status == Status::Idle && !stopped);
        if !waiting.is_empty() {
            thread.status = Status::Working;
            next = Some((waiting, thread.session_id.clone()));
        }
        thread.last_active_at = now_ms();
    });

    let Some((waiting, resume)) = next else {
        let mut runs = RUNS.lock().unwrap();
        if runs.get(&thread_id).is_some_and(|run| run.serial == serial) {
            runs.remove(&thread_id);
        }
        return;
    };
    let folder = app.state::<AppState>().attachments.clone();
    let messages = waiting
        .into_iter()
        .map(|(id, text)| Message { attachments: attach::load(&folder, &id).unwrap_or_default(), id, text })
        .collect();
    // The next run takes this one's place in the list as it starts.
    let args = StartArgs { thread_id: thread_id.clone(), cwd, messages, resume, fork: false, fork_at: None, options };
    if let Err(err) = start(&app, args) {
        update_thread(&app, &thread_id, true, |thread| {
            thread.status = Status::Failed;
            thread.notice(err);
            thread.settle_follow_ups(false);
        });
        let mut runs = RUNS.lock().unwrap();
        if runs.get(&thread_id).is_some_and(|run| run.serial == serial) {
            runs.remove(&thread_id);
        }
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
        Effect::Picture { step, shown } => {
            let state = app.state::<AppState>();
            let folder = state.pictures.clone();
            let kept = match shown {
                Shown::File(file) => pictures::keep_files(&folder, thread_id, &step, &[file]),
                Shown::Returned { images, said } => {
                    let images: Vec<&str> = images.iter().map(String::as_str).collect();
                    let kept = pictures::keep(&folder, thread_id, &step, &images);
                    if kept.is_empty() && !said.is_empty() {
                        let said: Vec<&str> = said.iter().map(String::as_str).collect();
                        let saved = state.browser.saved_pictures(thread_id, cwd, &said);
                        pictures::keep_files(&folder, thread_id, &step, &saved)
                    } else {
                        kept
                    }
                }
            };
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
        Effect::Output { step, printed } => {
            let kept = outputs::keep(&app.state::<AppState>().outputs, thread_id, &step, &printed.output);
            update_thread(app, thread_id, false, |thread| outputs::ended(&mut thread.items, &step, &printed, kept));
        }
        Effect::Detail { step, detail, marks } => {
            details::keep(&app.state::<AppState>().outputs, thread_id, &step, &detail);
            if let Some(marks) = marks {
                update_thread(app, thread_id, false, move |thread| {
                    for item in &mut thread.items {
                        if let Item::Tool { id, marks: shown, .. } = item {
                            if *id == step {
                                *shown = Some(marks.clone());
                            }
                        }
                    }
                });
            }
        }
        Effect::TurnEnded(outcome) => turn_ended(app, thread_id, serial, outcome),
        Effect::GoalTurn(seen) => {
            let (app, thread_id) = (app.clone(), thread_id.to_string());
            thread::spawn(move || {
                thread::sleep(GOAL_TURN_WITHIN);
                // Codex said the goal was still being worked towards, and has started nothing.
                let stalled = RUNS.lock().unwrap().get_mut(&thread_id).filter(|run| run.serial == serial).is_some_and(|run| {
                    let stalled = run.turns == seen && run.turn.is_none() && !run.closing;
                    if stalled {
                        run.goal_live = false;
                        run.settled = true;
                    }
                    stalled
                });
                if stalled {
                    update_thread(&app, &thread_id, true, |thread| {
                        if let Some(goal) = thread.goal.as_mut().filter(|goal| goal.state == GoalState::Active) {
                            goal.state = GoalState::Paused;
                            goal.note = Some("Codex did not carry on with it by itself.".into());
                        }
                    });
                    turn_ended(&app, &thread_id, serial, Outcome::Completed);
                }
            });
        }
    }
}

/// Records how a turn ended. Messages the agent never read start the next
/// turn, in the same process; with none, Ruddy closes its end and the process goes.
fn turn_ended<R: Runtime>(app: &AppHandle<R>, thread_id: &str, serial: u64, outcome: Outcome) {
    let mut next = None;
    let mut stays = false;
    update_thread(app, thread_id, true, |thread| {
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
        // On Codex's server the run stays connected between turns, for the phone's (`phone.rs`).
        stays = run.as_ref().is_some_and(|run| run.served.is_some() && !run.closing && phone::serving());
        if stays {
            thread.phone.get_or_insert_with(Default::default).seen = now_ms();
        }
        if waiting.is_empty() {
            if let Some(run) = run.as_mut() {
                if !stays {
                    run.close();
                }
                // A turn that ended well on a plan leaves the thread waiting for the user's
                // answer to it, though the process goes like any other.
                if let Some(planned) = run.planned().filter(|planned| went_well && present(thread, &planned.approval)) {
                    thread.status = Status::Waiting;
                    PLANS.lock().unwrap().insert(thread_id.to_string(), planned);
                }
            }
        } else {
            thread.status = Status::Working;
            next = Some(waiting);
        }
        thread.last_active_at = now_ms();
    });

    let Some(waiting) = next else {
        if !stays {
            gone_within(thread_id, serial, GOES_WITHIN);
        }
        return;
    };
    let folder = app.state::<AppState>().attachments.clone();
    let messages: Vec<Message> = waiting
        .into_iter()
        .map(|(id, text)| Message { attachments: attach::load(&folder, &id).unwrap_or_default(), id, text })
        .collect();
    let own = own_of(&messages);
    let started = match Prepared::from(&messages) {
        Ok(turn) => match RUNS.lock().unwrap().get_mut(thread_id).filter(|run| run.serial == serial) {
            Some(run) => {
                run.settled = false;
                match own {
                    Some(own) => run.own(own, turn.ids),
                    None => run.start_turn(turn),
                }
                Ok(())
            }
            None => Err("The run ended before the next message could be sent.".to_string()),
        },
        Err(err) => Err(err),
    };
    if let Err(err) = started {
        update_thread(app, thread_id, true, |thread| {
            thread.status = Status::Failed;
            thread.notice(err);
            thread.settle_follow_ups(false);
        });
        if let Some(run) = RUNS.lock().unwrap().get_mut(thread_id).filter(|run| run.serial == serial) {
            run.settled = true;
            run.close();
        }
    }
}

/// Both the worker and its model picker use the phone server when they can reach it.
fn connect_to_worker_server() -> Option<(phone::ws::Sender, phone::ws::Receiver)> {
    if !phone::serving() {
        return None;
    }
    phone::ws::connect(&phone::socket()?).ok()
}

/// Asks Codex a few questions that start no turn, and returns its answers in
/// order. This uses none of the user's allowance.
pub(crate) fn ask(bin: &Path, cwd: &Path, questions: &[(&str, Value)], patience: Duration) -> Result<Vec<Value>, String> {
    let mut child = crate::sys::command(bin)
        .arg("app-server")
        .current_dir(cwd)
        .env("PATH", agents::child_path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|err| format!("Could not start Codex: {err}"))?;
    let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
        let _ = child.kill();
        let _ = child.wait();
        return Err("Could not connect to Codex.".into());
    };
    let results = ask_over(stdin, stdout, questions, patience);
    let _ = child.kill();
    let _ = child.wait();
    results
}

fn ask_over(mut input: impl Write, output: impl Read + Send + 'static, questions: &[(&str, Value)], patience: Duration) -> Result<Vec<Value>, String> {
    let (found, answers) = mpsc::channel();
    thread::spawn(move || {
        for line in BufReader::new(output).lines() {
            let Ok(line) = line else { break };
            if let Ok(message) = serde_json::from_str::<Value>(&line) {
                // Answers have an id and no method of their own.
                if message["method"].is_null() && !message["id"].is_null() && found.send(message).is_err() {
                    break;
                }
            }
        }
    });

    let deadline = Instant::now() + patience;
    let wait = |id: u64| -> Result<Value, String> {
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let message = answers.recv_timeout(left).map_err(|_| "Codex did not answer.".to_string())?;
            if message["id"].as_u64() == Some(id) {
                return match message["error"]["message"].as_str() {
                    Some(error) => Err(error.to_string()),
                    None => Ok(message["result"].clone()),
                };
            }
        }
    };
    let unreachable = |err: std::io::Error| format!("Could not reach Codex: {err}");
    let hello = json!({
        "id": 1,
        "method": "initialize",
        "params": {
            "clientInfo": { "name": "ruddy", "title": "Ruddy", "version": env!("CARGO_PKG_VERSION") },
            "capabilities": { "experimentalApi": true },
        },
    });
    writeln!(input, "{hello}").map_err(unreachable)?;
    wait(1)?;
    writeln!(input, "{}", json!({ "method": "initialized" })).map_err(unreachable)?;
    let mut results = Vec::new();
    for (n, (method, params)) in questions.iter().enumerate() {
        let id = n as u64 + 2;
        writeln!(input, "{}", json!({ "id": id, "method": method, "params": params })).map_err(unreachable)?;
        results.push(wait(id)?);
    }
    Ok(results)
}

/// Asks Codex what it can run on: its models, each one's thinking levels and
/// whether it has a fast tier. Takes about a second.
pub fn options() -> Result<agents::Options, String> {
    let bin = agents::find_bin("codex").ok_or("Codex is not installed.")?;
    let folder = std::env::temp_dir();
    let questions = [
        ("model/list", json!({ "limit": 100 })),
        ("config/read", json!({ "includeLayers": false })),
        ("skills/list", json!({ "cwds": [folder] })),
    ];
    let query = |questions: &[(&str, Value)]| {
        let patience = Duration::from_secs(20);
        match connect_to_worker_server() {
            Some((to, from)) => ask_over(phone::ws::Lines::new(to), from, questions, patience),
            None => ask(&bin, &folder, questions, patience),
        }
    };
    // Without the list there is nothing to offer. Without the settings, the default model is a
    // guess; without the skills, none are listed. A Codex that refuses a later question is asked
    // again without it.
    let answers = query(&questions).or_else(|_| query(&questions[..2])).or_else(|_| query(&questions[..1]))?;
    let mut options = parse_options(&answers[0], answers.get(1).map(|settings| &settings["config"]));
    options.commands = answers.get(2).map(parse_skills).unwrap_or_default();
    options.commands.splice(0..0, own_commands());
    Ok(options)
}

/// What Codex listed for each project.
static IN_PROJECTS: agents::PerProject = agents::PerProject::new();

/// The skills Codex has in the project in `cwd`: the project's own, and the user's with them. No
/// turn is started, and none of the allowance is used.
pub fn project_commands(cwd: &str) -> Result<Vec<agents::CommandOption>, String> {
    let folder = Path::new(cwd);
    let places = [".codex/skills", ".agents/skills"].map(|place| folder.join(place));
    IN_PROJECTS.get(folder, &places, || {
        let answers = ask(&bin_for(cwd)?, folder, &[("skills/list", json!({ "cwds": [cwd] }))], Duration::from_secs(20))?;
        Ok(answers.first().map(parse_skills).unwrap_or_default())
    })
}

/// Codex's own commands that Ruddy has a request for. Codex lists none of them itself; a
/// message asks for each, the way Claude Code's are asked for.
pub(crate) fn own_commands() -> Vec<agents::CommandOption> {
    [
        ("goal", "Keep working until something is true", "<what must be true>"),
        ("compact", "Sum up the conversation so far to make room", ""),
        ("review", "Review my current changes and find issues", "[branch <name> | commit <sha> | instructions]"),
        ("init", "Create an AGENTS.md file with instructions for Codex", ""),
    ]
    .into_iter()
    .map(|(name, about, hint)| agents::CommandOption::new(name, format!("/{name}"), about, hint))
    .collect()
}

/// The Codex to ask: the one on this machine, or in a test the stand-in of the project.
fn bin_for(cwd: &str) -> Result<PathBuf, String> {
    #[cfg(test)]
    if let Some(stand_in) = tests::stand_in_for(cwd) {
        return Ok(stand_in);
    }
    let _ = cwd;
    agents::find_bin("codex").ok_or_else(|| "Codex is not installed.".to_string())
}

/// Gives Codex's own record of a thread the name Ruddy shows it under, so it is found by that
/// name in Codex's own apps too. Codex takes a name for a thread it has not opened (0.171).
pub fn rename(thread_id: &str, cwd: &str, codex_thread: &str, name: &str) -> Result<(), String> {
    let params = json!({ "threadId": codex_thread, "name": name });
    let live = RUNS
        .lock()
        .unwrap()
        .get_mut(thread_id)
        .filter(|run| !run.closing && run.input.is_some() && run.codex_thread.is_some())
        .map(|run| run.ask("thread/name/set", params.clone(), Asked::Other))
        .is_some();
    if live {
        return Ok(());
    }
    ask(&bin_for(cwd)?, Path::new(cwd), &[("thread/name/set", params)], Duration::from_secs(20)).map(|_| ())
}

/// What `/undo` leaves in the thread. Codex takes back what was said, never what was done.
pub const UNDID: &str = "Undid the last turn. Local file changes were not reverted.";

/// The threads whose last turn is being undone.
static UNDOING: LazyLock<Mutex<std::collections::HashSet<String>>> = LazyLock::new(Default::default);

struct Undoing(String);

impl Drop for Undoing {
    fn drop(&mut self) {
        UNDOING.lock().unwrap().remove(&self.0);
    }
}

/// How many of a thread's last turns are looked through for the one to undo.
const LOOKED_THROUGH: u32 = 100;

/// Takes the thread's last turn out of the conversation, in Codex's own record (`thread/revert`)
/// and in Ruddy's. Files the turn changed stay as they are. No turn is started, and none of the
/// allowance is used.
pub fn undo<R: Runtime>(app: &AppHandle<R>, thread_id: &str) -> Result<(), String> {
    let (thread, cwd) = {
        let state = app.state::<AppState>();
        let store = state.store.lock().unwrap();
        let thread = store.data.threads.iter().find(|t| t.id == thread_id).cloned().ok_or("That thread is no longer there.")?;
        let cwd = store.data.projects.iter().find(|p| p.id == thread.project_id).map(|p| p.path.clone()).ok_or("That project is no longer in Ruddy.")?;
        (thread, cwd)
    };
    if thread.agent != "codex" {
        return Err("Only a Codex thread can undo its last turn.".into());
    }
    if matches!(thread.status, Status::Working | Status::Waiting) {
        return Err("The agent is at work in this thread. Stop it first, then undo.".into());
    }
    let start = thread.last_turn().ok_or("There is no turn to undo.")?;
    let session = thread.session_id.clone().ok_or("There is no turn to undo.")?;
    if !UNDOING.lock().unwrap().insert(thread_id.to_string()) {
        return Err("The last turn is being undone already.".into());
    }
    let _undoing = Undoing(thread_id.to_string());

    // A process that has just ended its turn is let go first. One that stays on Codex's server
    // for the phone has the thread open there, and the server is asked.
    let gone_by = Instant::now() + Duration::from_secs(5);
    while RUNS.lock().unwrap().get(thread_id).is_some_and(|run| !run.idle_on_server()) {
        if Instant::now() >= gone_by {
            return Err("Codex is still finishing its last turn. Try again in a moment.".into());
        }
        thread::sleep(Duration::from_millis(40));
    }
    let bin = bin_for(&cwd)?;
    let query = |questions: &[(&str, Value)]| {
        let patience = Duration::from_secs(60);
        match connect_to_worker_server() {
            Some((to, from)) => ask_over(phone::ws::Lines::new(to), from, questions, patience),
            None => ask(&bin, Path::new(&cwd), questions, patience),
        }
    };
    // Codex carries an active goal on as soon as the thread is opened. One Ruddy holds as paused
    // may be active there still, if Ruddy was closed while it ran.
    if thread.goal.as_ref().is_some_and(|goal| matches!(goal.state, GoalState::Active | GoalState::Paused)) {
        let _ = query(&[("thread/goal/set", json!({ "threadId": session, "status": "paused", "origin": "user" }))]);
    }
    // Codex 0.179 takes a turn back only in a thread it has open ("thread not found" otherwise).
    let revert = |turn: &str| {
        query(&[
            ("thread/resume", json!({ "threadId": session, "excludeTurns": true })),
            ("thread/revert", json!({ "threadId": session, "beforeTurnId": turn })),
        ])
    };
    let look_up = |guess: bool| -> Result<Option<String>, String> {
        let params = json!({ "threadId": session, "limit": LOOKED_THROUGH, "sortDirection": "desc", "itemsView": "summary" });
        // Opened first: Codex lists nothing of a thread it has not taken stock of yet.
        let opened = ("thread/resume", json!({ "threadId": session, "excludeTurns": true }));
        let answers = query(&[opened, ("thread/turns/list", params)]).map_err(|why| format!("Codex could not undo the turn: {why}"))?;
        turn_in(&answers[1], &thread, start, guess)
    };
    let saved = thread.items[start..].iter().find_map(|item| if let Item::User { turn_id, follow_up: None, .. } = item { turn_id.clone() } else { None });
    let turn = match saved {
        Some(turn) => match revert(&turn) {
            Ok(_) => None,
            // Codex knows it by another id, or has let it go already.
            Err(why) if why.contains("turn not found") => look_up(false)?,
            Err(why) => return Err(format!("Codex could not undo the turn: {why}")),
        },
        None => look_up(true)?,
    };
    if let Some(turn) = turn {
        revert(&turn).map_err(|why| format!("Codex could not undo the turn: {why}"))?;
    }

    let known: std::collections::HashSet<String> =
        thread.items.iter().filter_map(|item| if let Item::User { id, .. } = item { Some(id.clone()) } else { None }).collect();
    let sets_goal = |item: &Item| matches!(item, Item::User { text, follow_up: None, .. } if matches!(goal_command(text), Some(GoalOp::Set(_))));
    let goal_goes = thread.goal.is_some() && thread.items[start..].iter().any(sets_goal);
    if goal_goes {
        // Codex may have no goal for the thread any more. Ruddy then has none either.
        let _ = query(&[("thread/goal/clear", json!({ "threadId": session, "origin": "user" }))]);
    }
    let first = item_id(&thread.items[start]).to_string();
    update_thread(app, thread_id, true, move |thread| {
        thread.undo_turn(&first, &known);
        if goal_goes {
            thread.goal = None;
        }
        // What the thread has used, and how full it is, Codex says with the next turn.
        thread.tokens = None;
        if thread.status == Status::Failed {
            thread.status = Status::Idle;
        }
        thread.notice(UNDID);
        thread.last_active_at = now_ms();
    });
    Ok(())
}

/// The id of the turn that begins at the thread's item `start`, in Codex's list of its turns,
/// newest first: the one that holds a message of the turn, or follows the turn before it. With
/// neither to go by it is the newest, if Ruddy may `guess`. None if Codex never had the turn, as
/// when its process could not start.
fn turn_in(listed: &Value, thread: &Thread, start: usize, guess: bool) -> Result<Option<String>, String> {
    let turns: Vec<&Value> = listed["data"].as_array().map(|all| all.iter().collect()).unwrap_or_default();
    let id = |turn: &Value| turn["id"].as_str().map(str::to_string);
    let ours: Vec<&str> = thread.items[start..].iter().filter_map(|item| if let Item::User { id, .. } = item { Some(id.as_str()) } else { None }).collect();
    let holds_ours = |turn: &&&Value| {
        turn["items"].as_array().into_iter().flatten().any(|item| item["clientId"].as_str().is_some_and(|client| ours.contains(&client)))
    };
    // A goal's message is followed by turns of Codex's own: the first is where it began.
    if let Some(turn) = turns.iter().rev().find(holds_ours) {
        return Ok(id(turn));
    }
    if let Item::User { after: Some(after), .. } = &thread.items[start] {
        if let Some(at) = turns.iter().position(|turn| turn["id"] == after.as_str()) {
            return Ok(at.checked_sub(1).and_then(|next| id(turns[next])));
        }
    }
    if turns.is_empty() {
        return Ok(None);
    }
    if !guess {
        return Err("Codex does not have the last turn as Ruddy knows it, so nothing was undone.".into());
    }
    Ok(id(turns[0]))
}

/// Who is signed in to Codex, and how much of the plan's allowance is used. No turn is
/// started, and none of the allowance is used. Without the allowance (an API key has none)
/// the second answer is null.
pub fn account(cwd: &str) -> Result<(Value, Value), String> {
    let bin = bin_for(cwd)?;
    let questions = [("account/read", json!({ "refreshToken": false })), ("account/rateLimits/read", json!({}))];
    let patience = Duration::from_secs(20);
    let mut answers = match ask(&bin, Path::new(cwd), &questions, patience) {
        Ok(answers) => answers,
        Err(_) => ask(&bin, Path::new(cwd), &questions[..1], patience)?,
    };
    answers.resize(2, Value::Null);
    let limits = answers.pop().unwrap_or_default();
    Ok((answers.pop().unwrap_or_default(), limits))
}

/// The MCP servers Codex has in the project in `cwd`, and what each offers. Codex starts them to
/// see; no turn is started, and none of the allowance is used. A new Codex is asked each time, so
/// what its settings say now is what is shown.
pub(crate) fn mcp_servers(cwd: &str, patience: Duration) -> Result<Vec<McpServer>, String> {
    let questions = [("mcpServerStatus/list", json!({ "detail": "toolsAndAuthOnly", "limit": 100 }))];
    let answers = ask(&bin_for(cwd)?, Path::new(cwd), &questions, patience)?;
    Ok(answers.first().map(parse_mcp).unwrap_or_default())
}

/// Reads the servers out of Codex's answer. It names a connection only for a thread that is open
/// (`runtimeStatus`); otherwise what it could not start and who is not signed in still show.
fn parse_mcp(listed: &Value) -> Vec<McpServer> {
    listed["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|server| {
            let why = server["toolsError"].as_str().map(str::trim).filter(|why| !why.is_empty());
            let state = match server["runtimeStatus"].as_str() {
                Some("connected") => McpState::Connected,
                Some("starting") => McpState::Connecting,
                Some("authenticationRequired") => McpState::SignIn,
                Some("failed" | "cancelled") => McpState::Failed,
                Some("disabled") => McpState::Off,
                _ if server["authStatus"] == "notLoggedIn" => McpState::SignIn,
                _ if why.is_some() => McpState::Failed,
                _ => McpState::On,
            };
            Some(McpServer {
                name: server["name"].as_str()?.to_string(),
                state,
                tools: server["tools"].as_object().map(|tools| tools.len()),
                why: why.map(str::to_string),
            })
        })
        .collect()
}

/// The skills Codex lists, each asked for the way Codex spells it: `$name` in the message.
/// Codex takes that as plain text (0.171): the agent knows its skills by name.
pub(crate) fn parse_skills(listed: &Value) -> Vec<agents::CommandOption> {
    let mut seen = std::collections::HashSet::new();
    listed["data"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|folder| folder["skills"].as_array().into_iter().flatten())
        .filter(|skill| skill["enabled"] != false)
        .filter_map(|skill| {
            let name = skill["name"].as_str().filter(|name| agents::is_command_name(name))?;
            let about = skill["shortDescription"].as_str().filter(|short| !short.trim().is_empty()).or(skill["description"].as_str());
            seen.insert(name.to_string()).then(|| agents::CommandOption::new(name, format!("${name}"), about.unwrap_or_default(), ""))
        })
        .collect()
}

/// Where Default's model and level come from: the user's own Codex settings, or Codex itself.
pub const SETTINGS_FROM: &str = "~/.codex/config.toml";
pub const OWN_DEFAULT_FROM: &str = "Codex\u{2019}s own default";

/// Reads the models out of Codex's answer. `config` is the user's own Codex settings as
/// `config/read` gives them, whose model and reasoning level the Default entry stands for.
fn parse_options(listed: &Value, config: Option<&Value>) -> agents::Options {
    let own_model = config.and_then(|config| config["model"].as_str()).filter(|model| !model.is_empty());
    let own_effort = config.and_then(|config| config["model_reasoning_effort"].as_str()).filter(|level| !level.is_empty());
    let all: Vec<&Value> = listed["data"].as_array().into_iter().flatten().filter(|model| model["hidden"] != true).collect();
    let text = |model: &Value, key: &str| model[key].as_str().unwrap_or_default().to_string();
    let efforts = |model: &Value| -> Vec<String> {
        model["supportedReasoningEfforts"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|level| level["reasoningEffort"].as_str())
            .map(str::to_string)
            .collect()
    };
    let fast = |model: &Value| {
        model["serviceTiers"].as_array().is_some_and(|tiers| tiers.iter().any(|tier| tier["id"] == FAST_TIER))
    };
    let id = |model: &Value| model["id"].as_str().or(model["model"].as_str()).unwrap_or_default().to_string();

    // Ruddy's Default passes no model, which leaves the choice to the user's own settings.
    let usual = all
        .iter()
        .find(|model| own_model.is_some_and(|own| id(model) == own))
        .or(all.iter().find(|model| model["isDefault"] == true));
    let own = usual.is_some_and(|model| own_model.is_some_and(|own| id(model) == own));
    let unlisted = own_model.filter(|_| !own);
    // The level: the one the settings name, where the model takes it, else the one Codex gives the model.
    let default_effort = usual.and_then(|model| {
        own_effort
            .filter(|level| efforts(model).iter().any(|l| l == level))
            .or(model["defaultReasoningEffort"].as_str().filter(|level| !level.is_empty()))
            .map(str::to_string)
    });
    let from_settings = own || (usual.is_some() && own_effort.is_some_and(|level| default_effort.as_deref() == Some(level)));
    let mut models = vec![agents::ModelOption {
        value: None,
        name: "Default".into(),
        description: "your Codex setting".into(),
        resolved: match unlisted {
            Some(own) => Some(own.to_string()),
            None => usual.map(|model| text(model, "model")).filter(|full| !full.is_empty()).or_else(|| usual.map(|model| id(model))),
        },
        efforts: usual.map(|model| efforts(model)).unwrap_or_default(),
        auto_mode: true,
        fast: usual.is_some_and(|model| fast(model)),
        group: None,
    }];
    for model in &all {
        let value = id(model);
        if value.is_empty() {
            continue;
        }
        let name = text(model, "displayName");
        models.push(agents::ModelOption {
            name: if name.is_empty() { value.clone() } else { name },
            description: text(model, "description"),
            resolved: Some(text(model, "model")).filter(|full| !full.is_empty()).or(Some(value.clone())),
            efforts: efforts(model),
            // The picker hides a mode called auto from models that cannot take Claude Code's. Codex's can.
            auto_mode: true,
            fast: fast(model),
            group: None,
            value: Some(value),
        });
    }
    agents::Options {
        models,
        modes: MODES
            .iter()
            .map(|(value, name, description, risky, ..)| agents::ModeOption {
                value: value.to_string(),
                name: name.to_string(),
                description: description.to_string(),
                risky: *risky,
            })
            .collect(),
        default_mode: Some(USUAL_MODE.to_string()),
        commands: Vec::new(),
        // A model the settings name that Codex does not list is still the one it runs on.
        default_model: unlisted.map(str::to_string).or(usual.map(|model| id(model))),
        default_effort: if unlisted.is_some() { own_effort.map(str::to_string) } else { default_effort },
        default_source: if unlisted.is_some() || from_settings {
            Some(SETTINGS_FROM.to_string())
        } else {
            usual.map(|_| OWN_DEFAULT_FROM.to_string())
        },
    }
}

#[cfg(test)]
pub(crate) mod tests;

/// What goes on in an archived thread without a message sent from the window.
#[cfg(test)]
mod archived {
    use super::*;
    use crate::e2e::{app_with_a_project, current};

    /// An archived manager and two archived workers of its.
    fn a_team() -> (AppHandle<tauri::test::MockRuntime>, PathBuf, [String; 3]) {
        let (app, root) = app_with_a_project();
        let ids: [String; 3] = std::array::from_fn(|_| new_id());
        for (at, id) in ids.iter().enumerate() {
            let mut thread: Thread = serde_json::from_value(json!({
                "id": id, "projectId": "p", "title": "Away", "agent": "codex", "sessionId": "ct", "createdAt": 0, "lastActiveAt": 0, "status": "idle", "items": [],
            }))
            .unwrap();
            thread.marks.archived = true;
            thread.marks.archived_at = Some(1);
            thread.asked = (at > 0).then(|| crate::team::Asked { by: ids[0].clone(), name: "art".into(), ..Default::default() });
            app.state::<AppState>().store.lock().unwrap().data.threads.push(thread);
        }
        (app, root, ids)
    }

    fn away(app: &AppHandle<tauri::test::MockRuntime>, ids: &[String; 3]) -> [bool; 3] {
        std::array::from_fn(|at| current(app, &ids[at]).marks.archived)
    }

    fn from_the_phone() -> Vec<Outside> {
        let said = Said { id: "u1".into(), client: Some("the-phone".into()), text: "Check the links".into() };
        vec![Outside { turn: "t1".into(), started: now_ms(), messages: vec![said], steps: Vec::new() }]
    }

    #[test]
    fn a_turn_from_the_phone_brings_it_back() {
        // Looked at with nothing new, it stays.
        let (app, root, ids) = a_team();
        update_thread(&app, &ids[1], true, |thread| bring_in(thread, Vec::new(), "phone", None));
        assert_eq!(away(&app, &ids), [true; 3]);
        // A turn that is over, in a worker: its manager comes along, the other worker does not.
        update_thread(&app, &ids[1], true, |thread| bring_in(thread, from_the_phone(), "phone", None));
        assert_eq!(away(&app, &ids), [false, false, true]);
        let saved = crate::Store::load(root.join("state.json")).data.threads;
        assert_eq!(saved.iter().filter(|thread| thread.marks.archived).map(|thread| &thread.id).collect::<Vec<_>>(), [&ids[2]]);
        let _ = std::fs::remove_dir_all(root);
        // One under way, in the manager: its workers come along.
        let (app, root, ids) = a_team();
        update_thread(&app, &ids[0], true, |thread| bring_in(thread, Vec::new(), "phone", Some("t2")));
        assert_eq!(away(&app, &ids), [false; 3]);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn an_answer_to_its_plan_brings_it_back() {
        let (app, root, ids) = a_team();
        let planned = Planned { approval: "plan".into(), codex_thread: "ct".into(), cwd: "/".into(), options: RunOptions::default() };
        PLANS.lock().unwrap().insert(ids[1].clone(), planned);
        crate::answer_approval(app.clone(), ids[1].clone(), "plan".into(), Answer::Deny).unwrap();
        assert_eq!(away(&app, &ids), [false, false, true]);
        let _ = std::fs::remove_dir_all(root);
    }
}
