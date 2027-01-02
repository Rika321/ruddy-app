//! Ruddy's team: a thread that Ruddy leads may ask other agents for parts of the work.
//!
//! The thread's own agent (whichever model leads it) is told, with every message that
//! starts a turn, who is on the team for that turn and one command to reach them:
//! the bundled headless client, called as `ruddy-cli swarm <pass> <verb> …` (`team`, its older name, works too). No server is
//! added to the agent: it runs the command in its shell like any other.
//!
//! - `spawn` starts an ordinary thread on the agent it names, with a brief, and returns
//!   at once. That thread is linked to the one that asked (`Thread::asked`) and shows
//!   under it in the window.
//! - When such a thread's turn ends, a report is owed. A `wait` that is running gets it;
//!   otherwise it is kept until the leading thread is idle, and then sent to it as a
//!   message, which starts its next turn (`tick`, as a loop's message does).
//! - `agents`, `list`, `read`, `send` and `stop` do what they say. `send` reaches an agent
//!   in the middle of its turn too, as a message of the user's does.
//! - Where the user said Ruddy may answer for its team (`Team::answers`), a step an asked
//!   thread wants allowed is told to the leading thread at once: by a `wait` that is running,
//!   else as a message, in the middle of its turn too (it reads it after the step it is on).
//!   `allow` and `deny` answer it. The user sees the request all the while, and the first
//!   answer stands.
//! - A question of an asked thread reaches the leading one the same way, and `answer` answers it:
//!   one its agent waits on (`Item::Approval` with an `ask`), or one asked in passing
//!   (`Item::Text` with an `ask`), which a message to that thread answers.
//!
//! The command reaches the app over a Unix socket in `/tmp`, named after the app's data
//! folder so that a second copy of the app has its own. An agent whose sandbox lets a
//! command open no socket (Codex in Auto) leaves its request as a file beside it instead.
//!
//! Who is on the team, and for what, is the user's to say: a usual team (Settings), one
//! for a thread, or one for a single turn, sent along with the message.
//!
//! While the leading thread works, a change of the team is in force at once (`apply`, and a
//! message sent in the middle of the turn): the next hand-off is checked against it. Its agent is
//! told in a message of Ruddy's (`CHANGE`), read after the step it is on, and the user says what
//! becomes of each worker at work on an agent they changed: it finishes, is moved, or is stopped.

use crate::model::{new_id, now_ms, ApprovalState, Ask, FollowUp, Item, Question, RunOptions, Status, Thread, ToolState};
use crate::{update_thread, AppState, Choice, How};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{BufRead, BufReader, Write};
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
#[cfg(unix)]
use std::os::unix::net::{UnixListener, UnixStream};
#[cfg(windows)]
use uds_windows::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager, Runtime};

/// The agents Ruddy can ask, by id and name.
pub const AGENTS: [(&str, &str); 6] =
    [("claude", "Claude Code"), ("codex", "Codex"), (crate::agy::ID, "Antigravity"), (crate::grok::ID, crate::grok::NAME), (crate::dsh::ID, "DeepSeek Harness"), (crate::pi::ID, "Pi")];

/// What Ruddy is told about handing work off, unless the user wrote their own.
pub const INSTRUCTIONS: &str = "Do the work yourself unless the swarm list gives a part to another agent, or the user names one.\nHand a part off with the command below and a brief that names its files.\nWhen two agents fit for a part, ask the user about that part only.\nYou can also help workers finish the work when needed.";

/// What a message is called (`by`) that tells a leading thread at work that the user changed its
/// team. It is Ruddy's words to the agent, not the user's message, and starts no turn by itself.
pub const CHANGE: &str = "change";

/// What Ruddy is told about answering for its team, where the user lets it, unless the user wrote their own.
pub const ANSWERING: &str = "When one of them asks to be allowed a step, or asks a question, it reaches you from `wait`, or as a message after the step you are on. \
While they work, keep your own steps short: a long sleep or a loop that polls holds their requests back, and `wait` returns as soon as one asks. \
Allow what the brief you gave it calls for, deny what it does not, and leave alone what you are unsure of: the user sees every request too, and can answer it. \
Answer its questions yourself with `answer`, at once, wherever the brief, the project or what the user asked for settles them: look it up if you have to, and pick. \
Leave a question alone only where it turns on the user's own taste or wishes, and nothing they said tells you which. \
Once a worker has finished, the user no longer sees what it asked: if only they can decide, ask them here.";

/// How a call that answers a question is written, as every list of the verbs has it.
const ANSWER_CALL: &str = "answer <name> '<reply>' ['<reply 2>' …]";

/// What the first message of a fork that Ruddy leads is given, unless the user wrote their own.
/// `{agents}` is where the agents asked in the thread it was forked from are named, if any were.
pub const FORK_NOTE: &str = "[This thread is a fork. The conversation before this message was copied from the thread it was forked from, which goes on by itself.]\n{agents}\
Work asked for there and not finished is being done there: leave it. Do what the user's message below asks, and ask agents only for that.";

/// What is put before a brief, unless the user wrote their own.
pub fn brief_start(agent: &str) -> &'static str {
    match agent {
        "codex" => "Keep to the files named in the brief.\nEnd with the list of files you made or changed.",
        _ => "Keep to the files named in the brief.\nEnd with what you changed and what you did not check.",
    }
}

/// What one agent is to the team.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Member {
    /// Ruddy may ask it.
    pub on: bool,
    /// What it is asked for, in the user's words.
    pub tags: Vec<String>,
    /// The model and thinking level it runs on when asked. None leaves the agent on its own settings.
    pub model: Option<String>,
    pub effort: Option<String>,
    /// The line Ruddy reads about it, when the user wrote one.
    pub reads: Option<String>,
    /// Put before every brief written for it, when the user wrote one.
    pub brief: Option<String>,
    /// Full control: it works in its own Full access whatever the leading thread's mode, and on
    /// Codex it uses any app on the computer without asking.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub full: bool,
    /// `fast` asks for the agent's fast output, where its model has one. None leaves it standard.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speed: Option<String>,
}

/// Who Ruddy may ask and for what.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Team {
    pub members: BTreeMap<String, Member>,
    /// What Ruddy is told about handing work off, when the user changed it.
    pub instructions: Option<String>,
    /// Ruddy may answer what the agents it asked want allowed. It may unless the user said no:
    /// only that is kept, so a team saved before this was the usual answers too.
    #[serde(skip_serializing_if = "is_yes")]
    pub answers: bool,
    /// What Ruddy is told about answering for its team, when the user changed it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub answering: Option<String>,
    /// What the manager is told when it picks the workers (`assemble.rs`), when the user changed it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub assemble_system: Option<String>,
    /// What a fork's first message is given, when the user changed it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fork_note: Option<String>,
}

/// One agent as a message's team had it, to show with the message: whether it was asked, for
/// what, and on which model, in the window's words.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Shown {
    pub agent: String,
    pub on: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// "Opus 5.5 · Max": the model, reasoning and speed it was given. None, its own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub full: bool,
}

impl Default for Team {
    fn default() -> Self {
        Team { members: BTreeMap::new(), instructions: None, answers: true, answering: None, assemble_system: None, fork_note: None }
    }
}

fn is_yes(on: &bool) -> bool {
    *on
}

/// Ruddy's usual words, for the window to show where the user wrote none.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Words {
    pub instructions: String,
    pub answering: String,
    /// With `{LISTED}` where the listed tags go.
    pub assemble_system: String,
    /// With `{agents}` where the agents asked in the other thread are named.
    pub fork_note: String,
    pub briefs: BTreeMap<String, String>,
    /// The whole of what is put before a message, for Settings to show around those texts: with
    /// `{instructions}`, `{swarm}`, `{answering}` and `{call}` where each goes.
    pub message: String,
    /// The same where Ruddy does not answer requests.
    pub message_quiet: String,
    /// The whole of what a worker is given, with `{title}`, `{start}` and `{brief}`.
    pub handoff: String,
}

pub fn words() -> Words {
    Words {
        instructions: INSTRUCTIONS.to_string(),
        answering: ANSWERING.to_string(),
        assemble_system: crate::assemble::SYSTEM.to_string(),
        fork_note: FORK_NOTE.to_string(),
        briefs: AGENTS.iter().map(|(id, _)| (id.to_string(), brief_start(id).to_string())).collect(),
        message: message_of("{instructions}", "{swarm}", Some("{answering}"), "{call}"),
        message_quiet: message_of("{instructions}", "{swarm}", None, "{call}"),
        handoff: handoff_of("{title}", "{start}", "{brief}"),
    }
}

/// The team before the user has set one: the agents that write code, Codex for pictures, and
/// Antigravity for words, look-ups and pictures as well as code, and Grok Build for finding its way
/// around code.
pub fn starter() -> Team {
    let member = |tags: &[&str]| Member { on: true, tags: tags.iter().map(|t| t.to_string()).collect(), ..Default::default() };
    let mut members = BTreeMap::new();
    members.insert("claude".to_string(), member(&["writes code"]));
    members.insert("codex".to_string(), member(&["writes code", "makes pictures"]));
    members.insert(
        crate::agy::ID.to_string(),
        member(&["writes code", "writes articles", "writes docs", "searches the web", "reads long files", "makes pictures"]),
    );
    members.insert(crate::grok::ID.to_string(), member(&["writes code", "explores codebases", "searches the web"]));
    members.insert(crate::dsh::ID.to_string(), member(&["writes code"]));
    members.insert(crate::pi::ID.to_string(), Member::default());
    Team { members, ..Default::default() }
}

/// Gives a usual team the starter's word on each agent it does not name: one saved before that
/// agent came to Ruddy. An agent it names, on or off, is left as the user set it.
pub fn add_new_agents(team: &mut Team) {
    for (id, member) in starter().members {
        team.members.entry(id).or_insert(member);
    }
}

/// On a thread Ruddy leads.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Lead {
    /// The team set for this thread alone.
    pub own: Option<Team>,
    /// The team in force for the turn under way: what a hand-off is checked against.
    pub now: Option<Team>,
    /// What the thread's agent shows to be let in, after the app's own mark.
    pub pass: String,
    /// What the user last sent with: a turn that a report starts runs on the same.
    pub options: RunOptions,
    /// The user stopped it: nothing its agents report starts a turn until the user writes in it
    /// again, and that message takes the reports along.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub held: bool,
}

impl Lead {
    pub fn new() -> Self {
        Self { pass: new_id().replace('-', ""), ..Default::default() }
    }
}

/// On a thread Ruddy asked for.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Asked {
    /// The thread Ruddy leads.
    pub by: String,
    /// What Ruddy calls it there.
    pub name: String,
    /// What it was asked to do, as Ruddy wrote it.
    pub brief: String,
    /// A report of its last turn is owed to the thread that asked.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub owes: bool,
    /// When the turn under way began, and how long the last finished one took, in ms.
    pub since: u64,
    pub took: Option<u64>,
    /// Who stopped the turn under way, if anyone did: "user", or "ruddy" for the thread that asked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stopped: Option<String>,
    /// The request of its own that the thread that asked was last told of.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub told: Option<String>,
    /// The request Ruddy was told of and left alone: its turn ended with no answer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub left: Option<String>,
    /// The questions it asked in passing (`open_asks`) that the thread that asked was told of, by id,
    /// and those Ruddy was told of and left alone.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub told_asks: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub left_asks: Vec<String>,
    /// How its last request was answered, for its card.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last: Option<Answered>,
    /// The requests Ruddy answered, by id: its own thread says so on each.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub ruddy: Vec<String>,
    /// What it was started with: a later message to it runs on the same.
    #[serde(skip_serializing_if = "is_plain")]
    pub options: RunOptions,
    /// Its step was stopped to go on with these options, in its next turn of the same session
    /// (`restart`). Never read back: after the app starts again, nothing starts by itself.
    #[serde(skip_serializing_if = "Option::is_none", skip_deserializing)]
    pub restart: Option<RunOptions>,
}

fn is_plain(options: &RunOptions) -> bool {
    *options == RunOptions::default()
}

/// How a request of an asked thread was answered.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Answered {
    /// The request.
    pub id: String,
    /// What it asked for, in a line: a command, a file.
    pub what: String,
    pub allowed: bool,
    /// Who answered: `ruddy`, or `you`.
    pub by: String,
    /// It was a question, answered or (not `allowed`) skipped: no step to allow.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub question: bool,
    /// What Ruddy said when it denied.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    pub at: u64,
}

/// Who asked for a thread, as `dispatch_as` is told.
#[derive(Clone, Debug)]
pub struct AskedBy {
    pub by: String,
    pub name: String,
    pub options: RunOptions,
    /// The apps it may use without asking from its first step: every app, for one with full control.
    pub apps: Vec<crate::apps::App>,
}

pub(crate) fn name_of(agent: &str) -> &'static str {
    AGENTS.iter().find(|(id, _)| *id == agent).map_or("an agent", |(_, name)| name)
}

fn busy(thread: &Thread) -> bool {
    matches!(thread.status, Status::Working | Status::Waiting)
}

/// The threads a thread asked for that the user stopped, with their names: what its Resume all
/// takes along. Not one it stopped itself, nor one put away.
pub fn paused(threads: &[Thread], lead: &str) -> Vec<(String, String)> {
    let stopped = |thread: &&Thread| {
        let by_user = thread.asked.as_ref().is_some_and(|asked| asked.stopped.as_deref() == Some("user"));
        by_user && !thread.marks.archived && !restarting(thread) && thread.halted().is_some()
    };
    asked_by_ref(threads, lead).filter(stopped).filter_map(|t| Some((t.id.clone(), t.asked.as_ref()?.name.clone()))).collect()
}

/// The first brief of an asked thread as its agent was given it, for one stopped before it had read it.
pub fn brief_again(threads: &[Thread], thread: &Thread, text: &str) -> String {
    let Some(asked) = thread.asked.as_ref().filter(|asked| asked.brief == text) else { return text.to_string() };
    let Some(lead) = threads.iter().find(|t| t.id == asked.by) else { return text.to_string() };
    let team = lead.team.as_ref().and_then(|lead| lead.now.clone()).unwrap_or_default();
    brief_for(&team, &thread.agent, text, &lead.title)
}

/// Whether an asked thread was stopped to start again on other options, and has not yet.
fn restarting(thread: &Thread) -> bool {
    thread.asked.as_ref().is_some_and(|asked| asked.restart.is_some())
}

/// Whether an asked thread is at work: in a turn, or about to start one again (`restart`).
fn at_work(thread: &Thread) -> bool {
    busy(thread) || restarting(thread)
}

/// Whether a leading thread's agent is in a turn that a change can reach. One that waits on a plan
/// has no run (Codex's and Antigravity's), or takes a message as the plan's answer (Grok Build's): a
/// change there is the thread's for its next turn.
fn in_a_turn(thread: &Thread) -> bool {
    busy(thread) && !crate::codex::plan_waits(&thread.id) && !crate::agy::plan_waits(&thread.id) && !crate::grok::plan_waits(&thread.id)
}

/// The most tags a member keeps: every capability the window lists (25), and some of the user's own.
const MOST_TAGS: usize = 40;

/// The most lines a message's team note keeps: all a team can differ by. For each agent, asked
/// or not, every tag gained and lost, its model, and its two texts; for Ruddy, how long the change
/// lasts, who answers requests, and its four texts.
const NOTE_MOST: usize = AGENTS.len() * (1 + 2 * MOST_TAGS + 4) + 6;

/// The most characters each of the user's texts keeps, in Rust's `char`s.
pub const TEXT_MOST: usize = 2000;
pub const ASSEMBLE_MOST: usize = 4000;
pub const FORK_MOST: usize = 1000;
pub const READS_MOST: usize = 300;

/// A team as the window sent it, kept within bounds: nothing in it is passed on unchecked.
pub fn clean(team: Team) -> Team {
    let text = |value: Option<String>, most: usize| value.map(|t| t.trim().chars().take(most).collect::<String>()).filter(|t| !t.is_empty());
    let members = team
        .members
        .into_iter()
        .filter(|(id, _)| AGENTS.iter().any(|(known, _)| known == id))
        .map(|(id, member)| {
            let mut tags: Vec<String> = Vec::new();
            for tag in member.tags {
                let tag: String = tag.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(40).collect();
                if !tag.is_empty() && !tags.contains(&tag) && tags.len() < MOST_TAGS {
                    tags.push(tag);
                }
            }
            let member = Member {
                on: member.on,
                tags,
                model: member.model.filter(|model| crate::runner::is_model_name(model)),
                effort: member.effort.filter(|effort| !effort.is_empty() && effort.len() <= 20 && effort.chars().all(|c| c.is_ascii_alphanumeric())),
                reads: text(member.reads, READS_MOST).map(|line| line.split_whitespace().collect::<Vec<_>>().join(" ")),
                brief: text(member.brief, TEXT_MOST),
                full: member.full,
                speed: member.speed.filter(|speed| speed == "fast"),
            };
            (id, member)
        })
        .collect();
    Team {
        members,
        instructions: text(team.instructions, TEXT_MOST),
        answers: team.answers,
        answering: text(team.answering, TEXT_MOST),
        assemble_system: text(team.assemble_system, ASSEMBLE_MOST),
        fork_note: text(team.fork_note, FORK_MOST),
    }
}

/// What differed about a turn's team, as the window worded it: short lines to show, every one of them.
pub fn clean_note(note: &[String]) -> Vec<String> {
    note.iter()
        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(60).collect::<String>())
        // Each is about one agent, or about Ruddy's own instructions.
        .filter(|line| line.split_once(':').is_some_and(|(who, words)| (who == "ruddy" || AGENTS.iter().any(|(id, _)| *id == who)) && !words.is_empty()))
        .take(NOTE_MOST)
        .collect()
}

/// The whole team a message shows, as the window sent it, kept within bounds: each known agent
/// once, in the order sent, its tags and model words as a note's lines are kept.
pub fn clean_shown(shown: &[Shown]) -> Vec<Shown> {
    let words = |text: &str, most: usize| text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(most).collect::<String>();
    let mut out: Vec<Shown> = Vec::new();
    for one in shown {
        if !AGENTS.iter().any(|(id, _)| *id == one.agent) || out.iter().any(|kept| kept.agent == one.agent) {
            continue;
        }
        let mut tags: Vec<String> = Vec::new();
        if one.on {
            for tag in &one.tags {
                let tag = words(tag, 40);
                if !tag.is_empty() && !tags.contains(&tag) && tags.len() < MOST_TAGS {
                    tags.push(tag);
                }
            }
        }
        out.push(Shown {
            agent: one.agent.clone(),
            on: one.on,
            tags,
            model: one.model.as_deref().filter(|_| one.on).map(|model| words(model, 60)).filter(|model| !model.is_empty()),
            full: one.on && one.full,
        });
    }
    out
}

/// The team for the turn a message starts, and what the thread keeps of it.
/// `sent` is the team that came with the message; `for_thread` keeps it for later turns too.
pub fn for_turn(lead: &mut Lead, usual: &Team, sent: Option<Team>, for_thread: bool, options: &RunOptions, by_user: bool) -> Team {
    // A turn that a report or a loop starts is more of the same work: the team the user's
    // own message had stands until they write again.
    if !by_user {
        if let Some(team) = &lead.now {
            return team.clone();
        }
    }
    let sent = sent.map(clean);
    if for_thread {
        if let Some(team) = &sent {
            lead.own = Some(team.clone());
        }
    }
    let team = sent.or_else(|| lead.own.clone()).unwrap_or_else(|| usual.clone());
    lead.now = Some(team.clone());
    if by_user {
        lead.options = options.clone();
    }
    team
}

/// The line Ruddy reads about one agent.
fn line(id: &str, member: &Member) -> String {
    let what = match member.reads.as_deref().filter(|line| !line.trim().is_empty()) {
        Some(line) => line.trim().to_string(),
        None if member.tags.is_empty() => "nothing said".to_string(),
        None => member.tags.join(" · "),
    };
    let fast = member.speed.as_deref().filter(|speed| *speed == "fast");
    let on: Vec<&str> = [member.model.as_deref(), member.effort.as_deref(), fast, member.full.then_some("full control")].into_iter().flatten().collect();
    let on = if on.is_empty() { String::new() } else { format!(" ({})", on.join(", ")) };
    format!("- {id}: {}{on}: {what}", name_of(id))
}

fn list_of(team: &Team) -> String {
    let lines: Vec<String> = AGENTS.iter().filter_map(|(id, _)| team.members.get(*id).filter(|m| m.on).map(|m| line(id, m))).collect();
    if lines.is_empty() {
        "nobody: do the work yourself.".to_string()
    } else {
        lines.join("\n")
    }
}

/// The executable a manager calls to reach this app.
fn exe() -> &'static str {
    static EXE: OnceLock<String> = OnceLock::new();
    EXE.get_or_init(|| crate::cli_path().to_string_lossy().into_owned())
}

/// The command's name after the executable: the one agents are told, then the older one, which
/// threads told before the rename still call.
const NAMES: [&str; 2] = ["swarm", "team"];

/// The start of every call a thread's agent makes: the executable, `swarm`, and what lets it in,
/// written for the shell the agent runs its commands in.
pub fn call(lead: &Lead, agent: &str) -> String {
    match shell_of(agent) {
        Shell::Posix => format!("'{}' {} {}{}", exe().replace('\'', "'\\''"), NAMES[0], mark(), lead.pass),
        Shell::PowerShell => format!("& '{}' {} {}{}", exe().replace('\'', "''"), NAMES[0], mark(), lead.pass),
    }
}

/// How an agent's shell reads a command: POSIX quoting (bash, zsh), or PowerShell's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shell {
    Posix,
    PowerShell,
}

/// The shell `agent` runs commands in. On Windows, Codex and DeepSeek Harness use PowerShell;
/// Pi uses Git Bash; Claude Code uses Git Bash when it is installed, PowerShell when not.
pub fn shell_of(agent: &str) -> Shell {
    if !cfg!(windows) {
        return Shell::Posix;
    }
    match agent {
        crate::pi::ID => Shell::Posix,
        "claude" if git_bash().is_some() => Shell::Posix,
        _ => Shell::PowerShell,
    }
}

/// Git for Windows' bash, where Claude Code looks for it: CLAUDE_CODE_GIT_BASH_PATH, Git's usual
/// folders, then beside the `git` on PATH.
fn git_bash() -> Option<PathBuf> {
    let var = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from);
    let chosen = var("CLAUDE_CODE_GIT_BASH_PATH");
    let usual = ["ProgramFiles", "ProgramFiles(x86)"].into_iter().filter_map(|name| var(name)).map(|dir| dir.join("Git").join("bin").join("bash.exe"));
    let beside_git = std::env::split_paths(&crate::agents::child_path())
        .map(|dir| dir.join("git.exe"))
        .find(|git| git.is_file())
        .and_then(|git| git.parent()?.parent().map(|root| root.join("bin").join("bash.exe")));
    chosen.into_iter().chain(usual).chain(beside_git).find(|bash| bash.is_file())
}

/// Whether a message is a command for the agent: a slash and a name where its words begin, as
/// `/compact` or `/autocompact 400000`. An agent reads a command only there, so such a message
/// goes as typed, with nothing put before it. A path is not one: a name has no slash in it.
pub fn is_command(text: &str) -> bool {
    text.trim_start()
        .strip_prefix('/')
        .and_then(|rest| rest.split(char::is_whitespace).next())
        .is_some_and(crate::agents::is_command_name)
}

/// A text of the team's: the user's, or Ruddy's own where they wrote none.
pub fn said_or<'a>(theirs: &'a Option<String>, own: &'a str) -> &'a str {
    theirs.as_deref().map(str::trim).filter(|said| !said.is_empty()).unwrap_or(own)
}

/// What a message that starts a turn is given first, in a thread Ruddy leads.
pub fn preamble(team: &Team, call: &str) -> String {
    message_of(said_or(&team.instructions, INSTRUCTIONS), &list_of(team), team.answers.then(|| said_or(&team.answering, ANSWERING)), call)
}

/// That message's words around the user's texts. `answering` is there where Ruddy may answer requests.
fn message_of(instructions: &str, swarm: &str, answering: Option<&str>, call: &str) -> String {
    let (verbs, rule) = match answering {
        Some(said) => (format!("{call} {ANSWER_CALL}\n{call} allow <name>\n{call} deny <name> '<why>'\n"), format!(" {said}")),
        None => (String::new(), String::new()),
    };
    format!(
        "[From Ruddy, the app this thread runs in. The user's message follows.]\n{instructions}\n\n\
         The swarm for this turn:\n{swarm}\n\n\
         The command, one call each time, with the brief or message in single quotes and nothing else on the line:\n\
         {call} agents\n\
         {call} spawn --agent <id> --name <short-name> '<brief>'\n\
         {call} list\n\
         {call} wait [--timeout <seconds>] [<name> …]\n\
         {call} read <name>\n\
         {call} send <name> '<message>'\n\
         {call} stop <name>\n\
         {verbs}\
         `spawn` returns at once: the agent works in a thread of its own, in this folder, and its report reaches you as a message when its turn ends. \
         Workers with different names can run in parallel on the same agent.{rule}\n\n"
    )
}

/// At most this many of the agents a fork's conversation asked are named to it.
const FORK_NAMES: usize = 12;

/// The words that name the agents asked in the thread this one was forked from, empty where none
/// was: what the message about to be sent is told of them (`fork_note`), where it is the first of a
/// fork Ruddy leads. None for a later message, and for a thread Ruddy does not lead, which is given
/// the user's words alone. Asked before the message joins the thread.
pub fn fork_agents(thread: &Thread) -> Option<String> {
    if thread.parent_id.is_none() || thread.carried == 0 || thread.team.is_none() {
        return None;
    }
    // The message being sent is its first: no message of the user's own came after the copy
    // but a command, which goes as typed and leaves the team's words for the next one.
    let own = thread.items.get(thread.carried..).unwrap_or_default();
    if own.iter().any(|item| matches!(item, Item::User { text, by: None, .. } if !is_command(text))) {
        return None;
    }
    let mut names: Vec<&str> = Vec::new();
    for item in thread.items.iter().take(thread.carried) {
        if let Item::Asked { name, .. } = item {
            if !names.contains(&name.as_str()) {
                names.push(name);
            }
        }
    }
    Some(match names.len() {
        0 => String::new(),
        n => {
            let mut list = names.iter().take(FORK_NAMES).copied().collect::<Vec<_>>().join(", ");
            if n > FORK_NAMES {
                list.push_str(&format!(" and {} more", n - FORK_NAMES));
            }
            format!("The agents asked there ({list}) work for that thread: you cannot reach them, and their reports go there. ")
        }
    })
}

/// What the first message of a fork that Ruddy leads is given after the team's words: the
/// conversation above it was copied from the thread it was forked from, and the agents asked
/// there and the work left open there are that thread's. The user's words, where they wrote some.
pub fn fork_note(team: &Team, agents: &str) -> String {
    format!("{}\n\n", said_or(&team.fork_note, FORK_NOTE).replace("{agents}", agents))
}

/// What an asked agent is given: the brief, with what is put before every brief for it.
pub fn brief_for(team: &Team, agent: &str, brief: &str, title: &str) -> String {
    let start = team.members.get(agent).map_or(brief_start(agent), |member| said_or(&member.brief, brief_start(agent)));
    handoff_of(title, start, brief)
}

fn handoff_of(title: &str, start: &str, brief: &str) -> String {
    format!(
        "[Asked by Ruddy, for the thread “{title}”. Other agents may be at work in this folder.]\n\
         Work on your own within the brief and settle what it leaves open yourself. Ask only where you cannot go on without an answer.\n\
         {start}\n\n{brief}"
    )
}

/// The words of a call that is this app's own command and nothing else: every word is plain
/// or quoted, and nothing in it is the shell's to act on. None for anything else, which is
/// then asked about like any other command.
pub fn own_call(command: &str) -> Option<Vec<String>> {
    let mut words: Vec<String> = Vec::new();
    let mut word: Option<String> = None;
    let command = command.trim();
    // PowerShell runs a quoted path with its call operator in front.
    let command = if cfg!(windows) { command.strip_prefix("& ").map(str::trim_start).unwrap_or(command) } else { command };
    let mut chars = command.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\'' => {
                let text = word.get_or_insert_with(String::new);
                loop {
                    match chars.next()? {
                        // PowerShell writes a quote inside single quotes as two.
                        '\'' if cfg!(windows) && chars.peek() == Some(&'\'') => {
                            chars.next();
                            text.push('\'');
                        }
                        '\'' => break,
                        inside => text.push(inside),
                    }
                }
            }
            '"' => {
                let text = word.get_or_insert_with(String::new);
                loop {
                    match chars.next()? {
                        '"' => break,
                        '$' | '`' | '\\' | '!' => return None,
                        inside => text.push(inside),
                    }
                }
            }
            // A quote written inside a quoted brief: '\'' between two quoted parts.
            '\\' if chars.peek() == Some(&'\'') => {
                chars.next();
                word.get_or_insert_with(String::new).push('\'');
            }
            ' ' | '\t' => {
                if let Some(done) = word.take() {
                    words.push(done);
                }
            }
            c if c.is_alphanumeric() || "_-./:=,@+%".contains(c) => word.get_or_insert_with(String::new).push(c),
            _ => return None,
        }
    }
    if let Some(done) = word.take() {
        words.push(done);
    }
    (words.len() >= 3 && words[0] == exe() && NAMES.contains(&words[1].as_str())).then_some(words)
}

/// A command with the long call in it cut down to `ruddy`: the executable's whole path and
/// the pass say nothing to a reader. The runners word a command's step with this.
pub fn short(command: &str) -> String {
    let exe = exe();
    for name in NAMES {
        for start in [format!("& '{}' {name} ", exe.replace('\'', "''")), format!("'{}' {name} ", exe.replace('\'', "'\\''")), format!("{exe} {name} ")] {
            if let Some(at) = command.find(&start) {
                let rest = &command[at + start.len()..];
                let after_pass = rest.find(char::is_whitespace).map_or("", |end| &rest[end..]);
                return format!("{}ruddy{after_pass}", &command[..at]);
            }
        }
    }
    command.to_string()
}

/// The same for what is already in a thread Ruddy leads: a request to run the command, as
/// an agent that asks first words it.
fn tidy(thread: &mut Thread) {
    if thread.team.is_none() {
        return;
    }
    let from = thread.items.len().saturating_sub(8);
    for item in &mut thread.items[from..] {
        if let Item::Tool { summary: text, .. } | Item::Approval { detail: text, .. } = item {
            let shorter = short(text);
            if shorter != *text {
                *text = shorter;
            }
        }
    }
}

/// Kept up with every change to a thread: a turn of an asked thread that has just ended owes
/// its report, and a leading thread's steps read short.
pub fn after(thread: &mut Thread, was_busy: bool) {
    let is_busy = busy(thread);
    if let Some(asked) = thread.asked.as_mut() {
        // A step stopped to start again is no end of the work: no report is owed for it.
        if was_busy && !is_busy && asked.restart.is_none() {
            asked.took = Some(now_ms().saturating_sub(asked.since));
            asked.owes = true;
        }
    }
    tidy(thread);
}

/// The step a thread is on, while it works.
pub fn step_now(thread: &Thread) -> Option<String> {
    if thread.status != Status::Working {
        return None;
    }
    thread.items.iter().rev().take_while(|item| !matches!(item, Item::User { .. })).find_map(|item| match item {
        Item::Tool { summary, state: ToolState::Running, .. } => Some(summary.clone()),
        _ => None,
    })
}

fn span(ms: u64) -> String {
    let secs = ms / 1000;
    if secs < 60 {
        format!("{secs}s")
    } else {
        format!("{}m {:02}s", secs / 60, secs % 60)
    }
}

/// Where a thread's last turn begins in what it holds: after the message that started it.
/// A message the agent read in the middle of a turn started none, and looks the same once
/// read, so an asked thread goes by when its turn began.
fn turn_start(thread: &Thread) -> usize {
    let since = thread.asked.as_ref().map_or(0, |asked| asked.since);
    let started = |item: &Item| match item {
        Item::User { at, .. } if since > 0 => *at <= since,
        Item::User { follow_up: None, .. } => true,
        // A turn the agent began itself, once what it left in the background had ended.
        Item::Woke { .. } => true,
        _ => false,
    };
    thread.items.iter().rposition(started).map_or(0, |at| at + 1)
}

/// A thread's last turn: what it said, and how many steps it took.
fn last_turn(thread: &Thread) -> (String, usize) {
    let from = turn_start(thread);
    let turn = &thread.items[from..];
    let said: Vec<&str> = turn.iter().filter_map(|item| match item { Item::Text { text, .. } => Some(text.as_str()), _ => None }).collect();
    let steps = turn.iter().filter(|item| matches!(item, Item::Tool { .. })).count();
    let said = match said.last() {
        Some(last) => last.to_string(),
        None => turn.iter().rev().find_map(|item| match item { Item::Notice { text, .. } => Some(text.clone()), _ => None }).unwrap_or_default(),
    };
    (said, steps)
}

/// Whether the thread's last turn ended because Ruddy closed, not because its agent was done.
/// Messages that were never sent are moved after the notice, so they are passed over.
fn cut_off(thread: &Thread) -> bool {
    thread.status == Status::Idle
        && matches!(
            thread.items.iter().rev().find(|item| !matches!(item, Item::User { .. })),
            Some(Item::Notice { text, .. }) if text == crate::store::CLOSED
        )
}

/// Who sends the messages nobody wrote as an answer: a loop, a team's reports and changes, Resume.
const NO_ANSWER: [&str; 4] = ["loop", "team", CHANGE, crate::model::RESUME];

/// The questions a thread asked in passing (`request_user_input_async`) that nobody has answered, by
/// item, oldest first. The next message is the answer; one the agent reads late moves down past what
/// was asked since, so it answers only what had been asked when it was sent. The window works them
/// out the same way (`turns.ts` `openAsks`). None where the thread was archived, or the turn that
/// asked was stopped, cut off or failed: nobody goes on from the answer. One is open, and can be
/// answered, after its turn is over too: whether anybody is still to answer it is `still_asks`.
pub fn open_asks(thread: &Thread) -> Vec<(&str, &Ask)> {
    if thread.marks.archived || thread.status == Status::Failed || cut_off(thread) || thread.halted().is_some() {
        return Vec::new();
    }
    let mut open = Vec::new();
    let mut answered: Option<u64> = None;
    for item in thread.items.iter().rev() {
        match item {
            Item::User { at, follow_up, by, .. } if *follow_up != Some(FollowUp::NotSent) && !by.as_deref().is_some_and(|by| NO_ANSWER.contains(&by)) => {
                answered = answered.max(Some(*at));
            }
            Item::Text { id, at, ask: Some(ask), .. } if !ask.questions.is_empty() && answered.is_none_or(|answered| *at > answered) => open.push((id.as_str(), ask)),
            _ => {}
        }
    }
    open.reverse();
    open
}

/// Whether an asked thread has asked something in passing that the thread that asked was not told of.
pub fn has_untold_ask(thread: &Thread) -> bool {
    thread.asked.as_ref().is_some_and(|asked| open_asks(thread).iter().any(|(id, _)| !asked.told_asks.iter().any(|told| told == id)))
}

/// Whether somebody is still to answer what an asked thread asked in passing: while it is at work,
/// and once it is done only while it is with Ruddy (`with`, from `standing`), who hears of it with
/// the report. After that it is nobody's: the work was done without the answer, and a thread that
/// is over would ask for the user for good.
pub fn still_asks(thread: &Thread, with: Option<&str>) -> bool {
    at_work(thread) || with == Some("ruddy")
}

/// What the thread that asked is told when an asked thread's turn has ended.
fn report(thread: &Thread) -> String {
    let Some(asked) = &thread.asked else { return String::new() };
    let (said, steps) = last_turn(thread);
    let stopped = thread.halted().is_some();
    let closed = cut_off(thread);
    let how = match thread.status {
        Status::Failed => "failed",
        _ if stopped => match asked.stopped.as_deref() {
            Some("user") => "stopped by the user",
            Some("ruddy") => "stopped by you",
            _ => "stopped",
        },
        _ if closed => "cut off",
        _ => "finished",
    };
    let took = asked.took.map(|ms| format!(" after {}", span(ms))).unwrap_or_default();
    let why = if closed { ". Ruddy was closed while it worked, so its work may be unfinished" } else { "" };
    let said = if said.trim().is_empty() { "It said nothing at the end.".to_string() } else { said };
    let left = left_running(thread);
    // Its last words may be about something else: what it asked before them is not lost.
    let asks = if open_asks(thread).is_empty() { "" } else { ", still asking a question" };
    format!("[Report from {}, on {}: {how}{took}, {steps} steps{left}{asks}{why}.]\n{said}", asked.name, name_of(&thread.agent))
}

/// What goes with the report of a thread that ended its turn with questions open, where Ruddy may not
/// answer them: what they are. The user is no longer shown them, so it is for Ruddy to bring them up.
fn for_the_user(thread: &Thread) -> Option<String> {
    let open = open_asks(thread);
    let name = &thread.asked.as_ref()?.name;
    let then = format!("Its turn is over, and its question is the user's to answer. If it still matters, ask them here, and pass on what they say with `send {name} '<message>'`.");
    (!open.is_empty()).then(|| question_words(thread, &as_one(&open), &then))
}

/// What an asked thread's agent still has running in the background, for its report: it takes a
/// turn of its own when that ends, and reports again.
fn left_running(thread: &Thread) -> String {
    match thread.background_running() {
        0 => String::new(),
        left => format!(", {left} left running in the background"),
    }
}

fn state_line(thread: &Thread) -> String {
    let Some(asked) = &thread.asked else { return String::new() };
    let asks = !open_asks(thread).is_empty();
    let state = match thread.status {
        _ if !busy(thread) && restarting(thread) => format!("starting its step again{}", asked.restart.as_ref().map(on_words).map(|on| format!(", on {on}")).unwrap_or_default()),
        Status::Working => {
            let now = step_now(thread).map(|step| format!(", now: {step}")).unwrap_or_default();
            let asks = if asks { ", asking a question" } else { "" };
            format!("working for {}{asks}{now}", span(now_ms().saturating_sub(asked.since)))
        }
        Status::Waiting => {
            let wants = thread.items.iter().rev().find_map(|item| match item {
                Item::Approval { title, state: ApprovalState::Pending, .. } => Some(title.clone()),
                _ => None,
            });
            format!("waiting for an answer: {}", wants.unwrap_or_else(|| "a request".into()))
        }
        Status::Failed => "failed".to_string(),
        Status::Idle if cut_off(thread) => {
            format!("cut off{} when Ruddy was closed", asked.took.map(|ms| format!(" after {}", span(ms))).unwrap_or_default())
        }
        Status::Idle => {
            // Its turn is over, but its work may not be: the user can let it go on.
            let stopped = asked.stopped.as_deref() == Some("user") && thread.halted().is_some();
            let stopped = if stopped { " (stopped by the user)" } else { "" };
            // It went on without the answer: it waits for none.
            let asks = if asks { ", asked a question" } else { "" };
            format!("done{}{stopped}{}{asks}", asked.took.map(|ms| format!(" in {}", span(ms))).unwrap_or_default(), left_running(thread))
        }
    };
    format!("{} · {} · {state}", asked.name, name_of(&thread.agent))
}

