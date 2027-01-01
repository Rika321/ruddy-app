//! Data shared with the frontend. Field names are camelCase on the wire;
//! `src/lib/types.ts` mirrors this file.

use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::time::{SystemTime, UNIX_EPOCH};

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub id: String,
    pub name: String,
    pub path: String,
    pub added_at: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    Idle,
    Working,
    /// The agent is blocked on an approval from the user.
    Waiting,
    Failed,
}

/// How the user wants the next run to go. `None` leaves that choice to the
/// agent's own settings.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RunOptions {
    pub model: Option<String>,
    /// How hard the agent thinks, e.g. `high`.
    pub effort: Option<String>,
    /// What the agent may do without asking, e.g. `plan`.
    pub mode: Option<String>,
    /// `fast` asks for the agent's fast output; `standard` or nothing leaves it off.
    pub speed: Option<String>,
    /// The agent a new thread runs on, e.g. `codex`. Nothing means Claude Code.
    /// A thread stays on the agent it was started with.
    pub agent: Option<String>,
    /// A new thread is led by Ruddy: it may ask other agents for parts of the work (`team.rs`).
    pub ruddy: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ToolState {
    Running,
    Ok,
    Error,
}

/// What a turn ends on when it was stopped, whichever agent it is.
pub const STOPPED: &str = "Stopped.";

/// Who a message is by when it is Resume's own (`resume` in `lib.rs`): the window shows none.
pub const RESUME: &str = "resume";

/// What a stop cut off, kept on its notice: the thread is a checkpoint to go on from there.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Halt {
    /// The step the agent was on, by its id, and as the thread words it. Neither when it was on none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub step: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub during: Option<String>,
    /// How long that step had run, or without one the turn.
    pub ms: u64,
    /// Stop was pressed twice: the agent was ended at once.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub forced: bool,
    /// The thread went on from here since.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub resumed: bool,
}

/// Stop was pressed, and the agent is ending its turn. Pressed again, it is ended at once.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Stopping {
    /// The step the agent was on, by its id.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub step: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub forced: bool,
}

/// How something the agent left running in the background stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BackgroundState {
    Running,
    /// It ended by itself, and well.
    Done,
    Failed,
    /// The user stopped it, or it went with its run.
    Stopped,
}

/// Questions an agent asks the user, each with options to pick from, and the answers once given.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Ask {
    pub questions: Vec<Question>,
    /// One per question, in order: the picked labels, joined by ", " when several, or the user's own words.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub answers: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Question {
    pub question: String,
    /// A short label for it, a word or two.
    #[serde(default)]
    pub header: String,
    #[serde(default)]
    pub multi_select: bool,
    #[serde(default)]
    pub options: Vec<Choice>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Choice {
    pub label: String,
    #[serde(default)]
    pub description: String,
    /// What the option would look like, when the agent drew it: a mock, a snippet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ApprovalState {
    Pending,
    Allowed,
    AlwaysAllowed,
    Denied,
    /// The run ended before the user answered.
    Expired,
    /// Answered on the phone, which was asked as well (`phone.rs`).
    Elsewhere,
}

/// Where a message sent while the agent was working stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FollowUp {
    /// Sent now: handed to the running agent, which has not read it yet.
    Queued,
    /// Queued: kept until the turn ends, and then it starts the next one. Where the user asked
    /// for that, and for an agent that takes nothing while a turn runs.
    Held,
    /// The run ended before the agent read it, or the user took it back to change it.
    NotSent,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AttachmentKind {
    Image,
    Pdf,
    Text,
    /// Anything sent by its path rather than inline (a song, a video, a file too big to send):
    /// the agent opens it from disk.
    File,
}

/// A file sent along with a message, as the window hands it over.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Attachment {
    pub kind: AttachmentKind,
    pub name: String,
    /// `image/png`, `application/pdf`, `text/plain` and so on.
    pub media_type: String,
    /// Base64 for images and PDFs; the text itself for text; the absolute path for a file.
    pub data: String,
    /// A few words for the card, e.g. "3 pages".
    #[serde(default)]
    pub detail: String,
    /// A small preview of an image, as a data URL.
    #[serde(default)]
    pub thumb: Option<String>,
}

/// What a sent message keeps of an attachment: enough to show it. The whole of
/// it stays in Ruddy’s folder (`~/.ruddy`) (`attach::save`), for the window to ask for.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AttachmentRef {
    pub kind: AttachmentKind,
    pub name: String,
    pub detail: String,
    pub thumb: Option<String>,
    /// A text's first few lines, for its card. Missing on messages sent before cards had them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview: Option<String>,
}

/// A command a step ran. What it printed is kept as a file in Ruddy’s folder (`~/.ruddy`)
/// (`outputs.rs`); the step carries only what the card under it says besides.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Ran {
    /// The whole command, as the agent ran it, up to `outputs::COMMAND_MAX` bytes.
    pub command: String,
    /// The code it left with. None while it runs, and where the agent did not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<i32>,
    /// How long it ran, in milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ms: Option<u64>,
    /// It was stopped before it was over.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stopped: bool,
    /// How much of what it printed is kept, in bytes. 0: nothing, or nothing yet.
    #[serde(default, skip_serializing_if = "nothing_kept")]
    pub bytes: u64,
    /// What it printed was longer, and only its end is kept.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cut: bool,
}

fn nothing_kept(bytes: &u64) -> bool {
    *bytes == 0
}

impl Ran {
    pub fn new(command: &str) -> Self {
        Self { command: crate::outputs::command(command), ..Self::default() }
    }
}

/// A picture a step returned, kept as a file in Ruddy’s folder (`~/.ruddy`)
/// (`pictures.rs`). The step carries only this much of it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Picture {
    /// Its file name in the thread's pictures folder.
    pub file: String,
    /// `image/png`, `image/jpeg` and so on.
    pub media_type: String,
    /// In pixels. 0 when the size could not be read.
    pub width: u32,
    pub height: u32,
    pub bytes: u64,
}

/// Something a step made that the Page tab can show.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Page {
    /// A Claude artifact the agent published, at its claude.ai address.
    Artifact {
        url: String,
        title: Option<String>,
        version: Option<u64>,
    },
    /// An HTML or SVG file the agent wrote, by its full path.
    File { path: String },
    /// A document the agent wrote for the user to read, such as Antigravity's walkthrough. What
    /// it says is kept here, as it was written: the Page tab shows it from the thread.
    Doc { title: String, path: String, text: String },
}

/// One of the steps on an agent's checklist, and where it stands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Todo {
    pub title: String,
    pub status: TodoState,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TodoState {
    Pending,
    InProgress,
    Done,
}

/// A step's counts, shown at the end of its line. Only what the step has is set.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Marks {
    /// Lines a change added and removed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub removed: Option<u32>,
    /// Lines a step read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lines: Option<u32>,
    /// What a search found.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub found: Option<u32>,
    /// Steps a helper agent took.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub steps: Option<u32>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Item {
    /// A message the user sent. One saved while Ruddy still picked threads also
    /// has where it was sent and why (`route`, `movedTo`), which is passed over.
    User {
        id: String,
        at: u64,
        text: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        attachments: Vec<AttachmentRef>,
        /// Set on a message sent while the agent was working, until the agent reads it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        follow_up: Option<FollowUp>,
        /// Codex accepted this message into a turn already in progress.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        steered: bool,
        /// Where the agent's own record stood at the end of the turn before this
        /// message: the point a fork from here is cut at. Claude Code's id of that
        /// turn's last entry, Codex's id of the turn, DeepSeek Harness's number of the
        /// event that ended it. Missing on a thread's first turn, and on messages from
        /// before Ruddy noted it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        after: Option<String>,
        /// Codex's id of the turn this message started or joined: the turn `/undo` takes back.
        /// Missing on other agents' messages, and on ones from before Ruddy noted it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        turn_id: Option<String>,
        /// A command of Ruddy's own that the message was sent under, as it was typed:
        /// `/loop 10m`. The agent gets the words after it, not this.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        lead: Option<String>,
        /// Who sent it, when that was not the user: `loop` for a message the thread's loop sent again,
        /// `phone` for one the user sent from their phone (`phone.rs`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        by: Option<String>,
        /// With `by: "phone"`: the device, as the window names it ("iPhone").
        #[serde(default, skip_serializing_if = "Option::is_none")]
        device: Option<String>,
        /// With `by: "team"`: the threads of the agents whose reports these are.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        about: Vec<String>,
        /// What was different about the team for this message's turn, a few words each.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        team_note: Vec<String>,
        /// The whole team the message went out with, to show with `team_note`. Older ones have none.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        team_shown: Vec<crate::team::Shown>,
    },
    Text {
        id: String,
        at: u64,
        text: String,
        /// Questions the agent asked in passing (Codex's `request_user_input_async`), which `text`
        /// says in words. It waits on no answer: the user's next message is the answer.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ask: Option<Ask>,
    },
    /// What the agent thought before a step or a note, when it says it (most thinking comes without words).
    Thought {
        id: String,
        at: u64,
        text: String,
        /// About how long it thought: from the item before it to this, or as its thinking streamed.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ms: Option<u64>,
        /// The agent thought, but its words were kept from Ruddy (Claude's `redacted_thinking`).
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        redacted: bool,
    },
    Tool {
        id: String,
        at: u64,
        name: String,
        summary: String,
        state: ToolState,
        /// What the step returned to look at: a screenshot, or an image file it read.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pictures: Vec<Picture>,
        /// Paths from a delivery receipt. Missing on calls made before Ruddy kept receipts.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sent_files: Option<Vec<String>>,
        /// A page the step published or wrote, to open in the Page tab.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        page: Option<Page>,
        /// The app on the computer the step was taken in, by name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        app: Option<String>,
        /// A command: what it was, and how it ended. What it printed is kept in a file (`outputs.rs`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        run: Option<Ran>,
        /// What opening the step shows, counted (`details.rs`): "+1 −4", "9 lines", "4 steps".
        #[serde(default, skip_serializing_if = "Option::is_none")]
        marks: Option<Marks>,
    },
    Approval {
        id: String,
        at: u64,
        tool: String,
        title: String,
        detail: String,
        /// Whether the agent offered a rule to save for "always allow".
        can_always: bool,
        /// The agent is asking to go ahead with a plan, not to use a tool.
        #[serde(default)]
        plan: bool,
        /// What the "always" answer is called, when it is not a rule saved for the project.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        always_label: Option<String>,
        /// What the "always" answer does, when that needs saying. Words between backticks are code.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        always_note: Option<String>,
        /// What saying yes does, or why the agent asks, when the request itself does not say. Words between backticks are code.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        note: Option<String>,
        /// The app on the computer it asks to use, by name. Yes lets the thread use it, or every thread.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        app: Option<String>,
        /// Not a step to allow: questions for the user, answered by picking (Claude's `AskUserQuestion`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ask: Option<Ask>,
        state: ApprovalState,
    },
    Notice {
        id: String,
        at: u64,
        text: String,
        /// On the notice of a stop: what it cut off.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        halt: Option<Halt>,
    },
    /// Ruddy asked another agent for a part of the work here: `thread` is that agent's own thread.
    Asked {
        id: String,
        at: u64,
        thread: String,
        name: String,
        agent: String,
    },
    /// A command or a helper the agent left running when its turn ended. The turn ended all the
    /// same; this says how that work stands. `at` is when the turn ended, `since` when the work began.
    Background {
        id: String,
        at: u64,
        /// The agent's own id for it.
        task: String,
        /// The agent's few words for it.
        what: String,
        /// What it runs, when it is a command.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        command: Option<String>,
        since: u64,
        state: BackgroundState,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ended_at: Option<u64>,
    },
    /// The agent began a turn of its own, with no message: work it left in the background had ended.
    Woke { id: String, at: u64 },
    /// The steps the agent set out for its work, and where each stands as it last said:
    /// Antigravity's `update_steps`. One a turn, kept up to date where it was first set out.
    Checklist { id: String, at: u64, steps: Vec<Todo> },
}

/// What a fork takes from the thread it is cut from.
#[derive(Debug)]
pub struct Cut {
    /// The thread's items that come along, oldest first.
    pub items: Vec<Item>,
    /// Where the agent's copy of its record stops (`Item::User::after`). None takes all of it.
    pub point: Option<String>,
    /// The message the cut fell before, when it fell before one: the message a fork
    /// was asked from, or the one that began the turn under way.
    pub before: Option<String>,
}

/// Said when a message carries no note of where it sits in the agent's record.
const UNMARKED: &str = "Ruddy has no note of where this sits in the agent’s own record, so it cannot fork from here.      Fork the whole thread instead, once it is not working.";

/// A message Ruddy sends again on a timer until it is stopped: the thread's loop (`loops.rs`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Repeat {
    pub text: String,
    /// Seconds from one sending to the next.
    pub every: u64,
    /// When it is sent next, if the thread is idle then.
    pub next_at: u64,
    /// How many times it has been sent, the first one counted.
    pub runs: u32,
    pub since: u64,
    /// Why it is not counting down: Ruddy was closed, Stop was pressed, or a run failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held: Option<String>,
    /// The model, thinking level and mode it was started with. Each sending uses them.
    #[serde(default)]
    pub options: RunOptions,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GoalState {
    /// The agent works towards it, turn after turn.
    Active,
    /// It is kept, and nothing works towards it until it is carried on.
    Paused,
    /// The agent says it holds.
    Met,
    /// The agent cannot go on: a limit, or something only the user can do.
    Stuck,
}

/// What the agent keeps working towards, as the agent itself reports it. Codex's, so far.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Goal {
    pub text: String,
    pub state: GoalState,
    pub since: u64,
    /// What the agent says it has spent on it.
    #[serde(default)]
    pub tokens: u64,
    #[serde(default)]
    pub secs: u64,
    /// Why it is paused or stuck, in words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// The model, thinking level and mode it was set with. Carrying it on uses them.
    #[serde(default)]
    pub options: RunOptions,
}

/// How many tokens a thread has used, and how full its context is, as its agent last counted
/// them (`context.rs`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tokens {
    /// Read over all the thread's turns, the part that came from the cache counted in.
    pub input: u64,
    /// Of `input`, what came from the cache.
    #[serde(default)]
    pub cached: u64,
    /// Written over all the thread's turns.
    pub output: u64,
    /// What the conversation took up at the agent's last reply.
    #[serde(default)]
    pub context: u64,
    /// The most the model takes, when the agent says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<u64>,
    /// Where the agent shortens the conversation by itself, when that is known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compacts_at: Option<u64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Thread {
    pub id: String,
    pub project_id: String,
    pub title: String,
    pub agent: String,
    /// The provider's own session id, set once the agent reports it.
    pub session_id: Option<String>,
    /// The model the agent said it ran on last, e.g. `claude-opus-5-5`.
    #[serde(default)]
    pub model: Option<String>,
    /// Thread this one was forked from.
    pub parent_id: Option<String>,
    /// The parent's message this fork was cut before. None for a fork of the whole thread.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forked_at: Option<String>,
    /// How many of its first items came over from the parent.
    #[serde(default)]
    pub carried: usize,
    /// Where the agent's own record stood when the last finished turn ended (`Item::User::after`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leaf: Option<String>,
    pub created_at: u64,
    pub last_active_at: u64,
    pub status: Status,
    #[serde(default)]
    pub items: Vec<Item>,
    /// The thread's loop, while it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repeat: Option<Repeat>,
    /// The thread's goal, while it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goal: Option<Goal>,
    /// What the thread has used, where the agent keeps Ruddy told.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens: Option<Tokens>,
    /// Ruddy leads it: it may ask other agents for parts of the work (`team.rs`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team: Option<crate::team::Lead>,
    /// Ruddy asked for it from another thread.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asked: Option<crate::team::Asked>,
    /// Pinned, archived, unread: what the projects column shows of it (`threads.rs`).
    #[serde(default, flatten)]
    pub marks: crate::threads::Marks,
    /// What it keeps for the phone (`phone.rs`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phone: Option<crate::phone::Kept>,
    /// Since when Claude Code has been compacting the conversation, while it does. Never read
    /// back from disk: a run that is gone compacts nothing.
    #[serde(default, skip_serializing_if = "Option::is_none", skip_deserializing)]
    pub compacting: Option<u64>,
}