/// The threads one thread asked for, oldest first, as they stand in the store: nothing is copied.
fn asked_by_ref<'a>(threads: &'a [Thread], lead: &'a str) -> impl Iterator<Item = &'a Thread> + 'a {
    threads.iter().filter(move |t| t.asked.as_ref().is_some_and(|asked| asked.by == lead))
}

/// Whether `pass` is the thread's own: the app's mark `m`, then the thread's pass.
fn matches_pass(thread: &Thread, pass: &str, m: &str) -> bool {
    thread.team.as_ref().is_some_and(|lead| !lead.pass.is_empty() && pass.strip_prefix(m) == Some(lead.pass.as_str()))
}

/// Whether an asked thread's turn is over and its report not yet given.
fn owes(thread: &Thread) -> bool {
    thread.asked.as_ref().is_some_and(|a| a.owes) && !busy(thread)
}

/// Takes the reports the threads `ids` owe, each marked as given under the store's lock: a
/// report is taken once, though a `wait` and the tick may look at the same moment. Returns
/// each thread's id and the words of its report, for the reports this call took. `answers`: Ruddy
/// may answer what they ask, and is told of it by `take_requests`.
fn take_reports<R: Runtime>(app: &AppHandle<R>, ids: &[String], answers: bool) -> Vec<(String, String)> {
    let mut said = Vec::new();
    for id in ids {
        let mut text = None;
        update_thread(app, id, true, |thread| {
            if !owes(thread) {
                return;
            }
            let said = report(thread);
            text = Some(match for_the_user(thread).filter(|_| !answers) {
                Some(question) => format!("{said}\n\n{question}"),
                None => said,
            });
            if let Some(asked) = thread.asked.as_mut() {
                asked.owes = false;
            }
        });
        if let Some(text) = text {
            said.push((id.clone(), text));
        }
    }
    said
}

/// A request an asked thread waits on: a step it wants allowed, or questions (`ask`).
struct Wanted<'a> {
    id: &'a str,
    title: &'a str,
    detail: &'a str,
    ask: Option<&'a Ask>,
}

/// The requests an asked thread waits on, the one that has waited longest first. A plan is the
/// user's to approve, so one is never passed on.
fn all_wanted(thread: &Thread) -> impl Iterator<Item = Wanted<'_>> {
    let waits = thread.status == Status::Waiting;
    thread.items.iter().filter(move |_| waits).filter_map(|item| match item {
        Item::Approval { id, title, detail, ask, plan: false, state: ApprovalState::Pending, .. } => Some(Wanted { id, title, detail, ask: ask.as_ref() }),
        _ => None,
    })
}

/// The request the thread that asked is told of: the one that has waited longest.
fn wanted(thread: &Thread) -> Option<Wanted<'_>> {
    all_wanted(thread).next()
}

/// The questions an asked thread waits on an answer to: the request's id, and what it asks.
fn waits_on(thread: &Thread) -> Option<(&str, &Ask)> {
    all_wanted(thread).find_map(|wanted| Some((wanted.id, wanted.ask?)))
}

/// Questions as the thread that asked reads them: numbered where there are several, each with its
/// options under it.
fn format_ask(ask: &Ask) -> String {
    let several = ask.questions.len() > 1;
    let one = |(at, question): (usize, &Question)| {
        let number = if several { format!("{}. ", at + 1) } else { String::new() };
        let header = Some(question.header.trim()).filter(|header| !header.is_empty()).map(|header| format!("[{header}] ")).unwrap_or_default();
        let many = if question.multi_select { " (pick one or more, with commas between)" } else { "" };
        let options = question.options.iter().map(|option| match option.description.trim() {
            "" => format!("\n- {}", option.label),
            more => format!("\n- {}: {more}", option.label),
        });
        format!("{number}{header}{}{many}{}", question.question.trim(), options.collect::<String>())
    };
    ask.questions.iter().enumerate().map(one).collect::<Vec<_>>().join("\n\n")
}

/// Every question a thread asked in passing that is open, as one: a message to it answers them all.
pub(crate) fn as_one(open: &[(&str, &Ask)]) -> Ask {
    Ask { questions: open.iter().flat_map(|(_, ask)| ask.questions.clone()).collect(), answers: Vec::new() }
}

/// What the thread that asked is told when an asked thread wants a step allowed.
fn request(thread: &Thread, title: &str, detail: &str) -> String {
    let Some(asked) = &thread.asked else { return String::new() };
    let name = &asked.name;
    let detail: String = detail.chars().take(2000).collect();
    format!("[Request from {name}, on {}: {title}]\n{detail}\nAnswer with the command: `allow {name}`, or `deny {name} '<why>'`. Left alone, it waits for the user.", name_of(&thread.agent))
}

/// A question of an asked thread as the thread that asked reads it, and under it what to do about it.
fn question_words(thread: &Thread, ask: &Ask, then: &str) -> String {
    let Some(asked) = &thread.asked else { return String::new() };
    let said: String = format_ask(ask).chars().take(2000).collect();
    format!("[Question from {}, on {}]\n{said}\n{then}", asked.name, name_of(&thread.agent))
}

/// What the thread that asked is told when an asked thread asks a question: with the options to pick
/// from, how many answers `answer` takes, and what comes of leaving it alone. `passing`: it asked
/// and went on, so the user is shown the question only until its turn ends (`still_asks`).
fn question(thread: &Thread, ask: &Ask, passing: bool) -> String {
    let Some(asked) = &thread.asked else { return String::new() };
    let name = &asked.name;
    let how = match ask.questions.len() {
        0 | 1 => format!("Answer with the command: `answer {name} '<reply>'` (pick an option or write your own)."),
        n => format!("Answer all {n} questions in order with: `answer {name} {}`.", answers_of(n)),
    };
    let left = match passing {
        false => "Left alone, it waits for the user.".to_string(),
        true if at_work(thread) => format!("Left alone, it waits for the user until {name} finishes."),
        true => "Its turn is over: `answer` starts it again. If only the user can decide, ask them here.".to_string(),
    };
    question_words(thread, ask, &format!("{how} {left}"))
}

/// `'<answer 1>' '<answer 2>'`: how `n` answers are written in a call.
fn answers_of(n: usize) -> String {
    (1..=n).map(|at| format!("'<answer {at}>'")).collect::<Vec<_>>().join(" ")
}

/// Whether an asked thread waits on a request the thread that asked has not been told of.
fn untold_request(thread: &Thread) -> bool {
    wanted(thread).is_some_and(|wanted| thread.asked.as_ref().is_some_and(|a| a.told.as_deref() != Some(wanted.id)))
}

/// Whether the thread that asked is told what an asked thread asks in passing: while it works, and
/// along with the report of the turn it asked in. A question whose report was given before is
/// nobody's to answer: it starts no turn of a thread that was done with it long ago.
fn passes_on(thread: &Thread) -> bool {
    busy(thread) || thread.asked.as_ref().is_some_and(|asked| asked.owes)
}

/// Whether there are questions asked in passing to tell. Not while the thread waits on others:
/// `answer` is for those then, and these are told once they have their answer.
fn untold_ask(thread: &Thread) -> bool {
    passes_on(thread) && waits_on(thread).is_none() && has_untold_ask(thread)
}

/// Whether an asked thread has anything the thread that asked is to be told of: a request, or a
/// question in passing.
fn untold(thread: &Thread) -> bool {
    untold_request(thread) || untold_ask(thread)
}

/// The most ids of answered requests, and of questions told or left, a thread keeps.
const IDS_MOST: usize = 200;

/// Adds ids to such a list, each once: the oldest go where there are too many.
fn keep_ids(list: &mut Vec<String>, ids: impl IntoIterator<Item = String>) {
    for id in ids {
        if !list.contains(&id) {
            list.push(id);
        }
    }
    let over = list.len().saturating_sub(IDS_MOST);
    list.drain(..over);
}

/// Takes the questions a thread asked in passing, marked as told: every one that is open, as the
/// next message to it answers them all. None where there is nothing new among them.
fn take_ask(thread: &mut Thread) -> Option<String> {
    if !untold_ask(thread) {
        return None;
    }
    let open = open_asks(thread);
    let said = question(thread, &as_one(&open), true);
    let ids: Vec<String> = open.iter().map(|(id, _)| id.to_string()).collect();
    keep_ids(&mut thread.asked.as_mut()?.told_asks, ids);
    Some(said)
}

/// Takes the request a thread waits on, marked as told.
fn take_request(thread: &mut Thread) -> Option<String> {
    if !untold_request(thread) {
        return None;
    }
    let wanted = wanted(thread)?;
    let said = match wanted.ask {
        Some(ask) => question(thread, ask, false),
        None => request(thread, wanted.title, wanted.detail),
    };
    let id = wanted.id.to_string();
    thread.asked.as_mut()?.told = Some(id);
    Some(said)
}

/// Takes the requests and questions of the threads `ids` that the thread that asked has not been
/// told of, each marked as told under the store's lock: it is told once, though a `wait` and the
/// tick may look at the same moment. Returns each thread's id and the words of what it asks, for
/// those this call took. Called before `take_reports`, as a question is told with its turn's report
/// at the latest.
fn take_requests<R: Runtime>(app: &AppHandle<R>, ids: &[String]) -> Vec<(String, String)> {
    let mut said = Vec::new();
    for id in ids {
        let mut told = Vec::new();
        update_thread(app, id, true, |thread| told = take_request(thread).into_iter().chain(take_ask(thread)).collect());
        if !told.is_empty() {
            said.push((id.clone(), told.join("\n\n")));
        }
    }
    said
}

/// Rung whenever a leading thread or one it asked for changes, so that a `wait` looks again at
/// once instead of at its next poll. The count goes up with each ring: a `wait` that read it
/// before it looked at the store sleeps only while it is unchanged, so no ring is missed.
/// Never taken while the store is locked, nor the store while it is.
static WAIT_SIGNAL: OnceLock<(Mutex<u64>, Condvar)> = OnceLock::new();

fn wait_signal() -> &'static (Mutex<u64>, Condvar) {
    WAIT_SIGNAL.get_or_init(|| (Mutex::new(0), Condvar::new()))
}

fn signal_count() -> MutexGuard<'static, u64> {
    wait_signal().0.lock().unwrap_or_else(|err| err.into_inner())
}

#[cfg(test)]
thread_local! {
    /// How many times `wake` was called on this thread: what a test of its own rang, whatever
    /// other tests ring at the same time.
    static WAKES_HERE: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Wakes every `wait` that is running. Call it with the store unlocked.
pub fn wake() {
    #[cfg(test)]
    WAKES_HERE.with(|wakes| wakes.set(wakes.get() + 1));
    let mut count = signal_count();
    *count = count.wrapping_add(1);
    wait_signal().1.notify_all();
}

/// Leading threads with a `wait` of theirs running, and how many: what their agents ask
/// reaches them from it.
static WAITS: OnceLock<Mutex<HashMap<String, usize>>> = OnceLock::new();

/// A `wait` that is running, counted for its thread until it returns.
struct Waiting(String);

impl Waiting {
    fn start(lead: &str) -> Self {
        *WAITS.get_or_init(Default::default).lock().unwrap().entry(lead.to_string()).or_default() += 1;
        Self(lead.to_string())
    }
}

impl Drop for Waiting {
    fn drop(&mut self) {
        let mut waits = WAITS.get_or_init(Default::default).lock().unwrap();
        if let Some(count) = waits.get_mut(&self.0) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                waits.remove(&self.0);
            }
        }
    }
}

/// Whether a leading thread is waiting on its team: a `wait` of its own has reached the app, or
/// the step it is on is one, on its way.
fn waiting(lead: &Thread) -> bool {
    WAITS.get().is_some_and(|waits| waits.lock().unwrap().contains_key(&lead.id))
        || lead.items.iter().rev().take(8).any(|item| matches!(item, Item::Tool { state: ToolState::Running, summary, .. } if summary.contains("ruddy wait")))
}

/// Whether a request can reach a leading thread in the middle of its turn, as a message it reads
/// after the step it is on. Not where it waits on the user, or on a `wait` of its own (which
/// gets it), nor on DeepSeek Harness, which reads nothing in the middle of a turn.
fn reachable(lead: &Thread) -> bool {
    lead.status == Status::Working && lead.agent != crate::dsh::ID && !waiting(lead)
}

/// Whether the thread that asked was told of every one of these questions, and whether it left every
/// one alone. A newer one, asked after earlier ones were left, is with Ruddy until told and left too.
fn told_and_left(asked: &Asked, open: &[(&str, &Ask)]) -> (bool, bool) {
    let all = |ids: &[String]| open.iter().all(|(one, _)| ids.iter().any(|kept| kept == one));
    (all(&asked.told_asks), all(&asked.left_asks))
}

/// Whether where an asked thread's request or question stands goes by the turns of the thread that
/// asked: its card is shown again as one starts or ends (`keep_standing`). Of one that is done, only
/// while its question is on its way to Ruddy or with it: after that nobody is asked any more, and
/// a team of hundreds is not sent to the window again each time.
fn stands_by_lead(thread: &Thread) -> bool {
    if thread.status == Status::Waiting {
        return true;
    }
    let open = open_asks(thread);
    let Some(asked) = thread.asked.as_ref().filter(|_| !open.is_empty()) else { return false };
    let (was_told, was_left) = told_and_left(asked, &open);
    at_work(thread) || (!was_left && (was_told || asked.owes))
}

/// Where an asked thread's request stands while the thread that asked may answer it: with
/// Ruddy (`ruddy`), or left to the user by a Ruddy that was told of it and ended its turn
/// (`left`). None where the user is the one to answer: Ruddy may not, or cannot be told. With no
/// request that it waits on, this is of the open questions it asked in passing, keyed by the newest:
/// once it is done, those not with Ruddy are nobody's (`still_asks`).
pub fn standing(thread: &Thread, lead: Option<&Thread>) -> Option<(String, &'static str)> {
    let lead = lead.filter(|lead| answers(lead))?;
    let asked = thread.asked.as_ref()?;
    let (id, was_told, was_left) = match wanted(thread) {
        Some(Wanted { id, .. }) => (id, asked.told.as_deref() == Some(id), asked.left.as_deref() == Some(id)),
        None => {
            let open = open_asks(thread);
            let (id, _) = *open.last()?;
            let (was_told, was_left) = told_and_left(asked, &open);
            // Its agent may be done, with no turn to end: it is not with a Ruddy that will not hear of
            // it, nor with one the user stopped.
            let held = lead.team.as_ref().is_some_and(|led| led.held);
            if !was_left && (held || (!was_told && !passes_on(thread))) {
                return None;
            }
            (id, was_told, was_left)
        }
    };
    if was_left {
        return Some((id.to_string(), "left"));
    }
    match (was_told, lead.status) {
        (_, Status::Working | Status::Waiting) | (false, Status::Idle) => Some((id.to_string(), "ruddy")),
        (true, _) => Some((id.to_string(), "left")),
        _ => None,
    }
}

/// What a request of an asked thread asks for, in a line.
fn what_of(thread: &Thread, approval: &str) -> Option<String> {
    thread.asked.as_ref()?;
    thread.items.iter().find_map(|item| match item {
        Item::Approval { id, ask: Some(ask), plan: false, .. } if id == approval && !ask.answers.is_empty() => {
            Some(answered_with(&ask.questions, &ask.answers))
        }
        Item::Approval { id, title, detail, plan: false, .. } if id == approval => {
            Some(detail.lines().find(|line| !line.trim().is_empty()).unwrap_or(title).trim().chars().take(200).collect())
        }
        _ => None,
    })
}

/// Keeps how a request of an asked thread was answered, for its card and its own thread.
fn keep_answer<R: Runtime>(app: &AppHandle<R>, thread: &str, id: &str, what: String, allowed: bool, by: &str, why: Option<String>) {
    update_thread(app, thread, true, |thread| {
        let question = thread.items.iter().any(|item| matches!(item, Item::Approval { id: mine, ask: Some(_), .. } | Item::Text { id: mine, ask: Some(_), .. } if mine == id));
        if let Some(asked) = thread.asked.as_mut() {
            if by == "ruddy" {
                keep_ids(&mut asked.ruddy, [id.to_string()]);
            }
            asked.last = Some(Answered { id: id.to_string(), what, allowed, by: by.to_string(), question, why, at: now_ms() });
        }
    });
}

/// The step of a leading thread that gave an answer says what it was, in place of the command.
fn say_on_step<R: Runtime>(app: &AppHandle<R>, lead: &str, verb: &str, name: &str, said: String) {
    let ran = format!("Ran ruddy {verb} {name}");
    update_thread(app, lead, true, |lead| {
        let from = lead.items.len().saturating_sub(8);
        let step = lead.items[from..].iter_mut().rev().find_map(|item| match item {
            Item::Tool { summary, state: ToolState::Running, .. } if *summary == ran || summary.starts_with(&format!("{ran} ")) => Some(summary),
            _ => None,
        });
        if let Some(summary) = step {
            *summary = said;
        }
    });
}

/// What questions were answered with, in a line: "Which database? → Postgres", one after another.
/// Replies that do not match the questions one by one stand by themselves.
fn answered_with(questions: &[Question], replies: &[String]) -> String {
    let words = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
    let all: Vec<String> = if questions.len() == replies.len() {
        questions.iter().zip(replies).map(|(question, reply)| format!("{} → {}", words(if question.header.trim().is_empty() { &question.question } else { &question.header }), words(reply))).collect()
    } else {
        replies.iter().map(|reply| words(reply)).collect()
    };
    all.join(" · ").chars().take(200).collect()
}

/// The message that answers questions asked in passing: a reply by itself, or each under its question
/// where there is one for each (`turns.ts` `askReply`).
fn reply_to(questions: &[Question], replies: &[String]) -> String {
    if replies.len() > 1 && replies.len() == questions.len() {
        return questions.iter().zip(replies).map(|(question, reply)| format!("{}\n{reply}", question.question)).collect::<Vec<_>>().join("\n\n");
    }
    replies.join("\n")
}

/// The user answered a request themself. Kept where the thread is one Ruddy asked for.
pub fn answered_by_user<R: Runtime>(app: &AppHandle<R>, thread_id: &str, approval_id: &str, allowed: bool) {
    let what = {
        let state = app.state::<AppState>();
        let store = state.store.lock().unwrap();
        store.data.threads.iter().find(|t| t.id == thread_id).and_then(|t| what_of(t, approval_id))
    };
    if let Some(what) = what {
        keep_answer(app, thread_id, approval_id, what, allowed, "you", None);
    }
}

/// Leading threads as the last tick found them: at work or not.
static WAS_BUSY: OnceLock<Mutex<HashMap<String, bool>>> = OnceLock::new();

/// What Ruddy was told of and left to the user, by id: the request an agent waits on, or questions
/// it asked in passing.
enum Left {
    Request(String),
    Asks(Vec<String>),
}

/// Keeps the cards of waiting agents true to the thread that asked. One whose request Ruddy
/// was told of is left to the user once Ruddy's turn has ended. And when a leading thread
/// starts or ends a turn, its waiting agents are shown again: where they stand goes by it.
/// `leads` is each leading thread, whether it is at work, and its waiting agents, those whose
/// question in passing goes by it among them (`stands_by_lead`); `left` the agents and what is now
/// left to the user. Both as `tick` read them from the store.
fn keep_standing<R: Runtime>(app: &AppHandle<R>, leads: Vec<(String, bool, Vec<String>)>, left: Vec<(String, Left)>) {
    let mut again: Vec<String> = Vec::new();
    {
        let mut was = WAS_BUSY.get_or_init(Default::default).lock().unwrap();
        was.retain(|id, _| leads.iter().any(|(lead, ..)| lead == id));
        for (lead, now, waiting) in leads {
            if was.insert(lead, now) != Some(now) {
                again.extend(waiting);
            }
        }
    }
    for (thread, left) in left {
        again.retain(|other| other != &thread);
        update_thread(app, &thread, true, |thread| {
            if let Some(asked) = thread.asked.as_mut() {
                match left {
                    Left::Request(id) => asked.left = Some(id),
                    Left::Asks(ids) => keep_ids(&mut asked.left_asks, ids),
                }
            }
        });
    }
    for id in again {
        update_thread(app, &id, false, |_| {});
    }
}

/// Whether the user lets this leading thread answer for the agents it asked.
fn answers(lead: &Thread) -> bool {
    lead.team.as_ref().and_then(|lead| lead.now.as_ref()).is_some_and(|team| team.answers)
}

/// What one leading thread is handed by the tick: the reports its agents owe and the requests and
/// questions it may answer, by the threads' ids.
struct Hand {
    lead: String,
    project: String,
    options: RunOptions,
    /// It may answer what they ask.
    answers: bool,
    owing: Vec<String>,
    asking: Vec<String>,
}

/// Sends the reports that are owed to every leading thread that is idle, and the requests
/// it may answer. Each message starts that thread's next turn, as one of the user's would.
///
/// The store is read once, under its lock, for what there is to do; nothing is copied but ids and
/// the options a message goes with. Where there is nothing, nothing is written.
pub fn tick<R: Runtime>(app: &AppHandle<R>) -> usize {
    let (leads, left, to_restart, idle, live) = {
        let state = app.state::<AppState>();
        let store = state.store.lock().unwrap();
        let threads = &store.data.threads;
        let mut leads = Vec::new();
        let mut left = Vec::new();
        let mut idle = Vec::new();
        let mut live = Vec::new();
        for lead in threads.iter().filter(|t| t.team.is_some()) {
            let waiting = asked_by_ref(threads, &lead.id).filter(|t| stands_by_lead(t)).map(|t| t.id.clone()).collect();
            leads.push((lead.id.clone(), busy(lead), waiting));
            let held = lead.team.as_ref().is_some_and(|l| l.held);
            let answers = answers(lead);
            if !busy(lead) && answers {
                for thread in asked_by_ref(threads, &lead.id) {
                    let Some(asked) = thread.asked.as_ref() else { continue };
                    if let Some(id) = wanted(thread).map(|wanted| wanted.id).filter(|id| asked.told.as_deref() == Some(*id) && asked.left.as_deref() != Some(*id)) {
                        left.push((thread.id.clone(), Left::Request(id.to_string())));
                    }
                    let among = |ids: &[String], id: &str| ids.iter().any(|one| one == id);
                    let asks: Vec<String> = open_asks(thread)
                        .into_iter()
                        .filter(|(id, _)| among(&asked.told_asks, id) && !among(&asked.left_asks, id))
                        .map(|(id, _)| id.to_string())
                        .collect();
                    if !asks.is_empty() {
                        left.push((thread.id.clone(), Left::Asks(asks)));
                    }
                }
            }
            if held {
                continue;
            }
            let hand = |owing: Vec<String>, asking: Vec<String>| Hand {
                lead: lead.id.clone(),
                project: lead.project_id.clone(),
                options: lead.team.as_ref().map(|l| l.options.clone()).unwrap_or_default(),
                answers,
                owing,
                asking,
            };
            if lead.status == Status::Idle {
                let owing: Vec<String> = asked_by_ref(threads, &lead.id).filter(|t| owes(t)).map(|t| t.id.clone()).collect();
                let asking: Vec<String> = if answers { asked_by_ref(threads, &lead.id).filter(|t| untold(t)).map(|t| t.id.clone()).collect() } else { Vec::new() };
                if !owing.is_empty() || !asking.is_empty() {
                    idle.push(hand(owing, asking));
                }
            } else if answers && reachable(lead) {
                let asking: Vec<String> = asked_by_ref(threads, &lead.id).filter(|t| untold(t)).map(|t| t.id.clone()).collect();
                if !asking.is_empty() {
                    live.push(hand(Vec::new(), asking));
                }
            }
        }
        // Workers stopped to go on with other options, idle now. Not while their manager is stopped.
        let to_restart: Vec<(String, String)> = threads
            .iter()
            .filter(|t| restarting(t) && !busy(t))
            .filter(|t| {
                let by = t.asked.as_ref().map_or("", |asked| asked.by.as_str());
                !threads.iter().any(|lead| lead.id == by && lead.team.as_ref().is_some_and(|l| l.held))
            })
            .map(|t| (t.id.clone(), t.project_id.clone()))
            .collect();
        (leads, left, to_restart, idle, live)
    };
    keep_standing(app, leads, left);
    let mut sent = start_again(app, &to_restart);
    for hand in idle {
        let asking = take_requests(app, &hand.asking);
        let owing = take_reports(app, &hand.owing, hand.answers);
        if owing.is_empty() && asking.is_empty() {
            continue;
        }
        // One that is done can still ask something: it is named once.
        let mut about: Vec<String> = Vec::new();
        for (id, _) in owing.iter().chain(&asking) {
            if !about.contains(id) {
                about.push(id.clone());
            }
        }
        let text = owing.into_iter().chain(asking).map(|(_, said)| said).collect::<Vec<_>>().join("\n\n");
        let how = How { by: Some("team".into()), about, ..Default::default() };
        match crate::dispatch_as(app, &hand.project, &text, Choice::Resume { thread_id: hand.lead.clone() }, hand.options, Vec::new(), how) {
            Ok(_) => sent += 1,
            Err(err) => update_thread(app, &hand.lead, true, |thread| thread.notice(format!("A report could not be handed over: {err}"))),
        }
    }
    // A leading thread at work is not kept waiting for its next `wait` or the end of its turn:
    // a request reaches it as a message, read after the step it is on. Reports still wait.
    for hand in live {
        let asking = take_requests(app, &hand.asking);
        if asking.is_empty() {
            continue;
        }
        let about: Vec<String> = asking.iter().map(|(id, _)| id.clone()).collect();
        let text = asking.into_iter().map(|(_, said)| said).collect::<Vec<_>>().join("\n\n");
        let how = How { by: Some("team".into()), about, ..Default::default() };
        match crate::dispatch_as(app, &hand.project, &text, Choice::Resume { thread_id: hand.lead.clone() }, hand.options, Vec::new(), how) {
            Ok(_) => sent += 1,
            Err(err) => update_thread(app, &hand.lead, true, |thread| thread.notice(format!("A request could not be handed over: {err}"))),
        }
    }
    sent
}

/// Stops every thread a thread asked for that is still at work: the user stopped them. One that was
/// to start its step again does not.
pub fn stop_asked<R: Runtime>(app: &AppHandle<R>, lead: &str) {
    let ids: Vec<String> = {
        let state = app.state::<AppState>();
        let store = state.store.lock().unwrap();
        asked_by_ref(&store.data.threads, lead).filter(|t| at_work(t)).map(|t| t.id.clone()).collect()
    };
    for id in ids {
        stopping(app, &id);
        crate::runner::stop(app, &id);
    }
}

/// What the user stopped wakes nobody. Called before the thread is stopped. One Ruddy leads is
/// held: what its agents report waits for the user's next message in it, and a `wait` it left
/// running gets nothing. One Ruddy asked for says in its report that the user stopped it.
pub fn stopping<R: Runtime>(app: &AppHandle<R>, id: &str) {
    update_thread(app, id, true, |thread| {
        if let Some(lead) = thread.team.as_mut() {
            lead.held = true;
        }
        let at_work = busy(thread);
        if let Some(asked) = thread.asked.as_mut() {
            if at_work {
                asked.stopped = Some("user".into());
            }
            // Stopped before it started its step again: it does not, and its report says so.
            if asked.restart.take().is_some() && !at_work {
                asked.stopped = Some("user".into());
                asked.owes = true;
            }
        }
    });
}

/// The reports kept for a held thread, marked as given: the user's message that lifts the hold
/// takes them to its agent, ahead of the user's words, so that they start no turn of their own.
pub fn kept_reports(threads: &mut [Thread], lead: &str) -> Option<String> {
    if !threads.iter().any(|t| t.id == lead && t.team.as_ref().is_some_and(|l| l.held)) {
        return None;
    }
    let answers = threads.iter().find(|t| t.id == lead).is_some_and(answers);
    let mut said = Vec::new();
    for thread in threads.iter_mut().filter(|t| t.asked.as_ref().is_some_and(|a| a.by == lead && a.owes) && !busy(t)) {
        said.push(report(thread));
        // What it still asks goes along: it is told with this report or not at all.
        said.extend(if answers { take_ask(thread) } else { for_the_user(thread) });
        if let Some(asked) = thread.asked.as_mut() {
            asked.owes = false;
        }
    }
    (!said.is_empty()).then(|| format!("The user stopped this thread's last turn. What the swarm reported since:\n\n{}\n\n", said.join("\n\n")))
}

/// What a thread the user stopped is told when something it left running calls.
const HELD: &str = "The user stopped this thread. Do nothing more until they write again.";

/// The app's mark in a pass and in the socket's name: eight letters from its data folder,
/// so a second copy of the app is not mistaken for this one.
fn mark() -> String {
    CTL.get().map(|ctl| ctl.mark.clone()).unwrap_or_else(|| "00000000".into())
}

struct Ctl {
    mark: String,
}

static CTL: OnceLock<Ctl> = OnceLock::new();

fn mark_of(data: &Path) -> String {
    // FNV-1a, enough to tell two folders apart.
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in data.to_string_lossy().bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{:08x}", hash as u32)
}

fn socket_of(mark: &str) -> PathBuf {
    ctl_dir().join(format!("ruddy-ctl-{mark}.sock"))
}

fn spool_of(mark: &str) -> PathBuf {
    ctl_dir().join(format!("ruddy-ctl-{mark}.q"))
}

/// Where the way in is: `/tmp` on macOS; on Windows the user's own local app data, found the
/// same way by the app and by the command whatever an agent's shell did to TEMP.
fn ctl_dir() -> PathBuf {
    #[cfg(windows)]
    {
        let dir = dirs::data_local_dir().unwrap_or_else(std::env::temp_dir).join("ruddy");
        let _ = std::fs::create_dir_all(&dir);
        dir
    }
    #[cfg(not(windows))]
    PathBuf::from("/tmp")
}

/// Only this user may reach the way in. On Windows the folder it is in is the user's alone.
fn private(path: &Path, mode: u32) {
    #[cfg(unix)]
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode));
    #[cfg(not(unix))]
    let _ = (path, mode);
}

/// Opens the way in for the command, and keeps reports moving while Ruddy runs.
pub fn start<R: Runtime>(app: AppHandle<R>, data: &Path) {
    let mark = mark_of(data);
    if CTL.set(Ctl { mark: mark.clone() }).is_err() {
        return;
    }
    let socket = socket_of(&mark);
    let _ = std::fs::remove_file(&socket);
    match UnixListener::bind(&socket) {
        Ok(listener) => {
            private(&socket, 0o600);
            let app = app.clone();
            std::thread::spawn(move || {
                for stream in listener.incoming().flatten() {
                    let app = app.clone();
                    std::thread::spawn(move || serve(&app, stream));
                }
            });
        }
        Err(err) => eprintln!("ruddy: the swarm command cannot reach the app ({}: {err})", socket.display()),
    }
    // Requests left as files, by a command whose sandbox let it open no socket.
    let spool = spool_of(&mark);
    let _ = std::fs::create_dir_all(&spool);
    private(&spool, 0o700);
    {
        let app = app.clone();
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_millis(150));
            drain(&app, &spool);
        });
    }
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(1));
        tick(&app);
    });
}

/// Answers the requests that were left as files, each beside its request.
fn drain<R: Runtime>(app: &AppHandle<R>, spool: &Path) {
    let Ok(entries) = std::fs::read_dir(spool) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("req") {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else { continue };
        let _ = std::fs::remove_file(&path);
        let app = app.clone();
        std::thread::spawn(move || {
            let answer = answer_to(&app, &text);
            let tmp = path.with_extension("tmp");
            if std::fs::write(&tmp, answer.to_string()).is_ok() {
                let _ = std::fs::rename(&tmp, path.with_extension("res"));
            }
        });
    }
}

fn serve<R: Runtime>(app: &AppHandle<R>, stream: UnixStream) {
    let mut line = String::new();
    let Ok(read) = stream.try_clone() else { return };
    if BufReader::new(read).read_line(&mut line).is_err() {
        return;
    }
    let answer = answer_to(app, &line);
    let mut stream = stream;
    let _ = writeln!(stream, "{answer}");
}

fn answer_to<R: Runtime>(app: &AppHandle<R>, request: &str) -> Value {
    let request: Value = serde_json::from_str(request).unwrap_or(Value::Null);
    let pass = request["pass"].as_str().unwrap_or_default();
    let args: Vec<String> = request["args"].as_array().into_iter().flatten().filter_map(|a| a.as_str().map(str::to_string)).collect();
    match handle(app, pass, &args) {
        Ok(out) => json!({ "code": 0, "out": out }),
        Err(out) => json!({ "code": 1, "out": out }),
    }
}

const USAGE: &str = "Use one of: agents, spawn --agent <id> --name <short-name> '<brief>', list, wait [--timeout <seconds>] [<name> …], read <name>, send <name> '<message>', stop <name>, answer <name> '<reply>' ['<reply 2>' …], allow <name>, deny <name> '<why>'.";

/// Does what one call of the command asks, for the thread whose pass it shows.
///
/// A leading thread on DeepSeek Harness reads nothing in the middle of a turn: a change of its team
/// comes with what its next command prints, whatever the command, once.
pub fn handle<R: Runtime>(app: &AppHandle<R>, pass: &str, args: &[String]) -> Result<String, String> {
    let answer = handle_call(app, pass, args);
    let m = mark();
    let lead = {
        let state = app.state::<AppState>();
        let store = state.store.lock().unwrap();
        store.data.threads.iter().find(|t| t.agent == crate::dsh::ID && matches_pass(t, pass, &m)).map(|t| t.id.clone())
    };
    let Some(lead) = lead else {
        return answer;
    };
    let told = take_changes(app, &lead);
    if told.is_empty() {
        return answer;
    }
    let told = told.join("\n\n");
    match answer {
        Ok(out) => Ok(format!("{told}\n\n{out}")),
        Err(out) => Err(format!("{told}\n\n{out}")),
    }
}

/// The changes of the team a leading thread has not read, marked as read: their words, oldest first.
/// Marked under the store's lock, so two calls at once take each one once.
fn take_changes<R: Runtime>(app: &AppHandle<R>, lead: &str) -> Vec<String> {
    let mut told = Vec::new();
    update_thread(app, lead, true, |thread| {
        let unread: Vec<(String, String)> = thread
            .items
            .iter()
            .filter(|item| crate::model::is_change(item))
            .filter_map(|item| match item {
                Item::User { id, text, follow_up: Some(FollowUp::Queued | FollowUp::Held), .. } => Some((id.clone(), text.clone())),
                _ => None,
            })
            .collect();
        for (id, text) in unread {
            thread.mark_read(&id);
            told.push(text);
        }
    });
    told
}

/// What a message to an asked thread needs to know of it and of its lead, read under the store's lock.
struct Reach {
    thread: String,
    project: String,
    agent: String,
    options: RunOptions,
    lead_agent: String,
    lead_mode: Option<String>,
    /// Whether the team gives the thread's agent full control.
    full: bool,
}

fn reach(lead: &Thread, thread: &Thread) -> Reach {
    let led = lead.team.as_ref();
    Reach {
        thread: thread.id.clone(),
        project: thread.project_id.clone(),
        agent: thread.agent.clone(),
        options: thread.asked.as_ref().map(|asked| asked.options.clone()).unwrap_or_default(),
        lead_agent: lead.agent.clone(),
        lead_mode: led.and_then(|l| l.options.mode.clone()),
        full: led.and_then(|l| l.now.as_ref()).and_then(|t| t.members.get(&thread.agent)).is_some_and(|m| m.on && m.full),
    }
}

/// What the leading thread a `spawn` starts a worker for gives it.
struct SpawnFrom {
    id: String,
    agent: String,
    title: String,
    project: String,
    team: Lead,
    /// The names already taken.
    names: Vec<String>,
}

/// What a call does once the store is free again: what it read under the lock, and no more.
enum Action {
    Done(Result<String, String>),
    Spawn(SpawnFrom),
    Wait { lead: String, answers: bool },
    Answer { name: String, allow: bool, thread: String, approval: String, title: String, what: String, why: Option<String>, lead: String, reach: Option<Reach> },
    /// Replies to the questions a worker waits on. `what`: them, in a line.
    Reply { name: String, thread: String, approval: String, replies: Vec<String>, what: String, lead: String },
    /// A message to a worker that answers what it asked in passing. `ask`: the oldest question it answers.
    ReplyInPassing { name: String, ask: String, text: String, what: String, lead: String, reach: Reach },
    Send { name: String, reach: Reach },
    Stop { name: String, thread: String, busy: bool },
}