/// Said when a message is no longer the user's to change: the agent has it, or was handed it.
pub const GONE_TO_THE_AGENT: &str = "That message has already gone to the agent.";

/// Whether an item is a change of the team the user put in force while the agent worked
/// (`team::CHANGE`): Ruddy's words to the agent, not a message of the user's.
pub fn is_change(item: &Item) -> bool {
    matches!(item, Item::User { by: Some(by), .. } if by == crate::team::CHANGE)
}

/// Whether an item is Resume's own message (`RESUME`): no words of the user's.
pub fn is_resume(item: &Item) -> bool {
    matches!(item, Item::User { by: Some(by), .. } if by == RESUME)
}

impl Thread {
    pub fn notice(&mut self, text: impl Into<String>) {
        self.items.push(Item::Notice {
            id: new_id(),
            at: now_ms(),
            text: text.into(),
            halt: None,
        });
    }

    /// The notice of the stop the thread stands at, by its place: the last thing in it, but for
    /// messages that were never sent. None once anything came after it.
    fn stop_notice(&self) -> Option<usize> {
        let at = self.items.iter().rposition(|item| !matches!(item, Item::User { follow_up: Some(_), .. }))?;
        matches!(&self.items[at], Item::Notice { text, .. } if text == STOPPED).then_some(at)
    }

    /// The stop the thread stands at, for Resume to go on from. None while its agent is at work,
    /// and where its last turn ended any other way. One from before Ruddy kept what a stop cut
    /// off says nothing of it.
    pub fn halted(&self) -> Option<Halt> {
        if self.status != Status::Idle {
            return None;
        }
        match &self.items[self.stop_notice()?] {
            Item::Notice { halt, .. } => Some(halt.clone().unwrap_or_default()),
            _ => None,
        }
    }

    /// Stop was pressed. The step the agent is on is noted now: it ends with the turn.
    pub fn stop_asked(&mut self) {
        if !matches!(self.status, Status::Working | Status::Waiting) {
            return;
        }
        if let Some(stopping) = self.marks.stopping.as_mut() {
            stopping.forced = true;
            return;
        }
        let step = self.items.iter().rev().find_map(|item| match item {
            Item::Tool { id, state: ToolState::Running, .. } => Some(id.clone()),
            _ => None,
        });
        self.marks.stopping = Some(Stopping { step, forced: false });
    }

    /// Kept up with every change to the thread: once a turn that was being stopped is over, its
    /// notice says what the stop cut off.
    pub fn stop_over(&mut self) {
        if matches!(self.status, Status::Working | Status::Waiting) {
            return;
        }
        let Some(stopping) = self.marks.stopping.take() else { return };
        let Some(at) = self.stop_notice() else { return };
        // A step that came to its own end in the moment the stop took was not cut off.
        let step = self.items.iter().find_map(|item| match item {
            Item::Tool { id, at, summary, state, .. } if Some(id) == stopping.step.as_ref() && *state != ToolState::Ok => Some((id.clone(), summary.clone(), *at)),
            _ => None,
        });
        let turn = self.items[..at].iter().rev().find_map(|item| match item {
            Item::User { at, follow_up: None, steered: false, .. } | Item::Woke { at, .. } => Some(*at),
            _ => None,
        });
        if let Item::Notice { at, halt, .. } = &mut self.items[at] {
            let since = step.as_ref().map(|(.., at)| *at).or(turn).unwrap_or(*at);
            let (step, during) = step.map(|(id, summary, _)| (id, summary)).unzip();
            *halt = Some(Halt { step, during, ms: at.saturating_sub(since), forced: stopping.forced, resumed: false });
        }
    }

    /// A turn is about to begin. The stop the thread stood at is one it went on from, and what
    /// stood in the way of the last turn is over.
    pub fn goes_on(&mut self) {
        if let Some(at) = self.halted().and_then(|_| self.stop_notice()) {
            if let Item::Notice { halt, .. } = &mut self.items[at] {
                halt.get_or_insert_with(Halt::default).resumed = true;
            }
        }
        self.marks.stopping = None;
        self.marks.session_lost = false;
    }

    /// How many of the things the agent left running in the background still run.
    pub fn background_running(&self) -> usize {
        self.items.iter().filter(|item| matches!(item, Item::Background { state: BackgroundState::Running, .. })).count()
    }

    /// Whether the work the agent calls `task` has a card in the thread already.
    pub fn has_background(&self, task: &str) -> bool {
        self.items.iter().any(|item| matches!(item, Item::Background { task: mine, .. } if mine == task))
    }

    /// The work the agent calls `task` has ended, as `state` says.
    pub fn background_ended(&mut self, task: &str, state: BackgroundState, at: u64) {
        for item in &mut self.items {
            if let Item::Background { task: mine, state: now, ended_at, .. } = item {
                if mine == task && *now == BackgroundState::Running {
                    *now = state;
                    *ended_at = Some(at);
                }
            }
        }
    }

    /// The agent's process is gone, and what it left running went with it.
    pub fn background_gone(&mut self, at: u64) {
        for item in &mut self.items {
            if let Item::Background { state, ended_at, .. } = item {
                if *state == BackgroundState::Running {
                    *state = BackgroundState::Stopped;
                    *ended_at = Some(at);
                }
            }
        }
    }

    /// The agent has started on message `id`. A follow-up it had not read yet
    /// moves to the end, so what the agent does next shows after it.
    pub fn mark_read(&mut self, id: &str) {
        self.mark_follow_up_read(id, false);
    }

    pub fn mark_steered(&mut self, id: &str) {
        self.mark_follow_up_read(id, true);
    }

    /// Message `id` is in the agent's turn `turn`: the first one it was in is kept.
    pub fn in_turn(&mut self, id: &str, turn: &str) {
        for item in &mut self.items {
            if let Item::User { id: mine, turn_id, .. } = item {
                if mine == id && turn_id.is_none() {
                    *turn_id = Some(turn.to_string());
                }
            }
        }
    }

    /// Where the last turn the agent has read begins: the place of its first message. Messages
    /// that joined a turn, or started it together, are one turn.
    pub fn last_turn(&self) -> Option<usize> {
        let read = |at: usize| match &self.items[at] {
            Item::User { follow_up: None, steered, turn_id, after, .. } => Some((*steered, turn_id, after)),
            _ => None,
        };
        let mut start = (0..self.items.len()).rev().find(|&at| read(at).is_some())?;
        while let Some(before) = (0..start).rev().find(|&at| read(at).is_some()) {
            let (Some((steered, turn, after)), Some((_, turn_before, after_before))) = (read(start), read(before)) else { break };
            let same = match (turn, turn_before) {
                (Some(turn), Some(before)) => turn == before,
                (None, None) => after.is_some() && after == after_before,
                _ => false,
            };
            if !steered && !same {
                break;
            }
            start = before;
        }
        Some(start)
    }

    /// Takes the turn that began with message `first` out of the thread, with all that came after
    /// it but what was never sent (`FollowUp`) and messages not in `known`, sent since.
    pub fn undo_turn(&mut self, first: &str, known: &HashSet<String>) {
        let Some(start) = self.items.iter().position(|item| matches!(item, Item::User { id, .. } if id == first)) else { return };
        let end = (start..self.items.len()).find(|&at| matches!(&self.items[at], Item::User { id, .. } if !known.contains(id))).unwrap_or(self.items.len());
        if let Item::User { after, .. } = &self.items[start] {
            self.leaf = after.clone();
        }
        let gone: Vec<Item> = self.items.splice(start..end, []).collect();
        let unsent = gone.into_iter().filter(|item| matches!(item, Item::User { follow_up: Some(_), .. }));
        self.items.splice(start..start, unsent);
        self.carried = self.carried.min(start);
    }

    fn mark_follow_up_read(&mut self, id: &str, joined_turn: bool) {
        let Some(at) = self.items.iter().position(|item| {
            matches!(item, Item::User { id: mine, follow_up: Some(FollowUp::Queued | FollowUp::Held), .. } if mine == id)
        }) else {
            return;
        };
        let mut item = self.items.remove(at);
        if let Item::User { follow_up, steered, after, .. } = &mut item {
            *follow_up = None;
            *steered = joined_turn;
            // It joins the turn the agent is on, or starts the one after the last that finished.
            *after = self.leaf.clone();
        }
        self.items.push(item);
    }

    /// Where a fork of this thread is cut: before the message `at`, or after everything.
    /// Never inside a turn that is still under way (`running`): such a fork takes what
    /// came before that turn. A message that joined a turn as a follow-up is cut before
    /// that turn's first message, the only place the agent itself can copy up to.
    pub fn cut(&self, at: Option<&str>, running: bool) -> Result<Cut, String> {
        // A message the agent has read says where its turn began (`after`).
        let read = |index: usize| match &self.items[index] {
            Item::User { after, follow_up: None, .. } => Some(after),
            _ => None,
        };
        let turn_start = |point: &Option<String>| (0..self.items.len()).find(|&i| read(i) == Some(point));
        let first_message = (0..self.items.len()).find(|&i| read(i).is_some());

        let (mut before, mut point) = match at {
            // Everything, and the agent copies its whole record.
            None if !running => return Ok(Cut { items: self.settled(self.items.len()), point: None, before: None }),
            None => (self.items.len(), self.leaf.clone()),
            Some(id) => {
                let index = (0..self.items.len())
                    .find(|&i| matches!(&self.items[i], Item::User { id: mine, follow_up: None, .. } if mine == id))
                    .ok_or("That message has not reached the agent, so there is nothing to fork from.")?;
                let point = read(index).cloned().flatten();
                if point.is_none() && Some(index) != first_message {
                    return Err(UNMARKED.into());
                }
                (turn_start(&point).unwrap_or(index), point)
            }
        };
        if running {
            // Where the turn under way began, once the agent has started on its message.
            if let Some(start) = turn_start(&self.leaf).filter(|&start| before >= start) {
                before = start;
                point = self.leaf.clone();
            }
        }
        let items = self.settled(before);
        if !items.iter().any(|item| matches!(item, Item::User { .. })) {
            return Err(if running && at.is_none() {
                "Its first turn is still under way, so there is nothing to fork yet."
            } else {
                "Nothing comes before this message, so there is nothing to fork."
            }
            .into());
        }
        if point.is_none() {
            return Err(UNMARKED.into());
        }
        let before = match self.items.get(before) {
            Some(Item::User { id, follow_up: None, .. }) => Some(id.clone()),
            _ => None,
        };
        Ok(Cut { items, point, before })
    }

    /// The first `count` items as a fork carries them: without messages the agent
    /// never read, and with nothing left running or waiting for an answer.
    fn settled(&self, count: usize) -> Vec<Item> {
        let mut items: Vec<Item> = self.items[..count]
            .iter()
            .filter(|item| !matches!(item, Item::User { follow_up: Some(_), .. }))
            .cloned()
            .collect();
        for item in &mut items {
            match item {
                Item::Approval { state, .. } if *state == ApprovalState::Pending => *state = ApprovalState::Expired,
                Item::Tool { state, .. } if *state == ToolState::Running => *state = ToolState::Error,
                _ => {}
            }
        }
        items
    }

    /// Settles the messages the agent has not read, once its turn is over. With `carry_on`,
    /// what starts the next turn comes back as (id, text), oldest first: everything that was
    /// sent now and never read, or else the one message that has been queued the longest.
    /// The rest of the queue waits for that turn to end. Otherwise they are all kept, marked
    /// as not sent, after everything else.
    ///
    /// A change of the team the agent has not read (`team::CHANGE`) starts no turn by itself: it
    /// goes along in front of the messages that do, or else is settled where it is, unread. The
    /// next turn's own words have the team in force.
    pub fn settle_follow_ups(&mut self, carry_on: bool) -> Vec<(String, String)> {
        if carry_on {
            let mut sent: Vec<(String, String)> = self
                .items
                .iter()
                .filter_map(|item| match item {
                    Item::User { id, text, follow_up: Some(FollowUp::Queued), .. } if !is_change(item) => Some((id.clone(), text.clone())),
                    _ => None,
                })
                .collect();
            if sent.is_empty() {
                for item in &mut self.items {
                    if is_change(item) {
                        continue;
                    }
                    if let Item::User { id, text, follow_up, .. } = item {
                        if *follow_up == Some(FollowUp::Held) {
                            // It is on its way to the agent from here on.
                            *follow_up = Some(FollowUp::Queued);
                            sent.push((id.clone(), text.clone()));
                            break;
                        }
                    }
                }
            }
            if !sent.is_empty() {
                let mut along: Vec<(String, String)> = self
                    .items
                    .iter()
                    .filter_map(|item| match item {
                        Item::User { id, text, follow_up: Some(FollowUp::Queued), .. } if is_change(item) => Some((id.clone(), text.clone())),
                        _ => None,
                    })
                    .collect();
                along.append(&mut sent);
                return along;
            }
            self.settle_changes();
            return Vec::new();
        }
        self.settle_changes();
        let (mut unread, rest): (Vec<Item>, Vec<Item>) = std::mem::take(&mut self.items)
            .into_iter()
            .partition(|item| matches!(item, Item::User { follow_up: Some(FollowUp::Queued | FollowUp::Held), .. }));
        for item in &mut unread {
            if let Item::User { follow_up, .. } = item {
                *follow_up = Some(FollowUp::NotSent);
            }
        }
        self.items = rest;
        self.items.append(&mut unread);
        Vec::new()
    }

    /// The changes of the team the agent never read, once nothing will take them to it: they stay
    /// where they are, as not sent. They are no message of the user's to send again or change.
    fn settle_changes(&mut self) {
        for item in &mut self.items {
            if is_change(item) {
                if let Item::User { follow_up: follow_up @ Some(FollowUp::Queued | FollowUp::Held), .. } = item {
                    *follow_up = Some(FollowUp::NotSent);
                }
            }
        }
    }

    /// Where a message that waits over the composer sits: one queued for the end of the turn,
    /// or one that was never sent. None for a message the agent has, or has been handed, and for
    /// a change of the team, which is not the user's message.
    fn waiting_at(&self, id: &str) -> Option<usize> {
        self.items.iter().position(|item| {
            matches!(item, Item::User { id: mine, follow_up: Some(FollowUp::Held | FollowUp::NotSent), .. } if mine == id) && !is_change(item)
        })
    }

    /// Whether the message `id` still waits, and so can be changed, sent or taken out.
    pub fn waits(&self, id: &str) -> bool {
        self.waiting_at(id).is_some()
    }

    /// Takes a waiting message out of the thread, and says where it stood.
    pub fn take_waiting(&mut self, id: &str) -> Option<usize> {
        let at = self.waiting_at(id)?;
        self.items.remove(at);
        Some(at)
    }

    /// A queued message was handed to the agent after all: it is no longer the user's to change.
    pub fn handed(&mut self, id: &str) {
        for item in &mut self.items {
            if let Item::User { id: mine, follow_up, .. } = item {
                if mine == id && *follow_up == Some(FollowUp::Held) {
                    *follow_up = Some(FollowUp::Queued);
                }
            }
        }
    }