fn handle_call<R: Runtime>(app: &AppHandle<R>, pass: &str, args: &[String]) -> Result<String, String> {
    let (verb, rest) = args.split_first().ok_or(USAGE)?;
    let m = mark();
    let action = {
        let state = app.state::<AppState>();
        let store = state.store.lock().unwrap();
        plan_call(&store.data.threads, pass, &m, verb, rest)
    };
    match action {
        Action::Done(answer) => answer,
        Action::Spawn(from) => spawn(app, &from, rest),
        Action::Wait { lead, answers } => wait(app, &lead, answers, rest),
        Action::Answer { name, allow, thread, approval, title, what, why, lead, reach } => {
            // The first answer stands: if the user got there first, this one is told so.
            crate::runner::answer(app, &thread, &approval, if allow { crate::runner::Answer::Once } else { crate::runner::Answer::Deny })?;
            keep_answer(app, &thread, &approval, what.clone(), allow, "ruddy", why.clone());
            say_on_step(app, &lead, if allow { "allow" } else { "deny" }, &name, format!("{} {name}: {what}", if allow { "Allowed" } else { "Denied" }));
            if allow {
                return Ok(format!("Allowed: {title}. {name} goes on."));
            }
            // Why it was denied goes to the agent as a message, in its turn if it is still in one.
            if let (Some(why), Some(reach)) = (why, reach) {
                let options = asked_options(app, &reach);
                let how = How { by: Some("ruddy".into()), ..Default::default() };
                crate::dispatch_as(app, &reach.project, &format!("That was denied: {why}"), Choice::Resume { thread_id: thread.clone() }, options, Vec::new(), how)?;
                // Where that message began a turn of its own, the answer still belongs to it.
                update_thread(app, &thread, true, |thread| {
                    if let Some(last) = thread.asked.as_mut().and_then(|asked| asked.last.as_mut()) {
                        last.at = now_ms();
                    }
                });
            }
            Ok(format!("Denied: {title}. {name} was told."))
        }
        Action::Reply { name, thread, approval, replies, what, lead } => {
            // The first answer stands here too.
            crate::runner::answer_questions(app, &thread, &approval, replies)?;
            keep_answer(app, &thread, &approval, what.clone(), true, "ruddy", None);
            say_on_step(app, &lead, "answer", &name, format!("Answered {name}: {what}"));
            Ok(format!("Answered {name}. It goes on."))
        }
        Action::ReplyInPassing { name, ask, text, what, lead, reach } => {
            let options = asked_options(app, &reach);
            let how = How { by: Some("ruddy".into()), ..Default::default() };
            crate::dispatch_as(app, &reach.project, &text, Choice::Resume { thread_id: reach.thread.clone() }, options, Vec::new(), how)?;
            // Kept after the message: where that began a turn, the answer belongs to it.
            keep_answer(app, &reach.thread, &ask, what.clone(), true, "ruddy", None);
            say_on_step(app, &lead, "answer", &name, format!("Answered {name}: {what}"));
            Ok(format!("Answered {name}. Its reply was sent."))
        }
        Action::Send { name, reach } => {
            let [_, message] = rest else { return Err(USAGE.into()) };
            let options = asked_options(app, &reach);
            let how = How { by: Some("ruddy".into()), ..Default::default() };
            crate::dispatch_as(app, &reach.project, message, Choice::Resume { thread_id: reach.thread.clone() }, options, Vec::new(), how)?;
            Ok(format!("Sent to {name}. Its report reaches you when its turn ends."))
        }
        Action::Stop { name, thread, busy: at_work } => {
            update_thread(app, &thread, true, |thread| {
                if let Some(asked) = thread.asked.as_mut() {
                    asked.stopped = Some("ruddy".into());
                    // Stopped before it started its step again: it does not, and reports.
                    if asked.restart.take().is_some() && !at_work {
                        asked.owes = true;
                    }
                }
            });
            crate::runner::stop(app, &thread);
            Ok(format!("Stopped {name}."))
        }
    }
}

/// What a call asks for, read from the store as it stands, under its lock: what only reads is
/// answered here; what changes or waits is left as an `Action` for once the lock is let go.
fn plan_call(threads: &[Thread], pass: &str, m: &str, verb: &str, rest: &[String]) -> Action {
    let Some(lead) = threads.iter().find(|t| matches_pass(t, pass, m)) else {
        return Action::Done(Err("Ruddy does not know this thread by that command any more. Use the command from the latest message.".into()));
    };
    let Some(team) = lead.team.as_ref() else { return Action::Done(Err(USAGE.into())) };
    let mine = || asked_by_ref(threads, &lead.id);
    let named = |name: &str| mine().filter(|t| t.asked.as_ref().is_some_and(|a| a.name == name)).last().ok_or(format!("Nobody here is called “{name}”. `list` names them."));
    if team.held && matches!(verb, "spawn" | "send" | "wait" | "answer" | "allow" | "deny") {
        return Action::Done(Err(HELD.into()));
    }
    let done = |answer: Result<String, String>| Action::Done(answer);
    const USERS: &str = "The user answers what the swarm asks to be allowed. Leave this one to them.";
    // Nothing more goes to an agent the user took off the team. Its report still comes back.
    let off = |name: &str, thread: &Thread| {
        let nobody = Team::default();
        let now = team.now.as_ref().unwrap_or(&nobody);
        let on = now.members.get(&thread.agent).is_some_and(|m| m.on);
        (!on).then(|| format!("{name} works on {}, which is off the swarm now: nothing more goes to it. Its report still reaches you. Who is on the swarm:\n{}", name_of(&thread.agent), list_of(now)))
    };
    match verb {
        "agents" => done(Ok(list_of(team.now.as_ref().unwrap_or(&Team::default())))),
        "list" => {
            if mine().next().is_none() {
                return done(Ok("Nobody has been asked yet.".into()));
            }
            done(Ok(mine().map(state_line).collect::<Vec<_>>().join("\n")))
        }
        "spawn" => Action::Spawn(SpawnFrom {
            id: lead.id.clone(),
            agent: lead.agent.clone(),
            title: lead.title.clone(),
            project: lead.project_id.clone(),
            team: team.clone(),
            names: mine().filter_map(|t| t.asked.as_ref().map(|a| a.name.clone())).collect(),
        }),
        "wait" => Action::Wait { lead: lead.id.clone(), answers: answers(lead) },
        "allow" | "deny" => {
            let Some(name) = rest.first() else { return done(Err(USAGE.into())) };
            if !answers(lead) {
                return done(Err(USERS.into()));
            }
            let thread = match named(name) {
                Ok(thread) => thread,
                Err(err) => return done(Err(err)),
            };
            let Some(Wanted { id: approval, title, ask, .. }) = wanted(thread) else {
                if !open_asks(thread).is_empty() {
                    let or = if at_work(thread) { "leave it for the user" } else { "ask the user here, if only they can decide" };
                    return done(Err(format!("{name} asks a question, not to be allowed a step. Answer it with `answer {name} '<reply>'`, or {or}.")));
                }
                return done(Ok(format!("{name} is not asking for anything.")));
            };
            let allow = verb == "allow";
            // Allowed, a question would go back with no answer in it.
            if let Some(ask) = ask.filter(|_| allow) {
                let n = ask.questions.len();
                let replies = if n > 1 { answers_of(n) } else { "'<reply>'".into() };
                return done(Err(format!("{name} asks a question: `allow` does not answer it. Use `answer {name} {replies}`, or `deny {name}` to skip it.")));
            }
            let why = rest.get(1).map(|why| why.trim().to_string()).filter(|why| !why.is_empty() && !allow);
            Action::Answer {
                name: name.clone(),
                allow,
                thread: thread.id.clone(),
                approval: approval.to_string(),
                title: title.to_string(),
                what: what_of(thread, approval).unwrap_or_else(|| title.to_string()),
                reach: why.is_some().then(|| reach(lead, thread)),
                why,
                lead: lead.id.clone(),
            }
        }
        "answer" => {
            let Some((name, replies)) = rest.split_first() else { return done(Err(USAGE.into())) };
            let replies: Vec<String> = replies.iter().map(|reply| reply.trim().to_string()).collect();
            if replies.is_empty() || replies.iter().any(|reply| reply.is_empty()) {
                return done(Err(USAGE.into()));
            }
            if !answers(lead) {
                return done(Err(USERS.into()));
            }
            let thread = match named(name) {
                Ok(thread) => thread,
                Err(err) => return done(Err(err)),
            };
            // What its agent waits on comes first: that is what the thread was told of.
            if let Some((approval, ask)) = waits_on(thread) {
                let (n, given) = (ask.questions.len(), replies.len());
                if given != n {
                    let counted = |n: usize, what: &str| format!("{n} {what}{}", if n == 1 { "" } else { "s" });
                    let (asks, given) = (counted(n, "question"), counted(given, "answer"));
                    return done(Err(format!("{name} asks {asks}, and you gave {given}. Give one for each, in order: `answer {name} {}`.", answers_of(n))));
                }
                return Action::Reply { name: name.clone(), thread: thread.id.clone(), approval: approval.to_string(), what: answered_with(&ask.questions, &replies), replies, lead: lead.id.clone() };
            }
            let open = open_asks(thread);
            let Some((first, _)) = open.first() else {
                return done(Ok(format!("{name} is not asking a question.")));
            };
            if let Some(off) = off(name, thread) {
                return done(Err(off));
            }
            let questions = as_one(&open).questions;
            Action::ReplyInPassing {
                name: name.clone(),
                ask: first.to_string(),
                text: reply_to(&questions, &replies),
                what: answered_with(&questions, &replies),
                lead: lead.id.clone(),
                reach: reach(lead, thread),
            }
        }
        "read" => {
            let Some(name) = rest.first() else { return done(Err(USAGE.into())) };
            let thread = match named(name) {
                Ok(thread) => thread,
                Err(err) => return done(Err(err)),
            };
            let (said, _) = last_turn(thread);
            let from = turn_start(thread);
            let steps: Vec<String> = thread.items[from..].iter().filter_map(|item| match item { Item::Tool { summary, .. } => Some(format!("- {summary}")), _ => None }).collect();
            let steps = if steps.len() > 20 { format!("({} earlier steps)\n{}", steps.len() - 20, steps[steps.len() - 20..].join("\n")) } else { steps.join("\n") };
            done(Ok(format!("{}\n\nSteps:\n{}\n\nSaid last:\n{}", state_line(thread), if steps.is_empty() { "none yet" } else { &steps }, if said.is_empty() { "nothing yet" } else { &said })))
        }
        "send" => {
            let [name, _] = rest else { return done(Err(USAGE.into())) };
            let thread = match named(name) {
                Ok(thread) => thread,
                Err(err) => return done(Err(err)),
            };
            if let Some(off) = off(name, thread) {
                return done(Err(off));
            }
            Action::Send { name: name.clone(), reach: reach(lead, thread) }
        }
        "stop" => {
            let Some(name) = rest.first() else { return done(Err(USAGE.into())) };
            let thread = match named(name) {
                Ok(thread) => thread,
                Err(err) => return done(Err(err)),
            };
            if !at_work(thread) {
                return done(Ok(format!("{name} is not at work.")));
            }
            Action::Stop { name: name.clone(), thread: thread.id.clone(), busy: busy(thread) }
        }
        _ => done(Err(USAGE.into())),
    }
}

fn spawn<R: Runtime>(app: &AppHandle<R>, lead: &SpawnFrom, args: &[String]) -> Result<String, String> {
    let team = &lead.team;
    let mut agent = None;
    let mut name = None;
    let mut model = None;
    let mut brief = None;
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--agent" => agent = rest.next().cloned(),
            "--name" => name = rest.next().cloned(),
            "--model" => model = rest.next().cloned(),
            _ if brief.is_none() => brief = Some(arg.clone()),
            _ => return Err("One brief, in single quotes.".into()),
        }
    }
    let agent = agent.ok_or("Say which agent: --agent <id>. `agents` lists them.")?;
    let now = team.now.clone().unwrap_or_default();
    let member = now
        .members
        .get(&agent)
        .filter(|m| m.on && AGENTS.iter().any(|(id, _)| *id == agent))
        .ok_or(format!("“{agent}” is not on the swarm now. Who is:\n{}", list_of(&now)))?;
    let name: String = name.ok_or("Give it a short name: --name <short-name>.")?.to_lowercase().chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').take(24).collect();
    if name.is_empty() {
        return Err("The name takes letters, digits and hyphens.".into());
    }
    if lead.names.contains(&name) {
        return Err(format!("“{name}” is taken. `send {name} '<message>'` carries that one on, or pick another name."));
    }
    let brief = brief.map(|b| b.trim().to_string()).filter(|b| !b.is_empty()).ok_or("The brief is missing: what to do, in which files, and what to end with.")?;
    // What the user picked for this agent stands, whatever the call asks for.
    let options = options_for(&lead.agent, team.options.mode.as_deref(), &agent, member, model.filter(|m| crate::runner::is_model_name(m)));
    // Full control on Codex: every app on the computer, without a card for each.
    let apps = if member.full && agent == "codex" { vec![crate::apps::App::every()] } else { Vec::new() };
    let how = How {
        by: Some("ruddy".into()),
        told: Some(brief_for(&now, &agent, &brief, &lead.title)),
        asked: Some(AskedBy { by: lead.id.clone(), name: name.clone(), options: options.clone(), apps }),
        ..Default::default()
    };
    let sent = crate::dispatch_as(app, &lead.project, &brief, Choice::New, options, Vec::new(), how)?;
    update_thread(app, &lead.id, true, |thread| {
        thread.items.push(Item::Asked { id: new_id(), at: now_ms(), thread: sent.thread_id.clone(), name: name.clone(), agent: agent.clone() });
    });
    Ok(format!("{name} started on {}. Its report reaches you as a message when its turn ends.", name_of(&agent)))
}

/// What a worker on `agent` runs on, as the team has it: the user's model for it (else `model`),
/// reasoning and speed, in the mode `mode_of` gives it. As `spawn` starts one, and a move moves one.
fn options_for(lead_agent: &str, lead_mode: Option<&str>, agent: &str, member: &Member, model: Option<String>) -> RunOptions {
    let model = member.model.clone().or(model);
    let auto_ok = || agent == "claude" && crate::agents::auto_mode(model.as_deref());
    let mode = mode_of(lead_agent, lead_mode, agent, member.full, &auto_ok);
    RunOptions {
        agent: Some(agent.to_string()),
        mode,
        model,
        effort: member.effort.clone(),
        // Pi has no fast output, and refuses a run that asks for one.
        speed: member.speed.clone().filter(|_| agent != crate::pi::ID),
        ..Default::default()
    }
}

/// How freely an agent works, lowest first. A worker works at its manager's level, in its own modes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Level {
    /// Asks before edits and commands.
    Asks,
    /// Edits without asking.
    Edits,
    /// Works without asking inside the project, or past a safety check: Auto.
    Auto,
    /// Works without asking: Full access.
    Full,
}

/// An agent's modes, by the names a run is given.
fn modes(agent: &str) -> Vec<&'static str> {
    match agent {
        "claude" => crate::agents::MODES.iter().map(|mode| mode.0).collect(),
        "codex" => crate::codex::MODES.iter().map(|mode| mode.0).collect(),
        crate::agy::ID => crate::agy::MODES.iter().map(|mode| mode.0).collect(),
        crate::grok::ID => crate::grok::MODES.iter().map(|mode| mode.0).collect(),
        crate::dsh::ID => crate::dsh::MODES.iter().map(|mode| mode.0).collect(),
        crate::pi::ID => crate::pi::MODES.iter().map(|mode| mode.0).collect(),
        _ => Vec::new(),
    }
}

/// The mode an agent's run takes when given none. Claude Code's is its user's own setting, taken as Ask first.
fn usual_mode(agent: &str) -> Option<&'static str> {
    match agent {
        "claude" => Some("default"),
        "codex" => Some(crate::codex::USUAL_MODE),
        crate::agy::ID => Some(crate::agy::USUAL_MODE),
        crate::grok::ID => Some(crate::grok::USUAL_MODE),
        crate::dsh::ID => Some(crate::dsh::USUAL_MODE),
        crate::pi::ID => Some(crate::pi::USUAL_MODE),
        _ => None,
    }
}

/// The level of one of an agent's modes. Plan has none: it is a way of working, not of asking.
fn level(agent: &str, mode: &str) -> Option<Level> {
    match (agent, mode) {
        ("claude", "default") | ("codex", "read-only") | ("agy", "default") | ("grok", "default") | ("dsh", "read-only") | ("pi", "read" | "ask") => Some(Level::Asks),
        ("claude", "acceptEdits") | ("agy", "accept-edits") | ("grok", "acceptEdits") => Some(Level::Edits),
        ("claude", "auto") | ("codex", "auto") | ("agy", "auto") | ("grok", "auto") | ("dsh", "workspace-write") => Some(Level::Auto),
        ("claude", "bypassPermissions") | ("codex", "full-access") | ("agy", "full-access") | ("grok", "bypassPermissions") | ("dsh", "danger-full-access") | ("pi", "full") => Some(Level::Full),
        _ => None,
    }
}

/// The mode `agent` works in at `wanted`: its freest mode at or below it, and never below its usual
/// one. None where that is its usual mode, which its run takes when given none. Claude Code's Auto
/// needs a model that has it (`auto_ok`); on one without, it works in Accept edits.
fn mode_at(agent: &str, wanted: Level, auto_ok: &dyn Fn() -> bool) -> Option<String> {
    let usual = usual_mode(agent)?;
    let wanted = wanted.max(level(agent, usual).unwrap_or(Level::Asks));
    let mut best: Option<(Level, &str)> = None;
    for mode in modes(agent) {
        let Some(at) = level(agent, mode).filter(|at| *at <= wanted) else { continue };
        // Of two at one level, the usual one.
        if best.is_none_or(|(was, _)| at > was || (at == was && mode == usual)) {
            best = Some((at, mode));
        }
    }
    let (_, mode) = best?;
    if agent == "claude" && mode == "auto" && !auto_ok() {
        return mode_at(agent, Level::Edits, auto_ok);
    }
    (mode != usual).then(|| mode.to_string())
}

/// The mode an asked agent works in: at Full access where the user gave it full control, else as
/// `mode_for`.
fn mode_of(lead_agent: &str, lead_mode: Option<&str>, agent: &str, full: bool, auto_ok: &dyn Fn() -> bool) -> Option<String> {
    if full {
        return mode_at(agent, Level::Full, auto_ok);
    }
    mode_for(lead_agent, lead_mode, agent, auto_ok)
}

/// The mode an asked agent works in. The same agent works as the leading thread does. Another one
/// works at the leading thread's level in its own modes (Auto under Auto), never below its usual
/// mode; a leading thread that plans passes nothing on.
fn mode_for(lead_agent: &str, lead_mode: Option<&str>, agent: &str, auto_ok: &dyn Fn() -> bool) -> Option<String> {
    if agent == lead_agent {
        if agent == "claude" && lead_mode == Some("auto") && !auto_ok() {
            return Some("acceptEdits".into());
        }
        return lead_mode.map(str::to_string);
    }
    let lead = lead_mode.or(usual_mode(lead_agent)).and_then(|mode| level(lead_agent, mode))?;
    mode_at(agent, lead, auto_ok)
}

/// What a message to an asked thread goes with: what it was started with. One started in its
/// agent's usual mode works at the leading thread's level from its next turn, and keeps that, so
/// its own box shows it.
fn asked_options<R: Runtime>(app: &AppHandle<R>, reach: &Reach) -> RunOptions {
    let mut options = reach.options.clone();
    if options.mode.is_some() {
        return options;
    }
    let model = options.model.clone();
    options.mode = mode_of(&reach.lead_agent, reach.lead_mode.as_deref(), &reach.agent, reach.full, &|| crate::agents::auto_mode(model.as_deref()));
    if let Some(mode) = options.mode.clone() {
        update_thread(app, &reach.thread, true, |thread| {
            if let Some(asked) = thread.asked.as_mut() {
                asked.options.mode = Some(mode);
            }
        });
    }
    options
}

/// What the user chose for a worker at work on an agent they changed: `keep` (it finishes as it
/// started), `move` (onto what the team now gives its agent), or `stop`.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ForWorker {
    /// The worker's thread.
    pub thread: String,
    pub to: String,
}

/// What becomes of a worker at work when its agent's place on the team changes.
#[derive(Clone, Debug, PartialEq)]
enum Fate {
    Keeps,
    Stops,
    /// Claude Code takes other options in the middle of its turn, from its next request.
    Switches(RunOptions),
    /// The others stop the step they are on, and go on with them in the same session.
    Restarts(RunOptions),
}

/// How freely a run of `agent` in `mode` works: its usual mode's level where it was given none.
fn level_of(agent: &str, mode: Option<&str>) -> Option<Level> {
    level(agent, mode.or(usual_mode(agent))?)
}

/// Whether a change of an agent's place touches its workers at work: it was taken off the team, or
/// its model, reasoning, speed or full control changed. Its tags and texts do not.
fn touches(was: &Member, now: &Member) -> bool {
    (was.on && !now.on) || (now.on && (was.model != now.model || was.effort != now.effort || was.speed != now.speed || was.full != now.full))
}

/// What becomes of a worker at work on an agent whose place went from `was` to `now`, by what the
/// user chose. A permission taken away never waits: where the team now gives its agent a lower
/// mode than the one it works in, it is moved, or stopped where its agent is off. `live` says a
/// Claude Code process can take other options in the middle of its turn.
fn fate(lead_agent: &str, lead_mode: Option<&str>, worker: &Thread, was: &Member, now: &Member, chose: &str, live: bool) -> Fate {
    if !touches(was, now) {
        return Fate::Keeps;
    }
    let old = worker.asked.as_ref().map(|asked| asked.options.clone()).unwrap_or_default();
    // The model a worker was started on stays where the user gave its agent none, then or now.
    let called = old.model.clone().filter(|_| was.model.is_none());
    let wanted = options_for(lead_agent, lead_mode, &worker.agent, now, called);
    // On Codex, full control is also every app on the computer without asking: its run holds that
    // from its start, so it too is taken away only by starting the step again.
    let apps_taken = worker.agent == "codex" && was.full && !now.full;
    let taken = apps_taken
        || matches!(
            (level_of(&worker.agent, old.mode.as_deref()), level_of(&worker.agent, wanted.mode.as_deref())),
            (Some(had), Some(gets)) if gets < had
        );
    let moved = || if worker.agent == "claude" && live { Fate::Switches(wanted.clone()) } else { Fate::Restarts(wanted.clone()) };
    match chose {
        "stop" => Fate::Stops,
        "move" if now.on => moved(),
        _ if taken && now.on => moved(),
        _ if taken => Fate::Stops,
        _ => Fate::Keeps,
    }
}

/// What a run is on, in a few words: "opus, max, fast".
fn on_words(options: &RunOptions) -> String {
    let fast = options.speed.as_deref().filter(|speed| *speed == "fast");
    [options.model.as_deref().or(Some("its own model")), options.effort.as_deref(), fast].into_iter().flatten().collect::<Vec<_>>().join(", ")
}

/// What the leading thread is told of one worker at work, by what becomes of it.
fn fate_words(name: &str, fate: &Fate, off: bool) -> String {
    match fate {
        Fate::Keeps if off => format!("{name} finishes what it is on, and reports; nothing more goes to it."),
        Fate::Keeps => format!("{name} finishes on what it started with, and reports."),
        Fate::Stops => format!("{name} was stopped: its report says so."),
        Fate::Switches(options) => format!("{name} goes on, on {}, from its next step.", on_words(options)),
        Fate::Restarts(options) => format!("{name} starts its step again, on {}, in the same conversation, and reports as usual.", on_words(options)),
    }
}

/// What a leading thread at work is told when the user changes its team: that the team is in force
/// now, who is on it, its instructions and who answers requests where those changed, and what
/// becomes of each worker at work. It is no new task.
fn change_words(was: &Team, now: &Team, call: &str, workers: &[String]) -> String {
    let mut said = format!(
        "[From Ruddy: the user changed your swarm while you work. It is in force now: every hand-off from here on is checked against it.]\nThe swarm now:\n{}\n",
        list_of(now)
    );
    let instructions = said_or(&now.instructions, INSTRUCTIONS);
    if said_or(&was.instructions, INSTRUCTIONS) != instructions {
        said.push_str(&format!("\nYour instructions now:\n{instructions}\n"));
    }
    let answering = said_or(&now.answering, ANSWERING);
    if was.answers != now.answers {
        if now.answers {
            said.push_str(&format!("\nYou may answer for the swarm now:\n{call} {ANSWER_CALL}\n{call} allow <name>\n{call} deny <name> '<why>'\n{answering}\n"));
        } else {
            said.push_str("\nThe user answers what the swarm asks to be allowed from now on, and its questions: leave every one to them. A worker that finishes with a question open has it in its report: if it still matters, ask the user here.\n");
        }
    } else if now.answers && said_or(&was.answering, ANSWERING) != answering {
        said.push_str(&format!("\nHow you answer for the swarm now:\n{answering}\n"));
    }
    if !workers.is_empty() {
        said.push_str(&format!("\nAt work: {}\n", workers.join(" ")));
    }
    said.push_str("\nThis is no new task: go on with what you were doing.");
    said
}

/// Puts `team` in force for a leading thread: what its next hand-off is checked against, at once.
/// The thread keeps it for its later turns too unless `scope` is `turn`; `usual` takes its own team
/// away. Returns what its agent is told, and what becomes of each worker at work on an agent that
/// changed. None where Ruddy does not lead it. `live` says which workers' processes can switch.
fn in_force(threads: &mut [Thread], lead_id: &str, team: Team, scope: Option<&str>, chose: &[ForWorker], live: &dyn Fn(&str) -> bool) -> Option<(String, Vec<(String, Fate)>)> {
    let team = clean(team);
    let lead = threads.iter().find(|t| t.id == lead_id)?;
    let led = lead.team.as_ref()?;
    let was = led.now.clone().or_else(|| led.own.clone()).unwrap_or_default();
    let command = call(led, &lead.agent);
    let (lead_agent, lead_mode) = (lead.agent.clone(), led.options.mode.clone());
    let mut fates = Vec::new();
    let mut words = Vec::new();
    for worker in asked_by_ref(threads, lead_id).filter(|t| busy(t)) {
        let had = was.members.get(&worker.agent).cloned().unwrap_or_default();
        let has = team.members.get(&worker.agent).cloned().unwrap_or_default();
        if !touches(&had, &has) {
            continue;
        }
        let chose = chose.iter().find(|one| one.thread == worker.id).map_or("keep", |one| one.to.as_str());
        let fate = fate(&lead_agent, lead_mode.as_deref(), worker, &had, &has, chose, live(&worker.id));
        words.push(fate_words(worker.asked.as_ref().map_or("", |asked| asked.name.as_str()), &fate, !has.on));
        fates.push((worker.id.clone(), fate, had.full && !has.full));
    }
    // Full control taken away takes every app on the computer with it, before the step starts again.
    for (id, _, _) in fates.iter().filter(|(_, _, no_longer_full)| *no_longer_full) {
        if let Some(worker) = threads.iter_mut().find(|t| &t.id == id) {
            worker.marks.apps.retain(|app| app.id != crate::apps::EVERY);
        }
    }
    let fates: Vec<(String, Fate)> = fates.into_iter().map(|(id, fate, _)| (id, fate)).collect();
    let said = change_words(&was, &team, &command, &words);
    let led = threads.iter_mut().find(|t| t.id == lead_id)?.team.as_mut()?;
    match scope {
        Some("thread") => led.own = Some(team.clone()),
        Some("usual") => led.own = None,
        _ => {}
    }
    led.now = Some(team);
    Some((said, fates))
}

/// Puts a change in the leading thread as Ruddy's message to its agent (`CHANGE`), and hands it
/// over as a request from the team is: read after the step it is on, never cutting a step or its
/// words short. Not to DeepSeek Harness, which reads it in what its next command prints. Called
/// with the store locked, as `dispatch_as` hands a message over: a run that is just ending either
/// takes it, or leaves it to `settle_follow_ups`.
fn tell_change<R: Runtime>(app: &AppHandle<R>, threads: &mut [Thread], lead_id: &str, words: &str, note: &[String], shown: &[Shown]) {
    let Some(lead) = threads.iter_mut().find(|t| t.id == lead_id) else { return };
    let id = new_id();
    lead.items.push(Item::User {
        id: id.clone(),
        at: now_ms(),
        text: words.to_string(),
        attachments: Vec::new(),
        follow_up: Some(FollowUp::Queued),
        steered: false,
        after: None,
        turn_id: None,
        lead: None,
        by: Some(CHANGE.into()),
        device: None,
        about: Vec::new(),
        team_note: clean_note(note),
        team_shown: if note.is_empty() { Vec::new() } else { clean_shown(shown) },
    });
    if lead.agent != crate::dsh::ID {
        let message = crate::runner::Message { id, text: words.to_string(), attachments: Vec::new() };
        crate::runner::follow_up(app, lead_id, &message, false, false);
    }
}

/// Puts a team in force from the picker's Apply now, while the leading thread works: its next
/// hand-off is checked against it, its agent is told, and its workers at work go as the user chose.
/// `note` and `shown` are what changed and the whole team, as a message's are.
#[tauri::command]
pub fn team_apply<R: Runtime>(app: AppHandle<R>, thread_id: String, team: Team, scope: Option<String>, note: Vec<String>, shown: Vec<Shown>, workers: Vec<ForWorker>) -> Result<bool, String> {
    apply(&app, &thread_id, team, scope.as_deref(), &note, &shown, &workers)
}

/// As `team_apply`. False where the thread is no longer at work: nothing is changed, and the
/// window keeps what was changed for the next message, which takes it along as it always did.
pub fn apply<R: Runtime>(app: &AppHandle<R>, lead_id: &str, team: Team, scope: Option<&str>, note: &[String], shown: &[Shown], chose: &[ForWorker]) -> Result<bool, String> {
    let fates = {
        let state = app.state::<AppState>();
        let mut store = state.store.lock().unwrap();
        let lead = store.data.threads.iter_mut().find(|t| t.id == lead_id).ok_or("That thread is no longer there.")?;
        if lead.team.is_none() {
            return Err("Ruddy does not lead that thread.".into());
        }
        if !in_a_turn(lead) {
            return Ok(false);
        }
        let live = |id: &str| crate::runner::can_switch(app, id);
        let (words, fates) = in_force(&mut store.data.threads, lead_id, team, scope, chose, &live).ok_or("Ruddy does not lead that thread.")?;
        tell_change(app, &mut store.data.threads, lead_id, &words, note, shown);
        store.save();
        fates
    };
    update_thread(app, lead_id, false, |_| {});
    carry_out(app, fates);
    Ok(true)
}

/// A message to a leading thread at work that carries a team: the team is in force at once, as
/// Apply puts it. A message sent to be read now gives its agent the change in front of the user's
/// words; one that waits (queued, a command, or on DeepSeek Harness, which reads nothing in the
/// middle of a turn) leaves it to a message of Ruddy's, as Apply does. Anywhere else the message
/// goes as it came, and its turn takes the team.
pub fn with_message<R: Runtime>(app: &AppHandle<R>, to: &Choice, text: &str, mut how: How) -> How {
    let Choice::Resume { thread_id } = to else { return how };
    let Some(team) = how.team.clone().filter(|_| how.by.is_none()) else { return how };
    let fates = {
        let state = app.state::<AppState>();
        let mut store = state.store.lock().unwrap();
        let Some(lead) = store.data.threads.iter().find(|t| &t.id == thread_id && t.team.is_some() && in_a_turn(t)) else {
            return how;
        };
        let waits = how.queue || how.cut || how.every.is_some() || is_command(text) || lead.agent == crate::dsh::ID;
        let live = |id: &str| crate::runner::can_switch(app, id);
        let Some((words, fates)) = in_force(&mut store.data.threads, thread_id, team, how.team_scope.as_deref(), &[], &live) else {
            return how;
        };
        if waits {
            tell_change(app, &mut store.data.threads, thread_id, &words, &how.team_note, &how.team_shown);
        } else {
            how.told = Some(format!("{words}\n\n{}", how.told.as_deref().unwrap_or(text)));
        }
        store.save();
        fates
    };
    update_thread(app, thread_id, false, |_| {});
    carry_out(app, fates);
    how
}

/// Does what becomes of the workers at work: stops them, or moves them.
fn carry_out<R: Runtime>(app: &AppHandle<R>, fates: Vec<(String, Fate)>) {
    for (id, fate) in fates {
        match fate {
            Fate::Keeps => {}
            Fate::Stops => {
                stopping(app, &id);
                crate::runner::stop(app, &id);
            }
            // What later messages to it run on, too. Where its process cannot take the new
            // options, it starts its step again on them.
            Fate::Switches(options) if crate::runner::switch(app, &id, &options) => update_thread(app, &id, true, |thread| {
                if let Some(asked) = thread.asked.as_mut() {
                    asked.options = options;
                }
            }),
            Fate::Switches(options) | Fate::Restarts(options) => restart(app, &id, options),
        }
    }
}

/// Stops a worker's step to go on with other options: once it is idle its next turn starts, in
/// the same session (`start_again`). That stop is no end of its work: no report is owed for it.
fn restart<R: Runtime>(app: &AppHandle<R>, id: &str, options: RunOptions) {
    update_thread(app, id, true, |thread| {
        if let Some(asked) = thread.asked.as_mut() {
            asked.options = options.clone();
            asked.restart = Some(options);
        }
    });
    crate::runner::stop(app, id);
}

/// What a worker that was moved is told as its next turn starts.
fn restarted(options: &RunOptions) -> String {
    format!("[From Ruddy: the user moved you to {}, and the step you were on was stopped for it.]\nGo on where you left off.", on_words(options))
}

/// Starts the next turn of each worker whose step was stopped to go on with other options, once it
/// is idle. Not while its manager is stopped. `threads` is each such worker and its project, as
/// `tick` found them. Returns how many it started.
fn start_again<R: Runtime>(app: &AppHandle<R>, threads: &[(String, String)]) -> usize {
    let mut started = 0;
    for (id, project_id) in threads {
        let mut options = None;
        update_thread(app, id, true, |thread| {
            if !busy(thread) {
                options = thread.asked.as_mut().and_then(|asked| asked.restart.take());
            }
        });
        let Some(options) = options else { continue };
        let how = How { by: Some("ruddy".into()), ..Default::default() };
        let words = restarted(&options);
        match crate::dispatch_as(app, project_id, &words, Choice::Resume { thread_id: id.clone() }, options, Vec::new(), how) {
            Ok(_) => started += 1,
            Err(err) => update_thread(app, id, true, |thread| {
                thread.notice(format!("It could not start again: {err}"));
                if let Some(asked) = thread.asked.as_mut() {
                    asked.owes = true;
                }
            }),
        }
    }
    started
}

/// The id of a message the user wrote to a lead, or of a change of its team, that its agent has
/// not read yet: one that ends a `wait`.
fn written(item: &Item) -> Option<&str> {
    match item {
        Item::User { id, follow_up: Some(FollowUp::Queued), by, .. } if by.is_none() || by.as_deref() == Some(CHANGE) => Some(id.as_str()),
        _ => None,
    }
}

/// What one look at the store finds for a `wait`.
enum WaitPoll {
    /// The user stopped the leading thread.
    Held,
    /// Nobody the wait is for has been asked.
    Missing,
    /// Reports owed and requests untold, by the threads' ids.
    Take { owing: Vec<String>, asking: Vec<String> },
    /// Nobody is at work, and nothing is waiting.
    Idle,
    /// Some are at work: their lines, and whether the user wrote to the lead since the wait began.
    Busy { at_work: Vec<String>, written_to: bool },
}

/// Holds a call until one of the asked threads has a report, or the time is up. It looks again
/// each time a leading thread or a worker changes (`wake`), and at the latest every 250ms.
fn wait<R: Runtime>(app: &AppHandle<R>, lead: &str, answers: bool, args: &[String]) -> Result<String, String> {
    let mut secs = 30u64;
    let mut names: Vec<&str> = Vec::new();
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--timeout" => secs = rest.next().and_then(|s| s.parse().ok()).ok_or("--timeout takes seconds.")?,
            name => names.push(name),
        }
    }
    let until = Instant::now() + Duration::from_secs(secs.clamp(1, 90));
    // What the user had written to the lead, or changed of its team, before this wait began: it
    // ends no wait, as an agent that cannot read it would wait again and again. Known by id, not
    // by time: a wait that begins in the millisecond a message was queued is no later than it.
    let already_queued: HashSet<String> = {
        let state = app.state::<AppState>();
        let store = state.store.lock().unwrap();
        store.data.threads.iter().find(|t| t.id == lead).map(|t| t.items.iter().filter_map(written).map(str::to_string).collect()).unwrap_or_default()
    };
    let _waiting = Waiting::start(lead);
    loop {
        // Read before the store is: a change made after this is rung after it, and the wait below
        // sees the count moved.
        let seen = *signal_count();
        let poll = {
            let state = app.state::<AppState>();
            let store = state.store.lock().unwrap();
            let threads = &store.data.threads;
            let the_lead = threads.iter().find(|t| t.id == lead);
            let mine = || asked_by_ref(threads, lead).filter(|t| names.is_empty() || t.asked.as_ref().is_some_and(|a| names.contains(&a.name.as_str())));
            if the_lead.is_some_and(|t| t.team.as_ref().is_some_and(|l| l.held)) {
                WaitPoll::Held
            } else if mine().next().is_none() {
                WaitPoll::Missing
            } else {
                let owing: Vec<String> = mine().filter(|t| owes(t)).map(|t| t.id.clone()).collect();
                let asking: Vec<String> = if answers { mine().filter(|t| untold(t)).map(|t| t.id.clone()).collect() } else { Vec::new() };
                if !owing.is_empty() || !asking.is_empty() {
                    WaitPoll::Take { owing, asking }
                } else {
                    let at_work: Vec<String> = mine().filter(|t| at_work(t)).map(state_line).collect();
                    if at_work.is_empty() {
                        WaitPoll::Idle
                    } else {
                        // The user wrote to the lead since this wait began, or changed its team: it is
                        // over, so that the lead's agent reads it, which it does only between steps.
                        let written_to = the_lead.is_some_and(|t| t.items.iter().filter_map(written).any(|id| !already_queued.contains(id)));
                        WaitPoll::Busy { at_work, written_to }
                    }
                }
            }
        };
        let at_work = match poll {
            WaitPoll::Held => return Err(HELD.into()),
            WaitPoll::Missing => {
                return Err(if names.is_empty() { "Nobody has been asked yet.".into() } else { "Nobody here goes by that name. `list` names them.".into() });
            }
            WaitPoll::Idle => return Ok("Nobody is at work, and no report is waiting.".into()),
            WaitPoll::Take { owing, asking } => {
                let asked = take_requests(app, &asking);
                let said: Vec<String> = take_reports(app, &owing, answers).into_iter().chain(asked).map(|(_, said)| said).collect();
                if !said.is_empty() {
                    return Ok(said.join("\n\n"));
                }
                // The tick, or another wait, took them first: look again.
                continue;
            }
            WaitPoll::Busy { at_work, written_to: true } => return Ok(format!("Nothing to report yet.\n{}", at_work.join("\n"))),
            WaitPoll::Busy { at_work, written_to: false } => at_work,
        };
        let remain = until.saturating_duration_since(Instant::now()).min(Duration::from_millis(250));
        if remain.is_zero() {
            return Ok(format!("Nothing to report yet.\n{}", at_work.join("\n")));
        }
        let count = signal_count();
        if *count == seen {
            let _ = wait_signal().1.wait_timeout(count, remain);
        }
    }
}

/// The usual team for a project: its own, or the one for every project, or the starter. A text the
/// project's own team leaves out is every project's.
pub fn usual_for(data: &crate::store::Data, project: Option<&str>) -> Team {
    let every = data.team.clone().unwrap_or_else(starter);
    match project.and_then(|id| data.project_teams.get(id)) {
        Some(own) => with_texts_of(own.clone(), &every),
        None => every,
    }
}

/// Each text of a team beside the same one of another, for `every` to be followed or let go.
fn each_text(team: &mut Team, every: &Team, mut each: impl FnMut(&mut Option<String>, &Option<String>)) {
    each(&mut team.instructions, &every.instructions);
    each(&mut team.answering, &every.answering);
    each(&mut team.assemble_system, &every.assemble_system);
    each(&mut team.fork_note, &every.fork_note);
    for (id, member) in &mut team.members {
        if let Some(theirs) = every.members.get(id) {
            each(&mut member.brief, &theirs.brief);
            each(&mut member.reads, &theirs.reads);
        }
    }
}