    /// What the rows over the composer do to a message that waits: `waiting-drop` takes it
    /// out, `waiting-hold` keeps it from being sent while the user changes it, and
    /// `waiting-free` lets it wait for the end of the turn again.
    pub fn waiting_do(&mut self, what: &str, id: &str) -> Result<(), String> {
        let at = self.waiting_at(id).ok_or(GONE_TO_THE_AGENT)?;
        let busy = matches!(self.status, Status::Working | Status::Waiting);
        match what {
            "waiting-drop" => {
                self.items.remove(at);
            }
            "waiting-hold" | "waiting-free" => {
                if let Item::User { follow_up, .. } = &mut self.items[at] {
                    // With no turn under way there is no end of one to wait for: it stays not sent.
                    *follow_up = Some(if what == "waiting-free" && busy { FollowUp::Held } else { FollowUp::NotSent });
                }
            }
            _ => return Err("Ruddy does not know that.".into()),
        }
        Ok(())
    }
}

/// A thread without its items, for lists.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadSummary {
    pub id: String,
    pub project_id: String,
    pub title: String,
    pub agent: String,
    pub parent_id: Option<String>,
    pub parent_title: Option<String>,
    /// The parent's message this fork was cut before, for the note on that message.
    pub forked_at: Option<String>,
    pub created_at: u64,
    pub last_active_at: u64,
    /// When the user last sent a message in this thread, from the window or phone.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_prompt_at: Option<u64>,
    pub status: Status,
    /// Last thing said in the thread, for the list.
    pub preview: String,
    #[serde(flatten)]
    pub marks: crate::threads::Marks,
    /// The agent has said what its session is called: its id can be copied.
    pub session: bool,
    /// The agent's own command can carry it on in Terminal.
    pub terminal: bool,
    /// Ruddy leads it.
    pub ruddy: bool,
    /// Ruddy asked for it from another thread: that thread, and the name it goes by there.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub asked: Option<AskedSummary>,
    /// The model it ran on last.
    pub model: Option<String>,
    /// Of a thread Ruddy asked for: the step it is on, the approval it waits on, when its turn
    /// began and how long its last one took, and the pictures of its last turn's steps.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub now: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wants: Option<Wants>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub since: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub took: Option<u64>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub shots: Vec<Picture>,
    /// How many of the things its agent left running in the background still run.
    #[serde(skip_serializing_if = "is_zero")]
    pub background: usize,
    /// Its last message came from the user's phone.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub phone: bool,
    /// The stop it stands at, for Resume to go on from.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stopped: Option<Halt>,
}

fn is_zero(count: &usize) -> bool {
    *count == 0
}

/// Why a thread exists, when Ruddy asked for it.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AskedSummary {
    pub by: String,
    pub name: String,
    pub brief: String,
    /// How its last request was answered.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last: Option<crate::team::Answered>,
    /// The model, level and mode it was started with: its own box starts from them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub options: Option<RunOptions>,
    /// Its step was stopped to start again on other options: it is at work, not done.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub restarting: bool,
    /// Who stopped its last turn, if anyone did: `user`, or `ruddy` for the thread that asked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stopped: Option<String>,
}

/// An approval a thread waits on, or a question it asked in passing, enough of it to answer from
/// the thread that asked.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Wants {
    pub id: String,
    pub title: String,
    pub detail: String,
    pub can_always: bool,
    /// The app on the computer it asks to use, by name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub app: Option<String>,
    /// Where it stands when Ruddy may answer it: `ruddy` while it is with Ruddy, `left`
    /// once Ruddy has left it to the user. Left out, the user is the one to answer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub with: Option<&'static str>,
    /// Not a step to allow: questions, answered by picking.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ask: Option<Ask>,
    /// The questions were asked in passing: the thread waits on nothing, and a message to it is
    /// the answer. `id` is then the message that asks. Of a thread that is done, only while they are
    /// with Ruddy (`team.rs` `still_asks`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub async_ask: bool,
}

pub fn summarize(thread: &Thread, all: &[Thread]) -> ThreadSummary {
    // A queued message can move in the transcript when it is read. Use when it was sent.
    let last_prompt_at = thread
        .items
        .iter()
        .skip(thread.carried)
        .filter_map(|item| match item {
            Item::User { at, by, .. } if matches!(by.as_deref(), None | Some("phone")) => Some(*at),
            _ => None,
        })
        .max();
    let preview = thread
        .items
        .iter()
        .rev()
        .find_map(|item| match item {
            Item::Text { text, .. } => Some(text.clone()),
            // A change of the team is Ruddy's words to the agent: the thread is not about it.
            Item::User { .. } if is_change(item) || is_resume(item) => None,
            Item::User { text, attachments, .. } if text.is_empty() => {
                Some(attachments.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(", "))
            }
            Item::User { text, .. } => Some(text.clone()),
            Item::Notice { text, .. } => Some(text.clone()),
            _ => None,
        })
        .unwrap_or_default();
    let preview: String = preview.split_whitespace().collect::<Vec<_>>().join(" ");
    // What the thread that asked shows of this one. Other threads carry none of it.
    let (now, wants, shots) = match &thread.asked {
        None => (None, None, Vec::new()),
        Some(_) => {
            // The request that has waited longest: the one Ruddy is told of, where it may answer.
            let lead = thread.asked.as_ref().and_then(|asked| all.iter().find(|t| t.id == asked.by));
            let standing = crate::team::standing(thread, lead);
            let with = |id: &str| standing.as_ref().filter(|(told, _)| told == id).map(|(_, with)| *with);
            let waits = thread.items.iter().find_map(|item| match item {
                Item::Approval { id, title, detail, can_always, app, ask, state: ApprovalState::Pending, .. } => Some(Wants {
                    id: id.clone(),
                    title: title.clone(),
                    detail: detail.clone(),
                    can_always: *can_always,
                    app: app.clone(),
                    with: with(id),
                    ask: ask.clone(),
                    async_ask: false,
                }),
                _ => None,
            });
            // It waits on nothing: every question asked in passing that is still open, as one. Once it is
            // done they are left out unless they are with Ruddy: nobody else is asked for an answer then.
            let wants = waits.or_else(|| {
                let open = crate::team::open_asks(thread);
                let (id, _) = *open.last()?;
                let with = with(id);
                if !crate::team::still_asks(thread, with) {
                    return None;
                }
                let ask = crate::team::as_one(&open);
                Some(Wants {
                    id: id.to_string(),
                    title: format!("{} asks", crate::team::name_of(&thread.agent)),
                    detail: ask.questions.iter().map(|q| q.question.as_str()).collect::<Vec<_>>().join("\n"),
                    can_always: false,
                    app: None,
                    with,
                    ask: Some(ask),
                    async_ask: true,
                })
            });
            let from = thread.items.iter().rposition(|item| matches!(item, Item::User { follow_up: None, .. })).map_or(0, |at| at + 1);
            let mut shots: Vec<Picture> = thread.items[from..]
                .iter()
                .flat_map(|item| match item {
                    Item::Tool { pictures, .. } => pictures.clone(),
                    _ => Vec::new(),
                })
                .collect();
            if shots.len() > 6 {
                shots.drain(..shots.len() - 6);
            }
            (crate::team::step_now(thread), wants, shots)
        }
    };
    ThreadSummary {
        id: thread.id.clone(),
        project_id: thread.project_id.clone(),
        title: thread.title.clone(),
        agent: thread.agent.clone(),
        parent_id: thread.parent_id.clone(),
        parent_title: thread
            .parent_id
            .as_ref()
            .and_then(|pid| all.iter().find(|t| &t.id == pid))
            .map(|t| t.title.clone()),
        forked_at: thread.forked_at.clone(),
        created_at: thread.created_at,
        last_active_at: thread.last_active_at,
        last_prompt_at,
        status: thread.status,
        preview: preview.chars().take(160).collect(),
        marks: thread.marks.clone(),
        session: thread.session_id.is_some(),
        terminal: crate::threads::in_terminal(thread),
        ruddy: thread.team.is_some(),
        asked: thread.asked.as_ref().map(|asked| AskedSummary {
            by: asked.by.clone(),
            name: asked.name.clone(),
            brief: asked.brief.clone(),
            last: asked.last.clone(),
            options: Some(asked.options.clone()).filter(|options| *options != RunOptions::default()),
            restarting: asked.restart.is_some(),
            stopped: asked.stopped.clone(),
        }),
        model: thread.model.clone(),
        now,
        wants,
        since: thread.asked.as_ref().map(|asked| asked.since),
        took: thread.asked.as_ref().and_then(|asked| asked.took),
        shots,
        background: thread.background_running(),
        phone: thread.items.iter().rev().find_map(|item| match item {
            Item::User { .. } if is_change(item) => None,
            Item::User { by, .. } => Some(by.as_deref() == Some("phone")),
            _ => None,
        }) == Some(true),
        stopped: thread.halted(),
    }
}