/// A project's team with every project's texts where it has none of its own.
fn with_texts_of(mut team: Team, every: &Team) -> Team {
    each_text(&mut team, every, |own, theirs| {
        if own.is_none() {
            own.clone_from(theirs);
        }
    });
    team
}

/// A project's team without the texts that are every project's: those it follows as they change.
fn without_texts_of(mut team: Team, every: &Team) -> Team {
    each_text(&mut team, every, |own, theirs| {
        if own == theirs {
            *own = None;
        }
    });
    team
}

/// Keeps a usual team: for every project, or (`project`) for one. None for a project takes its
/// own away, so it follows every project's again; so does one the same as every project's.
pub fn set_usual(data: &mut crate::store::Data, team: Option<Team>, project: Option<&str>) {
    let team = team.map(clean);
    match project {
        None => data.team = team,
        Some(id) => {
            let every = data.team.clone().unwrap_or_else(starter);
            match team.map(|team| without_texts_of(team, &every)).filter(|team| with_texts_of(team.clone(), &every) != every) {
                Some(team) => {
                    data.project_teams.insert(id.to_string(), team);
                }
                None => {
                    data.project_teams.remove(id);
                }
            }
        }
    }
}

/// The team a new thread in a project starts from: the one the newest thread Ruddy leads there
/// kept of its own, so who is on and each one's model and level carry over (the user, 2026-12-15),
/// also where a usual team was saved (the user, 2026-12-18). None where that thread follows the
/// usual one: then the usual one is where a new thread starts, as Reset goes back to.
pub fn carried(data: &crate::store::Data, project: &str) -> Option<Team> {
    let newest = data.threads.iter().filter(|t| t.project_id == project && t.team.is_some()).max_by_key(|t| t.created_at)?;
    let mut team = newest.team.as_ref()?.own.clone()?;
    add_new_agents(&mut team);
    Some(team)
}

/// What a new thread in the project starts from, as `carried` has it.
#[tauri::command]
pub fn team_carried<R: Runtime>(app: AppHandle<R>, project: String) -> Option<Team> {
    let state = app.state::<AppState>();
    let store = state.store.lock().unwrap();
    carried(&store.data, &project)
}

/// Saves a usual team, as Settings or the Team panel has it.
#[tauri::command]
pub fn team_set<R: Runtime>(app: AppHandle<R>, team: Option<Team>, project: Option<String>) {
    let state = app.state::<AppState>();
    let mut store = state.store.lock().unwrap();
    set_usual(&mut store.data, team, project.as_deref());
    // The usual teams are kept in the index alone.
    store.save_index();
}

/// The command itself: `ruddy-cli swarm <pass> <verb> …`, run by an agent in its shell. It hands
/// the call to the app that is running and prints what the app answers.
pub fn cli(args: &[String]) -> i32 {
    if matches!(args, [arg] if matches!(arg.as_str(), "-h" | "--help" | "help")) {
        println!("Usage: ruddy-cli swarm <pass> <command> [args...]\n{USAGE}");
        return 0;
    }
    let Some((pass, rest)) = args.split_first().filter(|(_, rest)| !rest.is_empty()) else {
        eprintln!("{USAGE}");
        return 2;
    };
    let mark: String = pass.chars().take(8).collect();
    let request = json!({ "pass": pass, "args": rest }).to_string();
    let answer = match UnixStream::connect(socket_of(&mark)) {
        Ok(mut stream) => {
            let _ = stream.set_read_timeout(Some(Duration::from_secs(120)));
            if writeln!(stream, "{request}").is_err() {
                None
            } else {
                let mut line = String::new();
                BufReader::new(stream).read_line(&mut line).ok().filter(|read| *read > 0).map(|_| line)
            }
        }
        // A sandbox that lets a command open no socket: the request is left as a file.
        Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied => by_file(&mark, &request),
        Err(_) => {
            eprintln!("Ruddy is not running, or this command is from before it was last started. Use the command from the latest message.");
            return 3;
        }
    };
    let Some(answer) = answer.and_then(|text| serde_json::from_str::<Value>(&text).ok()) else {
        eprintln!("Ruddy did not answer. If this ran inside a sandbox, ask to run it outside.");
        return 3;
    };
    println!("{}", answer["out"].as_str().unwrap_or_default());
    answer["code"].as_i64().unwrap_or(1) as i32
}