/// Payload of the `ruddy:thread` event.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadEvent {
    pub summary: ThreadSummary,
    pub thread: Thread,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sidebar_recency_uses_messages_from_the_user() {
        let prompt = |id: &str, at: u64, by: Option<&str>| {
            serde_json::from_value::<Item>(serde_json::json!({
                "kind": "user", "id": id, "at": at, "text": id, "by": by,
            }))
            .unwrap()
        };
        let mut thread = thread(vec![
            prompt("copied from a parent", 10, None),
            prompt("worker brief", 20, Some("ruddy")),
            prompt("team report", 50, Some("team")),
            prompt("loop", 60, Some("loop")),
        ]);
        thread.carried = 1;
        thread.last_active_at = 70;
        assert_eq!(summarize(&thread, &[]).last_prompt_at, None);

        thread.items.push(prompt("desktop message", 40, None));
        assert_eq!(summarize(&thread, &[]).last_prompt_at, Some(40));

        thread.items.push(prompt("phone message", 45, Some("phone")));
        thread.items.push(prompt("earlier queued message", 30, None));
        assert_eq!(summarize(&thread, &[]).last_prompt_at, Some(45));
    }

    fn user(id: &str, follow_up: Option<FollowUp>) -> Item {
        Item::User {
            id: id.into(),
            at: 0,
            text: format!("text {id}"),
            attachments: Vec::new(),
            follow_up,
            steered: false,
            after: None,
            turn_id: None,
            lead: None,
            by: None,
            device: None,
            about: Vec::new(),
            team_note: Vec::new(),
            team_shown: Vec::new(),
        }
    }

    /// A thread at work since 1000: a message, a step that ended and one that began at 4000.
    fn on_a_step() -> Thread {
        let step = |id: &str, at: u64, summary: &str, state: &str| {
            serde_json::from_value::<Item>(serde_json::json!({ "kind": "tool", "id": id, "at": at, "name": "Bash", "summary": summary, "state": state })).unwrap()
        };
        let mut thread = thread(vec![user("a", None), step("one", 2000, "Read notes.txt", "ok"), step("two", 4000, "Ran npm test", "running")]);
        if let Item::User { at, .. } = &mut thread.items[0] {
            *at = 1000;
        }
        thread.status = Status::Working;
        thread
    }

    /// Ends the thread's turn at `at`, as a runner does once its agent has stopped.
    fn stopped_at(thread: &mut Thread, at: u64, step: ToolState) {
        if let Some(Item::Tool { state, .. }) = thread.items.last_mut() {
            *state = step;
        }
        thread.status = Status::Idle;
        thread.items.push(Item::Notice { id: "n".into(), at, text: STOPPED.into(), halt: None });
        thread.stop_over();
    }

    #[test]
    fn a_stop_says_which_step_it_cut_off_and_for_how_long() {
        let mut thread = on_a_step();
        thread.stop_asked();
        assert_eq!(thread.marks.stopping, Some(Stopping { step: Some("two".into()), forced: false }));
        assert_eq!(thread.halted(), None, "its agent is still ending its turn");
        // Kept up with every change: nothing is said before the turn is over.
        thread.stop_over();
        assert!(thread.marks.stopping.is_some());
        stopped_at(&mut thread, 9000, ToolState::Error);
        let halt = Halt { step: Some("two".into()), during: Some("Ran npm test".into()), ms: 5000, forced: false, resumed: false };
        assert_eq!((thread.halted(), thread.marks.stopping.clone()), (Some(halt.clone()), None));
        assert_eq!(summarize(&thread, &[]).stopped, Some(halt.clone()));
        // A message kept back as not sent is not what the thread stands at.
        thread.items.push(user("late", Some(FollowUp::NotSent)));
        assert_eq!(thread.halted(), Some(halt));
        // Going on, it stands there no more, and the notice remembers that it did.
        thread.goes_on();
        thread.items.push(user("b", None));
        thread.status = Status::Working;
        assert_eq!(thread.halted(), None);
        assert!(thread.items.iter().any(|item| matches!(item, Item::Notice { halt: Some(halt), .. } if halt.resumed)));
    }

    #[test]
    fn a_stop_pressed_twice_is_forced_and_one_between_steps_counts_the_turn() {
        let mut thread = on_a_step();
        thread.stop_asked();
        thread.stop_asked();
        // The step came to its own end meanwhile: it was not cut off, so the turn is what was.
        stopped_at(&mut thread, 9000, ToolState::Ok);
        assert_eq!(thread.halted(), Some(Halt { step: None, during: None, ms: 8000, forced: true, resumed: false }));

        // Stop on a thread that is not at work marks nothing.
        thread.stop_asked();
        assert_eq!(thread.marks.stopping, None);
        // One from before Ruddy kept what a stop cut off can go on all the same.
        let mut old = on_a_step();
        old.status = Status::Idle;
        old.notice(STOPPED);
        assert_eq!(old.halted(), Some(Halt::default()));
        // A turn that failed is no stop.
        old.status = Status::Failed;
        assert_eq!(old.halted(), None);
    }

    /// A message the agent read, in the turn that began where its record stood at `after`.
    fn asked(id: &str, after: Option<&str>) -> Item {
        Item::User {
            id: id.into(),
            at: 0,
            text: format!("text {id}"),
            attachments: Vec::new(),
            follow_up: None,
            steered: false,
            after: after.map(str::to_string),
            turn_id: None,
            lead: None,
            by: None,
            device: None,
            about: Vec::new(),
            team_note: Vec::new(),
            team_shown: Vec::new(),
        }
    }

    fn text(id: &str) -> Item {
        Item::Text { id: id.into(), at: 0, text: id.into(), ask: None }
    }

    fn thread(items: Vec<Item>) -> Thread {
        Thread {
            id: "t".into(),
            project_id: "p".into(),
            title: "t".into(),
            agent: "claude".into(),
            session_id: None,
            model: None,
            parent_id: None,
            forked_at: None,
            carried: 0,
            leaf: None,
            created_at: 0,
            last_active_at: 0,
            status: Status::Working,
            items,
            repeat: None,
            goal: None,
            tokens: None,
            marks: Default::default(),
            phone: None,
            compacting: None,
            team: None,
            asked: None,
        }
    }

    /// The ids of what a cut takes along, and where the agent's copy stops.
    fn taken(cut: &Cut) -> (Vec<String>, Option<&str>) {
        let ids = order(&thread(cut.items.clone()));
        (ids, cut.point.as_deref())
    }

    /// Three finished turns: a, then b with a follow-up it took (b2), then c.
    fn three_turns() -> Thread {
        let mut t = thread(vec![
            asked("a", None),
            text("1"),
            asked("b", Some("p1")),
            text("2"),
            asked("b2", Some("p1")),
            text("3"),
            asked("c", Some("p2")),
            text("4"),
        ]);
        t.status = Status::Idle;
        t.leaf = Some("p3".into());
        t
    }

    #[test]
    fn a_fork_of_an_idle_thread_takes_everything() {
        let cut = three_turns().cut(None, false).unwrap();
        assert_eq!(taken(&cut), (vec!["a", "1", "b", "2", "b2", "3", "c", "4"].into_iter().map(String::from).collect(), None));
    }

    #[test]
    fn a_fork_from_a_message_takes_what_came_before_its_turn() {
        let t = three_turns();
        let ids = |list: &[&str]| list.iter().map(|id| id.to_string()).collect::<Vec<_>>();
        assert_eq!(taken(&t.cut(Some("c"), false).unwrap()), (ids(&["a", "1", "b", "2", "b2", "3"]), Some("p2")));
        assert_eq!(taken(&t.cut(Some("b"), false).unwrap()), (ids(&["a", "1"]), Some("p1")));
        // A follow-up the agent took into a turn is cut where that turn began.
        assert_eq!(taken(&t.cut(Some("b2"), false).unwrap()), (ids(&["a", "1"]), Some("p1")));
        // Nothing comes before the first message, and a step is not a message.
        assert!(t.cut(Some("a"), false).unwrap_err().contains("Nothing comes before"));
        assert!(t.cut(Some("1"), false).is_err());
    }

    #[test]
    fn a_fork_never_cuts_into_a_turn_under_way() {
        let mut t = three_turns();
        // A fourth turn is under way, with a follow-up the agent has not read yet.
        t.items.extend([asked("d", Some("p3")), text("5"), user("e", Some(FollowUp::Queued))]);
        t.items.push(Item::Tool {
            id: "step".into(),
            at: 0,
            name: "Bash".into(),
            summary: "Ran sleep 5".into(),
            state: ToolState::Running,
            pictures: Vec::new(),
            sent_files: None,
            page: None,
            app: None,
            run: None,
            marks: None,
        });
        t.status = Status::Working;
        let whole = t.cut(None, true).unwrap();
        assert_eq!((taken(&whole).1, whole.before.as_deref()), (Some("p3"), Some("d")));
        assert_eq!(order(&thread(whole.items)), ["a", "1", "b", "2", "b2", "3", "c", "4"]);
        // From the message that began it, or one the agent has not read: the same cut, or none.
        assert_eq!(taken(&t.cut(Some("d"), true).unwrap()), taken(&t.cut(None, true).unwrap()));
        assert!(t.cut(Some("e"), true).unwrap_err().contains("has not reached the agent"));
        // An earlier message is cut as ever.
        assert_eq!(taken(&t.cut(Some("c"), true).unwrap()).1, Some("p2"));

        // A thread on its first turn has nothing to give yet.
        let mut first = thread(vec![asked("a", None), text("1")]);
        first.status = Status::Working;
        assert!(first.cut(None, true).unwrap_err().contains("first turn is still under way"));
    }

    #[test]
    fn a_fork_leaves_nothing_waiting_and_drops_what_the_agent_never_read() {
        let mut t = three_turns();
        t.items.push(Item::Approval {
            id: "plan".into(),
            at: 0,
            tool: "Plan".into(),
            title: "Codex has a plan".into(),
            detail: String::new(),
            can_always: false,
            plan: true,
            always_label: None,
            always_note: None,
            note: None,
            app: None,
            ask: None,
            state: ApprovalState::Pending,
        });
        t.items.push(user("late", Some(FollowUp::NotSent)));
        let cut = t.cut(None, false).unwrap();
        assert!(matches!(cut.items.last(), Some(Item::Approval { state: ApprovalState::Expired, .. })), "{cut:#?}");
        assert!(!cut.items.iter().any(|item| matches!(item, Item::User { id, .. } if id == "late")));
    }

    #[test]
    fn a_message_from_before_ruddy_noted_its_place_cannot_be_forked_from() {
        let mut t = thread(vec![asked("a", None), text("1"), asked("b", None), text("2")]);
        t.status = Status::Idle;
        assert!(t.cut(Some("b"), false).unwrap_err().contains("no note of where this sits"));
        // The whole thread still can.
        assert_eq!(t.cut(None, false).unwrap().items.len(), 4);
    }

    #[test]
    fn a_follow_up_the_agent_reads_joins_the_turn_it_was_read_in() {
        let mut t = thread(vec![asked("a", None), user("b", Some(FollowUp::Queued)), text("1")]);
        t.leaf = Some("p1".into());
        t.mark_read("b");
        assert!(matches!(t.items.last(), Some(Item::User { after: Some(point), follow_up: None, .. }) if point == "p1"));
    }

    /// The items in order: `?` marks a queued follow-up, `!` one that was not sent.
    fn order(thread: &Thread) -> Vec<String> {
        thread
            .items
            .iter()
            .map(|item| match item {
                Item::User { id, follow_up: Some(FollowUp::Queued | FollowUp::Held), .. } => format!("{id}?"),
                Item::User { id, follow_up: Some(FollowUp::NotSent), .. } => format!("{id}!"),
                Item::User { id, .. }
                | Item::Text { id, .. }
                | Item::Thought { id, .. }
                | Item::Tool { id, .. }
                | Item::Approval { id, .. }
                | Item::Notice { id, .. }
                | Item::Asked { id, .. }
                | Item::Background { id, .. }
                | Item::Woke { id, .. }
                | Item::Checklist { id, .. } => id.clone(),
            })
            .collect()
    }

    #[test]
    fn words_saved_before_questions_in_passing_still_load_and_are_saved_the_same() {
        let saved = serde_json::json!({ "kind": "text", "id": "a", "at": 1, "text": "Done." });
        let item: Item = serde_json::from_value(saved.clone()).unwrap();
        assert!(matches!(&item, Item::Text { ask: None, .. }));
        assert_eq!(serde_json::to_value(&item).unwrap(), saved);

        let asks = serde_json::json!({ "kind": "text", "id": "b", "at": 2, "text": "Which color?\n- Red", "ask": {
            "questions": [{ "question": "Which color?", "header": "", "multiSelect": false, "options": [{ "label": "Red", "description": "" }] }],
        } });
        let item: Item = serde_json::from_value(asks.clone()).unwrap();
        assert!(matches!(&item, Item::Text { ask: Some(ask), .. } if ask.questions[0].options[0].label == "Red"));
        assert_eq!(serde_json::to_value(&item).unwrap(), asks);
    }

    #[test]
    fn a_step_saved_before_pages_existed_still_loads() {
        let saved = r#"{"kind":"tool","id":"toolu_1","at":1,"name":"Artifact","summary":"Used Artifact","state":"ok"}"#;
        let Item::Tool { page, pictures, .. } = serde_json::from_str::<Item>(saved).unwrap() else {
            panic!("a tool step");
        };
        assert!(page.is_none() && pictures.is_empty());

        let step = Item::Tool {
            id: "toolu_2".into(),
            at: 2,
            name: "Artifact".into(),
            summary: "Published Notes".into(),
            state: ToolState::Ok,
            pictures: Vec::new(),
            sent_files: None,
            page: Some(Page::Artifact { url: "https://claude.ai/artifact/x".into(), title: Some("Notes".into()), version: Some(3) }),
            app: None,
            run: None,
            marks: None,
        };
        let text = serde_json::to_string(&step).unwrap();
        assert!(text.contains(r#""page":{"kind":"artifact","url":"https://claude.ai/artifact/x","title":"Notes","version":3}"#), "{text}");
    }

    #[test]
    fn a_follow_up_moves_to_where_the_agent_read_it() {
        let mut t = thread(vec![user("a", None), text("1"), user("b", Some(FollowUp::Queued)), text("2")]);
        t.mark_read("b");
        assert_eq!(order(&t), ["a", "1", "2", "b"]);
        // Starting on a message that was never queued changes nothing.
        t.mark_read("a");
        assert_eq!(order(&t), ["a", "1", "2", "b"]);
    }

    #[test]
    fn unread_follow_ups_carry_on_or_are_kept_as_not_sent() {
        let items = vec![
            user("a", None),
            user("b", Some(FollowUp::Queued)),
            text("1"),
            user("c", Some(FollowUp::Queued)),
            Item::Notice { id: "n".into(), at: 0, text: "Stopped.".into(), halt: None },
        ];
        let mut carried = thread(items.clone());
        let next = carried.settle_follow_ups(true);
        assert_eq!(next, [("b".to_string(), "text b".to_string()), ("c".to_string(), "text c".to_string())]);
        assert_eq!(order(&carried), ["a", "b?", "1", "c?", "n"]);

        let mut dropped = thread(items);
        assert!(dropped.settle_follow_ups(false).is_empty());
        assert_eq!(order(&dropped), ["a", "1", "n", "b!", "c!"]);
    }

    #[test]
    fn a_message_held_for_the_turn_to_end_is_settled_like_a_queued_one() {
        let items = vec![user("a", None), user("b", Some(FollowUp::Held)), text("1")];
        let mut carried = thread(items.clone());
        assert_eq!(carried.settle_follow_ups(true), [("b".to_string(), "text b".to_string())]);
        carried.mark_read("b");
        assert_eq!(order(&carried), ["a", "1", "b"]);
        let mut dropped = thread(items);
        dropped.settle_follow_ups(false);
        assert_eq!(order(&dropped), ["a", "1", "b!"]);
        assert_eq!(serde_json::to_value(user("b", Some(FollowUp::Held))).unwrap()["followUp"], "held");
    }

    #[test]
    fn queued_messages_start_a_turn_each_and_what_was_sent_now_goes_first() {
        let held = |item: &Item| matches!(item, Item::User { follow_up: Some(FollowUp::Held), .. });
        let sent = |item: &Item| matches!(item, Item::User { follow_up: Some(FollowUp::Queued), .. });
        let mut t = thread(vec![user("a", None), user("b", Some(FollowUp::Held)), text("1"), user("c", Some(FollowUp::Held))]);
        // The oldest queued message starts the next turn. The other waits for that turn to end.
        assert_eq!(t.settle_follow_ups(true), [("b".to_string(), "text b".to_string())]);
        assert!(sent(&t.items[1]) && held(&t.items[3]), "{:?}", order(&t));
        t.mark_read("b");
        assert_eq!(t.settle_follow_ups(true), [("c".to_string(), "text c".to_string())]);
        t.mark_read("c");
        assert!(t.settle_follow_ups(true).is_empty());

        // What was sent now and never read goes before anything queued, all of it together.
        let mut t = thread(vec![
            user("a", None),
            user("b", Some(FollowUp::Held)),
            user("c", Some(FollowUp::Queued)),
            user("d", Some(FollowUp::Queued)),
        ]);
        assert_eq!(t.settle_follow_ups(true), [("c".to_string(), "text c".to_string()), ("d".to_string(), "text d".to_string())]);
        assert!(held(&t.items[1]));
    }

    /// A change of the team the user made while the agent worked (`team::CHANGE`).
    fn change(id: &str) -> Item {
        let mut item = user(id, Some(FollowUp::Queued));
        if let Item::User { by, .. } = &mut item {
            *by = Some(crate::team::CHANGE.into());
        }
        item
    }

    /// A change of the team starts no turn by itself. Unread when the turn ends, it goes along in
    /// front of a message that starts the next one, or is settled where it is, never offered again
    /// as a message of the user's.
    #[test]
    fn an_unread_change_of_the_team_starts_no_turn_and_goes_along_with_one_that_does() {
        let state = |t: &Thread, id: &str| {
            t.items.iter().find_map(|item| match item {
                Item::User { id: mine, follow_up, .. } if mine == id => Some(*follow_up),
                _ => None,
            })
        };
        // Alone, it starts nothing: it stays where it is, not sent, and waits over no composer.
        let mut alone = thread(vec![user("a", None), change("x"), text("1")]);
        assert!(alone.settle_follow_ups(true).is_empty());
        assert_eq!(state(&alone, "x"), Some(Some(FollowUp::NotSent)));
        assert_eq!(order(&alone), ["a", "x!", "1"]);
        assert!(!alone.waits("x") && alone.waiting_do("waiting-drop", "x").is_err(), "it is not the user's message to change or send");

        // With a message sent now and never read, it goes along first.
        let mut along = thread(vec![user("a", None), change("x"), text("1"), user("b", Some(FollowUp::Queued))]);
        assert_eq!(along.settle_follow_ups(true), [("x".to_string(), "text x".to_string()), ("b".to_string(), "text b".to_string())]);

        // With a queued one, the same: the queued one starts the turn, and it goes in front.
        let mut queued = thread(vec![user("a", None), change("x"), user("q", Some(FollowUp::Held)), text("1")]);
        assert_eq!(queued.settle_follow_ups(true), [("x".to_string(), "text x".to_string()), ("q".to_string(), "text q".to_string())]);
        assert_eq!(state(&queued, "q"), Some(Some(FollowUp::Queued)));

        // A turn that ended badly: the user's messages are kept as not sent, after everything;
        // the change is settled where it is.
        let mut failed = thread(vec![user("a", None), change("x"), user("b", Some(FollowUp::Queued)), text("1")]);
        assert!(failed.settle_follow_ups(false).is_empty());
        assert_eq!(order(&failed), ["a", "x!", "1", "b!"]);
        assert!(failed.waits("b") && !failed.waits("x"));

        // Not the user's words: no preview, no phone mark, no prompt time.
        let mut shown = thread(vec![user("a", None), text("Done."), change("x")]);
        if let Item::User { at, .. } = &mut shown.items[2] {
            *at = 99;
        }
        let summary = summarize(&shown, &[]);
        assert_eq!((summary.preview.as_str(), summary.phone, summary.last_prompt_at), ("Done.", false, Some(0)));
    }

    #[test]
    fn a_waiting_message_is_taken_out_held_back_and_let_go() {
        let state = |t: &Thread, at: usize| match &t.items[at] {
            Item::User { follow_up, .. } => *follow_up,
            _ => None,
        };
        let mut t = thread(vec![
            user("a", None),
            user("b", Some(FollowUp::Held)),
            user("c", Some(FollowUp::Queued)),
            user("d", Some(FollowUp::NotSent)),
        ]);
        t.status = Status::Working;
        // What the agent has, or has been handed, is no longer the user's to change.
        assert_eq!(t.waiting_do("waiting-drop", "a"), Err(GONE_TO_THE_AGENT.to_string()));
        assert_eq!(t.waiting_do("waiting-drop", "c"), Err(GONE_TO_THE_AGENT.to_string()));
        assert!(t.waiting_do("waiting-sing", "b").is_err());
        assert!(t.waits("b") && t.waits("d") && !t.waits("c") && !t.waits("a"));
        // Held back while it is changed, it is not sent when the turn ends.
        t.waiting_do("waiting-hold", "b").unwrap();
        assert_eq!(state(&t, 1), Some(FollowUp::NotSent));
        assert!(t.settle_follow_ups(true).len() == 1 && state(&t, 1) == Some(FollowUp::NotSent), "only what was sent now goes");
        t.waiting_do("waiting-free", "b").unwrap();
        assert_eq!(state(&t, 1), Some(FollowUp::Held));
        // Handed to the agent after all, it is the agent's.
        t.handed("b");
        assert_eq!(state(&t, 1), Some(FollowUp::Queued));
        // With no turn under way there is no end of one to wait for.
        t.status = Status::Idle;
        t.waiting_do("waiting-free", "d").unwrap();
        assert_eq!(state(&t, 3), Some(FollowUp::NotSent));
        assert_eq!(t.take_waiting("d"), Some(3));
        assert_eq!(t.take_waiting("d"), None);
        assert_eq!(order(&t), ["a", "b?", "c?"]);
    }

    #[test]
    fn a_message_saved_with_where_ruddy_sent_it_still_loads() {
        let saved = r#"{"kind":"user","id":"a","at":1,"text":"hi","route":{"action":"resume","target":"t","targetTitle":"T","reason":"sent 2 min after the last message","by":"rule"},"movedTo":"Other"}"#;
        let item = serde_json::from_str::<Item>(saved).unwrap();
        let Item::User { text, follow_up, .. } = &item else {
            panic!("a message");
        };
        assert_eq!((text.as_str(), *follow_up), ("hi", None));
        let again = serde_json::to_value(&item).unwrap();
        assert!(again.get("route").is_none() && again.get("movedTo").is_none(), "{again}");
    }

    #[test]
    fn a_plain_message_is_saved_as_before() {
        let saved = serde_json::to_value(user("a", None)).unwrap();
        assert!(saved.get("followUp").is_none());
        let queued = serde_json::to_value(user("b", Some(FollowUp::Queued))).unwrap();
        assert_eq!(queued["followUp"], "queued");
    }
}