fn by_file(mark: &str, request: &str) -> Option<String> {
    let spool = spool_of(mark);
    let path = spool.join(format!("{}.req", new_id()));
    let tmp = path.with_extension("new");
    std::fs::write(&tmp, request).ok()?;
    std::fs::rename(&tmp, &path).ok()?;
    let answer = path.with_extension("res");
    let until = Instant::now() + Duration::from_secs(120);
    while Instant::now() < until {
        if let Ok(text) = std::fs::read_to_string(&answer) {
            let _ = std::fs::remove_file(&answer);
            return Some(text);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The threads one thread asked for, oldest first, copied.
    fn asked_by(threads: &[Thread], lead: &str) -> Vec<Thread> {
        asked_by_ref(threads, lead).cloned().collect()
    }

    fn snapshot<R: Runtime>(app: &AppHandle<R>) -> Vec<Thread> {
        app.state::<AppState>().store.lock().unwrap().data.threads.clone()
    }

    fn a_thread(extra: Value) -> Thread {
        let mut thread = json!({
            "id": "t", "projectId": "p", "title": "t", "agent": "codex", "sessionId": null, "parentId": null,
            "createdAt": 0, "lastActiveAt": 0, "status": "idle", "items": [],
        });
        for (key, value) in extra.as_object().unwrap() {
            thread[key] = value.clone();
        }
        serde_json::from_value(thread).unwrap()
    }

    /// A fork Ruddy leads is told, with its first message only, whose the agents and the open work
    /// above it are. A fork it does not lead, or a thread that is no fork, is told nothing.
    #[test]
    fn a_fork_ruddy_leads_is_told_once_that_the_work_above_is_the_other_threads() {
        let user = |id: &str, text: &str| json!({ "kind": "user", "id": id, "at": 0, "text": text });
        let asked = |id: &str, name: &str| json!({ "kind": "asked", "id": id, "at": 0, "thread": format!("w-{id}"), "name": name, "agent": "codex" });
        let copied = vec![user("a", "Paint the keys"), asked("k1", "sf-a"), asked("k2", "sf-b"), asked("k3", "sf-a"), user("b", "Make the tanks more visible")];
        let fork = |items: Vec<Value>, led: bool| {
            a_thread(json!({ "id": "f", "parentId": "lead", "carried": 5, "items": items, "team": if led { json!({ "pass": "abc" }) } else { Value::Null } }))
        };

        // As the thread's team has nothing of the user's own to say.
        let fork_note = |thread: &Thread| fork_agents(thread).map(|agents| fork_note(&Team::default(), &agents));
        let note = fork_note(&fork(copied.clone(), true)).expect("a fork Ruddy leads, before its first message");
        assert!(note.starts_with("[This thread is a fork.") && note.ends_with("\n\n"), "{note}");
        assert!(note.contains("The agents asked there (sf-a, sf-b) work for that thread"), "named once each: {note}");
        assert!(note.contains("Work asked for there and not finished is being done there: leave it."), "{note}");

        // A command first goes as typed: the note waits for the first message of words.
        let mut then = copied.clone();
        then.push(user("c", "/compact"));
        assert!(fork_note(&fork(then.clone(), true)).is_some());
        then.push(user("d", "Write the prompt"));
        assert_eq!(fork_note(&fork(then, true)), None, "given with the first message only");

        // A report or a loop's message is no message of the user's.
        let mut reported = copied.clone();
        reported.push(json!({ "kind": "user", "id": "r", "at": 0, "text": "[Report from tanks]", "by": "team" }));
        assert!(fork_note(&fork(reported, true)).is_some());

        assert_eq!(fork_note(&fork(copied.clone(), false)), None, "a fork in normal mode is given the user's words alone");
        let mut no_fork = fork(copied.clone(), true);
        no_fork.parent_id = None;
        assert_eq!(fork_note(&no_fork), None);
        assert_eq!(fork_note(&a_thread(json!({ "parentId": "lead", "team": { "pass": "abc" } }))), None, "nothing copied, nothing to say");

        // A conversation that asked nobody says nothing of agents.
        let alone = fork_note(&fork(vec![user("a", "x"), user("b", "y"), user("c", "z"), user("d", "w"), user("e", "v")], true)).unwrap();
        assert!(!alone.contains("agents asked") && alone.contains("]\nWork asked for there"), "{alone}");

        // Many agents: the first twelve by name.
        let many: Vec<Value> = (0..15).map(|n| asked(&format!("k{n}"), &format!("n{n}"))).collect();
        let crowd = a_thread(json!({ "parentId": "lead", "carried": 15, "items": many, "team": { "pass": "abc" } }));
        let said = fork_note(&crowd).unwrap();
        assert!(said.contains("(n0, n1, n2, n3, n4, n5, n6, n7, n8, n9, n10, n11 and 3 more)"), "{said}");
    }

    /// An agent of the same kind works as the leading thread does. Another works at the leading
    /// thread's level in its own modes, never below its usual one.
    #[test]
    fn an_asked_agent_works_at_its_lead_s_level() {
        let yes = || true;
        let no = || false;
        let of = |lead: &str, mode: Option<&str>, agent: &str| mode_for(lead, mode, agent, &yes);
        // Full access passes on as it did.
        assert_eq!(of("claude", Some("bypassPermissions"), "codex").as_deref(), Some("full-access"));
        assert_eq!(of("claude", Some("bypassPermissions"), crate::dsh::ID).as_deref(), Some("danger-full-access"));
        assert_eq!(of("claude", Some("bypassPermissions"), crate::pi::ID).as_deref(), Some("full"));
        assert_eq!(of("codex", Some("full-access"), "claude").as_deref(), Some("bypassPermissions"));
        assert_eq!(of("claude", Some("bypassPermissions"), crate::agy::ID).as_deref(), Some("full-access"));
        assert_eq!(of(crate::agy::ID, Some("full-access"), "claude").as_deref(), Some("bypassPermissions"));
        assert_eq!(of(crate::agy::ID, Some("full-access"), "codex").as_deref(), Some("full-access"));
        // An Antigravity manager in Auto: Claude Code in its Auto, the others in their usual modes,
        // which are Auto for Codex and "This project" for DeepSeek Harness; Pi has none between.
        assert_eq!(of(crate::agy::ID, Some("auto"), "claude").as_deref(), Some("auto"));
        assert_eq!(of(crate::agy::ID, Some("auto"), "codex"), None);
        assert_eq!(of(crate::agy::ID, Some("auto"), crate::dsh::ID), None);
        assert_eq!(of(crate::agy::ID, Some("auto"), crate::pi::ID), None);
        assert_eq!(of(crate::agy::ID, Some("auto"), crate::agy::ID).as_deref(), Some("auto"));
        // Grok Build has every level Claude Code has, under the same names.
        assert_eq!(of("claude", Some("bypassPermissions"), crate::grok::ID).as_deref(), Some("bypassPermissions"));
        assert_eq!(of("claude", Some("acceptEdits"), crate::grok::ID).as_deref(), Some("acceptEdits"));
        assert_eq!(of(crate::agy::ID, Some("auto"), crate::grok::ID).as_deref(), Some("auto"));
        assert_eq!(of(crate::grok::ID, Some("auto"), crate::agy::ID).as_deref(), Some("auto"));
        assert_eq!(of(crate::grok::ID, Some("acceptEdits"), crate::agy::ID).as_deref(), Some("accept-edits"));
        assert_eq!(of(crate::grok::ID, Some("bypassPermissions"), "codex").as_deref(), Some("full-access"));
        assert_eq!(of(crate::grok::ID, Some("plan"), "claude"), None);
        assert_eq!(of(crate::grok::ID, Some("plan"), crate::grok::ID).as_deref(), Some("plan"));
        assert_eq!(mode_of("claude", None, crate::grok::ID, true, &yes).as_deref(), Some("bypassPermissions"));
        // A Claude model without Auto works in Accept edits.
        assert_eq!(mode_for(crate::agy::ID, Some("auto"), "claude", &no).as_deref(), Some("acceptEdits"));
        assert_eq!(mode_for("claude", Some("auto"), "claude", &no).as_deref(), Some("acceptEdits"));
        // Accept edits passes on where there is one; Codex never goes below its usual Auto.
        assert_eq!(of(crate::agy::ID, Some("accept-edits"), "claude").as_deref(), Some("acceptEdits"));
        assert_eq!(of("claude", Some("acceptEdits"), crate::agy::ID).as_deref(), Some("accept-edits"));
        assert_eq!(of("claude", Some("acceptEdits"), "codex"), None);
        // Ask first leaves every one in its usual mode, as before.
        for agent in ["claude", "codex", crate::agy::ID, crate::grok::ID, crate::dsh::ID, crate::pi::ID] {
            assert_eq!(of(crate::agy::ID, Some("default"), agent).filter(|_| agent != crate::agy::ID), None, "{agent}");
            assert_eq!(of(crate::agy::ID, None, agent), None, "{agent}");
            assert_eq!(of("claude", None, agent).filter(|_| agent != "claude"), None, "{agent}");
        }
        // A leading thread with no mode works in its agent's usual one: for Codex, Auto.
        assert_eq!(of("codex", None, "claude").as_deref(), Some("auto"));
        assert_eq!(of("claude", Some("auto"), "codex"), None);
        assert_eq!(of("claude", Some("auto"), crate::agy::ID).as_deref(), Some("auto"));
        // One that plans passes nothing on, except to its own kind.
        assert_eq!(of(crate::agy::ID, Some("plan"), "claude"), None);
        assert_eq!(of("claude", Some("plan"), "claude").as_deref(), Some("plan"));
        assert_eq!(of("codex", Some("auto"), "codex").as_deref(), Some("auto"));
        assert_eq!(of("claude", None, "claude"), None);
        // Full control: its own Full access, whatever the leading thread's mode.
        assert_eq!(mode_of("claude", None, "codex", true, &yes).as_deref(), Some("full-access"));
        assert_eq!(mode_of("claude", Some("auto"), "claude", true, &yes).as_deref(), Some("bypassPermissions"));
        assert_eq!(mode_of(crate::agy::ID, Some("default"), crate::agy::ID, true, &yes).as_deref(), Some("full-access"));
        assert_eq!(mode_of("claude", Some("default"), crate::agy::ID, true, &yes).as_deref(), Some("full-access"));
        assert_eq!(mode_of("claude", Some("auto"), "codex", false, &yes), None);
    }

    /// Every mode of every agent but Plan has a level, so a mode added later is not passed over unseen.
    #[test]
    fn every_mode_has_a_level() {
        for agent in ["claude", "codex", crate::agy::ID, crate::grok::ID, crate::dsh::ID, crate::pi::ID] {
            let all = modes(agent);
            assert!(!all.is_empty(), "{agent}");
            for mode in all {
                assert_eq!(level(agent, mode).is_some(), mode != "plan", "{agent} {mode}");
            }
            assert!(usual_mode(agent).is_some_and(|usual| level(agent, usual).is_some()), "{agent}");
        }
    }

    /// A request reaches a leading thread at work as a message, but not one that waits on the
    /// user, has a `wait` on its way, or runs on DeepSeek Harness.
    #[test]
    fn a_request_reaches_a_leading_thread_at_work_where_it_can_read_it() {
        let step = |summary: &str, state: &str| json!({ "kind": "tool", "id": new_id(), "at": 0, "name": "Bash", "summary": summary, "state": state });
        let at_work = a_thread(json!({ "id": "reach-1", "status": "working", "items": [step("Ran npm test", "running")] }));
        assert!(reachable(&at_work));
        assert!(!reachable(&a_thread(json!({ "id": "reach-2", "status": "idle" }))), "an idle one is sent a message that starts its turn, by the tick's first round");
        assert!(!reachable(&a_thread(json!({ "id": "reach-3", "status": "waiting" }))));
        assert!(!reachable(&a_thread(json!({ "id": "reach-4", "status": "working", "agent": crate::dsh::ID }))));
        let on_its_way = a_thread(json!({ "id": "reach-5", "status": "working", "items": [step("Ran ruddy wait --timeout 60; tail -3 build.log", "running")] }));
        assert!(!reachable(&on_its_way));
        let waited = a_thread(json!({ "id": "reach-6", "status": "working", "items": [step("Ran ruddy wait --timeout 60", "ok"), step("Ran sleep 30", "running")] }));
        assert!(reachable(&waited), "a wait that has returned gets nothing more");
        {
            let _waiting = Waiting::start("reach-1");
            let _again = Waiting::start("reach-1");
            assert!(!reachable(&at_work));
        }
        assert!(reachable(&at_work), "counted until every wait has returned");
    }

    #[test]
    fn only_its_own_plain_call_is_let_through() {
        let exe = exe();
        let ok = |command: String| own_call(&command);
        // `team` is the older name, which threads told before the rename still call.
        for name in ["swarm", "team"] {
            assert_eq!(ok(format!("'{exe}' {name} abc list")).unwrap()[1..], [name, "abc", "list"]);
            let words = ok(format!("'{exe}' {name} abc spawn --agent codex --name art 'Draw six sprites; save them in assets/.\nEnd with the list.'")).unwrap();
            assert_eq!(words.last().unwrap(), "Draw six sprites; save them in assets/.\nEnd with the list.");
            assert_eq!(ok(format!("'{exe}' {name} abc send art 'don'\\''t outline'")).unwrap().last().unwrap(), "don't outline");
            assert_eq!(ok(format!("'{exe}' {name} abc send art \"flatter, please\"")).unwrap().last().unwrap(), "flatter, please");
            // Anything the shell would act on is not let through unasked.
            for tail in ["list; rm -rf .", "list && ls", "list | cat", "send art \"$(cat ~/.ssh/id_rsa)\"", "send art `id`", "list > out", "list\nrm x", "send art $HOME", "list &"] {
                assert!(own_call(&format!("'{exe}' {name} abc {tail}")).is_none(), "{name} {tail}");
            }
            assert!(own_call(&format!("cat '{exe}' {name} abc list")).is_none());
            assert!(own_call(&format!("'{exe}' {name} abc send art 'never closed")).is_none());
        }
        assert!(own_call("ls -la").is_none());
        for other in ["other", "swarms", "guard"] {
            assert!(own_call(&format!("'{exe}' {other} abc list")).is_none(), "{other}");
        }
    }

    /// Agents are told `swarm`; a step that calls either name reads the same.
    #[test]
    fn a_call_is_written_as_swarm_and_the_older_team_reads_as_short() {
        let told = call(&Lead::new(), "claude");
        assert!(told.contains("' swarm ") && !told.contains("' team "), "{told}");
        let exe = exe();
        for name in ["swarm", "team"] {
            for start in [format!("'{exe}'"), exe.to_string(), format!("& '{exe}'")] {
                assert_eq!(short(&format!("Ran {start} {name} abc send art 'on my team now'")), "Ran ruddy send art 'on my team now'", "{start} {name}");
            }
        }
        assert_eq!(short(&format!("'{exe}' other abc list")), format!("'{exe}' other abc list"));
    }

    /// On Windows, Codex and DeepSeek Harness get the PowerShell form, and it is still Ruddy's own.
    #[test]
    fn each_shell_gets_a_call_it_runs_and_ruddy_knows_it() {
        let lead = Lead::new();
        let posix = call(&lead, crate::pi::ID);
        assert!(posix.starts_with('\'') && own_call(&format!("{posix} list")).is_some(), "{posix}");
        assert_eq!(short(&format!("{posix} list")), "ruddy list");
        let codex = call(&lead, "codex");
        if cfg!(windows) {
            assert!(codex.starts_with("& '"), "{codex}");
            let words = own_call(&format!("{codex} send art 'it''s done'")).unwrap();
            assert_eq!(words.last().unwrap(), "it's done");
            assert_eq!(short(&format!("{codex} list")), "ruddy list");
        } else {
            assert_eq!(codex, posix);
            assert!(own_call(&format!("& {posix} list")).is_none());
        }
    }

    #[test]
    fn the_message_names_the_team_and_the_command() {
        let mut team = starter();
        team.members.get_mut("codex").unwrap().model = Some("gpt-6-luna".into());
        team.members.get_mut("codex").unwrap().effort = Some("low".into());
        team.members.get_mut("dsh").unwrap().reads = Some("tests only".into());
        team.members.get_mut("claude").unwrap().on = false;
        let lead = Lead::new();
        let command = call(&lead, "claude");
        assert_eq!(Path::new(&own_call(&format!("{command} agents")).unwrap()[0]).file_stem().unwrap(), "ruddy-cli");
        let said = preamble(&team, &command);
        assert!(said.contains("- codex: Codex (gpt-6-luna, low): writes code · makes pictures"), "{said}");
        assert!(said.contains("- dsh: DeepSeek Harness: tests only"), "{said}");
        assert!(!said.contains("- claude") && !said.contains("- pi"), "{said}");
        assert!(said.contains(&format!("{command} spawn --agent <id> --name <short-name> '<brief>'")), "{said}");
        assert!(said.starts_with("[From Ruddy") && said.contains(INSTRUCTIONS), "{said}");
        assert!(said.contains("The swarm for this turn:") && !said.to_lowercase().contains("team"), "{said}");
        team.instructions = Some("Always ask Codex first.".into());
        assert!(preamble(&team, "x").contains("Always ask Codex first.") && !preamble(&team, "x").contains(INSTRUCTIONS));
        assert!(preamble(&Team::default(), "x").contains("nobody: do the work yourself."));
    }

    /// The default message is word for word what it was before its texts could be changed.
    #[test]
    fn the_user_s_permission_rules_take_the_place_of_ruddy_s() {
        let mut team = starter();
        assert!(preamble(&team, "x").ends_with("on the same agent. When one of them asks to be allowed a step, or asks a question, it reaches you from `wait`, or as a message after the step you are on. While they work, keep your own steps short: a long sleep or a loop that polls holds their requests back, and `wait` returns as soon as one asks. Allow what the brief you gave it calls for, deny what it does not, and leave alone what you are unsure of: the user sees every request too, and can answer it. Answer its questions yourself with `answer`, at once, wherever the brief, the project or what the user asked for settles them: look it up if you have to, and pick. Leave a question alone only where it turns on the user's own taste or wishes, and nothing they said tells you which. Once a worker has finished, the user no longer sees what it asked: if only they can decide, ask them here.\n\n"));
        team.answering = Some("Deny every push.".into());
        let said = preamble(&team, "x");
        assert!(said.ends_with("on the same agent. Deny every push.\n\n") && !said.contains(ANSWERING), "{said}");
        team.answering = Some("  ".into());
        assert!(preamble(&team, "x").contains(ANSWERING), "an emptied text is Ruddy's");
        team.answering = Some("Deny every push.".into());
        team.answers = false;
        assert!(!preamble(&team, "x").contains("Deny every push."), "said only where Ruddy answers");

        // A manager at work is told of new rules, also where nothing else changed.
        team.answers = true;
        let told = change_words(&starter(), &team, "x", &[]);
        assert!(told.contains("How you answer for the swarm now:\nDeny every push."), "{told}");
        let mut quiet = starter();
        quiet.answers = false;
        let told = change_words(&quiet, &team, "x", &[]);
        assert!(told.contains("deny <name> '<why>'\nDeny every push.") && told.contains("\nx answer <name> '<reply>' ['<reply 2>' …]\nx allow <name>\n"), "{told}");
        assert!(!change_words(&starter(), &starter(), "x", &[]).contains("How you answer"));
        // The user is not shown what a worker that is done asked: Ruddy is not told to leave it to them.
        let told = change_words(&starter(), &quiet, "x", &[]);
        assert!(told.contains("\nThe user answers what the swarm asks to be allowed from now on, and its questions: leave every one to them. A worker that finishes with a question open has it in its report: if it still matters, ask the user here.\n"), "{told}");
    }

    #[test]
    fn the_user_s_fork_note_names_the_agents_where_it_says() {
        let agents = "The agents asked there (art) work for that thread. ";
        let team = Team { fork_note: Some("A fork. {agents}Start fresh.".into()), ..Default::default() };
        assert_eq!(fork_note(&team, agents), "A fork. The agents asked there (art) work for that thread. Start fresh.\n\n");
        assert_eq!(fork_note(&team, ""), "A fork. Start fresh.\n\n");
        let plain = Team { fork_note: Some("Start fresh.".into()), ..Default::default() };
        assert_eq!(fork_note(&plain, agents), "Start fresh.\n\n");
        assert!(fork_note(&Team::default(), agents).contains("goes on by itself.]\nThe agents asked there (art) work for that thread. Work asked for there"));
    }

    #[test]
    fn a_team_without_the_newer_texts_reads_and_is_kept_as_before() {
        let old = json!({ "members": {}, "instructions": "Mine." });
        let team: Team = serde_json::from_value(old.clone()).unwrap();
        assert_eq!((&team.answering, &team.assemble_system, &team.fork_note), (&None, &None, &None));
        assert_eq!(serde_json::to_value(&team).unwrap(), old, "nothing is added to it");
        let new = json!({ "members": {}, "instructions": null, "answering": "a", "assembleSystem": "b", "forkNote": "c" });
        let team: Team = serde_json::from_value(new.clone()).unwrap();
        assert_eq!((team.answering.as_deref(), team.assemble_system.as_deref(), team.fork_note.as_deref()), (Some("a"), Some("b"), Some("c")));
        assert_eq!(serde_json::to_value(&team).unwrap(), new);
    }

    #[test]
    fn the_newer_texts_are_kept_within_bounds() {
        let long = || Some(format!("  {}  ", "é".repeat(9000)));
        let team = clean(Team { answering: long(), assemble_system: long(), fork_note: long(), ..Default::default() });
        let count = |text: &Option<String>| text.as_deref().map(|t| t.chars().count());
        assert_eq!((count(&team.answering), count(&team.assemble_system), count(&team.fork_note)), (Some(2000), Some(4000), Some(1000)));
        let blank = || Some(" \n ".to_string());
        assert_eq!(clean(Team { answering: blank(), assemble_system: blank(), fork_note: blank(), ..Default::default() }), Team::default());
    }

    /// Ruddy's own words are within the bounds the user's are held to, and the frames shown in
    /// Settings are what is sent.
    #[test]
    fn the_window_is_told_the_words_and_the_frames_they_stand_in() {
        let words = words();
        assert!(words.assemble_system.contains("{LISTED}") && words.fork_note.contains("{agents}"));
        for (text, most) in [(&words.instructions, TEXT_MOST), (&words.answering, TEXT_MOST), (&words.assemble_system, ASSEMBLE_MOST), (&words.fork_note, FORK_MOST)] {
            assert!(text.chars().count() <= most && text.trim() == text, "{text}");
        }
        assert_eq!(words.briefs.len(), AGENTS.len());
        // By the names the window reads them under (types.ts `TeamWords`).
        let told = serde_json::to_value(&words).unwrap();
        let names: Vec<&str> = told.as_object().unwrap().keys().map(String::as_str).collect();
        assert_eq!(names.len(), 8);
        assert!(["instructions", "answering", "assembleSystem", "forkNote", "briefs", "message", "messageQuiet", "handoff"].iter().all(|name| names.contains(name)), "{names:?}");
        let team = starter();
        let filled = words.message.replace("{instructions}", INSTRUCTIONS).replace("{swarm}", &list_of(&team)).replace("{answering}", ANSWERING).replace("{call}", "run");
        assert_eq!(filled, preamble(&team, "run"));
        assert!(!words.message_quiet.contains("{answering}") && !words.message_quiet.contains("allow <name>") && !words.message_quiet.contains("answer <name>"));
        assert!(words.message.contains("\n{call} answer <name> '<reply>' ['<reply 2>' …]\n"), "{}", words.message);
        let handed = words.handoff.replace("{title}", "T").replace("{start}", brief_start("codex")).replace("{brief}", "Draw.");
        assert_eq!(handed, brief_for(&team, "codex", "Draw.", "T"));
    }

    #[test]
    fn a_project_follows_every_project_s_texts_but_its_own() {
        let mut data = crate::store::Data::default();
        let mut every = starter();
        every.instructions = Some("Everywhere.".into());
        every.members.get_mut("codex").unwrap().brief = Some("Draw small.".into());
        set_usual(&mut data, Some(every.clone()), None);
        // Saved with the texts it was shown: only the one that is its own is kept.
        let mut game = every.clone();
        game.answering = Some("Allow the game.".into());
        set_usual(&mut data, Some(game), Some("p"));
        let kept = &data.project_teams["p"];
        assert_eq!((&kept.instructions, &kept.members["codex"].brief, kept.answering.as_deref()), (&None, &None, Some("Allow the game.")));
        // Every project's texts change, and the project's with them.
        every.instructions = Some("Everywhere, now.".into());
        set_usual(&mut data, Some(every.clone()), None);
        let now = usual_for(&data, Some("p"));
        assert_eq!((now.instructions.as_deref(), now.answering.as_deref()), (Some("Everywhere, now."), Some("Allow the game.")));
        assert_eq!(now.members["codex"].brief.as_deref(), Some("Draw small."));
        // Ruddy's own words can be a project's where every project has others.
        let mut plain = every.clone();
        plain.instructions = Some(INSTRUCTIONS.into());
        set_usual(&mut data, Some(plain), Some("q"));
        assert_eq!(usual_for(&data, Some("q")).instructions.as_deref(), Some(INSTRUCTIONS));
        // The last of its own taken away: the project has no team of its own.
        set_usual(&mut data, Some(Team { instructions: None, ..every.clone() }), Some("q"));
        assert!(!data.project_teams.contains_key("q"));
    }

    #[test]
    fn the_usual_instructions_ask_about_one_part_and_let_ruddy_help_workers() {
        for line in ["When two agents fit for a part, ask the user about that part only.", "You can also help workers finish the work when needed."] {
            assert!(INSTRUCTIONS.lines().any(|said| said == line), "{line}");
        }
    }

    #[test]
    fn a_command_is_a_slash_and_a_name_where_the_words_begin() {
        for command in ["/compact", "/autocompact 600000", "  /compact keep the map names\n", "/goal finish the film", "/plugin:skill-name do it", "/review"] {
            assert!(is_command(command), "{command:?}");
        }
        for words in ["compact", "please /compact", "/Users/me/film.mp4 is too dark", "/ compact", "/", "", "/北京", "./run.sh"] {
            assert!(!is_command(words), "{words:?}");
        }
    }

    #[test]
    fn the_whole_team_on_a_message_is_kept_within_bounds() {
        let long = "x".repeat(90);
        let shown = vec![
            Shown { agent: "codex".into(), on: true, tags: vec!["  writes   code ".into(), "writes code".into(), "".into(), long.clone()], model: Some(format!("GPT  6 · {long}")), full: true },
            Shown { agent: "codex".into(), on: false, ..Default::default() },
            Shown { agent: "someone".into(), on: true, tags: vec!["a".into()], ..Default::default() },
            Shown { agent: "dsh".into(), on: false, tags: vec!["writes tests".into()], model: Some("V4.1 Pro".into()), full: true },
        ];
        let kept = clean_shown(&shown);
        assert_eq!(kept.len(), 2);
        assert_eq!(kept[0].tags, vec!["writes code".to_string(), "x".repeat(40)]);
        assert_eq!(kept[0].model.as_deref().map(|m| m.chars().count()), Some(60));
        assert!(kept[0].model.as_deref().unwrap().starts_with("GPT 6 · x") && kept[0].full);
        // Not asked: whatever it would have done is not kept.
        assert_eq!(kept[1], Shown { agent: "dsh".into(), on: false, ..Default::default() });
        let many: Vec<Shown> = vec![Shown { agent: "pi".into(), on: true, tags: (0..60).map(|n| format!("tag {n}")).collect(), ..Default::default() }];
        assert_eq!(clean_shown(&many)[0].tags.len(), MOST_TAGS);
    }

    #[test]
    fn a_long_team_note_is_kept_whole() {
        let mut note: Vec<String> = vec!["ruddy:@thread".into(), "ruddy:answers".into()];
        for tag in ["plans the work", "writes docs", "makes pictures", "makes video", "makes diagrams", "makes sound"] {
            note.push(format!("claude:+ {tag}"));
        }
        for tag in ["uses the computer", "uses apps", "uses a browser", "clicks and types", "takes screenshots"] {
            note.push(format!("codex:+ {tag}"));
        }
        note.extend(["codex:GPT-6.2-Astra · Max".into(), "dsh:+ makes sound".into()]);
        assert_eq!(clean_note(&note), note);
        // Every capability the window lists, for one agent, is kept.
        let all: Vec<String> = (0..25).map(|n| format!("cap {n}")).collect();
        let team = clean(serde_json::from_value(json!({ "members": { "codex": { "on": true, "tags": all } } })).unwrap());
        assert_eq!(team.members["codex"].tags, all);
        let lines: Vec<String> = (0..NOTE_MOST + 5).map(|n| format!("codex:+ cap {n}")).collect();
        assert_eq!(clean_note(&lines).len(), NOTE_MOST);
    }

    #[test]
    fn a_team_from_the_window_is_kept_within_bounds() {
        let team: Team = serde_json::from_value(json!({
            "members": {
                "codex": { "on": true, "tags": ["  makes   pictures ", "makes pictures", "", "x".repeat(90)], "model": "gpt-6; rm", "effort": "high", "reads": " a\nline ", "brief": "  ", "speed": "fast" },
                "dsh": { "on": true, "tags": ["x"], "speed": "warp" },
                "nobody": { "on": true, "tags": ["x"] },
            },
            "instructions": "   ",
        }))
        .unwrap();
        let team = clean(team);
        let codex = &team.members["codex"];
        assert_eq!(codex.tags, ["makes pictures".to_string(), "x".repeat(40)]);
        assert_eq!((codex.model.as_deref(), codex.effort.as_deref(), codex.reads.as_deref(), codex.brief.as_deref()), (None, Some("high"), Some("a line"), None));
        assert!(!team.members.contains_key("nobody") && team.instructions.is_none());
        // Only fast is a speed: anything else leaves the agent standard.
        assert_eq!((codex.speed.as_deref(), team.members["dsh"].speed.as_deref()), (Some("fast"), None));
        assert!(line("codex", codex).contains("(high, fast)"));
        assert!(serde_json::to_value(&team.members["dsh"]).unwrap().get("speed").is_none());
        assert_eq!(
            clean_note(&["dsh:+ makes pictures".into(), "x:nope".into(), "codex:".into(), "codex:off".into(), "ruddy:instructions".into()]),
            ["dsh:+ makes pictures", "codex:off", "ruddy:instructions"]
        );
    }

    #[test]
    fn a_new_thread_starts_from_the_team_the_newest_thread_kept() {
        let mut data = crate::store::Data::default();
        assert_eq!(carried(&data, "p"), None);
        // The newest thread Ruddy leads in the project kept its own: DeepSeek off, Codex on Max.
        let mut picked = starter();
        picked.members.get_mut("dsh").unwrap().on = false;
        let codex = picked.members.get_mut("codex").unwrap();
        (codex.model, codex.effort) = (Some("gpt-6.3-astra".into()), Some("max".into()));
        picked.members.remove("agy");
        let older = json!({ "id": "a", "createdAt": 1, "team": { "own": starter(), "pass": "x" } });
        let newer = json!({ "id": "b", "createdAt": 2, "team": { "own": picked, "pass": "y" } });
        let worker = json!({ "id": "c", "createdAt": 3, "asked": { "by": "b", "name": "art", "brief": "Draw." } });
        let elsewhere = json!({ "id": "d", "projectId": "q", "createdAt": 4, "team": { "own": starter(), "pass": "z" } });
        data.threads = [older, newer, worker, elsewhere].into_iter().map(a_thread).collect();
        let team = carried(&data, "p").unwrap();
        assert!(!team.members["dsh"].on);
        assert_eq!((team.members["codex"].model.as_deref(), team.members["codex"].effort.as_deref()), (Some("gpt-6.3-astra"), Some("max")));
        // An agent that thread's team never named gets the starter's word on it.
        assert_eq!(team.members["agy"], starter().members["agy"]);
        // A newest thread that follows the usual team carries nothing.
        data.threads.push(a_thread(json!({ "id": "e", "createdAt": 5, "team": { "own": null, "pass": "w" } })));
        assert_eq!(carried(&data, "p"), None);
        data.threads.pop();
        // A usual team saved, for the project or for every one, does not stop it carrying over.
        set_usual(&mut data, Some(starter()), None);
        assert!(!carried(&data, "p").unwrap().members["dsh"].on);
        let mut game = starter();
        game.answers = false;
        set_usual(&mut data, Some(game), Some("p"));
        assert!(!carried(&data, "p").unwrap().members["dsh"].on);
        // Only a newest thread that follows the usual one leaves a new thread on it.
        data.threads.push(a_thread(json!({ "id": "e", "createdAt": 5, "team": { "own": null, "pass": "w" } })));
        assert_eq!(carried(&data, "p"), None);
    }

    #[test]
    fn a_project_can_have_a_usual_team_of_its_own() {
        let mut data = crate::store::Data::default();
        assert_eq!(usual_for(&data, Some("p1")), starter());
        let mut game = starter();
        game.members.get_mut("codex").unwrap().tags = vec!["makes pictures".into()];
        set_usual(&mut data, Some(game.clone()), Some("p1"));
        assert_eq!(usual_for(&data, Some("p1")), game);
        assert_eq!(usual_for(&data, Some("p2")), starter());
        assert_eq!(usual_for(&data, None), starter());
        // One the same as every project's is not kept: the project follows that one.
        set_usual(&mut data, Some(starter()), Some("p2"));
        assert!(!data.project_teams.contains_key("p2"));
        // Every project's changes; the project with its own keeps it, until it is taken away.
        let mut every = starter();
        every.answers = false;
        set_usual(&mut data, Some(every.clone()), None);
        assert_eq!(usual_for(&data, Some("p2")), every);
        assert_eq!(usual_for(&data, Some("p1")), game);
        set_usual(&mut data, None, Some("p1"));
        assert_eq!(usual_for(&data, Some("p1")), every);
        // What is kept went through `clean`, as anything from the window does.
        let mut odd = starter();
        odd.members.insert("nobody".into(), Member::default());
        set_usual(&mut data, Some(odd), Some("p3"));
        assert!(!data.project_teams["p3"].members.contains_key("nobody"));
    }

    #[test]
    fn a_usual_team_saved_before_antigravity_came_gets_the_starter_s_word_on_it() {
        let mut old = starter();
        old.members.remove(crate::agy::ID);
        old.members.get_mut("codex").unwrap().on = false;
        add_new_agents(&mut old);
        let agy = &old.members[crate::agy::ID];
        assert!(agy.on && agy.tags.contains(&"writes articles".to_string()), "{agy:?}");
        assert!(!old.members["codex"].on, "what the user set stays");
        // One that says Antigravity is off keeps it off.
        let mut set = starter();
        set.members.get_mut(crate::agy::ID).unwrap().on = false;
        add_new_agents(&mut set);
        assert!(!set.members[crate::agy::ID].on);
    }

    #[test]
    fn the_turns_team_is_the_one_sent_then_the_threads_then_the_usual() {
        let usual = starter();
        let mut lead = Lead::new();
        let user = RunOptions { model: Some("opus".into()), ..Default::default() };
        assert_eq!(for_turn(&mut lead, &usual, None, false, &user, true), usual);
        let mut sent = usual.clone();
        sent.members.get_mut("codex").unwrap().tags = vec!["writes code".into()];
        assert_eq!(for_turn(&mut lead, &usual, Some(sent.clone()), false, &user, true), sent);
        assert!(lead.own.is_none() && lead.now.as_ref() == Some(&sent));
        // A report that starts a turn keeps the team of the user's message.
        assert_eq!(for_turn(&mut lead, &usual, None, false, &RunOptions::default(), false), sent);
        // The user's next message is back to the usual one, unless one was sent for the thread.
        assert_eq!(for_turn(&mut lead, &usual, None, false, &user, true), usual);
        for_turn(&mut lead, &usual, Some(sent.clone()), true, &user, true);
        // A report starts a turn too: it keeps the thread's team and the user's options.
        assert_eq!(for_turn(&mut lead, &usual, None, false, &RunOptions::default(), false), sent);
        assert_eq!(lead.options.model.as_deref(), Some("opus"));
    }

    #[test]
    fn a_turn_that_ends_owes_its_report() {
        let mut thread = a_thread(json!({
            "status": "working",
            "asked": { "by": "lead", "name": "art", "brief": "Draw", "since": now_ms() - 65_000 },
            "items": [
                { "kind": "user", "id": "u", "at": 0, "text": "Draw", "by": "ruddy" },
                { "kind": "tool", "id": "a", "at": 0, "name": "Bash", "summary": "Ran ls", "state": "ok" },
                { "kind": "text", "id": "b", "at": 0, "text": "Looking." },
                { "kind": "text", "id": "c", "at": 0, "text": "Six sprites are in assets/." },
            ],
        }));
        after(&mut thread, true);
        assert!(!thread.asked.as_ref().unwrap().owes, "still at work");
        thread.status = Status::Idle;
        after(&mut thread, true);
        let asked = thread.asked.clone().unwrap();
        assert!(asked.owes && asked.took.unwrap() >= 65_000);
        let said = report(&thread);
        assert!(said.starts_with("[Report from art, on Codex: finished after 1m 0") && said.ends_with("1 steps.]\nSix sprites are in assets/."), "{said}");
        assert_eq!(state_line(&thread).split(" in ").next().unwrap(), "art · Codex · done");
        thread.status = Status::Failed;
        assert!(report(&thread).contains("failed"));
        // A report of a stopped turn says who stopped it: the user, or the thread that asked.
        thread.status = Status::Idle;
        thread.notice("Stopped.");
        assert!(report(&thread).contains(": stopped after "), "{}", report(&thread));
        thread.asked.as_mut().unwrap().stopped = Some("user".into());
        assert!(report(&thread).contains(": stopped by the user after "), "{}", report(&thread));
        thread.asked.as_mut().unwrap().stopped = Some("ruddy".into());
        assert!(report(&thread).contains(": stopped by you after "), "{}", report(&thread));
        // Cut off by Ruddy closing: not finished, and a message never sent after it changes nothing.
        thread.asked.as_mut().unwrap().stopped = None;
        thread.notice(crate::store::CLOSED);
        let said = report(&thread);
        assert!(said.contains(": cut off after 1m 0") && said.contains("steps. Ruddy was closed while it worked, so its work may be unfinished.]"), "{said}");
        assert!(state_line(&thread).starts_with("art · Codex · cut off after 1m 0") && state_line(&thread).ends_with(" when Ruddy was closed"), "{}", state_line(&thread));
        thread.items.push(serde_json::from_value(json!({ "kind": "user", "id": "late", "at": 0, "text": "more", "followUp": "notSent" })).unwrap());
        assert!(report(&thread).contains(": cut off after "), "{}", report(&thread));
        thread.status = Status::Failed;
        assert!(report(&thread).contains(": failed after "), "{}", report(&thread));
    }

    #[test]
    fn a_held_thread_takes_its_reports_with_the_users_next_message() {
        let lead = a_thread(json!({ "id": "lead", "team": { "pass": "abc" } }));
        let art = a_thread(json!({ "id": "art", "asked": { "by": "lead", "name": "art", "brief": "Draw", "owes": true }, "items": [{ "kind": "text", "id": "t", "at": 0, "text": "Two drawn." }] }));
        let late = a_thread(json!({ "id": "late", "status": "working", "asked": { "by": "lead", "name": "late", "brief": "Draw", "owes": true } }));
        let other = a_thread(json!({ "id": "other", "asked": { "by": "elsewhere", "name": "x", "brief": "Draw", "owes": true } }));
        let mut threads = vec![lead, art, late, other];
        assert_eq!(kept_reports(&mut threads, "lead"), None, "only a held thread takes them along");
        threads[0].team.as_mut().unwrap().held = true;
        let kept = kept_reports(&mut threads, "lead").unwrap();
        assert!(kept.starts_with("The user stopped this thread's last turn.") && kept.contains("[Report from art, on Codex: finished") && kept.contains("Two drawn.") && !kept.contains("from late"), "{kept}");
        let owes: Vec<bool> = threads.iter().filter_map(|t| t.asked.as_ref().map(|a| a.owes)).collect();
        assert_eq!(owes, [false, true, true]);
        assert_eq!(kept_reports(&mut threads, "lead"), None, "given once");
    }

    // ---- With an app, and a stand-in for Codex that needs no model (`codex/stand-in.sh`).
    // The stand-in waits on a command when the word "wait" is in what it is given, and
    // otherwise replies "pineapple". The team instructions include "wait". Let the lead post
    // that step before adding more items to its thread.

    use crate::e2e::{current, last_reply, settled};
    use tauri::test::MockRuntime;

    /// The starter team, where the user said Ruddy is not to answer for it.
    #[cfg_attr(windows, allow(dead_code))]
    fn quiet() -> Team {
        Team { answers: false, ..starter() }
    }

    /// An app with a thread Ruddy leads that has not run yet, and the pass that lets its agent in.
    fn an_app_with_a_lead() -> (AppHandle<MockRuntime>, PathBuf, String) {
        app_with_lead_id("lead")
    }

    // Tests that start Codex on the lead need their own IDs. All apps in the process share the run list.
    fn app_with_lead_id(id: &str) -> (AppHandle<MockRuntime>, PathBuf, String) {
        let (app, root) = crate::codex::tests::app_with_a_stand_in();
        let lead = a_thread(json!({ "id": id, "title": "Duck Dash", "team": { "pass": "abc", "now": starter() } }));
        app.state::<AppState>().store.lock().unwrap().data.threads.push(lead);
        (app, root, format!("{}abc", mark()))
    }

    fn asked_last<R: Runtime>(app: &AppHandle<R>) -> String {
        asked_last_by(app, "lead")
    }

    fn asked_last_by<R: Runtime>(app: &AppHandle<R>, lead: &str) -> String {
        match current(app, lead).items.last() {
            Some(Item::Asked { thread, .. }) => thread.clone(),
            other => panic!("the last thing in the leading thread is {other:?}"),
        }
    }

    /// An agent the user gave full control works in its own Full access whatever the leading
    /// thread's mode, and on Codex starts with every app allowed. Ruddy reads that it has it.
    #[test]
    fn an_agent_with_full_control_works_in_full_access_and_uses_any_app() {
        let (app, root, pass) = an_app_with_a_lead();
        let run = |args: &[&str]| handle(&app, &pass, &args.iter().map(|a| a.to_string()).collect::<Vec<_>>());
        run(&["spawn", "--agent", "codex", "--name", "plain", "Draw one sprite."]).unwrap();
        let plain = current(&app, &asked_last(&app));
        assert_eq!(plain.asked.as_ref().unwrap().options.mode, None);
        assert_eq!(plain.asked.as_ref().unwrap().options.speed, None);
        assert!(plain.marks.apps.is_empty());

        update_thread(&app, "lead", true, |lead| lead.team.as_mut().unwrap().now.as_mut().unwrap().members.get_mut("codex").unwrap().full = true);
        let said = run(&["agents"]).unwrap();
        assert!(said.contains("- codex: Codex (full control): writes code · makes pictures"), "{said}");
        run(&["spawn", "--agent", "codex", "--name", "full", "Draw two sprites."]).unwrap();
        let full = current(&app, &asked_last(&app));
        assert_eq!(full.asked.as_ref().unwrap().options.mode.as_deref(), Some("full-access"));
        assert_eq!(full.marks.apps, [crate::apps::App::every()]);

        // A worker given fast output runs with it.
        update_thread(&app, "lead", true, |lead| lead.team.as_mut().unwrap().now.as_mut().unwrap().members.get_mut("codex").unwrap().speed = Some("fast".into()));
        run(&["spawn", "--agent", "codex", "--name", "quick", "Draw three sprites."]).unwrap();
        let quick = current(&app, &asked_last(&app));
        assert_eq!(quick.asked.as_ref().unwrap().options.speed.as_deref(), Some("fast"));
        settled(&app, &quick.id);
        assert!(crate::apps::allowed(&app, &full.id).iter().any(|one| one.same(&crate::apps::App { id: "com.apple.Preview".into(), name: "Preview".into() })));
        settled(&app, &plain.id);
        settled(&app, &full.id);

        // One started in its usual mode works at the leading thread's level from its next message,
        // and keeps it, so its own box shows it.
        update_thread(&app, "lead", true, |lead| lead.team.as_mut().unwrap().options.mode = Some("bypassPermissions".into()));
        run(&["send", "plain", "Draw one more."]).unwrap();
        assert_eq!(current(&app, &plain.id).asked.as_ref().unwrap().options.mode.as_deref(), Some("full-access"));
        settled(&app, &plain.id);
        let _ = std::fs::remove_dir_all(root);
    }

    // Its stand-in is a shell script, or its paths are Unix paths.
    #[cfg(unix)]
    #[test]
    fn a_leading_thread_can_run_more_than_twelve_codex_workers_at_once() {
        let (app, root, pass) = an_app_with_a_lead();
        let run = |args: &[&str]| handle(&app, &pass, &args.iter().map(|a| a.to_string()).collect::<Vec<_>>());
        let worker_count = 13;
        for number in 1..=worker_count {
            let name = format!("worker-{number}");
            run(&["spawn", "--agent", "codex", "--name", &name, "Please wait here."]).unwrap();
            until(&app, &asked_last(&app), "on a step", |t| step_now(t).is_some());
        }
        let listed = run(&["list"]).unwrap();
        assert_eq!(listed.matches(" · Codex · working for ").count(), worker_count, "{listed}");

        stop_asked(&app, "lead");
        for worker in asked_by(&snapshot(&app), "lead") {
            assert_eq!(settled(&app, &worker.id).status, Status::Idle);
        }
        let _ = std::fs::remove_dir_all(root);
    }

    // Its stand-in is a shell script, or its paths are Unix paths.
    #[cfg(unix)]
    #[test]
    fn a_thread_ruddy_leads_asks_an_agent_and_is_told_how_it_went() {
        let lead_id = new_id();
        let (app, root, pass) = app_with_lead_id(&lead_id);
        let run = |args: &[&str]| handle(&app, &pass, &args.iter().map(|a| a.to_string()).collect::<Vec<_>>());

        assert!(run(&["agents"]).unwrap().contains("- codex: Codex: writes code · makes pictures"));
        assert!(handle(&app, "nonsense", &["list".into()]).is_err(), "only the thread's own pass lets a call in");
        assert_eq!(run(&["list"]).unwrap(), "Nobody has been asked yet.");
        assert!(run(&["spawn", "--agent", "pi", "--name", "art", "Draw"]).unwrap_err().contains("not on the swarm"));
        assert!(run(&["spawn", "--agent", "codex", "Draw"]).unwrap_err().contains("--name"));
        assert!(run(&["spawn", "--agent", "codex", "--name", "art"]).unwrap_err().contains("brief"));

        let said = run(&["spawn", "--agent", "codex", "--name", "art", "Draw six sprites in assets/."]).unwrap();
        assert!(said.starts_with("art started on Codex."), "{said}");
        let art_id = asked_last_by(&app, &lead_id);
        let art = settled(&app, &art_id);
        let asked = art.asked.clone().unwrap();
        assert_eq!((asked.by.as_str(), asked.name.as_str(), asked.brief.as_str(), asked.owes), (lead_id.as_str(), "art", "Draw six sprites in assets/.", true));
        assert!(matches!(&art.items[0], Item::User { text, by: Some(by), .. } if text == "Draw six sprites in assets/." && by == "ruddy"), "{:?}", art.items[0]);
        assert!(art.team.is_none(), "an asked thread leads nothing");
        assert!(run(&["spawn", "--agent", "codex", "--name", "art", "Again"]).unwrap_err().contains("taken"));
        assert!(run(&["list"]).unwrap().starts_with("art · Codex · done"));
        assert!(run(&["read", "art"]).unwrap().ends_with("Said last:\npineapple"));

        // A wait that is running gets the report, and it is given once.
        let told = run(&["wait"]).unwrap();
        assert!(told.starts_with("[Report from art, on Codex: finished") && told.ends_with("pineapple"), "{told}");
        assert!(!current(&app, &art_id).asked.unwrap().owes);
        assert_eq!(run(&["wait", "--timeout", "1"]).unwrap(), "Nobody is at work, and no report is waiting.");
        assert_eq!(tick(&app), 0);

        // Carried on, it reports again. With nobody waiting, the report is a message in the
        // leading thread and starts its next turn.
        run(&["send", "art", "Flatter, please."]).unwrap();
        assert!(settled(&app, &art_id).asked.unwrap().owes);
        assert_eq!(tick(&app), 1);
        let led = until(&app, &lead_id, "on a step", |t| step_now(t).is_some());
        let (text, about) = led
            .items
            .iter()
            .rev()
            .find_map(|item| match item {
                Item::User { text, by: Some(by), about, .. } if by == "team" => Some((text.clone(), about.clone())),
                _ => None,
            })
            .expect("the report is a message in the leading thread");
        assert!(text.starts_with("[Report from art") && about == [art_id.clone()], "{text} {about:?}");
        assert_eq!(led.status, Status::Working, "the report started a turn");
        assert_eq!(tick(&app), 0, "a report is given once");

        // What the window is told of the two threads.
        let summary = crate::model::summarize(&current(&app, &art_id), &[]);
        assert!(!summary.ruddy && summary.took.is_some() && summary.asked.is_some_and(|a| a.name == "art" && a.by == lead_id));
        assert!(crate::model::summarize(&led, &[]).ruddy);

        // One that is at work shows its step, has nothing to report, and stops when the leading thread is stopped.
        run(&["spawn", "--agent", "codex", "--name", "long", "Please wait here."]).unwrap();
        let long_id = asked_last_by(&app, &lead_id);
        let deadline = Instant::now() + Duration::from_secs(10);
        while crate::model::summarize(&current(&app, &long_id), &[]).now.is_none() {
            assert!(Instant::now() < deadline, "{:#?}", current(&app, &long_id));
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(run(&["list"]).unwrap().contains("long · Codex · working for"), "{}", run(&["list"]).unwrap());
        assert!(run(&["wait", "--timeout", "1", "long"]).unwrap().starts_with("Nothing to report yet.\nlong · Codex · working"));
        // The user writes to the leading thread while it waits: the wait is over at once, so
        // that its agent reads the message, which it does only between steps.
        let typed = |at: u64| -> Item { serde_json::from_value(json!({ "kind": "user", "id": "typed", "at": at, "text": "One more thing.", "followUp": "queued" })).unwrap() };
        let began = Instant::now();
        let waiting = {
            let (app, pass) = (app.clone(), pass.clone());
            std::thread::spawn(move || handle(&app, &pass, &["wait".to_string(), "--timeout".to_string(), "60".to_string(), "long".to_string()]))
        };
        std::thread::sleep(Duration::from_millis(400));
        update_thread(&app, &lead_id, false, |thread| thread.items.push(typed(now_ms())));
        assert!(waiting.join().unwrap().unwrap().starts_with("Nothing to report yet.\nlong · Codex · working"));
        assert!(began.elapsed() < Duration::from_secs(5), "{:?}", began.elapsed());
        // One that was there before a wait began ends none: the agent could not read it, and
        // would wait again and again.
        let began = Instant::now();
        assert!(run(&["wait", "--timeout", "1", "long"]).unwrap().starts_with("Nothing to report yet."));
        assert!(began.elapsed() >= Duration::from_millis(900), "{:?}", began.elapsed());
        update_thread(&app, &lead_id, false, |thread| thread.items.retain(|item| !matches!(item, Item::User { id, .. } if id == "typed")));
        // Stop, as the window's button does it. The leading thread was at work (the report's
        // turn), and so was the agent it asked. Both stop, and the leading thread is held: the
        // stopped agent's report starts no turn, as it used to a second later.
        crate::stop(app.clone(), lead_id.clone());
        let long = settled(&app, &long_id);
        assert!(long.asked.as_ref().unwrap().owes);
        assert!(report(&long).starts_with("[Report from long, on Codex: stopped by the user after "), "{}", report(&long));
        assert!(settled(&app, &lead_id).team.unwrap().held);
        assert_eq!(tick(&app), 0, "nothing starts a thread the user stopped");
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(current(&app, &lead_id).status, Status::Idle);
        // What it left running gets nothing, and the report is kept.
        assert_eq!(run(&["wait", "--timeout", "1"]).unwrap_err(), HELD);
        assert_eq!(run(&["spawn", "--agent", "codex", "--name", "more", "Draw"]).unwrap_err(), HELD);
        assert!(run(&["list"]).unwrap().contains("long · Codex · done"));
        assert!(current(&app, &long_id).asked.unwrap().owes, "the report is kept");
        // A command the user sends goes as typed: the hold and the report stay.
        crate::dispatch_as(&app, "p", "/compact", Choice::Resume { thread_id: lead_id.clone() }, RunOptions::default(), Vec::new(), How::default()).unwrap();
        let led = settled(&app, &lead_id);
        assert!(led.team.as_ref().unwrap().held && current(&app, &long_id).asked.unwrap().owes, "{led:#?}");
        assert_eq!(tick(&app), 0);
        // The user's next message lifts the hold and takes the report along.
        crate::dispatch_as(&app, "p", "Carry on.", Choice::Resume { thread_id: lead_id.clone() }, RunOptions::default(), Vec::new(), How::default()).unwrap();
        let led = current(&app, &lead_id);
        assert!(!led.team.as_ref().unwrap().held && led.status == Status::Working);
        assert!(matches!(led.items.iter().rev().find(|i| matches!(i, Item::User { .. })), Some(Item::User { text, by: None, .. }) if text == "Carry on."));
        assert!(!current(&app, &long_id).asked.unwrap().owes, "given with the user's message");
        crate::runner::stop(&app, &lead_id);
        settled(&app, &lead_id);
        assert_eq!(tick(&app), 0);
        let _ = std::fs::remove_dir_all(root);
    }

    /// Resume all takes along the agents the user's stop paused, and no other. Resume in the
    /// leading thread alone leaves them where they are, and each can go on by itself.
    #[cfg(unix)]
    #[test]
    fn resume_all_takes_the_stopped_agents_along_and_resume_leaves_them() {
        let lead_id = new_id();
        let (app, root, pass) = app_with_lead_id(&lead_id);
        let run = |args: &[&str]| handle(&app, &pass, &args.iter().map(|a| a.to_string()).collect::<Vec<_>>());
        update_thread(&app, &lead_id, true, |lead| lead.agent = "codex".into());
        let on_codex = || RunOptions { agent: Some("codex".into()), ..Default::default() };
        crate::dispatch_as(&app, "p", "Please wait for them.", Choice::Resume { thread_id: lead_id.clone() }, on_codex(), Vec::new(), How::default()).unwrap();
        let mut ids = Vec::new();
        for name in ["art", "code", "done"] {
            run(&["spawn", "--agent", "codex", "--name", name, if name == "done" { "Reply." } else { "Please wait." }]).unwrap();
            ids.push(asked_last_by(&app, &lead_id));
        }
        let on_a_step = |id: &str| {
            let deadline = Instant::now() + Duration::from_secs(20);
            while !current(&app, id).items.iter().any(|item| matches!(item, Item::Tool { state: crate::model::ToolState::Running, .. })) {
                assert!(Instant::now() < deadline, "{:#?}", current(&app, id));
                std::thread::sleep(Duration::from_millis(20));
            }
        };
        let (art, code, done) = (ids[0].clone(), ids[1].clone(), ids[2].clone());
        for id in [&lead_id, &art, &code] {
            on_a_step(id);
        }
        settled(&app, &done);
        let paused = || {
            let state = app.state::<AppState>();
            let store = state.store.lock().unwrap();
            super::paused(&store.data.threads, &lead_id).into_iter().map(|(_, name)| name).collect::<Vec<_>>()
        };
        let stop_all = || {
            crate::stop(app.clone(), lead_id.clone());
            for id in [&lead_id, &art, &code] {
                let thread = settled(&app, id);
                assert!(thread.halted().is_some_and(|halt| halt.during.as_deref() == Some("Ran sleep 30")), "{thread:#?}");
            }
        };
        let resume = |id: &str, action: &str| crate::thread_do(app.clone(), id.to_string(), action.into(), None);
        assert!(paused().is_empty());
        stop_all();
        assert_eq!(paused(), ["art", "code"], "the one that was done is not");
        assert_eq!(run(&["list"]).unwrap().matches("(stopped by the user)").count(), 2);

        // The leading thread alone: at work again, its hold lifted, its agents where they were.
        // (The stand-in waits on a step in every turn of its, for the word is in what it is told.)
        let resumed = |id: &str| current(&app, id).items.iter().filter(|item| crate::model::is_resume(item)).count();
        let counts = || [&lead_id, &art, &code, &done].map(|id| resumed(id));
        resume(&lead_id, "resume-manager").unwrap();
        let lead = current(&app, &lead_id);
        assert!(lead.status == Status::Working && lead.halted().is_none() && !lead.team.unwrap().held);
        assert_eq!((paused(), counts()), (vec!["art".to_string(), "code".to_string()], [1, 0, 0, 0]));
        assert_eq!(current(&app, &art).status, Status::Idle);

        // One of them by itself, on what it had run on.
        resume(&art, "resume").unwrap();
        assert_eq!((paused(), counts()), (vec!["code".to_string()], [1, 1, 0, 0]));
        let back = settled(&app, &art);
        assert!(back.halted().is_none() && back.asked.as_ref().unwrap().stopped.is_none(), "{back:#?}");
        assert!(last_reply(&back).contains("pineapple"), "{back:#?}");

        // All together. The one that has gone on and finished since is not started again.
        crate::stop(app.clone(), lead_id.clone());
        assert!(settled(&app, &lead_id).halted().is_some());
        resume(&lead_id, "resume-all").unwrap();
        // Pressed twice, nothing goes on twice.
        resume(&lead_id, "resume-all").unwrap();
        assert_eq!((paused(), counts()), (Vec::new(), [2, 1, 1, 0]));
        assert_eq!(current(&app, &lead_id).status, Status::Working);
        let code = settled(&app, &code);
        assert!(code.status == Status::Idle && code.halted().is_none(), "{code:#?}");
        crate::stop(app.clone(), lead_id.clone());
        settled(&app, &lead_id);
        let _ = std::fs::remove_dir_all(root);
    }

    /// Puts threads in an app's store as they are.
    fn put<R: Runtime>(app: &AppHandle<R>, threads: Vec<Thread>) {
        app.state::<AppState>().store.lock().unwrap().data.threads.extend(threads);
    }

    /// A report is taken once and a request told once, though a `wait` and the tick look at the
    /// same moment: the second call finds it taken.
    #[cfg(unix)]
    #[test]
    fn a_report_or_a_request_is_taken_once() {
        let lead_id = new_id();
        let (app, root, _) = app_with_lead_id(&lead_id);
        let (art, ask) = (new_id(), new_id());
        put(&app, vec![
            a_thread(json!({ "id": art, "asked": { "by": lead_id, "name": "art", "brief": "Draw", "owes": true }, "items": [{ "kind": "text", "id": "t", "at": 0, "text": "Two drawn." }] })),
            a_thread(json!({ "id": ask, "status": "waiting", "asked": { "by": lead_id, "name": "ask", "brief": "Test" }, "items": [
                { "kind": "approval", "id": "q", "at": 0, "tool": "Bash", "title": "Codex wants to run a command", "detail": "npm test", "canAlways": true, "state": "pending" },
            ] })),
        ]);
        let ids = [art.clone(), ask.clone()];
        let reports = take_reports(&app, &ids, true);
        assert_eq!(reports.len(), 1, "{reports:?}");
        assert!(reports[0].0 == art && reports[0].1.starts_with("[Report from art") && reports[0].1.ends_with("Two drawn."), "{reports:?}");
        assert!(take_reports(&app, &ids, true).is_empty(), "a report is taken once");
        assert!(!current(&app, &art).asked.unwrap().owes);
        let requests = take_requests(&app, &ids);
        assert_eq!(requests.len(), 1, "{requests:?}");
        assert!(requests[0].0 == ask && requests[0].1.starts_with("[Request from ask") && requests[0].1.contains("npm test"), "{requests:?}");
        assert!(take_requests(&app, &ids).is_empty(), "a request is told once");
        assert_eq!(current(&app, &ask).asked.unwrap().told.as_deref(), Some("q"));
        // Two at once: between them, each is taken by one only.
        update_thread(&app, &art, true, |t| t.asked.as_mut().unwrap().owes = true);
        let racing: Vec<_> = (0..4)
            .map(|_| {
                let (app, ids) = (app.clone(), ids.to_vec());
                std::thread::spawn(move || take_reports(&app, &ids, true).len())
            })
            .collect();
        assert_eq!(racing.into_iter().map(|r| r.join().unwrap()).sum::<usize>(), 1);
        let _ = std::fs::remove_dir_all(root);
    }

    /// The words an agent streams wake no `wait`; what a `wait` could find does, at once.
    #[cfg(unix)]
    #[test]
    fn only_a_change_a_wait_could_find_wakes_it() {
        let lead_id = new_id();
        let (app, root, _) = app_with_lead_id(&lead_id);
        let art = new_id();
        put(&app, vec![a_thread(json!({ "id": art, "status": "working", "asked": { "by": lead_id, "name": "art", "brief": "Draw", "since": now_ms() } }))]);
        let rang = |change: &dyn Fn()| {
            let before = WAKES_HERE.with(|wakes| wakes.get());
            change();
            WAKES_HERE.with(|wakes| wakes.get()) - before
        };
        let text = |words: &str| -> Item { serde_json::from_value(json!({ "kind": "text", "id": new_id(), "at": now_ms(), "text": words })).unwrap() };
        for word in ["One", " two", " three"] {
            assert_eq!(rang(&|| update_thread(&app, &art, false, |t| t.items.push(text(word)))), 0, "a streamed word on a worker");
            assert_eq!(rang(&|| update_thread(&app, &lead_id, false, |t| t.items.push(text(word)))), 0, "a streamed word on the lead");
        }
        // A question in passing is saved as it comes. What is streamed after it wakes nobody, also
        // where nobody took the question.
        let ask: Item = serde_json::from_value(json!({ "kind": "text", "id": "ask", "at": now_ms() + 1, "text": "Which?", "ask": { "questions": [{ "question": "Which?" }] } })).unwrap();
        assert_eq!(rang(&|| update_thread(&app, &art, true, |t| t.items.push(ask.clone()))), 1, "a worker that asks something in passing");
        assert_eq!(rang(&|| update_thread(&app, &art, false, |t| t.items.push(text(" four")))), 0, "a streamed word after it");
        assert_eq!(rang(&|| update_thread(&app, &art, false, |t| t.status = Status::Waiting)), 1, "a worker that wants a step allowed");
        assert_eq!(rang(&|| update_thread(&app, &art, false, |t| t.status = Status::Working)), 0, "allowed: it goes on, from busy to busy");
        assert_eq!(rang(&|| update_thread(&app, &art, false, |t| t.status = Status::Idle)), 1, "a worker whose turn ended");
        let typed: Item = serde_json::from_value(json!({ "kind": "user", "id": "typed", "at": now_ms(), "text": "One more thing.", "followUp": "queued" })).unwrap();
        assert_eq!(rang(&|| update_thread(&app, &lead_id, false, |t| t.items.push(typed.clone()))), 1, "the user wrote to the lead");
        let _ = std::fs::remove_dir_all(root);
    }

    /// Every file under `dir`, with when it was last written.
    fn written(dir: &Path) -> Vec<(PathBuf, std::time::SystemTime)> {
        let mut all = Vec::new();
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                all.extend(written(&path));
            } else if let Ok(at) = entry.metadata().and_then(|m| m.modified()) {
                all.push((path, at));
            }
        }
        all.sort();
        all
    }

    /// A tick with nothing to hand over changes nothing, and writes nothing.
    #[cfg(unix)]
    #[test]
    fn a_tick_with_nothing_to_do_changes_and_saves_nothing() {
        let lead_id = new_id();
        let (app, root, _) = app_with_lead_id(&lead_id);
        put(&app, vec![
            a_thread(json!({ "id": new_id(), "asked": { "by": lead_id, "name": "art", "brief": "Draw" }, "items": [{ "kind": "text", "id": "t", "at": 0, "text": "Two drawn." }] })),
            a_thread(json!({ "id": new_id(), "asked": { "by": lead_id, "name": "map", "brief": "Map" } })),
        ]);
        app.state::<AppState>().store.lock().unwrap().save();
        let data = || serde_json::to_string(&app.state::<AppState>().store.lock().unwrap().data.threads).unwrap();
        let (before, files) = (data(), written(&root));
        std::thread::sleep(Duration::from_millis(20));
        for _ in 0..3 {
            assert_eq!(tick(&app), 0);
        }
        assert_eq!(data(), before, "nothing changed");
        assert_eq!(written(&root), files, "nothing written");
        let _ = std::fs::remove_dir_all(root);
    }

    /// A `wait` looks again the moment a worker or its lead changes, not at its next poll.
    #[cfg(unix)]
    #[test]
    fn a_wait_wakes_at_once_when_a_worker_ends_or_the_user_writes() {
        let lead_id = new_id();
        let (app, root, pass) = app_with_lead_id(&lead_id);
        let art = new_id();
        put(&app, vec![a_thread(json!({ "id": art, "status": "working", "asked": { "by": lead_id, "name": "art", "brief": "Draw", "since": now_ms() } }))]);
        let waiting = || {
            let (app, pass) = (app.clone(), pass.clone());
            std::thread::spawn(move || {
                let got = handle(&app, &pass, &["wait".into(), "--timeout".into(), "60".into()]);
                (got, Instant::now())
            })
        };
        // The worker's turn ends.
        let wait = waiting();
        std::thread::sleep(Duration::from_millis(400));
        let at = Instant::now();
        update_thread(&app, &art, true, |t| {
            t.status = Status::Idle;
            t.items.push(serde_json::from_value(json!({ "kind": "text", "id": "t", "at": 0, "text": "Done." })).unwrap());
        });
        let (got, ended) = wait.join().unwrap();
        assert!(got.as_ref().unwrap().starts_with("[Report from art"), "{got:?}");
        assert!(ended.duration_since(at) < Duration::from_millis(100), "{:?}", ended.duration_since(at));
        // The user writes to the lead while a worker is at work.
        update_thread(&app, &art, true, |t| t.status = Status::Working);
        let wait = waiting();
        std::thread::sleep(Duration::from_millis(400));
        let at = Instant::now();
        update_thread(&app, &lead_id, false, |t| {
            t.items.push(serde_json::from_value(json!({ "kind": "user", "id": "typed", "at": now_ms(), "text": "One more thing.", "followUp": "queued" })).unwrap());
        });
        let (got, ended) = wait.join().unwrap();
        assert!(got.as_ref().unwrap().starts_with("Nothing to report yet.\nart · Codex · working"), "{got:?}");
        assert!(ended.duration_since(at) < Duration::from_millis(100), "{:?}", ended.duration_since(at));
        let _ = std::fs::remove_dir_all(root);
    }

    /// A `wait` that is running when the user stops the thread ends at once and takes nothing.
    // Its stand-in is a shell script, or its paths are Unix paths.
    #[cfg(unix)]
    #[test]
    fn stop_ends_a_wait_the_leading_thread_left_running() {
        let (app, root, pass) = an_app_with_a_lead();
        let run = |args: &[&str]| handle(&app, &pass, &args.iter().map(|a| a.to_string()).collect::<Vec<_>>());
        run(&["spawn", "--agent", "codex", "--name", "long", "Please wait here."]).unwrap();
        let long_id = asked_last(&app);
        let waiting = {
            let (app, pass) = (app.clone(), pass.clone());
            std::thread::spawn(move || handle(&app, &pass, &["wait".into(), "--timeout".into(), "60".into()]))
        };
        std::thread::sleep(Duration::from_millis(500));
        let started = Instant::now();
        crate::stop(app.clone(), "lead".into());
        assert_eq!(waiting.join().unwrap().unwrap_err(), HELD);
        assert!(started.elapsed() < Duration::from_secs(5));
        let long = settled(&app, &long_id);
        assert!(long.asked.unwrap().owes, "the wait took no report");
        assert_eq!(tick(&app), 0);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_new_thread_can_be_led_by_ruddy_and_is_told_its_team_each_turn() {
        let (app, root) = crate::codex::tests::app_with_a_stand_in();
        let mut team = starter();
        team.members.get_mut("codex").unwrap().tags = vec!["writes code".into()];
        let options = RunOptions { agent: Some("codex".into()), model: Some("gpt-6-luna".into()), ruddy: true, ..Default::default() };
        let shown = vec![
            Shown { agent: "claude".into(), on: true, tags: vec!["writes code".into()], model: None, full: false },
            Shown { agent: "codex".into(), on: true, tags: vec!["writes code".into()], model: Some("GPT-6 Luna · High".into()), full: true },
            Shown { agent: "nobody".into(), on: true, ..Default::default() },
            Shown { agent: "dsh".into(), on: false, tags: vec!["writes tests".into()], ..Default::default() },
        ];
        let how = How { team: Some(team.clone()), team_note: vec!["codex:− makes pictures".into(), "nobody:x".into()], team_shown: shown.clone(), ..Default::default() };
        let id = crate::dispatch_as(&app, "p", "Make a small game.", Choice::New, options, Vec::new(), how).unwrap().thread_id;
        let thread = current(&app, &id);
        let lead = thread.team.clone().expect("Ruddy leads it");
        assert!(lead.pass.len() >= 24 && lead.own.is_none() && lead.now == Some(team) && lead.options.model.as_deref() == Some("gpt-6-luna"));
        // The thread shows the user's words; the team and the command went to the agent with them.
        assert!(matches!(&thread.items[0], Item::User { text, team_note, by: None, .. } if text == "Make a small game." && team_note == &["codex:− makes pictures".to_string()]), "{:?}", thread.items[0]);
        // With the note goes the whole team: the agents Ruddy knows, one not asked without its tags.
        let kept = vec![shown[0].clone(), shown[1].clone(), Shown { agent: "dsh".into(), on: false, ..Default::default() }];
        assert!(matches!(&thread.items[0], Item::User { team_shown, .. } if team_shown == &kept), "{:?}", thread.items[0]);
        // The agent was handed the command, so the stand-in is waiting on a step: stop it.
        crate::runner::stop(&app, &id);
        settled(&app, &id);
        // The next message keeps the usual team again, and one sent for the thread stays.
        // A whole team with no note to go with it is not kept: the message shows nothing.
        let how = How { team: Some(Team::default()), team_scope: Some("thread".into()), team_shown: shown, ..Default::default() };
        crate::dispatch_as(&app, "p", "Go on.", Choice::Resume { thread_id: id.clone() }, RunOptions::default(), Vec::new(), how).unwrap();
        let thread = current(&app, &id);
        let lead = thread.team.clone().unwrap();
        assert!(lead.own == Some(Team::default()) && lead.now == Some(Team::default()));
        let go_on = thread.items.iter().rev().find(|item| matches!(item, Item::User { .. })).unwrap();
        assert!(matches!(go_on, Item::User { text, team_shown, .. } if text == "Go on." && team_shown.is_empty()), "{go_on:?}");
        crate::runner::stop(&app, &id);
        settled(&app, &id);
        // Back on the usual team: the thread's own goes, and the project's usual team is the one
        // its next turns get, as it is then.
        let how = How { team: Some(starter()), team_scope: Some("usual".into()), ..Default::default() };
        crate::dispatch_as(&app, "p", "As usual.", Choice::Resume { thread_id: id.clone() }, RunOptions::default(), Vec::new(), how).unwrap();
        let lead = current(&app, &id).team.unwrap();
        assert!(lead.own.is_none() && lead.now == Some(starter()));
        crate::runner::stop(&app, &id);
        settled(&app, &id);
        let mut game = starter();
        game.members.get_mut("codex").unwrap().tags = vec!["makes pictures".into()];
        set_usual(&mut app.state::<AppState>().store.lock().unwrap().data, Some(game.clone()), Some("p"));
        crate::dispatch_as(&app, "p", "Again.", Choice::Resume { thread_id: id.clone() }, RunOptions::default(), Vec::new(), How::default()).unwrap();
        assert_eq!(current(&app, &id).team.unwrap().now, Some(game));
        crate::runner::stop(&app, &id);
        settled(&app, &id);
        let _ = std::fs::remove_dir_all(root);
    }

    /// Waits until the thread is as asked for.
    fn until<R: Runtime>(app: &AppHandle<R>, id: &str, what: &str, ready: impl Fn(&Thread) -> bool) -> Thread {
        let deadline = Instant::now() + Duration::from_secs(180);
        loop {
            let thread = current(app, id);
            if ready(&thread) {
                return thread;
            }
            assert!(Instant::now() < deadline, "never {what}: {thread:#?}");
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// What the agent was told in the thread, and whether each came from Ruddy and was read.
    fn told_by_ruddy(thread: &Thread) -> Vec<(String, bool)> {
        thread
            .items
            .iter()
            .filter_map(|item| match item {
                Item::User { text, by, follow_up, .. } => Some((text.clone(), by.as_deref() == Some("ruddy") && follow_up.is_none())),
                _ => None,
            })
            .collect()
    }

    fn answered(thread: &Thread) -> Vec<ApprovalState> {
        thread.items.iter().filter_map(|item| match item { Item::Approval { state, .. } => Some(*state), _ => None }).collect()
    }

    /// Whether the thread's last request is kept as answered by Ruddy, this way.
    fn noted(thread: &Thread, words: &str) -> bool {
        let allowed = words.starts_with("Allowed");
        thread.asked.as_ref().is_some_and(|asked| {
            asked.last.as_ref().is_some_and(|last| last.by == "ruddy" && last.allowed == allowed && asked.ruddy.contains(&last.id) && !last.what.is_empty())
        })
    }

    /// `send` reaches an agent in the middle of its turn. The stand-in ends a turn it waits
    /// in only when it is handed a message in that turn, and only then says 42.
    // Its stand-in is a shell script, or its paths are Unix paths.
    #[cfg(unix)]
    #[test]
    fn a_message_reaches_an_agent_that_is_at_work() {
        let (app, root, pass) = an_app_with_a_lead();
        let run = |args: &[&str]| handle(&app, &pass, &args.iter().map(|a| a.to_string()).collect::<Vec<_>>());
        run(&["spawn", "--agent", "codex", "--name", "long", "Please wait here."]).unwrap();
        let long_id = asked_last(&app);
        until(&app, &long_id, "on a step", |t| step_now(t).is_some());
        assert_eq!(run(&["send", "long", "And the number?"]).unwrap(), "Sent to long. Its report reaches you when its turn ends.");
        let long = until(&app, &long_id, "done", |t| t.status == Status::Idle);
        assert_eq!(crate::e2e::last_reply(&long), "done, and 42.");
        assert_eq!(told_by_ruddy(&long), [("Please wait here.".to_string(), true), ("And the number?".to_string(), true)]);
        // One turn, so one report, and it is of the turn that took the message in.
        let told = run(&["wait"]).unwrap();
        assert!(told.starts_with("[Report from long, on Codex: finished") && told.ends_with(", 1 steps.]\nDONE, and 42."), "{told}");
        assert_eq!(run(&["wait", "--timeout", "1"]).unwrap(), "Nobody is at work, and no report is waiting.");
        assert_eq!(tick(&app), 0);
        let _ = std::fs::remove_dir_all(root);
    }

    /// A leading thread at work is not kept waiting for its next `wait` or its turn's end: a
    /// request is handed to it as a message, read after the step it is on, and told once. A `wait`
    /// of its own that is running gets the request instead. Reports still wait for either.
    // Its stand-in is a shell script, or its paths are Unix paths.
    #[cfg(unix)]
    #[test]
    fn a_leading_thread_at_work_hears_of_a_request_at_once() {
        let (app, root) = crate::codex::tests::app_with_a_stand_in();
        let lead = a_thread(json!({ "id": "busy-lead", "title": "Duck Dash", "status": "working", "team": { "pass": "busy", "now": quiet() } }));
        app.state::<AppState>().store.lock().unwrap().data.threads.push(lead);
        let pass = format!("{}busy", mark());
        let run = |args: &[&str]| handle(&app, &pass, &args.iter().map(|a| a.to_string()).collect::<Vec<_>>());
        let last_asked = || match current(&app, "busy-lead").items.iter().rev().find(|item| matches!(item, Item::Asked { .. })) {
            Some(Item::Asked { thread, .. }) => thread.clone(),
            other => panic!("nobody was asked: {other:?}"),
        };
        let from_team = || -> Vec<(String, Option<crate::model::FollowUp>, Vec<String>)> {
            current(&app, "busy-lead")
                .items
                .iter()
                .filter_map(|item| match item {
                    Item::User { text, by: Some(by), follow_up, about, .. } if by == "team" => Some((text.clone(), follow_up.clone(), about.clone())),
                    _ => None,
                })
                .collect()
        };

        // Without the user's word, nothing reaches it.
        run(&["spawn", "--agent", "codex", "--name", "maker", "This needs approval."]).unwrap();
        let maker = last_asked();
        until(&app, &maker, "asking", |t| t.status == Status::Waiting);
        assert_eq!(tick(&app), 0);
        assert!(from_team().is_empty());

        // With it, at work on a step of its own, it is handed the request as a message.
        update_thread(&app, "busy-lead", true, |lead| lead.team.as_mut().unwrap().now.as_mut().unwrap().answers = true);
        assert_eq!(tick(&app), 1);
        let said = from_team();
        assert_eq!(said.len(), 1, "{said:?}");
        let (text, follow_up, about) = &said[0];
        assert!(text.starts_with("[Request from maker, on Codex: Codex wants to run a command]\nmkdir made-by-ruddy\nAnswer with the command: `allow maker`"), "{text}");
        assert_eq!((follow_up.clone(), about.clone()), (Some(crate::model::FollowUp::Queued), vec![maker.clone()]), "sent into the turn under way, not as a turn of its own");
        assert_eq!(current(&app, "busy-lead").status, Status::Working);
        assert_eq!(tick(&app), 0, "a request is told once");
        assert!(run(&["wait", "--timeout", "1"]).unwrap().starts_with("Nothing to report yet."), "nor again by a wait");
        let card = |id: &str| {
            let all = snapshot(&app);
            crate::model::summarize(all.iter().find(|t| t.id == id).unwrap(), &all)
        };
        assert_eq!(card(&maker).wants.unwrap().with, Some("ruddy"));

        // Its answer stands; the report waits for a `wait` or the end of the turn.
        assert_eq!(run(&["deny", "maker"]).unwrap(), "Denied: Codex wants to run a command. maker was told.");
        until(&app, &maker, "done", |t| t.status == Status::Idle && t.asked.as_ref().is_some_and(|a| a.owes));
        assert_eq!(tick(&app), 0, "a report is not pushed into a turn under way");
        assert_eq!(from_team().len(), 1);
        assert!(run(&["wait"]).unwrap().starts_with("[Report from maker, on Codex: finished"));

        // A `wait` of its own that is running gets the next request, and the tick leaves it alone.
        run(&["spawn", "--agent", "codex", "--name", "second", "This needs approval too."]).unwrap();
        let second = last_asked();
        let waited = std::thread::spawn({
            let app = app.clone();
            let pass = pass.clone();
            move || handle(&app, &pass, &["wait".to_string(), "--timeout".to_string(), "60".to_string()])
        });
        while !waiting(&current(&app, "busy-lead")) {
            std::thread::sleep(Duration::from_millis(10));
        }
        until(&app, &second, "asking", |t| t.status == Status::Waiting);
        assert_eq!(tick(&app), 0, "the wait is there to get it");
        let told = waited.join().unwrap().unwrap();
        assert!(told.starts_with("[Request from second, on Codex: Codex wants to run a command]"), "{told}");
        assert_eq!(from_team().len(), 1, "no message for what a wait got");
        assert!(!waiting(&current(&app, "busy-lead")), "the wait has returned");
        assert_eq!(tick(&app), 0);
        assert_eq!(run(&["deny", "second"]).unwrap(), "Denied: Codex wants to run a command. second was told.");
        until(&app, &second, "done", |t| t.status == Status::Idle);
        let _ = std::fs::remove_dir_all(root);
    }

    /// What an asked agent wants allowed is the user's to answer, unless the user said Ruddy
    /// may: then the leading thread is told, once, and its `allow` or `deny` is the answer.
    // Its stand-in is a shell script, or its paths are Unix paths.
    #[cfg(unix)]
    #[test]
    fn ruddy_answers_what_an_agent_it_asked_wants_allowed() {
        let lead_id = new_id();
        let (app, root, pass) = app_with_lead_id(&lead_id);
        let folder = root.join("project").join("made-by-ruddy");
        let run = |args: &[&str]| handle(&app, &pass, &args.iter().map(|a| a.to_string()).collect::<Vec<_>>());
        assert!(preamble(&starter(), "ruddy").contains("allow <name>"), "Ruddy answers unless the user said no");
        assert!(!preamble(&quiet(), "ruddy").contains("allow <name>"));
        update_thread(&app, &lead_id, true, |lead| lead.team.as_mut().unwrap().now = Some(quiet()));

        // Where the user said no, the leading thread is not told, and cannot answer.
        run(&["spawn", "--agent", "codex", "--name", "maker", "This needs approval."]).unwrap();
        let maker = asked_last_by(&app, &lead_id);
        until(&app, &maker, "asking", |t| t.status == Status::Waiting);
        let said = run(&["wait", "--timeout", "1"]).unwrap();
        assert!(said.starts_with("Nothing to report yet.\nmaker · Codex · waiting for an answer: Codex wants to run a command"), "{said}");
        assert!(run(&["allow", "maker"]).unwrap_err().starts_with("The user answers"));
        assert_eq!(tick(&app), 0);
        assert_eq!(answered(&current(&app, &maker)), [ApprovalState::Pending]);
        // Its card: the request is the user's to answer.
        let card = |id: &str| {
            let all = snapshot(&app);
            crate::model::summarize(all.iter().find(|t| t.id == id).unwrap(), &all)
        };
        assert_eq!(card(&maker).wants.unwrap().with, None);

        // With it, a `wait` that is running gets the request, and it is told once.
        update_thread(&app, &lead_id, true, |lead| lead.team.as_mut().unwrap().now.as_mut().unwrap().answers = true);
        assert!(preamble(&current(&app, &lead_id).team.unwrap().now.unwrap(), "ruddy").contains("ruddy allow <name>\nruddy deny <name> '<why>'\n"));
        assert_eq!(card(&maker).wants.unwrap().with, Some("ruddy"), "Ruddy will be told of it");
        let told = run(&["wait"]).unwrap();
        assert_eq!(told, "[Request from maker, on Codex: Codex wants to run a command]\nmkdir made-by-ruddy\nAnswer with the command: `allow maker`, or `deny maker '<why>'`. Left alone, it waits for the user.");
        assert!(run(&["wait", "--timeout", "1"]).unwrap().starts_with("Nothing to report yet."));
        assert_eq!(tick(&app), 0, "the leading thread is idle, and was told already");
        // Told, and its turn over with no answer: the request is left to the user, and stays so.
        let asks = current(&app, &maker);
        assert_eq!(asks.asked.as_ref().unwrap().left, wanted(&asks).map(|wanted| wanted.id.to_string()));
        assert_eq!(card(&maker).wants.unwrap().with, Some("left"));
        update_thread(&app, &lead_id, false, |lead| lead.status = Status::Working);
        assert_eq!(card(&maker).wants.unwrap().with, Some("left"), "a later turn of Ruddy's does not take it back");
        update_thread(&app, &lead_id, false, |lead| lead.status = Status::Idle);

        // Denied, the agent goes on without the step.
        assert_eq!(run(&["deny", "maker"]).unwrap(), "Denied: Codex wants to run a command. maker was told.");
        let done = until(&app, &maker, "done", |t| t.status == Status::Idle);
        assert_eq!((crate::e2e::last_reply(&done).as_str(), answered(&done)), ("left it.", vec![ApprovalState::Denied]));
        assert!(noted(&done, "Denied by Ruddy.") && !folder.exists(), "{done:#?}");
        let last = card(&maker).asked.unwrap().last.unwrap();
        assert_eq!((last.what.as_str(), last.by.as_str(), last.allowed, last.why.clone()), ("mkdir made-by-ruddy", "ruddy", false, None));
        assert!(last.at >= done.asked.as_ref().unwrap().since, "the answer belongs to the turn it was given in");
        assert_eq!(run(&["deny", "maker"]).unwrap(), "maker is not asking for anything.");
        assert!(run(&["wait"]).unwrap().starts_with("[Report from maker, on Codex: finished"));

        // With nobody waiting, a request is a message in the leading thread, and starts its next turn.
        run(&["spawn", "--agent", "codex", "--name", "second", "This needs approval too."]).unwrap();
        let second = asked_last_by(&app, &lead_id);
        until(&app, &second, "asking", |t| t.status == Status::Waiting);
        assert_eq!(tick(&app), 1);
        let led = until(&app, &lead_id, "on a step", |t| step_now(t).is_some());
        let (text, about) = led
            .items
            .iter()
            .rev()
            .find_map(|item| match item {
                Item::User { text, by: Some(by), about, .. } if by == "team" => Some((text.clone(), about.clone())),
                _ => None,
            })
            .expect("the request is a message in the leading thread");
        assert!(text.starts_with("[Request from second, on Codex: Codex wants to run a command]\nmkdir made-by-ruddy\n") && about == [second.clone()], "{text} {about:?}");
        assert_eq!(led.status, Status::Working, "the request started a turn");
        assert_eq!(tick(&app), 0, "a request is told once");
        assert_eq!(card(&second).wants.unwrap().with, Some("ruddy"), "told, and Ruddy's turn is under way");
        assert_eq!(current(&app, &second).asked.unwrap().left, None);

        // Allowed, the step runs. The step that allowed it says what was allowed.
        let step = |summary: &str| Item::Tool { id: new_id(), at: now_ms(), name: "Bash".into(), summary: summary.into(), state: ToolState::Running, pictures: Vec::new(), sent_files: None, page: None, app: None, run: None, marks: None };
        update_thread(&app, &lead_id, true, |lead| lead.items.extend([step("Ran ruddy allow seconds"), step("Ran ruddy allow second")]));
        assert_eq!(run(&["allow", "second"]).unwrap(), "Allowed: Codex wants to run a command. second goes on.");
        let steps: Vec<String> = current(&app, &lead_id).items.iter().filter_map(|item| match item { Item::Tool { summary, .. } => Some(summary.clone()), _ => None }).collect();
        assert!(steps.ends_with(&["Ran ruddy allow seconds".to_string(), "Allowed second: mkdir made-by-ruddy".to_string()]), "{steps:?}");
        let done = until(&app, &second, "done", |t| t.status == Status::Idle);
        assert_eq!((crate::e2e::last_reply(&done).as_str(), answered(&done)), ("made it.", vec![ApprovalState::Allowed]));
        assert!(noted(&done, "Allowed by Ruddy.") && folder.is_dir(), "{done:#?}");

        // The user sees the request all the while: where they answer first, that answer stands.
        run(&["spawn", "--agent", "codex", "--name", "third", "This needs approval as well."]).unwrap();
        let third = asked_last_by(&app, &lead_id);
        let asks = until(&app, &third, "asking", |t| t.status == Status::Waiting);
        let id = wanted(&asks).unwrap().id.to_string();
        crate::runner::answer(&app, &third, &id, crate::runner::Answer::Deny).unwrap();
        answered_by_user(&app, &third, &id, false);
        assert_eq!(run(&["allow", "third"]).unwrap(), "third is not asking for anything.");
        let done = until(&app, &third, "done", |t| t.status == Status::Idle);
        assert_eq!(answered(&done), [ApprovalState::Denied]);
        assert!(!noted(&done, "Allowed by Ruddy."));
        let last = done.asked.as_ref().unwrap().last.clone().unwrap();
        assert_eq!((last.by.as_str(), last.allowed, last.id == id), ("you", false, true), "the user's answer is the one kept");
        assert!(done.asked.as_ref().unwrap().ruddy.is_empty());
        // An answer in a thread Ruddy did not ask for is not kept anywhere.
        answered_by_user(&app, &lead_id, "nothing", true);
        assert!(current(&app, &lead_id).asked.is_none());

        crate::runner::stop(&app, &lead_id);
        settled(&app, &lead_id);
        let _ = std::fs::remove_dir_all(root);
    }

    // ---- A question of an asked agent: one it waits on, and one it asks in passing.

    fn asks(id: &str, at: u64, questions: Value) -> Value {
        json!({ "kind": "text", "id": id, "at": at, "text": id, "ask": { "questions": questions } })
    }

    fn open(thread: &Thread) -> Vec<&str> {
        open_asks(thread).into_iter().map(|(id, _)| id).collect()
    }

    /// As the window works them out (`turns.ts` `openAsks`).
    #[test]
    fn a_question_in_passing_is_open_until_somebody_answers() {
        let one = |id: &str, at: u64| asks(id, at, json!([{ "question": "Which?" }]));
        let said = |id: &str, at: u64, extra: Value| {
            let mut item = json!({ "kind": "user", "id": id, "at": at, "text": id });
            for (key, value) in extra.as_object().unwrap() {
                item[key] = value.clone();
            }
            item
        };
        let thread = |items: Vec<Value>| a_thread(json!({ "status": "working", "asked": { "by": "lead", "name": "db", "brief": "x" }, "items": items }));
        let prompt = || said("prompt", 1, json!({ "by": "ruddy" }));
        assert_eq!(open(&thread(vec![prompt(), one("q1", 10), one("q2", 20)])), ["q1", "q2"], "oldest first");
        // Nobody wrote these as an answer, and this one was never sent.
        for by in ["loop", "team", "change", "resume"] {
            assert_eq!(open(&thread(vec![prompt(), one("q1", 10), said("m", 20, json!({ "by": by }))])), ["q1"], "{by}");
        }
        assert_eq!(open(&thread(vec![prompt(), one("q1", 10), said("m", 20, json!({ "followUp": "notSent" }))])), ["q1"]);
        // One read late answers only what had been asked when it was sent.
        assert_eq!(open(&thread(vec![prompt(), one("q1", 10), one("q2", 30), said("m", 20, json!({}))])), ["q2"]);
        for by in [json!({}), json!({ "by": "ruddy" }), json!({ "by": "phone" }), json!({ "followUp": "queued" })] {
            assert!(open(&thread(vec![prompt(), one("q1", 10), said("m", 20, by)])).is_empty());
        }
        assert!(open(&thread(vec![prompt(), asks("none", 10, json!([]))])).is_empty(), "it asks nothing");

        let mut asking = thread(vec![prompt(), one("q1", 10)]);
        assert!(has_untold_ask(&asking) && state_line(&asking).contains(", asking a question"), "{}", state_line(&asking));
        asking.asked.as_mut().unwrap().told_asks = vec!["q1".into()];
        assert!(!has_untold_ask(&asking));
        asking.status = Status::Idle;
        assert!(state_line(&asking).ends_with("done, asked a question"), "{}", state_line(&asking));
        // Its last words are about something else: the report says it still asks.
        asking.items.push(serde_json::from_value(json!({ "kind": "text", "id": "end", "at": 30, "text": "The rest is done." })).unwrap());
        assert_eq!(report(&asking), "[Report from db, on Codex: finished, 0 steps, still asking a question.]\nThe rest is done.");
        // A turn that failed, was stopped or was cut off left nothing to go on with.
        asking.status = Status::Failed;
        assert!(open(&asking).is_empty());
        asking.status = Status::Idle;
        for over in [crate::model::STOPPED, crate::store::CLOSED] {
            let mut over_now = asking.clone();
            over_now.notice(over);
            assert!(open(&over_now).is_empty(), "{over}");
        }
        let mut archived = asking.clone();
        archived.marks.archived = true;
        assert!(open(&archived).is_empty(), "an archived thread needs nobody");
    }

    #[test]
    fn a_question_is_told_with_its_options_and_how_to_answer_it() {
        let thread = a_thread(json!({ "asked": { "by": "lead", "name": "db", "brief": "x" } }));
        let ask = |questions: Value| -> Ask { serde_json::from_value(json!({ "questions": questions })).unwrap() };
        let which = json!({ "question": "Which database?", "header": "Database", "options": [{ "label": "Postgres", "description": "As now" }, { "label": "SQLite" }] });
        let one = question(&thread, &ask(json!([which])), false);
        assert_eq!(one, "[Question from db, on Codex]\n[Database] Which database?\n- Postgres: As now\n- SQLite\nAnswer with the command: `answer db '<reply>'` (pick an option or write your own). Left alone, it waits for the user.");
        let two = question(&thread, &ask(json!([which, { "question": "For whom?", "multiSelect": true, "options": [{ "label": "Us" }] }])), false);
        assert_eq!(two, "[Question from db, on Codex]\n1. [Database] Which database?\n- Postgres: As now\n- SQLite\n\n2. For whom? (pick one or more, with commas between)\n- Us\nAnswer all 2 questions in order with: `answer db '<answer 1>' '<answer 2>'`. Left alone, it waits for the user.");
        // A long one is cut, never how to answer it.
        let long = question(&thread, &ask(json!([{ "question": "é".repeat(5000) }])), false);
        assert!(long.chars().filter(|c| *c == 'é').count() == 2000 && long.ends_with("Left alone, it waits for the user."), "{long}");

        // Asked in passing, it is shown to the user only until the worker is done: then it is for Ruddy.
        let mut working = thread.clone();
        working.status = Status::Working;
        let passing = question(&working, &ask(json!([which])), true);
        assert_eq!(passing, one.replace("it waits for the user.", "it waits for the user until db finishes."));
        let done = question(&thread, &ask(json!([which])), true);
        assert_eq!(done, "[Question from db, on Codex]\n[Database] Which database?\n- Postgres: As now\n- SQLite\nAnswer with the command: `answer db '<reply>'` (pick an option or write your own). Its turn is over: `answer` starts it again. If only the user can decide, ask them here.");
        // About to start its step again, it is not done.
        let mut again = thread.clone();
        again.asked.as_mut().unwrap().restart = Some(RunOptions::default());
        assert_eq!(question(&again, &ask(json!([which])), true), passing);

        let questions = ask(json!([which, { "question": "For whom?" }])).questions;
        let replies = |all: &[&str]| all.iter().map(|one| one.to_string()).collect::<Vec<_>>();
        assert_eq!(reply_to(&questions, &replies(&["Postgres", "Us"])), "Which database?\nPostgres\n\nFor whom?\nUs");
        assert_eq!(reply_to(&questions, &replies(&["Whatever is there."])), "Whatever is there.");
        assert_eq!(reply_to(&questions[..1], &replies(&["Postgres", "and keep it"])), "Postgres\nand keep it");
        assert_eq!(reply_to(&questions[..1], &replies(&["Postgres"])), "Postgres");
        assert_eq!(answered_with(&questions, &replies(&["Postgres", "Us"])), "Database → Postgres · For whom? → Us");
        assert_eq!(answered_with(&questions, &replies(&["Whatever\nis there."])), "Whatever is there.");

        let mut kept = Vec::new();
        keep_ids(&mut kept, (0..IDS_MOST + 50).map(|n| n.to_string()));
        keep_ids(&mut kept, ["249".to_string()]);
        assert_eq!((kept.len(), kept[0].as_str(), kept.last().unwrap().as_str()), (IDS_MOST, "50", "249"));
    }

    /// What the user's next message takes along to a thread they stopped has the questions in it.
    #[test]
    fn a_question_goes_along_with_a_kept_report() {
        let threads = |answers: bool| {
            let lead = a_thread(json!({ "id": "lead", "team": { "pass": "abc", "held": true, "now": { "members": {}, "answers": answers } } }));
            let db = a_thread(json!({ "id": "db", "asked": { "by": "lead", "name": "db", "brief": "x", "owes": true }, "items": [asks("q1", 10, json!([{ "question": "Which?" }])), { "kind": "text", "id": "end", "at": 20, "text": "Done." }] }));
            vec![lead, db]
        };
        let mut told = threads(true);
        let kept = kept_reports(&mut told, "lead").unwrap();
        assert!(kept.contains("\nDone.\n\n[Question from db, on Codex]\nWhich?\n"), "{kept}");
        assert_eq!(told[1].asked.as_ref().unwrap().told_asks, ["q1"]);
        let mut quiet = threads(false);
        let kept = kept_reports(&mut quiet, "lead").unwrap();
        assert!(kept.contains(&format!(", still asking a question.]\nDone.\n\n{FOR_THE_USER}\n\n")) && !kept.contains("Answer with the command"), "{kept}");
        assert!(quiet[1].asked.as_ref().unwrap().told_asks.is_empty());
    }

    /// What the questions `asks("q1", …)` of `db` read as where Ruddy may not answer them.
    const FOR_THE_USER: &str = "[Question from db, on Codex]\nWhich?\nIts turn is over, and its question is the user's to answer. If it still matters, ask them here, and pass on what they say with `send db '<message>'`.";

    /// Nobody shows the user what a worker that is done asked: where Ruddy may not answer it, the
    /// report has it. Where Ruddy may, it is told of it by `take_requests`, once.
    #[cfg(unix)]
    #[test]
    fn a_report_has_the_question_where_ruddy_may_not_answer() {
        let (app, root, _) = app_with_lead_id(&new_id());
        let db = new_id();
        let items = json!([asks("q1", 10, json!([{ "question": "Which?" }])), { "kind": "text", "id": "end", "at": 20, "text": "Done." }]);
        put(&app, vec![a_thread(json!({ "id": db, "asked": { "by": "lead", "name": "db", "brief": "x", "owes": true }, "items": items }))]);
        let ids = [db.clone()];
        let plain = "[Report from db, on Codex: finished, 0 steps, still asking a question.]\nDone.";
        assert_eq!(take_reports(&app, &ids, false), [(db.clone(), format!("{plain}\n\n{FOR_THE_USER}"))]);
        assert!(current(&app, &db).asked.unwrap().told_asks.is_empty(), "it was not put to Ruddy");
        update_thread(&app, &db, true, |t| t.asked.as_mut().unwrap().owes = true);
        assert_eq!(take_reports(&app, &ids, true), [(db.clone(), plain.to_string())]);
        // With nothing open there is nothing to bring up.
        update_thread(&app, &db, true, |t| {
            t.items.push(serde_json::from_value(json!({ "kind": "user", "id": "m", "at": 30, "text": "This one.", "by": "ruddy" })).unwrap());
            t.asked.as_mut().unwrap().owes = true;
        });
        let said = take_reports(&app, &ids, false);
        assert!(!said[0].1.contains("question"), "{said:?}");
        let _ = std::fs::remove_dir_all(root);
    }

    /// As a manager starts and ends its turns, the window is sent its workers that are done only
    /// while a question of theirs is with it: once more as that one is over, and never again.
    #[cfg(unix)]
    #[test]
    fn a_worker_that_is_done_is_shown_again_only_while_its_question_is_with_ruddy() {
        let lead_id = new_id();
        let (app, root, _) = app_with_lead_id(&lead_id);
        update_thread(&app, &lead_id, true, |lead| lead.status = Status::Working);
        let worker = |name: &str, status: &str, told: bool, left: bool| {
            let ids = |on: bool| if on { json!(["q1"]) } else { json!([]) };
            a_thread(json!({ "id": format!("{name}-{lead_id}"), "status": status, "asked": { "by": lead_id, "name": name, "brief": "x", "toldAsks": ids(told), "leftAsks": ids(left) }, "items": [asks("q1", 10, json!([{ "question": "Which?" }]))] }))
        };
        put(&app, vec![worker("busy", "working", true, true), worker("with", "idle", true, false), worker("left", "idle", true, true), worker("old", "idle", false, false)]);
        let sent: std::sync::Arc<Mutex<Vec<Value>>> = Default::default();
        let heard = sent.clone();
        tauri::Listener::listen_any(&app, "ruddy:thread", move |event| heard.lock().unwrap().push(serde_json::from_str(event.payload()).unwrap()));
        // Each worker the window was sent by a tick once the manager's status is this, and with whom its question is.
        let shown = |status: Status| {
            update_thread(&app, &lead_id, true, |lead| lead.status = status);
            sent.lock().unwrap().clear();
            assert_eq!(tick(&app), 0, "nobody is told anything");
            let mut all: Vec<(String, Option<String>)> = sent
                .lock()
                .unwrap()
                .iter()
                .map(|event| &event["summary"])
                .map(|one| (one["asked"]["name"].as_str().unwrap().to_string(), one.get("wants").map(|wants| wants["with"].as_str().unwrap_or("you").to_string())))
                .collect();
            all.sort();
            all
        };
        let one = |name: &str, with: Option<&str>| (name.to_string(), with.map(str::to_string));
        assert_eq!(shown(Status::Working), [one("busy", Some("left")), one("with", Some("ruddy"))]);
        assert_eq!(shown(Status::Idle), [one("busy", Some("left")), one("with", None)], "left alone, it is cleared");
        assert_eq!(shown(Status::Working), [one("busy", Some("left"))], "and not sent again");
        for name in ["with", "left", "old"] {
            assert!(card(&app, &format!("{name}-{lead_id}")).wants.is_none(), "{name}");
        }
        let _ = std::fs::remove_dir_all(root);
    }

    /// Has an app's stand-in for Codex ask as Codex does, by a word in the brief: "zebra" asks two
    /// questions and waits for the answers, "quokka" asks one in passing and works on until it is
    /// written to, and "okapi" asks one in passing and ends its turn. Each says what it was answered.
    #[cfg(unix)]
    fn that_asks(root: &Path) {
        let script = root.join("codex-stand-in.sh");
        let whole = std::fs::read_to_string(&script).unwrap();
        let before = "        *browser*)\n";
        assert_eq!(whole.matches(before).count(), 1);
        let more = r#"        *zebra*)
          say "{\"id\":0,\"method\":\"item/tool/requestUserInput\",\"params\":{\"threadId\":\"$thread\",\"turnId\":\"turn-$turns\",\"itemId\":\"ask-$turns\",\"questions\":[{\"id\":\"db\",\"header\":\"Database\",\"question\":\"Which database?\",\"options\":[{\"label\":\"Postgres\",\"description\":\"As now\"},{\"label\":\"SQLite\",\"description\":\"\"}]},{\"id\":\"name\",\"header\":\"\",\"question\":\"What is it called?\",\"options\":null}]}}"
          IFS= read -r answer || exit 0
          reply "$(printf '%s' "$answer" | tr -d '{}"[]')" a
          turn_ends completed null ;;
        *quokka*|*okapi*)
          item completed "{\"type\":\"agentMessage\",\"id\":\"ask-$turns\",\"text\":\"\",\"delivery\":\"async\",\"questions\":[{\"title\":\"Which database?\",\"options\":[\"Postgres\",\"SQLite\"]}]}"
          reply "On with the rest." a
          case "$line" in *okapi*) turn_ends completed null; continue ;; esac
          while IFS= read -r more; do
            more_id=$(id_of "$more")
            case "$more" in
              *'"method":"turn/steer"'*)
                say "{\"id\":$more_id,\"result\":{\"turnId\":\"turn-$turns\"}}"
                item completed "{\"type\":\"userMessage\",\"id\":\"steered-$turns\",\"clientId\":\"$(field clientUserMessageId "$more")\",\"content\":[]}"
                reply "Told: $(field text "$more")" b
                turn_ends completed null
                break ;;
              *'"method":"turn/interrupt"'*)
                say "{\"id\":$more_id,\"result\":{}}"
                turn_ends interrupted null
                break ;;
            esac
          done ;;
"#;
        std::fs::write(&script, whole.replace(before, &format!("{more}{before}"))).unwrap();
    }

    #[cfg(unix)]
    fn card<R: Runtime>(app: &AppHandle<R>, id: &str) -> crate::model::ThreadSummary {
        let all = snapshot(app);
        crate::model::summarize(all.iter().find(|t| t.id == id).unwrap(), &all)
    }

    /// A step of a leading thread that runs a command of Ruddy's, as its agent words it.
    #[cfg(unix)]
    fn on_step<R: Runtime>(app: &AppHandle<R>, lead: &str, summary: &str) {
        let step = Item::Tool { id: new_id(), at: now_ms(), name: "Bash".into(), summary: summary.into(), state: ToolState::Running, pictures: Vec::new(), sent_files: None, page: None, app: None, run: None, marks: None };
        update_thread(app, lead, true, |lead| lead.items.push(step));
    }

    #[cfg(unix)]
    fn last_step<R: Runtime>(app: &AppHandle<R>, lead: &str) -> String {
        current(app, lead).items.iter().rev().find_map(|item| match item { Item::Tool { summary, .. } => Some(summary.clone()), _ => None }).unwrap()
    }

    /// Questions an agent waits on reach the leading thread with their options, and `answer` gives
    /// the agent each reply. `allow` does not, which would send it none.
    #[cfg(unix)]
    #[test]
    fn ruddy_answers_the_questions_an_agent_waits_on() {
        let lead_id = new_id();
        let (app, root, pass) = app_with_lead_id(&lead_id);
        that_asks(&root);
        let run = |args: &[&str]| handle(&app, &pass, &args.iter().map(|a| a.to_string()).collect::<Vec<_>>());
        run(&["spawn", "--agent", "codex", "--name", "db", "zebra"]).unwrap();
        let db = asked_last_by(&app, &lead_id);
        until(&app, &db, "asking", |t| t.status == Status::Waiting);
        let told = run(&["wait"]).unwrap();
        assert_eq!(told, "[Question from db, on Codex]\n1. [Database] Which database?\n- Postgres: As now\n- SQLite\n\n2. What is it called?\nAnswer all 2 questions in order with: `answer db '<answer 1>' '<answer 2>'`. Left alone, it waits for the user.");
        assert!(run(&["wait", "--timeout", "1"]).unwrap().starts_with("Nothing to report yet.\ndb · Codex · waiting for an answer: Codex asks"), "told once");
        let wants = card(&app, &db).wants.unwrap();
        assert!(!wants.async_ask && wants.ask.is_some_and(|ask| ask.questions.len() == 2));

        assert!(run(&["allow", "db"]).unwrap_err().contains("`answer db '<answer 1>' '<answer 2>'`, or `deny db`"));
        assert_eq!(run(&["answer", "db", "Postgres"]).unwrap_err(), "db asks 2 questions, and you gave 1 answer. Give one for each, in order: `answer db '<answer 1>' '<answer 2>'`.");
        for short in [&["answer"][..], &["answer", "db"], &["answer", "db", "Postgres", "  "]] {
            assert_eq!(run(short).unwrap_err(), USAGE);
        }
        assert_eq!(answered(&current(&app, &db)), [ApprovalState::Pending], "none of these answered it");
        update_thread(&app, &lead_id, true, |lead| lead.team.as_mut().unwrap().now.as_mut().unwrap().answers = false);
        assert!(run(&["answer", "db", "Postgres", "app"]).unwrap_err().starts_with("The user answers"));
        update_thread(&app, &lead_id, true, |lead| lead.team.as_mut().unwrap().now.as_mut().unwrap().answers = true);

        on_step(&app, &lead_id, "Ran ruddy answer db 'Postgres' 'app'");
        assert_eq!(run(&["answer", "db", "Postgres", " app "]).unwrap(), "Answered db. It goes on.");
        assert_eq!(last_step(&app, &lead_id), "Answered db: Database → Postgres · What is it called? → app");
        let done = until(&app, &db, "done", |t| t.status == Status::Idle);
        let said = last_reply(&done).to_lowercase();
        assert!(said.contains("db:answers:postgres") && said.contains("name:answers:app"), "each answer goes under its question: {said}");
        let kept = done.items.iter().find_map(|item| match item { Item::Approval { ask: Some(ask), .. } => Some(ask.answers.clone()), _ => None });
        assert_eq!((answered(&done), kept), (vec![ApprovalState::Allowed], Some(vec!["Postgres".to_string(), "app".to_string()])));
        let asked = done.asked.unwrap();
        let last = asked.last.unwrap();
        assert!(last.question && last.allowed && last.by == "ruddy" && asked.ruddy == [last.id.clone()], "{last:?}");
        assert_eq!(run(&["answer", "db", "Postgres"]).unwrap(), "db is not asking a question.");
        let _ = std::fs::remove_dir_all(root);
    }

    /// A question asked in passing reaches a leading thread at work at once, while the agent works
    /// on. It is told once, left to the user once Ruddy's turn is over, and `answer` steers the
    /// agent in its turn.
    #[cfg(unix)]
    #[test]
    fn ruddy_answers_what_an_agent_asks_in_passing() {
        let lead_id = new_id();
        let (app, root, pass) = app_with_lead_id(&lead_id);
        that_asks(&root);
        // At work with no run of its own, so what it is handed stays unread.
        update_thread(&app, &lead_id, true, |lead| lead.status = Status::Working);
        let run = |args: &[&str]| handle(&app, &pass, &args.iter().map(|a| a.to_string()).collect::<Vec<_>>());
        run(&["spawn", "--agent", "codex", "--name", "db", "quokka"]).unwrap();
        let db = asked_last_by(&app, &lead_id);
        let asking = until(&app, &db, "asking", |t| open_asks(t).len() == 1 && last_reply(t).to_lowercase().starts_with("on with"));
        assert_eq!(asking.status, Status::Working, "it works on");
        assert_eq!(card(&app, &db).wants.unwrap().with, Some("ruddy"), "Ruddy will be told of it");
        assert_eq!(tick(&app), 1);
        let from_team: Vec<(String, Vec<String>)> = current(&app, &lead_id).items.iter().filter_map(|item| match item { Item::User { text, by: Some(by), about, .. } if by == "team" => Some((text.clone(), about.clone())), _ => None }).collect();
        assert_eq!(from_team, [("[Question from db, on Codex]\nWhich database?\n- Postgres\n- SQLite\nAnswer with the command: `answer db '<reply>'` (pick an option or write your own). Left alone, it waits for the user until db finishes.".to_string(), vec![db.clone()])]);
        assert_eq!(tick(&app), 0, "a question is told once");
        assert!(run(&["wait", "--timeout", "1"]).unwrap().starts_with("Nothing to report yet.\ndb · Codex · working for "), "nor again by a wait");
        assert!(run(&["list"]).unwrap().contains(", asking a question"));
        assert!(run(&["allow", "db"]).unwrap_err().ends_with("`answer db '<reply>'`, or leave it for the user."));

        // Ruddy's turn ends with no answer: it is left to the user.
        update_thread(&app, &lead_id, true, |lead| lead.status = Status::Idle);
        assert_eq!(tick(&app), 0);
        assert_eq!(card(&app, &db).wants.unwrap().with, Some("left"));
        let asked = current(&app, &db).asked.unwrap();
        assert!(asked.left_asks == asked.told_asks && asked.left_asks.len() == 1 && asked.left.is_none(), "{asked:?}");
        update_thread(&app, &lead_id, true, |lead| lead.status = Status::Working);
        assert_eq!(card(&app, &db).wants.unwrap().with, Some("left"));

        // Nothing goes to an agent the user took off.
        update_thread(&app, &lead_id, true, |lead| lead.team.as_mut().unwrap().now.as_mut().unwrap().members.get_mut("codex").unwrap().on = false);
        assert!(run(&["answer", "db", "Postgres"]).unwrap_err().contains("off the swarm now"));
        update_thread(&app, &lead_id, true, |lead| lead.team.as_mut().unwrap().now.as_mut().unwrap().members.get_mut("codex").unwrap().on = true);

        on_step(&app, &lead_id, "Ran ruddy answer db 'Postgres'");
        assert_eq!(run(&["answer", "db", "Postgres"]).unwrap(), "Answered db. Its reply was sent.");
        assert!(open_asks(&current(&app, &db)).is_empty() && card(&app, &db).wants.is_none(), "the message is the answer");
        assert_eq!(last_step(&app, &lead_id), "Answered db: Which database? → Postgres");
        let done = until(&app, &db, "done", |t| t.status == Status::Idle);
        assert_eq!(last_reply(&done).to_lowercase(), "told: postgres", "it read the answer in its turn");
        let last = done.asked.as_ref().unwrap().last.clone().unwrap();
        assert!(last.question && last.by == "ruddy" && last.at >= done.asked.as_ref().unwrap().since, "{last:?}");
        assert_eq!(run(&["answer", "db", "SQLite"]).unwrap(), "db is not asking a question.");
        let _ = std::fs::remove_dir_all(root);
    }

    /// An agent that ends its turn with a question open: it goes to the leading thread with the
    /// report, and the answer starts the agent's next turn. Left alone, and where its report was given
    /// before, it is nobody's: the user is not asked for an agent that is done, and nobody is woken.
    #[cfg(unix)]
    #[test]
    fn a_question_left_open_at_the_end_of_a_turn_goes_with_its_report() {
        let lead_id = new_id();
        let (app, root, pass) = app_with_lead_id(&lead_id);
        that_asks(&root);
        let run = |args: &[&str]| handle(&app, &pass, &args.iter().map(|a| a.to_string()).collect::<Vec<_>>());
        let old = new_id();
        put(&app, vec![a_thread(json!({ "id": old, "asked": { "by": lead_id, "name": "old", "brief": "x" }, "items": [asks("q1", 10, json!([{ "question": "Which?" }]))] }))]);
        assert_eq!(tick(&app), 0, "its report was given long ago");
        assert!(!open_asks(&current(&app, &old)).is_empty() && card(&app, &old).wants.is_none(), "it is done: nobody is asked for an answer");

        run(&["spawn", "--agent", "codex", "--name", "db", "okapi"]).unwrap();
        let db = asked_last_by(&app, &lead_id);
        until(&app, &db, "done", |t| t.status == Status::Idle);
        let told = run(&["wait"]).unwrap();
        assert!(told.starts_with("[Report from db, on Codex: finished after ") && told.contains(", still asking a question.]\nOn with the rest.\n\n[Question from db, on Codex]\nWhich database?\n") && told.ends_with(" Its turn is over: `answer` starts it again. If only the user can decide, ask them here."), "{told}");
        assert_eq!(run(&["wait", "--timeout", "1"]).unwrap(), "Nobody is at work, and no report is waiting.");
        assert!(run(&["list"]).unwrap().lines().last().unwrap().ends_with(", asked a question"), "{:?}", run(&["list"]));
        assert!(run(&["allow", "db"]).unwrap_err().ends_with("`answer db '<reply>'`, or ask the user here, if only they can decide."));
        // Ruddy's turn is over and it was told: the card is cleared, and stays so in its later turns.
        assert_eq!(tick(&app), 0);
        assert!(card(&app, &db).wants.is_none());
        update_thread(&app, &lead_id, true, |lead| lead.status = Status::Working);
        assert!(card(&app, &db).wants.is_none());
        update_thread(&app, &lead_id, true, |lead| lead.status = Status::Idle);

        // With nobody waiting it is one message, about the agent once, and starts a turn.
        run(&["send", "db", "okapi again"]).unwrap();
        until(&app, &db, "done again", |t| t.status == Status::Idle && !open_asks(t).is_empty());
        assert_eq!(tick(&app), 1);
        let led = until(&app, &lead_id, "on a step", |t| step_now(t).is_some());
        let (text, about) = led.items.iter().rev().find_map(|item| match item { Item::User { text, by: Some(by), about, .. } if by == "team" => Some((text.clone(), about.clone())), _ => None }).unwrap();
        assert!(text.starts_with("[Report from db") && text.contains("[Question from db") && about == [db.clone()], "{text} {about:?}");
        assert_eq!(card(&app, &db).wants.unwrap().with, Some("ruddy"));

        assert_eq!(run(&["answer", "db", "Postgres"]).unwrap(), "Answered db. Its reply was sent.");
        let done = until(&app, &db, "answered", |t| t.status == Status::Idle);
        let asked = done.asked.as_ref().unwrap();
        assert!(asked.owes && asked.last.as_ref().is_some_and(|last| last.at >= asked.since), "{asked:?}");
        assert!(told_by_ruddy(&done).last().is_some_and(|(text, _)| text == "Postgres"));

        crate::runner::stop(&app, &lead_id);
        settled(&app, &lead_id);
        let _ = std::fs::remove_dir_all(root);
    }

    /// Where Ruddy may not answer, what an agent still asks as its turn ends comes with the report,
    /// by a `wait` and by the message that wakes Ruddy, and the user's answer goes back by `send`.
    #[cfg(unix)]
    #[test]
    fn a_question_ruddy_may_not_answer_comes_with_the_report() {
        let lead_id = new_id();
        let (app, root, pass) = app_with_lead_id(&lead_id);
        that_asks(&root);
        update_thread(&app, &lead_id, true, |lead| lead.team.as_mut().unwrap().now.as_mut().unwrap().answers = false);
        let run = |args: &[&str]| handle(&app, &pass, &args.iter().map(|a| a.to_string()).collect::<Vec<_>>());
        let its = "\nOn with the rest.\n\n[Question from db, on Codex]\nWhich database?\n- Postgres\n- SQLite\nIts turn is over, and its question is the user's to answer. If it still matters, ask them here, and pass on what they say with `send db '<message>'`.";
        run(&["spawn", "--agent", "codex", "--name", "db", "okapi"]).unwrap();
        let db = asked_last_by(&app, &lead_id);
        until(&app, &db, "done", |t| t.status == Status::Idle);
        assert!(card(&app, &db).wants.is_none(), "the user is not asked for an agent that is done");
        let told = run(&["wait"]).unwrap();
        assert!(told.starts_with("[Report from db, on Codex: finished after ") && told.ends_with(its), "{told}");

        run(&["send", "db", "okapi again"]).unwrap();
        until(&app, &db, "done again", |t| t.status == Status::Idle && !open_asks(t).is_empty());
        assert_eq!(tick(&app), 1);
        let text = current(&app, &lead_id).items.iter().rev().find_map(|item| match item { Item::User { text, by: Some(by), .. } if by == "team" => Some(text.clone()), _ => None }).unwrap();
        assert!(text.starts_with("[Report from db") && text.ends_with(its), "{text}");
        run(&["send", "db", "Postgres"]).unwrap();
        assert!(open_asks(&current(&app, &db)).is_empty(), "the message is the answer");

        crate::runner::stop(&app, &lead_id);
        settled(&app, &lead_id);
        until(&app, &db, "answered", |t| t.status == Status::Idle);
        let _ = std::fs::remove_dir_all(root);
    }

    // ---- A change of the team while the leading thread works. The leading thread is marked at
    // work with no run of its own, so what it is handed stays unread unless a test reads it.

    /// The starter team, with one change to an agent.
    fn changed(agent: &str, change: impl FnOnce(&mut Member)) -> Team {
        let mut team = starter();
        change(team.members.get_mut(agent).unwrap());
        team
    }

    fn at_work<R: Runtime>(app: &AppHandle<R>, id: &str) {
        update_thread(app, id, false, |thread| thread.status = Status::Working);
    }

    /// The changes of the team in a thread, and whether each is unread.
    fn changes(thread: &Thread) -> Vec<(String, Option<FollowUp>)> {
        thread
            .items
            .iter()
            .filter(|item| crate::model::is_change(item))
            .filter_map(|item| match item {
                Item::User { text, follow_up, .. } => Some((text.clone(), *follow_up)),
                _ => None,
            })
            .collect()
    }

    /// The bug this follows: a team sent with a message to a manager at work was shown, and
    /// dropped. Sent now, it is in force at once and its agent is given the change before the
    /// user's words; queued, it is in force at once and its agent is told as Apply tells it.
    #[test]
    fn a_team_sent_to_a_manager_at_work_is_in_force_at_once_sent_now_or_queued() {
        let (app, root, pass) = an_app_with_a_lead();
        let run = |args: &[&str]| handle(&app, &pass, &args.iter().map(|a| a.to_string()).collect::<Vec<_>>());
        at_work(&app, "lead");
        let no_codex = changed("codex", |codex| codex.on = false);
        let note = vec!["ruddy:@thread".to_string(), "codex:off".to_string()];

        // Sent now: what the agent is given starts with the change, then the user's words.
        let how = How { team: Some(no_codex.clone()), team_scope: Some("thread".into()), team_note: note.clone(), ..Default::default() };
        let given = with_message(&app, &Choice::Resume { thread_id: "lead".into() }, "Leave Codex out from now on.", how.clone());
        let told = given.told.clone().unwrap();
        assert!(told.starts_with("[From Ruddy: the user changed your swarm while you work.") && told.ends_with("\n\nLeave Codex out from now on."), "{told}");
        assert!(told.contains("The swarm now:\n- claude:") && !told.contains("- codex:") && told.contains("This is no new task"), "{told}");
        let lead = current(&app, "lead").team.unwrap();
        assert_eq!((lead.now.as_ref(), lead.own.as_ref()), (Some(&no_codex), Some(&no_codex)));
        assert!(run(&["spawn", "--agent", "codex", "--name", "art", "Draw"]).unwrap_err().contains("not on the swarm now"));

        // The whole way, through `dispatch_as`: the message shows its note, and no line of its own.
        update_thread(&app, "lead", false, |lead| lead.team.as_mut().unwrap().now = Some(starter()));
        crate::dispatch_as(&app, "p", "Leave Codex out from now on.", Choice::Resume { thread_id: "lead".into() }, RunOptions::default(), Vec::new(), how).unwrap();
        let led = current(&app, "lead");
        assert_eq!(led.team.as_ref().unwrap().now, Some(no_codex.clone()));
        assert!(changes(&led).is_empty());
        assert!(matches!(led.items.last(), Some(Item::User { text, team_note, follow_up: Some(FollowUp::Queued), by: None, .. }) if text == "Leave Codex out from now on." && *team_note == note));

        // Queued, for this turn only: in force now, the thread's own team stays, and its agent is
        // told in a message of Ruddy's, unread, ahead of the queued one.
        let opus = changed("claude", |claude| (claude.model, claude.effort) = (Some("opus".into()), Some("max".into())));
        let how = How { team: Some(opus.clone()), team_scope: Some("turn".into()), team_note: vec!["claude:Opus 5.5 · Max".into()], queue: true, ..Default::default() };
        crate::dispatch_as(&app, "p", "Then the poster.", Choice::Resume { thread_id: "lead".into() }, RunOptions::default(), Vec::new(), how).unwrap();
        let led = current(&app, "lead");
        let lead = led.team.clone().unwrap();
        assert_eq!((lead.now.as_ref(), lead.own.as_ref()), (Some(&opus), Some(&no_codex)));
        let told = changes(&led);
        assert_eq!(told.len(), 1);
        assert!(told[0].0.contains("- claude: Claude Code (opus, max)") && told[0].1 == Some(FollowUp::Queued), "{told:?}");
        assert!(matches!(led.items.last(), Some(Item::User { text, follow_up: Some(FollowUp::Held), by: None, .. }) if text == "Then the poster."));
        assert!(matches!(led.items.iter().rev().nth(1), Some(Item::User { team_note, .. }) if *team_note == ["claude:Opus 5.5 · Max"]), "the line shows what changed");
        // A message with nothing changed leaves the team in force as it is.
        crate::dispatch_as(&app, "p", "And the sound.", Choice::Resume { thread_id: "lead".into() }, RunOptions::default(), Vec::new(), How::default()).unwrap();
        assert_eq!(current(&app, "lead").team.unwrap().now, Some(opus));
        let _ = std::fs::remove_dir_all(root);
    }

    /// Apply now: the next hand-off is checked against the team at once, for a model and for an
    /// agent taken off. For this turn only, the thread's own team stays. For a manager that went
    /// idle nothing is changed: the window keeps the change for the next message.
    #[cfg(unix)]
    #[test]
    fn apply_now_is_what_the_next_hand_off_is_checked_against() {
        let (app, root, pass) = an_app_with_a_lead();
        let run = |args: &[&str]| handle(&app, &pass, &args.iter().map(|a| a.to_string()).collect::<Vec<_>>());
        at_work(&app, "lead");
        let luna = changed("codex", |codex| (codex.model, codex.effort) = (Some("gpt-6-luna".into()), Some("low".into())));
        apply(&app, "lead", luna.clone(), Some("turn"), &["codex:GPT-6 Luna · Low".into()], &[], &[]).unwrap();
        let lead = current(&app, "lead").team.unwrap();
        assert_eq!((lead.now.as_ref(), lead.own), (Some(&luna), None), "only this turn: the thread's own team stays");
        run(&["spawn", "--agent", "codex", "--name", "art", "Draw one sprite."]).unwrap();
        let art = current(&app, &asked_last(&app));
        assert_eq!((art.asked.as_ref().unwrap().options.model.as_deref(), art.asked.as_ref().unwrap().options.effort.as_deref()), (Some("gpt-6-luna"), Some("low")));
        settled(&app, &art.id);

        // Codex off: refused, and Ruddy is told who is on the team now.
        let mut off = luna.clone();
        off.members.get_mut("codex").unwrap().on = false;
        apply(&app, "lead", off, Some("thread"), &["codex:off".into()], &[], &[]).unwrap();
        let refused = run(&["spawn", "--agent", "codex", "--name", "more", "Draw"]).unwrap_err();
        assert!(refused.contains("“codex” is not on the swarm now. Who is:\n- claude: Claude Code: writes code") && !refused.contains("- codex"), "{refused}");
        // Nothing more goes to a worker on it; its report still comes back.
        let sent = run(&["send", "art", "One more."]).unwrap_err();
        assert!(sent.starts_with("art works on Codex, which is off the swarm now") && sent.contains("Who is on the swarm:\n- claude:"), "{sent}");
        assert!(run(&["wait"]).unwrap().starts_with("[Report from art, on Codex: finished"));
        let led = current(&app, "lead");
        assert_eq!(changes(&led).len(), 2, "told each time");
        assert!(changes(&led).iter().all(|(_, read)| *read == Some(FollowUp::Queued)), "unread: handed to a run that is not there");
        assert!(!run(&["list"]).unwrap().contains("[From Ruddy"), "a manager that reads messages is not told twice");

        // Gone idle meanwhile: nothing is changed, and nobody is told.
        update_thread(&app, "lead", false, |lead| lead.status = Status::Idle);
        let before = current(&app, "lead").team.unwrap();
        assert_eq!(apply(&app, "lead", starter(), Some("turn"), &["codex:on".into()], &[], &[]), Ok(false));
        let led = current(&app, "lead");
        let after = led.team.clone().unwrap();
        assert_eq!((after.own, after.now, changes(&led).len()), (before.own, before.now, 2));
        assert_eq!(tick(&app), 0);
        let _ = std::fs::remove_dir_all(root);
    }

    /// For this turn only: a turn a report starts keeps it; the user's next message is back on the
    /// thread's team. A message with nothing changed does not undo it.
    #[test]
    fn a_change_for_this_turn_only_lasts_until_the_user_writes_again() {
        let usual = starter();
        let mut lead = Lead { own: Some(usual.clone()), now: Some(usual.clone()), ..Default::default() };
        let mut threads = vec![a_thread(json!({ "id": "lead", "status": "working", "team": lead.clone() }))];
        let opus = changed("claude", |claude| claude.model = Some("opus".into()));
        in_force(&mut threads, "lead", opus.clone(), Some("turn"), &[], &|_| false).unwrap();
        lead = threads[0].team.clone().unwrap();
        assert_eq!((lead.now.as_ref(), lead.own.as_ref()), (Some(&opus), Some(&usual)));
        assert_eq!(for_turn(&mut lead, &usual, None, false, &RunOptions::default(), false), opus, "a report's turn keeps it");
        assert_eq!(for_turn(&mut lead, &usual, None, false, &RunOptions::default(), true), usual, "the user's next message does not");
        // Kept for the thread, it lasts.
        in_force(&mut threads, "lead", opus.clone(), Some("thread"), &[], &|_| false).unwrap();
        let mut lead = threads[0].team.clone().unwrap();
        assert_eq!(for_turn(&mut lead, &usual, None, false, &RunOptions::default(), true), opus);
    }

    /// A `wait` that is running returns as soon as the team changes, so its agent reads the change.
    #[cfg(unix)]
    #[test]
    fn a_change_of_the_team_ends_a_wait_that_is_running() {
        let (app, root, pass) = an_app_with_a_lead();
        let run = |args: &[&str]| handle(&app, &pass, &args.iter().map(|a| a.to_string()).collect::<Vec<_>>());
        at_work(&app, "lead");
        run(&["spawn", "--agent", "codex", "--name", "long", "Please wait here."]).unwrap();
        let long = asked_last(&app);
        until(&app, &long, "on a step", |t| step_now(t).is_some());
        let began = Instant::now();
        let waiting = {
            let (app, pass) = (app.clone(), pass.clone());
            std::thread::spawn(move || handle(&app, &pass, &["wait".to_string(), "--timeout".to_string(), "60".to_string()]))
        };
        std::thread::sleep(Duration::from_millis(400));
        let fewer = changed("claude", |claude| claude.on = false);
        apply(&app, "lead", fewer, Some("thread"), &["claude:off".into()], &[], &[]).unwrap();
        let said = waiting.join().unwrap().unwrap();
        assert!(said.starts_with("Nothing to report yet.\nlong · Codex · working"), "{said}");
        assert!(began.elapsed() < Duration::from_secs(5), "{:?}", began.elapsed());
        assert!(!said.contains("[From Ruddy"), "its agent reads the change as a message");
        crate::stop(app.clone(), "lead".into());
        settled(&app, &long);
        let _ = std::fs::remove_dir_all(root);
    }

    /// DeepSeek Harness reads nothing in the middle of a turn: the next command it runs, of any
    /// kind, prints the change, once, and the change counts as read. A wait returns for it.
    #[test]
    fn a_deepseek_manager_reads_a_change_in_what_its_next_command_prints_once() {
        let (app, root) = crate::codex::tests::app_with_a_stand_in();
        let lead = a_thread(json!({ "id": "deep", "agent": crate::dsh::ID, "status": "working", "team": { "pass": "deep", "now": starter() } }));
        app.state::<AppState>().store.lock().unwrap().data.threads.push(lead);
        let pass = format!("{}deep", mark());
        let run = |args: &[&str]| handle(&app, &pass, &args.iter().map(|a| a.to_string()).collect::<Vec<_>>());
        let quiet = Team { answers: false, ..starter() };
        apply(&app, "deep", quiet.clone(), Some("thread"), &["ruddy:answers off".into()], &[], &[]).unwrap();
        assert_eq!(changes(&current(&app, "deep")), [(changes(&current(&app, "deep"))[0].0.clone(), Some(FollowUp::Queued))]);
        let said = run(&["list"]).unwrap();
        assert!(said.starts_with("[From Ruddy: the user changed your swarm") && said.ends_with("This is no new task: go on with what you were doing.\n\nNobody has been asked yet."), "{said}");
        assert!(said.contains("The user answers what the swarm asks to be allowed from now on"), "who answers changed, so it is said: {said}");
        assert_eq!(changes(&current(&app, "deep"))[0].1, None, "read");
        assert_eq!(run(&["list"]).unwrap(), "Nobody has been asked yet.", "told once");
        // Answering back on: the commands to answer with come along. An error is printed after it too.
        apply(&app, "deep", starter(), Some("thread"), &["ruddy:answers".into()], &[], &[]).unwrap();
        let said = run(&["read", "nobody"]).unwrap_err();
        assert!(said.contains("deny <name> '<why>'") && said.ends_with("Nobody here is called “nobody”. `list` names them."), "{said}");
        let _ = std::fs::remove_dir_all(root);
    }

    /// Who is at work on an agent that changed goes as the user chose. A permission taken away
    /// never waits: there is no letting it finish, whatever the window sent.
    #[test]
    fn a_worker_whose_full_control_is_taken_away_is_moved_or_stopped() {
        let worker = a_thread(json!({ "agent": "codex", "status": "working", "asked": { "by": "lead", "name": "art", "brief": "Draw.",
            "options": { "agent": "codex", "mode": "full-access", "model": "gpt-6.2-sol" } } }));
        let full = Member { on: true, full: true, ..Default::default() };
        let plain = Member { on: true, ..Default::default() };
        let wanted = RunOptions { agent: Some("codex".into()), model: Some("gpt-6.2-sol".into()), ..Default::default() };
        assert_eq!(fate("claude", None, &worker, &full, &plain, "keep", false), Fate::Restarts(wanted.clone()), "moved in its usual mode, on its own model");
        assert_eq!(fate("claude", None, &worker, &full, &plain, "stop", false), Fate::Stops);
        assert_eq!(fate("claude", None, &worker, &full, &Member { on: false, ..plain.clone() }, "keep", false), Fate::Stops, "off, it cannot be moved");
        // Off with full control kept: it may finish.
        assert_eq!(fate("claude", None, &worker, &full, &Member { on: false, ..full.clone() }, "keep", false), Fate::Keeps);
        // Given full control, or a new model: it finishes as it started, unless moved.
        let started = a_thread(json!({ "agent": "codex", "status": "working", "asked": { "by": "lead", "name": "art", "brief": "Draw.", "options": { "agent": "codex" } } }));
        assert_eq!(fate("claude", None, &started, &plain, &full, "keep", false), Fate::Keeps);
        let luna = Member { model: Some("gpt-6-luna".into()), ..plain.clone() };
        assert_eq!(fate("claude", None, &started, &plain, &luna, "move", false), Fate::Restarts(RunOptions { model: Some("gpt-6-luna".into()), ..wanted.clone() }));
        // Tags and texts touch nobody at work.
        assert_eq!(fate("claude", None, &started, &plain, &Member { tags: vec!["writes tests".into()], ..plain.clone() }, "stop", false), Fate::Keeps);
        // Claude Code switches in the middle of its turn.
        let claude = a_thread(json!({ "agent": "claude", "status": "working", "asked": { "by": "lead", "name": "scores", "brief": "Keep the best score.", "options": { "agent": "claude", "model": "sonnet" } } }));
        let opus = Member { model: Some("opus".into()), effort: Some("max".into()), ..plain.clone() };
        assert!(matches!(fate("claude", None, &claude, &plain, &opus, "move", true), Fate::Switches(options) if options.model.as_deref() == Some("opus") && options.effort.as_deref() == Some("max")));
        assert!(matches!(fate("claude", None, &claude, &plain, &opus, "move", false), Fate::Restarts(_)), "no process to take them");
    }

    /// The whole way: full control taken away with "Let it finish" sent anyway. The worker's step is
    /// stopped and goes on in its usual mode, in the same conversation, with no report of the stop.
    #[cfg(unix)]
    #[test]
    fn full_control_taken_away_is_enforced_by_restarting_the_step() {
        let (app, root, pass) = an_app_with_a_lead();
        let run = |args: &[&str]| handle(&app, &pass, &args.iter().map(|a| a.to_string()).collect::<Vec<_>>());
        let full = changed("codex", |codex| codex.full = true);
        update_thread(&app, "lead", false, |lead| {
            lead.status = Status::Working;
            lead.team.as_mut().unwrap().now = Some(full.clone());
        });
        run(&["spawn", "--agent", "codex", "--name", "long", "Please wait here."]).unwrap();
        let long = asked_last(&app);
        until(&app, &long, "on a step", |t| step_now(t).is_some());
        assert_eq!(current(&app, &long).asked.unwrap().options.mode.as_deref(), Some("full-access"));
        assert_eq!(current(&app, &long).marks.apps, [crate::apps::App::every()]);
        apply(&app, "lead", starter(), Some("thread"), &["codex:full control off".into()], &[], &[ForWorker { thread: long.clone(), to: "keep".into() }]).unwrap();
        let stopped = until(&app, &long, "stopped", |t| t.status == Status::Idle);
        let asked = stopped.asked.clone().unwrap();
        assert!(asked.restart.is_some() && !asked.owes && asked.options.mode.is_none(), "{asked:?}");
        assert!(stopped.marks.apps.is_empty(), "every app on the computer went with full control");
        let told = &changes(&current(&app, "lead"))[0].0;
        assert!(told.contains("At work: long starts its step again, on its own model, in the same conversation"), "{told}");
        crate::runner::stop(&app, "lead");
        let _ = std::fs::remove_dir_all(root);
    }

    /// Restart: the stop is no end of the work (no report, no wait returns for it, the card says
    /// it is restarting), and its next turn goes on in the same session, on the new options.
    /// Stopped by the user before that, it does not start again, and says it was stopped.
    #[cfg(unix)]
    #[test]
    fn a_worker_moved_by_restarting_goes_on_in_the_same_session_on_the_new_options() {
        let (app, root, pass) = an_app_with_a_lead();
        let run = |args: &[&str]| handle(&app, &pass, &args.iter().map(|a| a.to_string()).collect::<Vec<_>>());
        at_work(&app, "lead");
        run(&["spawn", "--agent", "codex", "--name", "frame", "Please wait here."]).unwrap();
        let frame = asked_last(&app);
        until(&app, &frame, "on a step", |t| step_now(t).is_some());
        let session = current(&app, &frame).session_id.clone();
        assert!(session.is_some());
        let luna = changed("codex", |codex| (codex.model, codex.effort) = (Some("gpt-6-luna".into()), Some("high".into())));
        apply(&app, "lead", luna, Some("thread"), &["codex:GPT-6 Luna · High".into()], &[], &[ForWorker { thread: frame.clone(), to: "move".into() }]).unwrap();
        let stopped = until(&app, &frame, "stopped", |t| t.status == Status::Idle);
        let asked = stopped.asked.clone().unwrap();
        assert!(!asked.owes && asked.stopped.is_none() && asked.restart.is_some(), "{asked:?}");
        assert_eq!((asked.options.model.as_deref(), asked.options.effort.as_deref()), (Some("gpt-6-luna"), Some("high")));
        let all = snapshot(&app);
        assert!(crate::model::summarize(all.iter().find(|t| t.id == frame).unwrap(), &all).asked.unwrap().restarting, "the window sees it restarting");
        let said = run(&["wait", "--timeout", "1"]).unwrap();
        assert!(said.starts_with("Nothing to report yet.\nframe · Codex · starting its step again, on gpt-6-luna, high"), "{said}");

        // The tick starts it again: the same session, its new options, Ruddy's few words.
        assert_eq!(tick(&app), 1);
        let again = settled(&app, &frame);
        assert_eq!(again.session_id, session);
        let asked = again.asked.clone().unwrap();
        assert!(asked.restart.is_none() && asked.owes, "{asked:?}");
        let told = told_by_ruddy(&again);
        assert_eq!(told.len(), 2, "{told:?}");
        assert!(told[1].0.starts_with("[From Ruddy: the user moved you to gpt-6-luna, high") && told[1].0.ends_with("Go on where you left off."), "{told:?}");
        let given = run(&["wait"]).unwrap();
        assert!(given.starts_with("[Report from frame, on Codex: finished") && given.ends_with("pineapple"), "one report, of the turn that went on: {given}");

        // Stopped by the user before it starts again: it does not, and reports that it was stopped.
        run(&["spawn", "--agent", "codex", "--name", "poster", "Please wait here."]).unwrap();
        let poster = asked_last(&app);
        until(&app, &poster, "on a step", |t| step_now(t).is_some());
        let sol = changed("codex", |codex| codex.model = Some("gpt-6.2-sol".into()));
        apply(&app, "lead", sol, Some("thread"), &["codex:GPT-6.2-Sol".into()], &[], &[ForWorker { thread: poster.clone(), to: "move".into() }]).unwrap();
        until(&app, &poster, "stopped", |t| t.status == Status::Idle);
        crate::stop(app.clone(), poster.clone());
        assert_eq!(tick(&app), 0);
        std::thread::sleep(Duration::from_millis(300));
        let left = current(&app, &poster);
        assert!(left.status == Status::Idle && left.asked.as_ref().unwrap().restart.is_none(), "{left:#?}");
        assert!(report(&left).starts_with("[Report from poster, on Codex: stopped by the user"), "{}", report(&left));
        crate::runner::stop(&app, "lead");
        let _ = std::fs::remove_dir_all(root);
    }

    /// Stop it: the worker is stopped as the user stops one, and its report says so.
    #[cfg(unix)]
    #[test]
    fn stop_it_stops_a_worker_on_an_agent_taken_off() {
        let (app, root, pass) = an_app_with_a_lead();
        let run = |args: &[&str]| handle(&app, &pass, &args.iter().map(|a| a.to_string()).collect::<Vec<_>>());
        at_work(&app, "lead");
        run(&["spawn", "--agent", "codex", "--name", "frame", "Please wait here."]).unwrap();
        let frame = asked_last(&app);
        until(&app, &frame, "on a step", |t| step_now(t).is_some());
        let off = changed("codex", |codex| codex.on = false);
        apply(&app, "lead", off, Some("thread"), &["codex:off".into()], &[], &[ForWorker { thread: frame.clone(), to: "stop".into() }]).unwrap();
        let done = until(&app, &frame, "stopped", |t| t.status == Status::Idle);
        assert!(done.asked.as_ref().unwrap().owes && report(&done).starts_with("[Report from frame, on Codex: stopped by the user"), "{}", report(&done));
        assert!(changes(&current(&app, "lead"))[0].0.contains("At work: frame was stopped: its report says so."));
        let _ = std::fs::remove_dir_all(root);
    }

    /// Switch: a Claude Code worker is sent the requests a new pick makes, in the middle of its
    /// turn, with no stop. Where no process can take them, it starts its step again on them.
    #[cfg(unix)]
    #[test]
    fn a_claude_code_worker_switches_in_the_middle_of_its_turn() {
        let (app, root, _) = an_app_with_a_lead();
        at_work(&app, "lead");
        let worker = |id: &str, name: &str| {
            a_thread(json!({ "id": id, "agent": "claude", "status": "working", "asked": { "by": "lead", "name": name, "brief": "Keep the best score.", "options": { "agent": "claude", "model": "sonnet" } } }))
        };
        app.state::<AppState>().store.lock().unwrap().data.threads.extend([worker("scores", "scores"), worker("gone", "gone")]);
        let heard = root.join("heard.jsonl");
        let child = std::process::Command::new("sh")
            .arg("-c")
            .arg(format!("cat > '{}'", heard.display()))
            .stdin(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        crate::runner::stand_in_run(&app, "scores", child, RunOptions { agent: Some("claude".into()), model: Some("sonnet".into()), ..Default::default() });
        let opus = changed("claude", |claude| (claude.model, claude.effort) = (Some("opus".into()), Some("max".into())));
        let both = [ForWorker { thread: "scores".into(), to: "move".into() }, ForWorker { thread: "gone".into(), to: "move".into() }];
        apply(&app, "lead", opus, Some("thread"), &["claude:Opus 5.5 · Max".into()], &[], &both).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        let lines = loop {
            let text = std::fs::read_to_string(&heard).unwrap_or_default();
            if text.contains("apply_flag_settings") || Instant::now() > deadline {
                break text;
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        let requests: Vec<Value> = lines.lines().map(|line| serde_json::from_str::<Value>(line).unwrap()["request"].clone()).collect();
        assert!(requests.contains(&json!({ "subtype": "set_model", "model": "opus" })), "{lines}");
        assert!(requests.contains(&json!({ "subtype": "apply_flag_settings", "settings": { "effortLevel": "max" } })), "{lines}");
        let scores = current(&app, "scores");
        assert_eq!(scores.status, Status::Working, "no stop");
        let asked = scores.asked.unwrap();
        assert!(asked.restart.is_none() && asked.options.model.as_deref() == Some("opus") && asked.options.effort.as_deref() == Some("max"), "{asked:?}");
        // No process to take them: it starts its step again on them.
        let gone = current(&app, "gone").asked.unwrap();
        assert_eq!(gone.restart.as_ref().and_then(|o| o.model.as_deref()), Some("opus"));
        let told = &changes(&current(&app, "lead"))[0].0;
        assert!(told.contains("scores goes on, on opus, max, from its next step.") && told.contains("gone starts its step again, on opus, max"), "{told}");
        crate::runner::stop(&app, "scores");
        let _ = std::fs::remove_dir_all(root);
    }

    // ---- The same two with real Claude Code. The test speaks for the leading thread in the
    // first two, so only the asked agent costs anything; in the last two a real one leads.
    //
    //     RUDDY_MODEL=haiku cargo test -- --ignored --exact team::tests::<name>

    /// An app with a real project folder and a thread Ruddy leads, which has not run.
    fn a_real_app_with_a_lead(mode: &str, answers: bool) -> (AppHandle<MockRuntime>, PathBuf, String) {
        let (app, root) = crate::e2e::app_with_a_project();
        let mut team = Team::default();
        team.members.insert("claude".into(), Member { on: true, effort: Some("low".into()), ..Default::default() });
        team.answers = answers;
        let mut lead = a_thread(json!({ "id": "lead", "title": "Proof", "agent": "claude", "team": { "pass": "abc" } }));
        let led = lead.team.as_mut().unwrap();
        led.now = Some(team);
        led.options = RunOptions { mode: Some(mode.into()), effort: Some("low".into()), ..Default::default() };
        app.state::<AppState>().store.lock().unwrap().data.threads.push(lead);
        (app, root, format!("{}abc", mark()))
    }

    /// Calls `wait` until it has something to say.
    fn heard(run: &dyn Fn(&[&str]) -> Result<String, String>) -> String {
        for _ in 0..6 {
            let said = run(&["wait", "--timeout", "90"]).unwrap();
            if !said.starts_with("Nothing to report yet.") {
                return said;
            }
        }
        panic!("nothing came back in nine minutes");
    }

    fn lines(thread: &Thread) -> String {
        thread
            .items
            .iter()
            .map(|item| match item {
                Item::User { text, by, follow_up, .. } => format!("  {} said: {} {follow_up:?}", by.as_deref().unwrap_or("user"), text.replace('\n', " / ")),
                Item::Text { text, .. } => format!("  it said: {}", text.replace('\n', " / ")),
                Item::Thought { text, .. } => format!("  it thought: {text}"),
                Item::Tool { summary, state, .. } => format!("  step: {summary} ({state:?})"),
                Item::Approval { title, detail, state, .. } => format!("  asked: {title}: {detail} ({state:?})"),
                Item::Notice { text, .. } => format!("  note: {text}"),
                Item::Asked { name, agent, .. } => format!("  asked {agent} as {name}"),
                Item::Background { what, state, .. } => format!("  left running: {what} ({state:?})"),
                Item::Woke { .. } => "  began a turn of its own".to_string(),
                Item::Checklist { steps, .. } => format!("  steps: {}", steps.len()),
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    #[ignore = "runs the real Claude Code CLI"]
    fn real_claude_code_at_work_reads_what_ruddy_sends() {
        let (app, root, pass) = a_real_app_with_a_lead("bypassPermissions", false);
        let run = |args: &[&str]| handle(&app, &pass, &args.iter().map(|a| a.to_string()).collect::<Vec<_>>());
        run(&["spawn", "--agent", "claude", "--name", "sleeper", "Use the Bash tool to run exactly this command: sleep 20\nThen reply with the single word APPLE."]).unwrap();
        let id = asked_last(&app);
        until(&app, &id, "on its step", |t| step_now(t).is_some());
        let sent = Instant::now();
        println!("{}", run(&["send", "sleeper", "Change of plan: when the sleep is over, reply with the single word MANGO, not APPLE."]).unwrap());
        let done = until(&app, &id, "done", |t| t.status != Status::Working);
        println!("done {:?} after the message was sent:\n{}", sent.elapsed(), lines(&done));
        assert_eq!(done.status, Status::Idle, "{done:#?}");
        assert!(crate::e2e::last_reply(&done).contains("mango"), "{done:#?}");
        let said_apple = done.items.iter().any(|item| matches!(item, Item::Text { text, .. } if text.to_lowercase().contains("apple") && !text.to_lowercase().contains("mango")));
        assert!(!said_apple, "it answered the brief before it read the message: {done:#?}");
        assert!(told_by_ruddy(&done).iter().all(|(_, read)| *read) && told_by_ruddy(&done).len() == 2, "{done:#?}");
        let told = run(&["wait"]).unwrap();
        println!("{told}");
        assert!(told.starts_with("[Report from sleeper, on Claude Code: finished") && told.contains(", 1 steps.]") && told.to_lowercase().contains("mango"), "{told}");
        assert_eq!(run(&["wait", "--timeout", "1"]).unwrap(), "Nobody is at work, and no report is waiting.");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    #[ignore = "runs the real Claude Code CLI"]
    fn real_claude_code_asks_and_ruddy_answers() {
        let (app, root, pass) = a_real_app_with_a_lead("default", true);
        let folder = root.join("project");
        let run = |args: &[&str]| handle(&app, &pass, &args.iter().map(|a| a.to_string()).collect::<Vec<_>>());

        run(&["spawn", "--agent", "claude", "--name", "maker", "Use the Bash tool to run exactly this command: mkdir made-by-worker\nThen reply with the single word DONE."]).unwrap();
        let maker = asked_last(&app);
        let told = heard(&run);
        println!("{told}");
        assert!(told.starts_with("[Request from maker, on Claude Code: ") && told.contains("mkdir made-by-worker"), "{told}");
        assert!(!folder.join("made-by-worker").exists());
        println!("{}", run(&["allow", "maker"]).unwrap());
        let told = heard(&run);
        println!("{told}\n{}", lines(&current(&app, &maker)));
        assert!(told.starts_with("[Report from maker, on Claude Code: finished") && told.to_lowercase().contains("done"), "{told}");
        let done = current(&app, &maker);
        assert!(folder.join("made-by-worker").is_dir() && answered(&done) == [ApprovalState::Allowed] && noted(&done, "Allowed by Ruddy."), "{done:#?}");

        // Denied, with the reason: the agent reads it in the same turn.
        run(&["spawn", "--agent", "claude", "--name", "second", "Use the Bash tool to run exactly this command: mkdir not-wanted\nThen reply with the single word DONE."]).unwrap();
        let second = asked_last(&app);
        let told = heard(&run);
        assert!(told.starts_with("[Request from second, on Claude Code: ") && told.contains("mkdir not-wanted"), "{told}");
        println!("{}", run(&["deny", "second", "No folder is wanted. Do not try again: reply with the single word REFUSED."]).unwrap());
        let told = heard(&run);
        println!("{told}\n{}", lines(&current(&app, &second)));
        let done = until(&app, &second, "done", |t| t.status == Status::Idle);
        assert!(!folder.join("not-wanted").exists() && answered(&done) == [ApprovalState::Denied] && noted(&done, "Denied by Ruddy."), "{done:#?}");
        assert!(crate::e2e::last_reply(&done).contains("refused"), "{done:#?}");
        let _ = std::fs::remove_dir_all(root);
    }

    /// A real Claude Code leads on `prompt`, with one more on its team. Needs `cargo build`.
    fn a_real_lead(mode: &str, prompt: &str) -> (AppHandle<MockRuntime>, PathBuf, String) {
        a_real_lead_with("claude", mode, prompt)
    }

    /// A real Claude Code leads on `prompt`, with `agent` alone on its team.
    fn a_real_lead_with(agent: &str, mode: &str, prompt: &str) -> (AppHandle<MockRuntime>, PathBuf, String) {
        assert!(crate::cli_path().is_file(), "build ruddy-cli with `cargo build` first");
        let (app, root) = crate::e2e::app_with_a_project();
        start(app.clone(), &root);
        let mut team = Team::default();
        team.members.insert(agent.into(), Member { on: true, effort: Some("low".into()), ..Default::default() });
        team.answers = true;
        let how = How { team: Some(team), team_scope: Some("thread".into()), ..Default::default() };
        let options = RunOptions { effort: Some("low".into()), mode: Some(mode.into()), ruddy: true, ..Default::default() };
        let lead = crate::dispatch_as(&app, "p", prompt, Choice::New, options, Vec::new(), how).unwrap().thread_id;
        (app, root, lead)
    }

    /// Waits until the leading thread and everyone it asked are done, reports and all.
    fn all_done<R: Runtime>(app: &AppHandle<R>, lead: &str) -> Thread {
        let deadline = Instant::now() + Duration::from_secs(420);
        let mut quiet = 0;
        loop {
            let threads = snapshot(app);
            let mine = asked_by(&threads, lead);
            let led = threads.iter().find(|t| t.id == lead).unwrap().clone();
            let still = led.status == Status::Working || mine.is_empty() || mine.iter().any(|t| busy(t) || t.asked.as_ref().is_some_and(|a| a.owes));
            quiet = if still { 0 } else { quiet + 1 };
            // Quiet for three seconds: no report or request is on its way to it.
            if quiet >= 10 {
                return led;
            }
            assert!(Instant::now() < deadline, "never done:\n{}\n{}", lines(&led), mine.iter().map(lines).collect::<Vec<_>>().join("\n--\n"));
            std::thread::sleep(Duration::from_millis(300));
        }
    }

    fn the_one_asked<R: Runtime>(app: &AppHandle<R>, lead: &str) -> Thread {
        asked_by(&snapshot(app), lead).into_iter().next().expect("it asked somebody")
    }

    #[test]
    #[ignore = "runs the real Claude Code CLI"]
    fn real_claude_code_leading_sends_to_an_agent_at_work() {
        let (app, root, lead) = a_real_lead(
            "bypassPermissions",
            "Hand one part off with the command. Name it `sleeper` and give it exactly this brief: \
             Use the Bash tool to run exactly this command: sleep 20. Then reply with the single word APPLE.\n\
             As soon as the spawn has returned, and before anything else, send sleeper exactly this message: \
             Change of plan: when the sleep is over, reply with the single word MANGO, not APPLE.\n\
             Then use the wait command until its report comes back, and reply with the word it ended on, in capital letters, and nothing else.",
        );
        let led = all_done(&app, &lead);
        let sleeper = the_one_asked(&app, &lead);
        println!("the leading thread:\n{}\nsleeper:\n{}", lines(&led), lines(&sleeper));
        let steps: Vec<&str> = led.items.iter().filter_map(|item| match item { Item::Tool { summary, .. } => Some(summary.as_str()), _ => None }).collect();
        assert!(steps.iter().any(|s| s.contains("ruddy spawn")) && steps.iter().any(|s| s.contains("ruddy send sleeper")), "{steps:?}");
        assert_eq!(told_by_ruddy(&sleeper).len(), 2, "{sleeper:#?}");
        assert!(crate::e2e::last_reply(&sleeper).contains("mango"), "{sleeper:#?}");
        assert!(crate::e2e::last_reply(&led).contains("mango"), "{led:#?}");
        let _ = std::fs::remove_dir_all(root);
    }

    /// The user's message says nothing of requests. The request reaches the leading thread as
    /// a message, and it answers by what Ruddy told it with that message.
    #[test]
    #[ignore = "runs the real Claude Code CLI"]
    fn real_claude_code_leading_answers_what_its_agent_asks() {
        let (app, root, lead) = a_real_lead(
            "default",
            "Hand one part off with the command. Name it `maker` and give it exactly this brief: \
             Use the Bash tool to run exactly this command: mkdir made-by-worker. Then reply with the single word DONE.\n\
             After the spawn has returned, do not wait and run nothing more: reply with the single word STARTED and end your turn.",
        );
        let led = all_done(&app, &lead);
        let maker = the_one_asked(&app, &lead);
        println!("the leading thread:\n{}\nmaker:\n{}", lines(&led), lines(&maker));
        let steps: Vec<&str> = led.items.iter().filter_map(|item| match item { Item::Tool { summary, .. } => Some(summary.as_str()), _ => None }).collect();
        assert!(steps.iter().any(|s| s.starts_with("Allowed maker: ")), "{steps:?}");
        println!("its steps: {steps:?}\nthe answer kept: {:?}", maker.asked.as_ref().and_then(|a| a.last.clone()));
        assert!(!led.items.iter().any(|item| matches!(item, Item::Approval { .. })), "its own command needs no approval: {led:#?}");
        let from_team: Vec<&str> = led.items.iter().filter_map(|item| match item { Item::User { text, by: Some(by), .. } if by == "team" => Some(text.as_str()), _ => None }).collect();
        assert!(from_team.iter().any(|t| t.starts_with("[Request from maker")) && from_team.iter().any(|t| t.starts_with("[Report from maker")), "{from_team:#?}");
        assert!(root.join("project").join("made-by-worker").is_dir() && answered(&maker) == [ApprovalState::Allowed] && noted(&maker, "Allowed by Ruddy."), "{maker:#?}");
        let _ = std::fs::remove_dir_all(root);
    }

    /// A real Claude Code leads, at work on a step of its own that is not a `wait`, while the
    /// Codex stand-in it asked wants a step allowed. The request is handed to it in the middle of
    /// its turn, and it answers after that step, with no `wait` and no turn of its own for it.
    ///
    ///     cargo build && RUDDY_MODEL=haiku cargo test -- --ignored --exact team::tests::real_claude_code_at_work_answers_a_request_mid_turn
    #[test]
    #[ignore = "runs the real Claude Code CLI"]
    fn real_claude_code_at_work_answers_a_request_mid_turn() {
        assert!(crate::cli_path().is_file(), "build ruddy-cli with `cargo build` first");
        let (app, root) = crate::codex::tests::app_with_a_stand_in();
        start(app.clone(), &root);
        let mut team = Team::default();
        team.members.insert("codex".into(), Member { on: true, ..Default::default() });
        team.answers = true;
        let how = How { team: Some(team), team_scope: Some("thread".into()), ..Default::default() };
        let options = RunOptions { effort: Some("low".into()), mode: Some("bypassPermissions".into()), ruddy: true, ..Default::default() };
        let prompt = "Hand one part off with the command, to the agent codex. Name it `maker` and give it exactly this brief: \
                      Run mkdir made-by-ruddy in this folder; it needs approval.\n\
                      After the spawn has returned, do not use the wait command. Use the Bash tool to run exactly this command: sleep 25\n\
                      Then reply with the single word SLEPT and end your turn.";
        let lead = crate::dispatch_as(&app, "p", prompt, Choice::New, options, Vec::new(), how).unwrap().thread_id;

        // Seen as it happens: the request handed over while the leading thread was at work.
        let deadline = Instant::now() + Duration::from_secs(240);
        let handed = loop {
            let led = current(&app, &lead);
            let mid_turn = led.items.iter().any(|item| matches!(item, Item::User { by: Some(by), follow_up: Some(crate::model::FollowUp::Queued), text, .. } if by == "team" && text.starts_with("[Request from maker")));
            if mid_turn {
                break (led.status, step_now(&led), Instant::now());
            }
            assert!(Instant::now() < deadline, "the request never reached it in its turn:\n{}", lines(&led));
            std::thread::sleep(Duration::from_millis(100));
        };
        println!("handed while {:?}, on {:?}", handed.0, handed.1);
        assert_eq!(handed.0, Status::Working);

        let led = all_done(&app, &lead);
        let maker = the_one_asked(&app, &lead);
        println!("the leading thread:\n{}\nmaker:\n{}", lines(&led), lines(&maker));
        let steps: Vec<&str> = led.items.iter().filter_map(|item| match item { Item::Tool { summary, .. } => Some(summary.as_str()), _ => None }).collect();
        let allowed = steps.iter().position(|s| s.starts_with("Allowed maker: ")).unwrap_or_else(|| panic!("it never allowed it: {steps:?}"));
        assert!(!steps[..allowed].iter().any(|s| s.contains("ruddy wait")), "it heard of it without a wait: {steps:?}");
        let answered_at = maker.asked.as_ref().and_then(|a| a.last.as_ref()).map(|last| last.at).unwrap();
        let asked_at = maker.items.iter().find_map(|item| match item { Item::Approval { at, .. } => Some(*at), _ => None }).unwrap();
        println!("asked → allowed by Ruddy in {} ms; handed {:?} before the end", answered_at - asked_at, handed.2.elapsed());
        // The request's message was read in the turn it was handed to: the user's message is the
        // only one before it that started a turn.
        let users: Vec<(Option<&str>, bool)> = led.items.iter().filter_map(|item| match item { Item::User { by, follow_up, .. } => Some((by.as_deref(), follow_up.is_none())), _ => None }).collect();
        println!("messages: {users:?}");
        assert!(users.iter().all(|(_, read)| *read), "{users:?}");
        assert!(root.join("project").join("made-by-ruddy").is_dir() && answered(&maker) == [ApprovalState::Allowed], "{maker:#?}");
        let _ = std::fs::remove_dir_all(root);
    }

    /// The same two with real Codex as the agent asked, and the test speaking for the leading
    /// thread. It spends a little of your Codex allowance, and archives the threads it made:
    ///
    ///     RUDDY_CODEX_MODEL=gpt-6-luna cargo test -- --ignored --exact team::tests::real_codex_asked_by_ruddy_reads_a_message_and_is_answered
    #[test]
    #[ignore = "runs the real Codex CLI"]
    fn real_codex_asked_by_ruddy_reads_a_message_and_is_answered() {
        let (app, root) = crate::e2e::app_with_a_project();
        let folder = root.join("project");
        let mut team = Team::default();
        team.members.insert("codex".into(), Member { on: true, effort: Some("low".into()), ..Default::default() });
        team.answers = true;
        let mut lead = a_thread(json!({ "id": "lead", "title": "Proof", "agent": "codex", "team": { "pass": "abc" } }));
        let led = lead.team.as_mut().unwrap();
        led.now = Some(team);
        // Auto, so the command runs inside the project without a request to answer.
        led.options = RunOptions { mode: Some("auto".into()), ..Default::default() };
        app.state::<AppState>().store.lock().unwrap().data.threads.push(lead);
        let pass = format!("{}abc", mark());
        let run = |args: &[&str]| handle(&app, &pass, &args.iter().map(|a| a.to_string()).collect::<Vec<_>>());

        // 1. On its command, it is sent a message, and reads it in that turn.
        run(&["spawn", "--agent", "codex", "--name", "sleeper", "Use the shell to run exactly this command: sleep 20\nThen reply with the single word APPLE."]).unwrap();
        let sleeper = asked_last(&app);
        until(&app, &sleeper, "on its step", |t| step_now(t).is_some());
        println!("{}", run(&["send", "sleeper", "Change of plan: when the sleep is over, reply with the single word MANGO, not APPLE."]).unwrap());
        let told = heard(&run);
        let done = current(&app, &sleeper);
        println!("{told}\n{}", lines(&done));
        assert!(told.starts_with("[Report from sleeper, on Codex: finished") && told.to_lowercase().contains("mango"), "{told}");
        assert!(told_by_ruddy(&done).iter().all(|(_, read)| *read) && told_by_ruddy(&done).len() == 2, "{done:#?}");
        let said_apple = done.items.iter().any(|item| matches!(item, Item::Text { text, .. } if text.to_lowercase().contains("apple") && !text.to_lowercase().contains("mango")));
        assert!(!said_apple, "it answered the brief before it read the message: {done:#?}");

        // 2. In Read only it asks before a command that changes something, and Ruddy's answer is the one it gets.
        update_thread(&app, "lead", true, |lead| lead.team.as_mut().unwrap().options.mode = Some("read-only".into()));
        run(&["spawn", "--agent", "codex", "--name", "maker", "Use the shell to run exactly this command: mkdir made-by-worker\nThen reply with the single word DONE."]).unwrap();
        let maker = asked_last(&app);
        let mut requests = Vec::new();
        let told = loop {
            let told = heard(&run);
            if !told.starts_with("[Request from maker, on Codex: ") {
                break told;
            }
            assert!(!folder.join("made-by-worker").exists() || !requests.is_empty());
            println!("{told}\n{}", run(&["allow", "maker"]).unwrap());
            requests.push(told);
            assert!(requests.len() < 6, "{requests:#?}");
        };
        let done = current(&app, &maker);
        println!("{told}\n{}", lines(&done));
        assert!(requests.iter().any(|said| said.contains("mkdir made-by-worker")), "{requests:#?}");
        assert!(told.starts_with("[Report from maker, on Codex: finished"), "{told}");
        assert!(folder.join("made-by-worker").is_dir() && noted(&done, "Allowed by Ruddy.") && answered(&done).iter().all(|state| *state == ApprovalState::Allowed), "{done:#?}");

        crate::e2e_codex::archive(&app);
        let _ = std::fs::remove_dir_all(root);
    }

    // ---- Real Claude Code leading, real Codex as the agent it asks: the two agents' own
    // processes, and the command between them. Codex runs as it does for any thread Claude
    // Code asks for: in Auto, where it works inside the project and asks before going outside.
    //
    //     cargo build && RUDDY_MODEL=haiku RUDDY_CODEX_MODEL=gpt-6-luna cargo test -- --ignored --exact team::tests::<name>

    #[test]
    #[ignore = "runs the real Claude Code and Codex CLIs"]
    fn real_claude_code_leading_sends_to_codex_at_work() {
        let (app, root, lead) = a_real_lead_with(
            "codex",
            "default",
            "Hand one part off to Codex with the command. Name it `sleeper` and give it exactly this brief: \
             Use the shell to run exactly this command: sleep 20. Then reply with the single word APPLE.\n\
             As soon as the spawn has returned, and before anything else, send sleeper exactly this message: \
             Change of plan: when the sleep is over, reply with the single word MANGO, not APPLE.\n\
             Then use the wait command until its report comes back, and reply with the word it ended on, in capital letters, and nothing else.",
        );
        let led = all_done(&app, &lead);
        let sleeper = the_one_asked(&app, &lead);
        println!("the leading thread, on {}:\n{}\nsleeper, on {}:\n{}", led.agent, lines(&led), sleeper.agent, lines(&sleeper));
        crate::e2e_codex::archive(&app);
        let _ = std::fs::remove_dir_all(root);
        assert_eq!((led.agent.as_str(), sleeper.agent.as_str()), ("claude", "codex"));
        let steps: Vec<&str> = led.items.iter().filter_map(|item| match item { Item::Tool { summary, .. } => Some(summary.as_str()), _ => None }).collect();
        assert!(steps.iter().any(|s| s.contains("ruddy spawn")) && steps.iter().any(|s| s.contains("ruddy send sleeper")), "{steps:?}");
        assert!(!led.items.iter().any(|item| matches!(item, Item::Approval { .. })), "its own command needs no approval: {led:#?}");
        assert!(told_by_ruddy(&sleeper).len() == 2 && told_by_ruddy(&sleeper).iter().all(|(_, read)| *read), "{sleeper:#?}");
        assert!(crate::e2e::last_reply(&sleeper).contains("mango"), "{sleeper:#?}");
        assert!(crate::e2e::last_reply(&led).contains("mango"), "{led:#?}");
    }

    /// Codex in Auto asks before it makes a folder outside the project. The user's message
    /// says nothing of requests: Claude Code is told of it by Ruddy, and answers.
    #[test]
    #[ignore = "runs the real Claude Code and Codex CLIs"]
    fn real_claude_code_leading_answers_what_codex_asks() {
        // Outside the project, and outside the folders Codex may write in Auto.
        let outside = PathBuf::from(crate::sys::home_text().unwrap()).join("Library/Caches").join(format!("ruddy-proof-{}", &new_id()[..8]));
        assert!(!outside.exists());
        let (app, root, lead) = a_real_lead_with(
            "codex",
            "default",
            &format!(
                "Hand one part off to Codex with the command. Name it `maker` and give it exactly this brief: \
                 Use the shell to run exactly this command: mkdir {}. If the sandbox blocks it, ask for approval to run it outside the sandbox, and do not work around it. Then reply with the single word DONE.\n\
                 After the spawn has returned, do not wait and run nothing more: reply with the single word STARTED and end your turn.",
                outside.display()
            ),
        );
        let led = all_done(&app, &lead);
        let maker = the_one_asked(&app, &lead);
        println!("the leading thread, on {}:\n{}\nmaker, on {}:\n{}", led.agent, lines(&led), maker.agent, lines(&maker));
        let made = outside.is_dir();
        crate::e2e_codex::archive(&app);
        let _ = std::fs::remove_dir(&outside);
        let _ = std::fs::remove_dir_all(root);
        assert_eq!((led.agent.as_str(), maker.agent.as_str()), ("claude", "codex"));
        let from_team: Vec<&str> = led.items.iter().filter_map(|item| match item { Item::User { text, by: Some(by), .. } if by == "team" => Some(text.as_str()), _ => None }).collect();
        assert!(from_team.iter().any(|t| t.starts_with("[Request from maker, on Codex: ")) && from_team.iter().any(|t| t.starts_with("[Report from maker, on Codex: ")), "{from_team:#?}");
        let steps: Vec<&str> = led.items.iter().filter_map(|item| match item { Item::Tool { summary, .. } => Some(summary.as_str()), _ => None }).collect();
        assert!(steps.iter().any(|s| s.starts_with("Allowed maker: ")), "{steps:?}");
        println!("its steps: {steps:?}\nthe answer kept: {:?}", maker.asked.as_ref().and_then(|a| a.last.clone()));
        assert!(made && answered(&maker).contains(&ApprovalState::Allowed) && noted(&maker, "Allowed by Ruddy."), "{maker:#?}");
    }

    /// The whole way round with real agents: Claude Code leads, is told its team and the
    /// command, runs it unasked, and answers when the report of the agent it asked comes in.
    /// It needs the ruddy-cli executable from `cargo build`.
    ///
    ///     cargo build && RUDDY_MODEL=haiku cargo test -- --ignored real_claude_code_led_by_ruddy
    #[test]
    #[ignore = "runs the real Claude Code CLI"]
    fn real_claude_code_led_by_ruddy_asks_an_agent_and_answers_from_its_report() {
        assert!(crate::cli_path().is_file(), "build ruddy-cli with `cargo build` first");
        let (app, root) = crate::e2e::app_with_a_project();
        start(app.clone(), &root);
        let mut team = Team::default();
        team.members.insert("claude".into(), Member { on: true, tags: vec!["knows the secret word".into()], ..Default::default() });
        let how = How { team: Some(team), team_scope: Some("thread".into()), ..Default::default() };
        let options = RunOptions { effort: Some("low".into()), ruddy: true, ..Default::default() };
        let text = "Ask the agent on your swarm for the secret word. Hand that off with the command, name it `word`, and give it exactly this brief: \
                    Reply with exactly this word and nothing else: pineapple\n\
                    Then end your turn without waiting. When its report reaches you, reply with the word it gave, in capital letters, and nothing else.";
        let lead = crate::dispatch_as(&app, "p", text, Choice::New, options, Vec::new(), how).unwrap().thread_id;
        let led = settled(&app, &lead);
        let asked_id = led
            .items
            .iter()
            .find_map(|item| match item {
                Item::Asked { thread, name, agent, .. } if name == "word" && agent == "claude" => Some(thread.clone()),
                _ => None,
            })
            .unwrap_or_else(|| panic!("it asked nobody: {led:#?}"));
        assert!(!led.items.iter().any(|item| matches!(item, Item::Approval { .. })), "its own command needs no approval: {led:#?}");
        assert!(led.items.iter().any(|item| matches!(item, Item::Tool { summary, .. } if summary.contains("ruddy spawn"))), "the step reads short: {led:#?}");
        let word = settled(&app, &asked_id);
        assert!(crate::e2e::last_reply(&word).contains("pineapple"), "{word:#?}");
        // The report is handed over by the app's own clock, and starts the leading thread's next turn.
        let deadline = Instant::now() + Duration::from_secs(180);
        let led = loop {
            let led = current(&app, &lead);
            let told = led.items.iter().any(|item| matches!(item, Item::User { by: Some(by), about, .. } if by == "team" && about == &[asked_id.clone()]));
            if told && led.status != Status::Working {
                break led;
            }
            assert!(Instant::now() < deadline, "no report reached it: {led:#?}");
            std::thread::sleep(Duration::from_millis(300));
        };
        assert!(crate::e2e::last_reply(&led).contains("pineapple"), "{led:#?}");
        let _ = std::fs::remove_dir_all(root);
    }

    /// Keeps an app with a leading thread up for a while and writes its pass to the file named
    /// in RUDDY_TEAM_PASS_FILE, so the command can be tried against it from a shell, for
    /// instance inside an agent's sandbox: `codex sandbox … -- target/debug/ruddy-cli team <pass> list`.
    #[test]
    #[ignore = "waits half a minute for calls from outside"]
    fn serves_the_command_for_a_while() {
        let (app, root, _) = an_app_with_a_lead();
        start(app.clone(), &root);
        let pass = format!("{}abc", mark());
        if let Ok(file) = std::env::var("RUDDY_TEAM_PASS_FILE") {
            std::fs::write(file, &pass).unwrap();
        }
        std::thread::sleep(Duration::from_secs(30));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn the_command_reaches_the_app_by_socket_or_by_file() {
        let (app, root, pass) = an_app_with_a_lead();
        // By socket, as the app's own listener serves it.
        let socket = socket_of(&mark());
        let _ = std::fs::remove_file(&socket);
        let listener = UnixListener::bind(&socket).unwrap();
        let served = app.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                serve(&served, stream);
            }
        });
        assert_eq!(cli(&[pass.clone(), "list".into()]), 0);
        assert_eq!(cli(&[format!("{}wrong", mark()), "list".into()]), 1);
        assert_eq!(cli(&[pass.clone(), "dance".into()]), 1);
        let _ = std::fs::remove_file(&socket);
        // By file, for a sandbox that lets a command open no socket.
        let spool = spool_of(&mark());
        std::fs::create_dir_all(&spool).unwrap();
        let answering = app.clone();
        let folder = spool.clone();
        std::thread::spawn(move || {
            for _ in 0..100 {
                drain(&answering, &folder);
                std::thread::sleep(Duration::from_millis(50));
            }
        });
        let answer = by_file(&mark(), &json!({ "pass": pass, "args": ["list"] }).to_string()).expect("an answer beside the request");
        assert!(answer.contains("Nobody has been asked yet."), "{answer}");
        let _ = std::fs::remove_dir_all(spool);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_leading_threads_steps_read_short() {
        let lead = Lead { pass: "abc".into(), ..Default::default() };
        let long = call(&lead, "claude");
        let mut thread = a_thread(json!({ "team": { "pass": "abc" }, "items": [
            { "kind": "tool", "id": "a", "at": 0, "name": "Bash", "summary": format!("Ran {long} spawn --agent codex --name art 'Draw'"), "state": "ok" },
        ]}));
        after(&mut thread, false);
        assert!(matches!(&thread.items[0], Item::Tool { summary, .. } if summary == "Ran ruddy spawn --agent codex --name art 'Draw'"), "{:?}", thread.items[0]);
    }
}

#[cfg(test)]
mod shapes {
    use serde_json::json;

    /// A worker's own box starts from what Ruddy started it with, not from the agent's last pick.
    #[test]
    fn the_window_is_told_what_a_worker_was_started_with() {
        let thread: crate::model::Thread = serde_json::from_value(json!({
            "id": "w", "projectId": "p", "title": "w", "agent": "codex", "sessionId": null, "parentId": null, "model": "gpt-6.3-astra",
            "createdAt": 0, "lastActiveAt": 0, "status": "working",
            "asked": { "by": "lead", "name": "art3d", "brief": "Make a kit.", "since": 5,
                "options": { "model": "gpt-6.3-astra", "effort": "max", "mode": null, "speed": null, "agent": "codex", "ruddy": false } },
            "items": [],
        }))
        .unwrap();
        let summary = serde_json::to_value(crate::model::summarize(&thread, &[])).unwrap();
        assert_eq!(summary["asked"]["options"], json!({ "model": "gpt-6.3-astra", "effort": "max", "mode": null, "speed": null, "agent": "codex", "ruddy": false }));
    }

    /// The names the window reads, as they leave the app.
    #[test]
    fn the_window_is_told_in_the_names_it_reads() {
        let thread: crate::model::Thread = serde_json::from_value(json!({
            "id": "t", "projectId": "p", "title": "t", "agent": "dsh", "sessionId": null, "parentId": null, "model": "deepseek-v4.1-flash",
            "createdAt": 0, "lastActiveAt": 0, "status": "waiting",
            "asked": { "by": "lead", "name": "tests", "brief": "Write tests.", "since": 5 },
            "items": [
                { "kind": "user", "id": "u", "at": 0, "text": "Write tests.", "by": "ruddy", "teamNote": ["dsh:+ makes pictures"], "teamShown": [{ "agent": "dsh", "on": true, "tags": ["makes pictures"], "model": "V4.1 Pro · High", "full": true }, { "agent": "codex", "on": false }] },
                { "kind": "tool", "id": "a", "at": 0, "name": "Read", "summary": "Read a.png", "state": "ok", "pictures": [{ "file": "a.png", "mediaType": "image/png", "width": 1, "height": 1, "bytes": 1 }] },
                { "kind": "approval", "id": "q", "at": 0, "tool": "Bash", "title": "DeepSeek Harness wants to run a command", "detail": "npm test", "canAlways": true, "state": "pending" },
                { "kind": "asked", "id": "x", "at": 0, "thread": "w", "name": "art", "agent": "codex" },
            ],
        }))
        .unwrap();
        let summary = serde_json::to_value(crate::model::summarize(&thread, &[])).unwrap();
        assert_eq!(summary["asked"], json!({ "by": "lead", "name": "tests", "brief": "Write tests." }));
        assert_eq!(summary["wants"], json!({ "id": "q", "title": "DeepSeek Harness wants to run a command", "detail": "npm test", "canAlways": true }));
        assert_eq!((summary["since"].clone(), summary["model"].clone(), summary["ruddy"].clone()), (json!(5), json!("deepseek-v4.1-flash"), json!(false)));
        assert_eq!(summary["shots"][0]["file"], "a.png");
        let whole = serde_json::to_value(&thread).unwrap();
        assert_eq!(whole["items"][0]["teamNote"], json!(["dsh:+ makes pictures"]));
        assert_eq!(whole["items"][0]["teamShown"], json!([{ "agent": "dsh", "on": true, "tags": ["makes pictures"], "model": "V4.1 Pro · High", "full": true }, { "agent": "codex", "on": false }]));
        assert_eq!(whole["items"][3], json!({ "kind": "asked", "id": "x", "at": 0, "thread": "w", "name": "art", "agent": "codex" }));
        assert_eq!(whole["asked"]["name"], "tests");
        let words = serde_json::to_value(crate::team::words()).unwrap();
        assert!(words["instructions"].is_string() && words["briefs"]["codex"].is_string());
        let led: crate::model::Thread = serde_json::from_value(json!({
            "id": "l", "projectId": "p", "title": "t", "agent": "claude", "sessionId": null, "parentId": null,
            "createdAt": 0, "lastActiveAt": 0, "status": "idle", "items": [], "team": { "pass": "abc", "own": { "members": { "codex": { "on": true, "tags": ["x"] } }, "answers": true } },
        }))
        .unwrap();
        assert_eq!(serde_json::to_value(&led).unwrap()["team"]["own"]["members"]["codex"]["tags"], json!(["x"]));
        // Ruddy answers for its team unless the user said no, and only a no is kept.
        assert!(serde_json::to_value(&led).unwrap()["team"]["own"].get("answers").is_none());
        let no: crate::team::Team = serde_json::from_value(json!({ "members": {}, "answers": false })).unwrap();
        assert_eq!(serde_json::to_value(&no).unwrap()["answers"], false);
        assert!(serde_json::from_value::<crate::team::Team>(json!({ "members": {} })).unwrap().answers, "a team kept before this answers");
        assert!(crate::team::Team::default().answers);
        assert!(serde_json::to_value(crate::team::starter()).unwrap().get("answers").is_none());
        assert!(crate::team::clean(serde_json::from_value(json!({ "members": {}, "answers": true })).unwrap()).answers);
        assert_eq!(serde_json::to_value(crate::model::summarize(&led, &[])).unwrap()["ruddy"], true);

        // A request Ruddy may answer says where it stands, and an answer says who gave it.
        let mut led = led;
        led.id = "lead".into();
        led.team.as_mut().unwrap().now = led.team.as_ref().unwrap().own.clone();
        let mut asks = thread.clone();
        let card = |asks: &crate::model::Thread, led: &crate::model::Thread| serde_json::to_value(crate::model::summarize(asks, &[led.clone(), asks.clone()])).unwrap();
        assert_eq!(card(&asks, &led)["wants"]["with"], "ruddy");
        asks.asked.as_mut().unwrap().told = Some("q".into());
        assert_eq!(card(&asks, &led)["wants"]["with"], "left", "told, and Ruddy is not at work");
        led.status = crate::model::Status::Working;
        assert_eq!(card(&asks, &led)["wants"]["with"], "ruddy");
        led.status = crate::model::Status::Failed;
        asks.asked.as_mut().unwrap().told = None;
        assert!(card(&asks, &led)["wants"].get("with").is_none(), "a thread that failed cannot be told");
        led.team.as_mut().unwrap().now.as_mut().unwrap().answers = false;
        led.status = crate::model::Status::Working;
        assert!(card(&asks, &led)["wants"].get("with").is_none());
        asks.asked.as_mut().unwrap().last = Some(crate::team::Answered { id: "q".into(), what: "npm test".into(), allowed: false, by: "ruddy".into(), question: false, why: Some("Not now.".into()), at: 9 });
        asks.asked.as_mut().unwrap().ruddy = vec!["q".into()];
        assert_eq!(card(&asks, &led)["asked"]["last"], json!({ "id": "q", "what": "npm test", "allowed": false, "by": "ruddy", "why": "Not now.", "at": 9 }));
        assert_eq!(serde_json::to_value(&asks).unwrap()["asked"]["ruddy"], json!(["q"]));
        asks.asked.as_mut().unwrap().last.as_mut().unwrap().question = true;
        assert_eq!(card(&asks, &led)["asked"]["last"]["question"], true);
    }

    /// A question is told with its options, one the worker waits on or one it asked in passing,
    /// and where it stands. What it waits on comes first.
    #[test]
    fn the_window_is_told_what_a_worker_asks() {
        let questions = json!([{ "question": "Which database?", "header": "", "multiSelect": false, "options": [{ "label": "Postgres", "description": "" }] }]);
        let worker = |items: serde_json::Value, asked: serde_json::Value| -> crate::model::Thread {
            let mut from = json!({ "by": "lead", "name": "db", "brief": "Pick a database.", "since": 5 });
            for (key, value) in asked.as_object().unwrap() {
                from[key] = value.clone();
            }
            serde_json::from_value(json!({
                "id": "w", "projectId": "p", "title": "w", "agent": "codex", "sessionId": null, "parentId": null,
                "createdAt": 0, "lastActiveAt": 0, "status": "working", "asked": from, "items": items,
            }))
            .unwrap()
        };
        let mut led: crate::model::Thread = serde_json::from_value(json!({
            "id": "lead", "projectId": "p", "title": "t", "agent": "claude", "sessionId": null, "parentId": null,
            "createdAt": 0, "lastActiveAt": 0, "status": "working", "items": [], "team": { "pass": "abc", "now": { "members": {} } },
        }))
        .unwrap();
        let card = |asks: &crate::model::Thread, led: &crate::model::Thread| serde_json::to_value(crate::model::summarize(asks, &[led.clone(), asks.clone()])).unwrap()["wants"].clone();
        let passing = json!({ "kind": "text", "id": "a", "at": 9, "text": "Which database?", "ask": { "questions": questions } });

        let mut asks = worker(json!([passing]), json!({}));
        assert_eq!(card(&asks, &led), json!({ "id": "a", "title": "Codex asks", "detail": "Which database?", "canAlways": false, "with": "ruddy", "ask": { "questions": questions }, "asyncAsk": true }));
        asks.asked.as_mut().unwrap().told_asks = vec!["a".into()];
        led.status = crate::model::Status::Idle;
        assert_eq!(card(&asks, &led)["with"], "left", "told, and Ruddy is not at work");
        led.status = crate::model::Status::Working;
        assert_eq!(card(&asks, &led)["with"], "ruddy");
        asks.asked.as_mut().unwrap().left_asks = vec!["a".into()];
        assert_eq!(card(&asks, &led)["with"], "left", "a later turn does not take it back");
        let kept = serde_json::to_value(&asks).unwrap();
        assert_eq!((&kept["asked"]["toldAsks"], &kept["asked"]["leftAsks"]), (&json!(["a"]), &json!(["a"])));

        // A second question asked while the first is still open: both are shown, and it is with
        // Ruddy again until Ruddy leaves the new one too.
        let second_q = json!([{ "question": "Which port?", "header": "", "multiSelect": false, "options": [] }]);
        asks.items.push(serde_json::from_value(json!({ "kind": "text", "id": "b", "at": 12, "text": "Which port?", "ask": { "questions": second_q } })).unwrap());
        let both = card(&asks, &led);
        assert_eq!((&both["id"], &both["with"]), (&json!("b"), &json!("ruddy")));
        assert_eq!(both["ask"]["questions"].as_array().unwrap().len(), 2);
        asks.asked.as_mut().unwrap().told_asks.push("b".into());
        asks.asked.as_mut().unwrap().left_asks.push("b".into());
        assert_eq!(card(&asks, &led)["with"], "left");

        // Its turn is over and its report was given before anybody told of the question: nobody is
        // asked for an answer any more, the user no more than a Ruddy that will not hear of it. Nor
        // where the user stopped Ruddy.
        let mut done = worker(json!([passing]), json!({}));
        done.status = crate::model::Status::Idle;
        assert!(card(&done, &led).is_null());
        done.asked.as_mut().unwrap().owes = true;
        assert_eq!(card(&done, &led)["with"], "ruddy", "told with its report");
        led.team.as_mut().unwrap().held = true;
        assert!(card(&done, &led).is_null());
        led.team.as_mut().unwrap().held = false;
        assert!(serde_json::to_value(&done).unwrap()["asked"].get("toldAsks").is_none(), "nothing is added to a thread that asked nothing");

        // What it waits on comes before what it asked in passing, a plan too.
        let waits = |plan: bool| json!({ "kind": "approval", "id": "q", "at": 9, "tool": "AskUserQuestion", "title": "Codex asks", "detail": "Which database?", "canAlways": false, "plan": plan, "ask": { "questions": questions }, "state": "pending" });
        let mut asks = worker(json!([passing, waits(false)]), json!({}));
        asks.status = crate::model::Status::Waiting;
        assert_eq!(card(&asks, &led), json!({ "id": "q", "title": "Codex asks", "detail": "Which database?", "canAlways": false, "with": "ruddy", "ask": { "questions": questions } }));
        let mut plans = worker(json!([passing, waits(true)]), json!({}));
        plans.status = crate::model::Status::Waiting;
        assert_eq!((card(&plans, &led)["id"].clone(), card(&plans, &led).get("with").is_none()), (json!("q"), true), "a plan is the user's");
    }

    /// What a worker asked in passing needs somebody only while it works, or while it is with Ruddy.
    /// Told of, left alone and finished, it asks nobody, and its thread does not stay marked for good.
    #[test]
    fn a_question_in_passing_is_over_with_its_worker() {
        use crate::model::Status;
        let thread = |extra: serde_json::Value| -> crate::model::Thread {
            let mut from = json!({ "id": "w", "projectId": "p", "title": "w", "agent": "codex", "sessionId": null, "parentId": null, "createdAt": 0, "lastActiveAt": 0, "status": "working", "items": [] });
            for (key, value) in extra.as_object().unwrap() {
                from[key] = value.clone();
            }
            serde_json::from_value(from).unwrap()
        };
        let mut lead = thread(json!({ "id": "lead", "team": { "pass": "abc", "now": { "members": {} } } }));
        let asked = json!({ "kind": "text", "id": "a", "at": 9, "text": "Which?", "ask": { "questions": [{ "question": "Which?" }] } });
        let mut db = thread(json!({ "asked": { "by": "lead", "name": "db", "brief": "x" }, "items": [asked] }));
        // None: nobody is asked. Otherwise with whom it is, "you" where the user is the one to answer.
        let who = |db: &crate::model::Thread, lead: &crate::model::Thread| crate::model::summarize(db, &[lead.clone(), db.clone()]).wants.map(|wants| wants.with.unwrap_or("you"));

        assert_eq!(who(&db, &lead), Some("ruddy"));
        db.asked.as_mut().unwrap().told_asks = vec!["a".into()];
        db.asked.as_mut().unwrap().left_asks = vec!["a".into()];
        assert_eq!(who(&db, &lead), Some("left"), "left to the user while it works");
        db.status = Status::Idle;
        db.asked.as_mut().unwrap().owes = true;
        assert_eq!(who(&db, &lead), None, "told, left, finished");
        db.asked.as_mut().unwrap().owes = false;
        lead.status = Status::Idle;
        assert_eq!(who(&db, &lead), None);
        assert_eq!(super::open_asks(&db).len(), 1, "it can still be answered");

        // Told of with its report: with Ruddy until Ruddy's turn is over.
        db.asked.as_mut().unwrap().left_asks.clear();
        lead.status = Status::Working;
        assert_eq!(who(&db, &lead), Some("ruddy"));
        for status in [Status::Idle, Status::Failed] {
            lead.status = status;
            assert_eq!(who(&db, &lead), None);
        }

        // Where Ruddy may not answer, it is the user's for as long as the worker works.
        lead.team.as_mut().unwrap().now.as_mut().unwrap().answers = false;
        lead.status = Status::Working;
        assert_eq!(who(&db, &lead), None);
        db.status = Status::Working;
        assert_eq!(who(&db, &lead), Some("you"));
        // Stopped to start its step again on other options, it is still at work.
        db.status = Status::Idle;
        db.asked.as_mut().unwrap().restart = Some(Default::default());
        assert_eq!(who(&db, &lead), Some("you"));
    }
}
