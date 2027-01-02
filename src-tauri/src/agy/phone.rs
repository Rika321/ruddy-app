//! Turns made on the phone, or in a terminal, brought into Ruddy's threads.
//!
//! `agy remote-control` (`crate::phone`) lets a phone work in the conversations on this computer,
//! those of Ruddy's threads among them. A run of Ruddy's is a process apart from it (`agy acp`),
//! so nothing is followed live: whole turns hand over. Two processes at work in one conversation
//! would write over each other, so Ruddy sends nothing into one that is open elsewhere.
//!
//! - A conversation open on the phone (since agy 1.5.30) or in a terminal is locked, and `agy
//!   conversations list` has it as `active`. `agy acp` takes no such lock.
//! - Antigravity keeps each conversation in a file of its own. One written since Ruddy last had
//!   the thread is read back with ACP's `session/load`, which changes nothing in it.
//! - What is read back has every message in order, with what the agent did after it, but no id and
//!   no time of any. Which ones are Ruddy's is told by their words (`known`).
//!
//! Checked against agy 1.6.4.

use super::side::whole_id;
use super::{bin_in, has_run, hello, worked_out, Opening, Run, Settings, Turn, CARRY_OUT, ID, NAME};
use crate::model::{is_resume, new_id, now_ms, ApprovalState, FollowUp, Item, Project, RunOptions, Status, Thread, ToolState};
use crate::side::Process;
use crate::{agents, find, sys, update_thread, AppState};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, LazyLock, Mutex};
use std::thread;
use std::time::{Duration, Instant, UNIX_EPOCH};
use tauri::{AppHandle, Manager, Runtime};

/// The line above turns made elsewhere.
const AWAY: &str = "While Ruddy was away";
/// What a message from elsewhere came from: Antigravity does not say which device.
const DEVICE: &str = NAME;
/// A picture in a message from elsewhere, in words.
const PICTURE: &str = "[picture]";
/// What a thread says when its conversation is open elsewhere.
const OPEN_ELSEWHERE: &str =
    "This conversation is open on your phone or in another Antigravity. Close it there and send again, or turn Antigravity off in Settings › Phone.";

/// How long `agy conversations list` may take: it takes about 0.2 s.
const LISTS_WITHIN: Duration = Duration::from_secs(8);
/// How long a conversation may take to be read back: 1 to 4 s, most of it Antigravity starting its
/// MCP servers. A message waits for it no longer than the second.
const READS_WITHIN: Duration = Duration::from_secs(45);
const READS_BEFORE_SENDING: Duration = Duration::from_secs(20);
/// How often a wait looks whether it is still wanted.
const TICK: Duration = Duration::from_millis(100);
/// How long (ms) a conversation open elsewhere must have been left alone before its last turn is
/// taken to be over.
const QUIET: u64 = 60_000;
/// How long the watcher leaves a conversation it got nothing from, the first time. Then twice as
/// long each time, up to 64 times this.
const LEAVES_FOR: Duration = Duration::from_secs(30);

/// Held while an idle thread's conversation is read back: one at a time, as each starts Antigravity
/// and its MCP servers.
static READING: Mutex<()> = Mutex::new(());

/// The conversations the watcher got nothing from, though they had been written: how many times in
/// a row, and until when it leaves them.
static LEFT: LazyLock<Mutex<HashMap<String, (u32, Instant)>>> = LazyLock::new(Default::default);

/// Whether the phone is on for Antigravity. It is one setting for all of Ruddy, so a test turns it
/// on for its own folder.
fn on(cwd: &str) -> bool {
    #[cfg(test)]
    if tests::ON.lock().unwrap().contains(cwd) {
        return true;
    }
    let _ = cwd;
    crate::phone::agy_on()
}

/// Whether the conversation is open in another Antigravity, where Ruddy must not write in it.
pub(super) fn session_busy(bin: &Path, session: &str) -> Result<bool, String> {
    let mut command = sys::command(bin);
    command.args(["conversations", "list", "--limit", "0"]).env("PATH", agents::child_path());
    let (ended, said) = find::run(&mut command, LISTS_WITHIN, 8 * 1024 * 1024)?;
    if !ended.success() {
        return Err("Antigravity did not list its conversations".into());
    }
    open_in(&String::from_utf8_lossy(&said), session)
}

/// The same by what `agy conversations list` printed, a row for each:
/// `ID  5.8 MB  2026-12-25 23:15  idle  Title`. One it does not have is open nowhere. A list with no
/// row Ruddy can read is no answer.
fn open_in(list: &str, session: &str) -> Result<bool, String> {
    let is_date = |word: &str| word.len() == 10 && word.split('-').map(|part| part.parse::<u16>().map_or(0, |_| part.len())).eq([4, 2, 2]);
    let rows: HashMap<&str, &str> = list
        .lines()
        .filter_map(|line| Some((line.split_whitespace().next()?, line.split_whitespace().skip_while(|word| !is_date(word)).nth(2)?)))
        .collect();
    match rows.get(session) {
        Some(status) => Ok(!status.eq_ignore_ascii_case("idle")),
        None if rows.is_empty() => Err("Ruddy could not read Antigravity’s list of conversations".into()),
        None => Ok(false),
    }
}

/// The folder Antigravity keeps its conversations in.
fn folder(cwd: &str) -> Option<PathBuf> {
    #[cfg(test)]
    if let Some(bin) = super::tests::bin_for(cwd) {
        return Some(bin.with_file_name("conversations"));
    }
    let _ = cwd;
    Some(PathBuf::from(sys::home_var()?).join(".gemini").join("antigravity-cli").join("conversations"))
}

/// A thread's conversation: where it is, and how far Ruddy has it.
struct Place {
    thread: String,
    session: String,
    cwd: String,
    /// When it was last written, as of what is in the thread (ms). 0 where Ruddy has not noted it.
    seen: u64,
    /// When the thread was last active.
    active: u64,
}

impl Place {
    fn of(thread: &Thread, projects: &[Project]) -> Option<Self> {
        let session = thread.session_id.clone().filter(|_| thread.agent == ID)?;
        let cwd = projects.iter().find(|project| project.id == thread.project_id)?.path.clone();
        let seen = thread.phone.as_ref().map_or(0, |kept| kept.seen);
        Some(Self { thread: thread.id.clone(), session, cwd, seen, active: thread.last_active_at })
    }

    /// When Antigravity last wrote in it (ms): the date of its file, or of the journal beside that
    /// while it is open. A journal with nothing in it is only from being read. `None` where
    /// Antigravity keeps it some other way.
    fn written(&self) -> Option<u64> {
        let folder = folder(&self.cwd).filter(|_| whole_id(&self.session))?;
        let dated = |name: String| {
            let about = folder.join(name).metadata().ok().filter(|about| about.len() > 0)?;
            u64::try_from(about.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_millis()).ok()
        };
        dated(format!("{}.db", self.session)).max(dated(format!("{}.db-wal", self.session)))
    }

    /// Whether it was written since an idle thread was last up to date with it.
    fn behind(&self) -> bool {
        let since = if self.seen > 0 { self.seen } else { self.active };
        self.written().is_some_and(|written| written > since)
    }
}

/// Whether something can be put in the thread at its end: nothing is at work in it, or about to be.
fn idle(thread: &Thread) -> bool {
    matches!(thread.status, Status::Idle | Status::Failed) && !has_run(&thread.id)
}

fn place_of<R: Runtime>(app: &AppHandle<R>, thread_id: &str, wanted: impl Fn(&Thread) -> bool) -> Option<Place> {
    let state = app.state::<AppState>();
    let store = state.store.lock().unwrap();
    let thread = store.data.threads.iter().find(|thread| thread.id == thread_id).filter(|thread| wanted(thread))?;
    Place::of(thread, &store.data.projects)
}

/// What comes before a run that carries a conversation on, with the phone on. Nothing is sent into
/// one that is open elsewhere: the messages stay over the composer, and the reason is returned.
/// What was done elsewhere comes into the thread first. `wanted` says whether the run still is.
pub(super) fn before_sending<R: Runtime>(
    app: &AppHandle<R>,
    bin: &Path,
    cwd: &str,
    thread_id: &str,
    session: &str,
    pending: &[String],
    wanted: &dyn Fn() -> bool,
) -> Result<(), String> {
    if !on(cwd) {
        return Ok(());
    }
    // The thread's own time is that of the message by now. Without a note of how far Ruddy has the
    // conversation it counts as behind from here on, whether or not this run gets to read it.
    if place_of(app, thread_id, |_| true).is_some_and(|place| place.seen == 0) {
        update_thread(app, thread_id, true, |thread| thread.phone.get_or_insert_with(Default::default).seen = 1);
    }
    let free = || match session_busy(bin, session) {
        Ok(false) => Ok(()),
        Ok(true) => Err(OPEN_ELSEWHERE.to_string()),
        Err(why) => Err(format!(
            "Ruddy could not check whether this conversation is open on your phone: {why}. Send again, or turn Antigravity off in Settings › Phone."
        )),
    };
    let ready = free().and_then(|()| match catch_up_thread_before(app, thread_id, pending, wanted) {
        // Reading it back took a moment, in which it may have been opened.
        Ok(true) => free(),
        Ok(false) => Ok(()),
        // Antigravity has those turns all the same: only the thread goes without.
        Err(why) => {
            if wanted() {
                update_thread(app, thread_id, true, |thread| thread.notice(format!("What was done on your phone could not be shown: {why}")));
            }
            Ok(())
        }
    });
    if ready.is_err() {
        // As a message no run took: the end of this one keeps it as not sent (`settle_follow_ups`).
        update_thread(app, thread_id, false, |thread| {
            for item in &mut thread.items {
                if let Item::User { id, by: None, follow_up: follow_up @ None, .. } = item {
                    if pending.contains(id) {
                        *follow_up = Some(FollowUp::Queued);
                    }
                }
            }
        });
    }
    ready
}

/// Brings what was done elsewhere into a thread that is about to send the messages `pending`, and
/// puts it before them. Returns whether the conversation was read back.
pub(super) fn catch_up_thread_before<R: Runtime>(app: &AppHandle<R>, thread_id: &str, pending: &[String], wanted: &dyn Fn() -> bool) -> Result<bool, String> {
    let Some(place) = place_of(app, thread_id, |_| true) else { return Ok(false) };
    if place.written().is_some_and(|written| written <= place.seen) {
        return Ok(false);
    }
    read_into(app, &place, Some(pending), READS_BEFORE_SENDING, wanted).map(|_| true)
}

/// Brings what was done elsewhere into an idle thread. Returns whether there was any.
pub fn catch_up_thread<R: Runtime>(app: &AppHandle<R>, thread_id: &str) -> Result<bool, String> {
    catch_up(app, thread_id, true)
}

/// The same. Unless it was `asked` for, a turn that may still be going on elsewhere is left until
/// it is over.
fn catch_up<R: Runtime>(app: &AppHandle<R>, thread_id: &str, asked: bool) -> Result<bool, String> {
    let _alone = READING.lock().unwrap_or_else(|err| err.into_inner());
    // Looked up only now: the thread may have been brought up to date while this waited.
    let Some(place) = place_of(app, thread_id, idle).filter(|place| on(&place.cwd) && place.behind()) else { return Ok(false) };
    let fresh = place.written().is_some_and(|written| now_ms().saturating_sub(written) < QUIET);
    if !asked && fresh && session_busy(&bin_in(&place.cwd)?, &place.session).unwrap_or(true) {
        return Ok(false);
    }
    let found = read_into(app, &place, None, READS_WITHIN, &|| on(&place.cwd));
    let mut left = LEFT.lock().unwrap();
    if matches!(found, Ok(true)) {
        left.remove(&place.session);
    } else {
        let times = left.get(&place.session).map_or(0, |(times, _)| *times);
        left.insert(place.session, (times + 1, Instant::now() + LEAVES_FOR * 2u32.pow(times.min(6))));
    }
    found
}

/// Brings every idle thread up to date. Returns how many had something to bring in, or why the
/// ones that could not be read were not, when none had. The watcher passes over, for a while,
/// conversations it got nothing from; `asked` looks at them all.
pub fn catch_up_all<R: Runtime>(app: &AppHandle<R>, asked: bool) -> Result<usize, String> {
    let places: Vec<Place> = {
        let state = app.state::<AppState>();
        let store = state.store.lock().unwrap();
        let threads = store.data.threads.iter().filter(|thread| !thread.marks.archived && idle(thread));
        threads.filter_map(|thread| Place::of(thread, &store.data.projects)).collect()
    };
    let left = |place: &Place| LEFT.lock().unwrap().get(&place.session).is_some_and(|(_, until)| Instant::now() < *until);
    let mut found = 0;
    let mut wrong = None;
    for place in places.iter().filter(|place| Path::new(&place.cwd).is_dir() && place.behind()) {
        if !asked && left(place) {
            continue;
        }
        match catch_up(app, &place.thread, asked) {
            Ok(true) => found += 1,
            Ok(false) => {}
            Err(why) => wrong = Some(why),
        }
    }
    wrong.filter(|_| found == 0).map_or(Ok(found), Err)
}

/// Brings a thread up to date as it is opened, while the window already shows it. Most times that
/// is only a look at a file's date.
pub fn maybe_catch_up_on_open<R: Runtime>(app: AppHandle<R>, thread_id: String) {
    if place_of(&app, &thread_id, idle).is_some_and(|place| on(&place.cwd) && place.behind()) {
        thread::spawn(move || drop(catch_up(&app, &thread_id, false)));
    }
}

/// Reads a conversation back and puts what was done in it elsewhere in its thread: at the end of
/// an idle one, or before the messages it is about to send. Returns whether there was any.
fn read_into<R: Runtime>(
    app: &AppHandle<R>,
    place: &Place,
    pending: Option<&[String]>,
    patience: Duration,
    wanted: &dyn Fn() -> bool,
) -> Result<bool, String> {
    // From before it is read: what is written from here on is for the next time.
    let written = place.written();
    let told = told(read_back(&bin_in(&place.cwd)?, &place.cwd, &place.session, patience, wanted)?);
    let state = app.state::<AppState>();
    let Some(mut thread) = state.store.lock().unwrap().data.threads.iter().find(|thread| thread.id == place.thread).cloned() else { return Ok(false) };
    let items = std::mem::take(&mut thread.items);
    let sending = pending.unwrap_or_default();
    let at = written.unwrap_or_else(now_ms);
    // The last turn that came from elsewhere goes along: it may not have been over when it came in.
    let again = last_given(&items, sending).is_some_and(|last| from_elsewhere(&items[last]));
    let words: Vec<&str> = told.iter().map(|turn| turn.said.as_str()).collect();
    let first = known(&given(&items, sending), &words).map_or(usize::MAX, |known| known - usize::from(again));
    let turns: Vec<Outside> = told
        .into_iter()
        .enumerate()
        .map(|(n, turn)| Outside { did: (n >= first).then(|| shown(app, &thread, &place.cwd, &turn.did, at)), said: turn.said })
        .collect();
    let mut found = false;
    update_thread(app, &place.thread, true, |thread| {
        // The thread went on meanwhile, or in another conversation: it is looked at again.
        if thread.session_id.as_deref() != Some(&place.session) || (pending.is_none() && !idle(thread)) {
            return;
        }
        found = bring_in(thread, turns, sending, at);
        if found && pending.is_none() {
            thread.last_active_at = thread.last_active_at.max(at);
            thread.status = Status::Idle;
            crate::threads::bring_back(thread);
        }
        let kept = thread.phone.get_or_insert_with(Default::default);
        kept.seen = kept.seen.max(written.unwrap_or(0));
    });
    Ok(found)
}

/// Has Antigravity read a conversation back: every update `session/load` tells it with, in order.
/// Gives up after `patience`, or once it is no longer wanted.
fn read_back(bin: &Path, cwd: &str, session: &str, patience: Duration, wanted: &dyn Fn() -> bool) -> Result<Vec<Value>, String> {
    let until = Instant::now() + patience;
    let mut command = sys::command(bin);
    command.arg("acp").current_dir(cwd).env("PATH", agents::child_path());
    let mut process = Process::start(command, NAME)?;
    let (out, heard) = process.talk();
    let load = json!({ "sessionId": session, "cwd": cwd, "mcpServers": [] });
    let read = ask(out, heard, 1, "initialize", hello(), until, wanted).and_then(|_| ask(out, heard, 2, "session/load", load, until, wanted));
    // It is closed, not killed, so that it leaves no journal and takes its MCP servers with it. That
    // takes it a few seconds, which nothing waits for.
    thread::spawn(move || process.end());
    read
}

/// Asks Antigravity something, and returns the updates that came before its answer.
fn ask(
    out: &mut dyn Write,
    heard: &mpsc::Receiver<Value>,
    id: u64,
    method: &str,
    params: Value,
    until: Instant,
    wanted: &dyn Fn() -> bool,
) -> Result<Vec<Value>, String> {
    let question = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
    writeln!(out, "{question}").and_then(|()| out.flush()).map_err(|err| format!("Could not reach Antigravity: {err}"))?;
    let mut updates = Vec::new();
    loop {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err("Antigravity took too long to read the conversation back.".into());
        }
        if !wanted() {
            return Err("Stopped.".into());
        }
        match heard.recv_timeout(left.min(TICK)) {
            Ok(mut message) if message["method"] == "session/update" => updates.push(message["params"].take()),
            Ok(message) if message.get("method").is_none() && message["id"] == id => {
                return match message["error"]["message"].as_str() {
                    Some(error) => Err(super::why(error)),
                    None if message.get("error").is_some_and(|error| !error.is_null()) => Err("Antigravity could not read the conversation back.".into()),
                    None => Ok(updates),
                };
            }
            Ok(_) | Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return Err("Antigravity closed before it had read the conversation back.".into()),
        }
    }
}

/// A message as it was read back, and the updates of what the agent did after it.
struct Told {
    said: String,
    did: Vec<Value>,
}

/// The conversation as it was read back, a message at a time. Whatever went to the agent at once,
/// several messages too, comes as one.
fn told(updates: Vec<Value>) -> Vec<Told> {
    let mut told: Vec<Told> = Vec::new();
    for params in updates {
        let update = &params["update"];
        if update["sessionUpdate"] == "user_message_chunk" {
            let said = match update["content"]["type"].as_str() {
                Some("image") => PICTURE,
                _ => update["content"]["text"].as_str().unwrap_or_default().trim(),
            };
            told.push(Told { said: said.to_string(), did: Vec::new() });
        } else if let Some(turn) = told.last_mut() {
            turn.did.push(params);
        }
    }
    told
}

/// Something the agent was given in the thread, by what tells it among the messages read back.
#[derive(Debug, PartialEq)]
enum Given<'a> {
    /// What the user wrote, or Ruddy for them.
    Words(&'a str),
    /// Files with no words: the first one's name.
    File(&'a str),
    /// Resume. The agent was told to go on, or was given the message before once more.
    GoesOn(&'a str),
    /// The user's yes to a plan, which is no message in the thread.
    Approved,
}

impl Given<'_> {
    fn is(&self, said: &str) -> bool {
        match self {
            Given::Words(words) => ends_with(said, words),
            Given::File(name) => said == PICTURE || said.contains(&format!("<attachment name=\"{}\"", name.replace('"', "'"))),
            Given::GoesOn(before) => said.contains(crate::GOES_ON) || ends_with(said, before),
            Given::Approved => said == CARRY_OUT,
        }
    }
}

/// Whether `said` is `words`, or ends with them on a line of their own: what Ruddy adds for the
/// agent (the team, a file) stands before the user's words.
fn ends_with(said: &str, words: &str) -> bool {
    let words = words.trim();
    let before = said.trim().strip_suffix(words).filter(|_| !words.is_empty());
    before.is_some_and(|before| before.is_empty() || before.trim_end_matches([' ', '\t']).ends_with('\n'))
}

/// What the agent was given in the thread, in order. A message that waits, that was never sent, or
/// that is only about to be (`pending`) is not among it.
fn given<'a>(items: &'a [Item], pending: &[String]) -> Vec<Given<'a>> {
    let mut given = Vec::new();
    let mut before = "";
    for item in items {
        match item {
            Item::User { id, .. } if pending.contains(id) => {}
            Item::User { follow_up: None, .. } if is_resume(item) => given.push(Given::GoesOn(before)),
            Item::User { text, follow_up: None, .. } if !text.trim().is_empty() => {
                given.push(Given::Words(text));
                before = text;
            }
            Item::User { attachments, follow_up: None, .. } => given.extend(attachments.first().map(|file| Given::File(&file.name))),
            Item::Approval { plan: true, state: ApprovalState::Allowed, .. } => given.push(Given::Approved),
            _ => {}
        }
    }
    given
}

/// How many of the messages read back the thread has, from the start: all up to the last one that
/// is also in the thread. The two are laid side by side so that as many as can be are, in order
/// (their longest common subsequence), and as early as can be: the same words sent again elsewhere
/// are new. A message may be missing on either side: one that never reached the agent, one that
/// joined a turn, those from before the thread began a new conversation. `None` when none is in
/// the thread: then nothing says which are Ruddy's.
fn known(given: &[Given], said: &[&str]) -> Option<usize> {
    let mut most = vec![0usize; said.len() + 1];
    for message in given {
        let mut corner = 0;
        for (n, said) in said.iter().enumerate() {
            let above = most[n + 1];
            most[n + 1] = if message.is(said) { corner + 1 } else { above.max(most[n]) };
            corner = above;
        }
    }
    let all = most[said.len()];
    most.iter().position(|count| *count == all).filter(|_| all > 0)
}

/// A turn read back, as the thread would have it. `did` is worked out only from the last known one on.
struct Outside {
    said: String,
    did: Option<Vec<Item>>,
}

/// What the agent did in a turn, as items. A run that would have shown it live is given the same
/// updates, so it reads the same, and what its steps printed and changed is kept to open them on.
fn shown<R: Runtime>(app: &AppHandle<R>, thread: &Thread, cwd: &str, did: &[Value], at: u64) -> Vec<Item> {
    let options = RunOptions::default();
    let Ok(settings) = Settings::from(&options) else { return Vec::new() };
    let mut run = Run::new(cwd, settings, Opening::New, Vec::new(), options);
    // The mark a goal's reply ends with is not for the user. In any other reply there is none.
    run.turn = Turn::Goal;
    let mut shown = thread.clone();
    let mut effects: Vec<_> = did.iter().flat_map(|params| run.on_note("session/update", params)).collect();
    effects.extend(run.thought_over());
    for effect in effects {
        if let Some((_, change)) = worked_out(app, &thread.id, cwd, effect) {
            change(&mut shown);
        }
    }
    let mut items = shown.items;
    // A step that is still going comes with the next look, once it has ended.
    items.retain(|item| !matches!(item, Item::Tool { state: ToolState::Running, .. }));
    // When each came and how long it took is not told.
    for item in &mut items {
        match item {
            Item::Text { at: when, .. } | Item::Checklist { at: when, .. } => *when = at,
            Item::Thought { at: when, ms, .. } => (*when, *ms) = (at, None),
            Item::Tool { at: when, run, .. } => {
                *when = at;
                if let Some(run) = run {
                    run.ms = None;
                }
            }
            _ => {}
        }
    }
    items
}

/// Where the last message the agent was given stands in the thread.
fn last_given(items: &[Item], pending: &[String]) -> Option<usize> {
    items.iter().rposition(|item| matches!(item, Item::User { id, follow_up: None, .. } if !pending.contains(id)))
}

/// Whether the item is a message that came from elsewhere.
fn from_elsewhere(item: &Item) -> bool {
    matches!(item, Item::User { by: Some(by), .. } if by == "phone")
}

/// How much a turn did: its steps, and then its words.
fn much(items: &[Item]) -> (usize, usize) {
    let words = |item: &Item| match item {
        Item::Text { text, .. } | Item::Thought { text, .. } => text.len(),
        _ => 0,
    };
    (items.len(), items.iter().map(words).sum())
}

/// Puts the turns the thread does not have in it: before the messages it is about to send, and
/// before ones that wait. Returns whether there was any. Doing it again adds nothing.
fn bring_in(thread: &mut Thread, mut turns: Vec<Outside>, pending: &[String], at: u64) -> bool {
    let words: Vec<&str> = turns.iter().map(|turn| turn.said.as_str()).collect();
    let Some(known) = known(&given(&thread.items, pending), &words) else { return false };
    let last = last_given(&thread.items, pending).filter(|last| from_elsewhere(&thread.items[*last]));
    let mut found = false;

    // The last turn that came in may not have been over then: it is shown as far as it is now.
    if let (Some(last), Some(did)) = (last, turns[known - 1].did.take()) {
        let same = matches!(&thread.items[last], Item::User { text, .. } if *text == turns[known - 1].said);
        let did_then = |item: &&Item| matches!(item, Item::Text { .. } | Item::Thought { .. } | Item::Tool { .. } | Item::Checklist { .. });
        let end = last + 1 + thread.items[last + 1..].iter().take_while(did_then).count();
        if same && much(&did) > much(&thread.items[last + 1..end]) {
            thread.items.splice(last + 1..end, did);
            found = true;
        }
    }

    let mut new: Vec<Item> = Vec::new();
    for turn in turns.drain(known..) {
        let Some(did) = turn.did.filter(|did| !did.is_empty() || !turn.said.is_empty()) else { continue };
        new.push(message(turn.said, at));
        new.extend(did);
    }
    if new.is_empty() {
        return found;
    }
    // One line stands over all that came from elsewhere since Ruddy's own last turn.
    if last.is_none() {
        new.insert(0, Item::Notice { id: new_id(), at, text: AWAY.into(), halt: None });
    }
    let waits = |item: &Item| matches!(item, Item::User { id, follow_up, .. } if follow_up.is_some() || pending.contains(id));
    let mut to = thread.items.iter().position(|item| matches!(item, Item::User { id, .. } if pending.contains(id))).unwrap_or(thread.items.len());
    while to > 0 && waits(&thread.items[to - 1]) {
        to -= 1;
    }
    thread.items.splice(to..to, new);
    true
}

/// A message the user sent from elsewhere.
fn message(text: String, at: u64) -> Item {
    Item::User {
        id: new_id(),
        at,
        text,
        attachments: Vec::new(),
        follow_up: None,
        steered: false,
        after: None,
        turn_id: None,
        lead: None,
        by: Some("phone".into()),
        device: Some(DEVICE.into()),
        about: Vec::new(),
        team_note: Vec::new(),
        team_shown: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::STAND_INS;
    use super::*;
    use crate::e2e::{app_with_a_project, current, settled};
    use crate::{dispatch, Choice};
    use std::collections::HashSet;
    use tauri::test::MockRuntime;

    /// The folders of the tests that have the phone on.
    pub(super) static ON: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(Default::default);

    const SESSION: &str = "11111111-2222-4333-8444-555555555555";

    fn item(value: Value) -> Item {
        serde_json::from_value(value).unwrap()
    }

    fn user(id: &str, text: &str) -> Item {
        item(json!({ "kind": "user", "id": id, "at": 1, "text": text }))
    }

    fn unsent(id: &str, text: &str) -> Item {
        item(json!({ "kind": "user", "id": id, "at": 1, "text": text, "followUp": "notSent" }))
    }

    fn reply(text: &str) -> Item {
        Item::Text { id: new_id(), at: 1, text: text.into(), ask: None }
    }

    fn a_thread(items: Vec<Item>) -> Thread {
        let mut thread: Thread = serde_json::from_value(json!({
            "id": "t", "projectId": "p", "title": "t", "agent": ID, "sessionId": SESSION, "createdAt": 1, "lastActiveAt": 1, "status": "idle", "items": [],
        }))
        .unwrap();
        thread.items = items;
        thread
    }

    /// A thread, or turns read back, in a few words: who said what, in order.
    fn words(items: &[Item]) -> Vec<String> {
        let mut words = Vec::new();
        for item in items {
            words.push(match item {
                Item::User { text, by, follow_up, .. } => match (by.as_deref(), follow_up) {
                    (Some("phone"), _) => format!("phone: {text}"),
                    (_, Some(FollowUp::NotSent)) => format!("not sent: {text}"),
                    _ => format!("you: {text}"),
                },
                Item::Text { text, .. } => text.clone(),
                Item::Notice { text, .. } => format!("({text})"),
                Item::Tool { summary, state, .. } => format!("{summary} [{state:?}]"),
                other => format!("{other:?}"),
            });
        }
        words
    }

    fn outside(turns: &[(&str, &[&str])]) -> Vec<Outside> {
        turns.iter().map(|(said, did)| Outside { said: said.to_string(), did: Some(did.iter().map(|text| reply(text)).collect()) }).collect()
    }

    #[test]
    fn the_list_says_whether_a_conversation_is_open_elsewhere() {
        let list = "\
Saved conversations: 2 (total 6.4 MB)

ID                                    SIZE      MODIFIED          STATUS  TITLE
11111111-2222-4333-8444-555555555555  5.8 MB    2026-12-25 23:15  idle    Keep it active on 2026-12-24
66666666-7777-4888-8999-aaaaaaaaaaaa  672.0 KB  2026-12-25 23:16  active  Phone work
";
        assert_eq!(open_in(list, SESSION), Ok(false), "by the row, not the title");
        assert_eq!(open_in(list, "66666666-7777-4888-8999-aaaaaaaaaaaa"), Ok(true));
        assert_eq!(open_in(list, "66666666"), Ok(false), "not one that starts the same");
        // No answer is not a no.
        assert!(open_in("", SESSION).is_err());
        assert!(open_in(&format!("{SESSION}  5.8 MB  an hour ago  active  Phone work"), SESSION).is_err());
    }

    /// Everything up to the last message of Ruddy's is known, whatever is missing on either side.
    #[test]
    fn what_follows_the_threads_own_messages_is_new() {
        use Given::*;
        let known = |given: &[Given], said: &[&str]| known(given, said);
        let team = "[From Ruddy, the app this thread runs in.]\nThe swarm: …\n\nBuild it.";
        assert_eq!(known(&[Words("Build it.")], &[team, "From the phone"]), Some(1), "what Ruddy adds stands before the words");
        assert_eq!(known(&[Words("one"), Words("two")], &["one\n\ntwo", "From the phone"]), Some(1), "two that went at once");
        assert_eq!(known(&[Words("one"), Words("lost")], &["one", "From the phone"]), Some(1), "one that never reached the agent, or joined a turn");
        assert_eq!(known(&[Words("old"), Words("new")], &["new", "From the phone"]), Some(1), "a conversation begun again");
        assert_eq!(known(&[Words("go on"), Words("x"), Words("go on")], &["go on", "x", "go on", "go on"]), Some(3), "the same words again are new");
        assert_eq!(known(&[Words("one")], &["one"]), Some(1));
        // The end of a sentence is not a message.
        assert_eq!(known(&[Words("on")], &["go on"]), None);
        assert_eq!(known(&[Words("one")], &["other", "another"]), None, "nothing says which are Ruddy's");
        assert_eq!(known(&[], &["From the phone"]), None);
        // What Ruddy tells the agent that is no message, or reads otherwise in the thread.
        assert_eq!(known(&[Words("Plan it"), Approved], &["Plan it", CARRY_OUT, "From the phone"]), Some(2));
        let go_on = format!("{}]\nGo on where you left off.", crate::GOES_ON);
        assert_eq!(known(&[Words("Build it."), GoesOn("Build it.")], &["Build it.", &go_on, "From the phone"]), Some(2));
        assert_eq!(known(&[Words("Build it."), GoesOn("Build it.")], &["Build it.", "Build it.", "From the phone"]), Some(2), "given again, whole");
        assert_eq!(known(&[File("a \"b\".txt")], &["<attachment name=\"a 'b'.txt\">\nhi\n</attachment>", "From the phone"]), Some(1));
        assert_eq!(known(&[File("a.png")], &[PICTURE, "From the phone"]), Some(1));
    }

    #[test]
    fn only_messages_the_agent_was_given_count() {
        let items = [
            user("a", "one"),
            unsent("b", "never went"),
            item(json!({ "kind": "user", "id": "c", "at": 1, "text": "", "attachments": [{ "kind": "text", "name": "a.txt", "detail": "" }] })),
            item(json!({ "kind": "approval", "id": "d", "at": 1, "tool": "Plan", "title": "", "detail": "", "canAlways": false, "plan": true, "state": "allowed" })),
            item(json!({ "kind": "approval", "id": "e", "at": 1, "tool": "Plan", "title": "", "detail": "", "canAlways": false, "plan": true, "state": "denied" })),
            item(json!({ "kind": "user", "id": "f", "at": 1, "text": "Resume", "by": "resume" })),
            user("g", "about to go"),
        ];
        assert_eq!(given(&items, &["g".into()]), [Given::Words("one"), Given::File("a.txt"), Given::Approved, Given::GoesOn("one")]);
    }

    #[test]
    fn turns_from_elsewhere_come_in_once_and_before_what_waits() {
        let turns = || outside(&[("Hello", &["Hi there"]), ("From the phone", &["Done there"])]);
        let mut thread = a_thread(vec![user("a", "Hello"), reply("Hi there"), unsent("b", "Later"), user("c", "Back here")]);
        let pending = ["c".to_string()];
        assert!(bring_in(&mut thread, turns(), &pending, 7));
        let now = ["you: Hello", "Hi there", "(While Ruddy was away)", "phone: From the phone", "Done there", "not sent: Later", "you: Back here"];
        assert_eq!(words(&thread.items), now);
        assert!(matches!(&thread.items[3], Item::User { at: 7, device: Some(device), .. } if device == "Antigravity"));
        assert!(!bring_in(&mut thread, turns(), &pending, 8), "read back again, it adds nothing");
        assert_eq!(words(&thread.items), now);

        // More from elsewhere goes under the same line, until Ruddy has had a turn in between.
        thread.items.truncate(5);
        let more = |last: &'static str| outside(&[("Hello", &["Hi there"]), ("From the phone", &["Done there"]), ("Again", &["Sure"]), ("Here", &["Yes"]), (last, &["Ok"])]);
        assert!(bring_in(&mut thread, more("Here")[..3].iter().map(|turn| Outside { said: turn.said.clone(), did: turn.did.clone() }).collect(), &[], 9));
        assert_eq!(words(&thread.items)[3..], ["phone: From the phone", "Done there", "phone: Again", "Sure"]);
        thread.items.extend([user("d", "Here"), reply("Yes")]);
        assert!(bring_in(&mut thread, more("Last"), &[], 10));
        assert_eq!(words(&thread.items)[7..], ["you: Here", "Yes", "(While Ruddy was away)", "phone: Last", "Ok"]);
    }

    /// A conversation can be read back in the middle of a turn: the next look has the rest of it.
    #[test]
    fn a_turn_that_was_still_going_is_filled_in_later() {
        let mut thread = a_thread(vec![user("a", "Hello"), reply("Hi there")]);
        assert!(bring_in(&mut thread, outside(&[("Hello", &["Hi there"]), ("From the phone", &["Looking"])]), &[], 7));
        thread.items.push(unsent("b", "Later"));
        let whole = || outside(&[("Hello", &["Hi there"]), ("From the phone", &["Looking", "Done there"])]);
        assert!(bring_in(&mut thread, whole(), &[], 8));
        assert_eq!(words(&thread.items)[2..], ["(While Ruddy was away)", "phone: From the phone", "Looking", "Done there", "not sent: Later"]);
        assert!(!bring_in(&mut thread, whole(), &[], 9));
        // A turn of Ruddy's own stays as the thread has it.
        let mut own = a_thread(vec![user("a", "Hello"), reply("Hi")]);
        assert!(!bring_in(&mut own, outside(&[("Hello", &["Hi there", "and more"])]), &[], 7));
        assert_eq!(words(&own.items), ["you: Hello", "Hi"]);
    }

    fn update(update: Value) -> Value {
        json!({ "sessionId": SESSION, "update": update })
    }

    #[test]
    fn a_turn_read_back_reads_as_it_would_have_live() {
        let (app, root) = app_with_a_project();
        let updates = vec![
            update(json!({ "sessionUpdate": "user_message_chunk", "content": { "type": "image", "data": "" } })),
            update(json!({ "sessionUpdate": "user_message_chunk", "content": { "type": "text", "text": "Test it.\n" } })),
            update(json!({ "sessionUpdate": "agent_thought_chunk", "messageId": "1", "content": { "type": "text", "text": "Hm." } })),
            update(json!({ "sessionUpdate": "tool_call", "toolCallId": "c1", "name": "run_command", "rawInput": { "CommandLine": "npm test" },
                "status": "completed", "rawOutput": { "exit_code": 1, "output": "1 failed" } })),
            update(json!({ "sessionUpdate": "agent_message_chunk", "messageId": "2", "content": { "type": "text", "text": "One fails.\n<!-- GOAL_CANCELLED -->" } })),
            update(json!({ "sessionUpdate": "tool_call", "toolCallId": "c2", "name": "run_command", "rawInput": { "CommandLine": "npm run dev" }, "status": "in_progress" })),
        ];
        let turns = told(updates);
        assert_eq!(turns.iter().map(|turn| turn.said.as_str()).collect::<Vec<_>>(), [PICTURE, "Test it."]);
        let did = shown(&app, &a_thread(Vec::new()), "/work", &turns[1].did, 7);
        assert_eq!(words(&did)[1..], ["Ran npm test [Error]", "One fails."], "{did:#?}");
        assert!(matches!(&did[0], Item::Thought { text, ms: None, at: 7, .. } if text == "Hm."), "{did:#?}");
        let Item::Tool { id, run: Some(run), at: 7, .. } = &did[1] else { panic!("{did:#?}") };
        assert_eq!((run.command.as_str(), run.code, run.ms), ("npm test", Some(1), None));
        let printed = crate::outputs::read(&app.state::<AppState>().outputs, "t", id);
        assert!(printed.is_some_and(|printed| printed.contains("1 failed")), "the step opens on what it printed");
        let _ = std::fs::remove_dir_all(root);
    }

    /// Plays `agy`: the files beside it say what it answers, and it writes down what it was asked.
    /// Each has a conversation of its own in place of `SESSION`.
    #[cfg(unix)]
    const AGY: &str = r#"#!/bin/sh
note() { echo "$1" >> "$0.log"; }
answer() { echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":$1}"; }
if [ "$1" = conversations ]; then
  note list
  cat "$0.list"
  exit 0
fi
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$line" in
    *'"initialize"'*) answer '{"protocolVersion":1}' ;;
    *'"session/new"'*) note new; answer '{"sessionId":"11111111-2222-4333-8444-555555555555","configOptions":[]}' ;;
    *'"session/load"'*)
      note load
      [ -f "$0.silent" ] && continue
      if [ -f "$0.broken" ]; then
        echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"error\":{\"code\":-32603,\"message\":\"Internal error: no such conversation\"}}"
        continue
      fi
      cat "$0.replay"
      answer '{}' ;;
    *'"session/resume"'*) note resume; answer '{"configOptions":[]}' ;;
    *'"session/prompt"'*)
      note prompt
      wrote=yes
      echo '{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"11111111-2222-4333-8444-555555555555","update":{"sessionUpdate":"agent_message_chunk","messageId":"r1","content":{"type":"text","text":"Done here."}}}}'
      answer '{"stopReason":"end_turn"}' ;;
    *) [ -n "$id" ] && answer '{"configOptions":[]}' ;;
  esac
done
# Antigravity writes a conversation that it worked in to its end as it closes.
[ -n "$wrote" ] && echo "written" >> "${0%/*}/conversations/11111111-2222-4333-8444-555555555555.db"
note closed
"#;

    /// An app with a thread that has had one turn on the stand-in, and the phone on for it.
    #[cfg(unix)]
    struct Played {
        app: AppHandle<MockRuntime>,
        root: PathBuf,
        bin: PathBuf,
        cwd: String,
        thread: String,
        /// The conversation's id, which no other test has: `LEFT` is one list for all of them.
        session: String,
    }

    #[cfg(unix)]
    impl Played {
        fn new() -> Self {
            use crate::sys::RealPath;
            use std::os::unix::fs::PermissionsExt;
            let (app, root) = app_with_a_project();
            let session = new_id();
            let bin = root.join("agy.sh");
            std::fs::write(&bin, AGY.replace(SESSION, &session)).unwrap();
            std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
            std::fs::create_dir(root.join("conversations")).unwrap();
            let cwd = root.join("project").real_path().unwrap().to_string_lossy().into_owned();
            STAND_INS.lock().unwrap().insert(cwd.clone(), bin.clone());
            let mut played = Self { app, root, bin, cwd, thread: String::new(), session };
            played.thread = played.send("Build it.", Choice::New);
            ON.lock().unwrap().insert(played.cwd.clone());
            played.is("idle");
            assert!(played.now().phone.is_some_and(|kept| kept.seen > 0), "the thread has all of its own turn");
            played
        }

        /// Sends a message and waits until its run has gone.
        fn send(&self, text: &str, to: Choice) -> String {
            let options = RunOptions { agent: Some(ID.into()), model: Some("gemini-4-carbon".into()), ..Default::default() };
            let sent = dispatch(&self.app, "p", text, to, options, Vec::new()).unwrap();
            settled(&self.app, &sent.thread_id);
            self.until("the run goes", || !has_run(&sent.thread_id));
            sent.thread_id
        }

        fn reply(&self, text: &str) {
            self.send(text, Choice::Resume { thread_id: self.thread.clone() });
        }

        fn until(&self, what: &str, test: impl Fn() -> bool) {
            let until = Instant::now() + Duration::from_secs(15);
            while !test() {
                assert!(Instant::now() < until, "never: {what}: {:?}", self.asked());
                thread::sleep(Duration::from_millis(20));
            }
        }

        fn beside(&self, name: &str) -> PathBuf {
            PathBuf::from(format!("{}.{name}", self.bin.display()))
        }

        /// The conversation is open elsewhere (`active`) or not (`idle`).
        fn is(&self, status: &str) {
            let row = format!("{}  5.8 MB  2026-12-25 23:15  {status}  Build it", self.session);
            std::fs::write(self.beside("list"), format!("ID  SIZE  MODIFIED  STATUS  TITLE\n{row}\n")).unwrap();
        }

        /// The conversation goes on elsewhere, and is these turns now.
        fn goes_on(&self, turns: &[(&str, &str)]) {
            let said = |kind: &str, text: &str| {
                let update = json!({ "sessionUpdate": kind, "messageId": new_id(), "content": { "type": "text", "text": text } });
                json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "sessionId": self.session, "update": update } }).to_string() + "\n"
            };
            let lines: String = turns.iter().map(|(user, agent)| said("user_message_chunk", user) + &said("agent_message_chunk", agent)).collect();
            std::fs::write(self.beside("replay"), lines).unwrap();
            thread::sleep(Duration::from_millis(5));
            std::fs::write(self.root.join("conversations").join(format!("{}.db", self.session)), "written").unwrap();
        }

        /// What the stand-in was asked since the last time.
        fn asked(&self) -> Vec<String> {
            let log = std::fs::read_to_string(self.beside("log")).unwrap_or_default();
            let _ = std::fs::remove_file(self.beside("log"));
            log.lines().filter(|line| *line != "closed").map(str::to_string).collect()
        }

        fn now(&self) -> Thread {
            current(&self.app, &self.thread)
        }

        fn words(&self) -> Vec<String> {
            words(&self.now().items)
        }
    }

    #[cfg(unix)]
    impl Drop for Played {
        fn drop(&mut self) {
            ON.lock().unwrap().remove(&self.cwd);
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_message_goes_once_the_phone_is_done_and_after_what_it_did() {
        let it = Played::new();
        assert_eq!(it.asked(), ["new", "prompt"]);

        // Open on the phone: nothing is sent into it, and the message is kept to send again.
        it.is("active");
        it.reply("And test it.");
        assert_eq!(it.asked(), ["list"]);
        assert_eq!(it.now().status, Status::Failed);
        assert_eq!(it.words(), ["you: Build it.", "Done here.", &format!("({OPEN_ELSEWHERE})"), "not sent: And test it."]);

        // Left there: what the phone did comes first, and it is checked again once that is read.
        it.is("idle");
        it.goes_on(&[("Build it.", "Done here."), ("From the phone", "Done there.")]);
        it.reply("Go on.");
        assert_eq!(it.asked(), ["list", "load", "list", "resume", "prompt"]);
        let now = it.now();
        assert_eq!(now.status, Status::Idle, "{now:#?}");
        let said = ["(While Ruddy was away)", "phone: From the phone", "Done there.", "not sent: And test it.", "you: Go on.", "Done here."];
        assert_eq!(it.words()[3..], said);

        // Nothing was done elsewhere since: nothing is read back.
        it.reply("More.");
        assert_eq!(it.asked(), ["list", "resume", "prompt"]);

        // Ruddy cannot tell: that is no yes.
        std::fs::write(it.beside("list"), "Something else\n").unwrap();
        it.reply("Still there?");
        assert_eq!(it.asked(), ["list"]);
        assert!(it.words().iter().any(|line| line.contains("could not check") && line.contains("Settings › Phone")), "{:?}", it.words());
        assert_eq!(it.words().last().unwrap(), "not sent: Still there?");
    }

    /// The phone went on, and has the conversation open still: the message is refused, and what
    /// the phone did comes in all the same once it has left. Also in a thread from before Ruddy
    /// noted how far it has the conversation, whose own time is by then that of the message.
    #[cfg(unix)]
    #[test]
    fn a_refused_message_does_not_hide_what_was_done_before_it() {
        for noted in [true, false] {
            let it = Played::new();
            if !noted {
                update_thread(&it.app, &it.thread, false, |thread| thread.phone = None);
            }
            it.goes_on(&[("Build it.", "Done here."), ("From the phone", "Done there.")]);
            it.is("active");
            it.reply("Go on.");
            it.is("idle");
            assert_eq!(catch_up_all(&it.app, false), Ok(1), "noted: {noted}");
            let refused = format!("({OPEN_ELSEWHERE})");
            assert_eq!(it.words()[2..], [&refused, "(While Ruddy was away)", "phone: From the phone", "Done there.", "not sent: Go on."]);
            assert_eq!(catch_up_all(&it.app, true), Ok(0));
        }
    }

    /// The watcher leaves an archived thread be. Brought up to date as it is opened, one that went
    /// on elsewhere comes back.
    #[cfg(unix)]
    #[test]
    fn an_archived_thread_comes_back_with_what_was_done_elsewhere() {
        let it = Played::new();
        let put_away = || {
            update_thread(&it.app, &it.thread, true, |thread| {
                thread.marks.archived = true;
                thread.marks.archived_at = Some(1);
            })
        };
        put_away();
        assert_eq!(catch_up_thread(&it.app, &it.thread), Ok(false));
        assert!(it.now().marks.archived, "nothing was done");
        it.goes_on(&[("Build it.", "Done here."), ("From the phone", "Done there.")]);
        assert_eq!(catch_up_all(&it.app, true), Ok(0));
        assert!(it.now().marks.archived);
        assert_eq!(catch_up_thread(&it.app, &it.thread), Ok(true));
        let marks = it.now().marks;
        assert!(!marks.archived && marks.archived_at.is_none());
    }

    #[cfg(unix)]
    #[test]
    fn a_message_goes_though_the_conversation_could_not_be_read_back() {
        let it = Played::new();
        it.goes_on(&[("Build it.", "Done here."), ("From the phone", "Done there.")]);
        std::fs::write(it.beside("broken"), "").unwrap();
        it.asked();
        it.reply("Go on.");
        assert_eq!(it.asked(), ["list", "load", "resume", "prompt"]);
        assert_eq!(it.words()[2..], ["you: Go on.", "(What was done on your phone could not be shown: no such conversation)", "Done here."]);
        assert_eq!(it.now().status, Status::Idle);
    }

    /// Antigravity that never answers holds nothing up for longer than it is given, and Stop ends
    /// the wait at once. It is closed, not killed.
    #[cfg(unix)]
    #[test]
    fn a_silent_antigravity_is_given_up_on() {
        let it = Played::new();
        update_thread(&it.app, &it.thread, false, |thread| thread.phone = None);
        it.goes_on(&[("Build it.", "Done here."), ("From the phone", "Done there.")]);
        std::fs::write(it.beside("silent"), "").unwrap();
        it.asked();
        let began = Instant::now();
        let read = read_back(&it.bin, &it.cwd, &it.session, Duration::from_millis(400), &|| true);
        assert!(read.is_err_and(|why| why.contains("too long")) && began.elapsed() < Duration::from_secs(3), "{:?}", began.elapsed());
        it.until("it is closed", || std::fs::read_to_string(it.beside("log")).is_ok_and(|log| log.contains("closed")));
        it.asked();

        let options = RunOptions { agent: Some(ID.into()), ..Default::default() };
        dispatch(&it.app, "p", "Go on.", Choice::Resume { thread_id: it.thread.clone() }, options, Vec::new()).unwrap();
        it.until("it is asked", || std::fs::read_to_string(it.beside("log")).is_ok_and(|log| log.contains("load")));
        let pressed = Instant::now();
        crate::stop(it.app.clone(), it.thread.clone());
        settled(&it.app, &it.thread);
        it.until("the run goes", || !has_run(&it.thread));
        assert!(pressed.elapsed() < Duration::from_secs(3), "{:?}", pressed.elapsed());
        assert_eq!(it.asked(), ["list", "load"], "no run was started");
        assert!(it.now().halted().is_some(), "{:#?}", it.now());
        std::fs::remove_file(it.beside("silent")).unwrap();
        assert_eq!(catch_up_all(&it.app, false), Ok(1), "what the phone did is not lost by it");
    }

    #[cfg(unix)]
    #[test]
    fn an_idle_thread_catches_up_by_itself() {
        let it = Played::new();
        it.asked();
        assert!(place_of(&it.app, &it.thread, idle).is_some_and(|place| place.written().is_some()));
        assert_eq!(catch_up_all(&it.app, false), Ok(0));
        assert!(it.asked().is_empty(), "what Ruddy's own run wrote, up to its end, is no news");

        // The phone is at it: its turn may not be over. Asked for, what there is comes in.
        it.goes_on(&[("Build it.", "Done here."), ("From the phone", "Looking.")]);
        it.is("active");
        assert_eq!(catch_up_all(&it.app, false), Ok(0));
        assert_eq!(it.asked(), ["list"]);
        assert_eq!(catch_up_all(&it.app, true), Ok(1));
        assert_eq!(it.asked(), ["load"]);
        assert_eq!(it.words()[2..], ["(While Ruddy was away)", "phone: From the phone", "Looking."]);
        assert_eq!(catch_up_all(&it.app, true), Ok(0));
        assert!(it.asked().is_empty(), "it is up to date");

        // Opened in the window once the phone has left it, the thread has the rest of the turn.
        it.is("idle");
        it.goes_on(&[("Build it.", "Done here."), ("From the phone", "Looking. Done there.")]);
        maybe_catch_up_on_open(it.app.clone(), it.thread.clone());
        it.until("the rest", || it.words()[2..] == ["(While Ruddy was away)", "phone: From the phone", "Looking. Done there."]);

        // One that is at work is its run's.
        it.goes_on(&[("Build it.", "Done here."), ("From the phone", "Looking. Done there."), ("Once more", "Yes.")]);
        update_thread(&it.app, &it.thread, false, |thread| thread.status = Status::Working);
        it.asked();
        assert_eq!((catch_up_all(&it.app, true), catch_up_thread(&it.app, &it.thread)), (Ok(0), Ok(false)));
        assert!(it.asked().is_empty());
        update_thread(&it.app, &it.thread, false, |thread| thread.status = Status::Failed);

        // One that cannot be read says why when asked for, and the watcher leaves it for a while.
        std::fs::write(it.beside("broken"), "").unwrap();
        assert_eq!(catch_up_all(&it.app, true), Err("no such conversation".into()));
        it.asked();
        assert_eq!(catch_up_all(&it.app, false), Ok(0));
        assert!(it.asked().is_empty(), "not again at once");
        std::fs::remove_file(it.beside("broken")).unwrap();
        assert_eq!(catch_up_thread(&it.app, &it.thread), Ok(true));
        assert_eq!((it.now().status, it.words().last().unwrap().as_str()), (Status::Idle, "Yes."));

        // Turned off, Ruddy looks no more.
        ON.lock().unwrap().remove(&it.cwd);
        it.goes_on(&[("Build it.", "Done here.")]);
        it.asked();
        assert_eq!(catch_up_all(&it.app, true), Ok(0));
        maybe_catch_up_on_open(it.app.clone(), it.thread.clone());
        assert!(it.asked().is_empty());
        it.is("active");
        it.reply("Go on.");
        assert_eq!(it.asked(), ["resume", "prompt"]);
    }

    /// Reading a conversation leaves a journal with nothing in it beside its file: that is no news.
    #[test]
    fn an_empty_journal_is_not_a_change() {
        let root = std::env::temp_dir().join(format!("ruddy-journal-{}", new_id()));
        let cwd = root.join("project").to_string_lossy().into_owned();
        std::fs::create_dir_all(root.join("conversations")).unwrap();
        STAND_INS.lock().unwrap().insert(cwd.clone(), root.join("agy.sh"));
        let mut place = Place { thread: "t".into(), session: SESSION.into(), cwd, seen: 0, active: 0 };
        assert_eq!((place.written(), place.behind()), (None, false), "kept some other way");
        let file = |name: &str| root.join("conversations").join(format!("{SESSION}{name}"));
        std::fs::write(file(".db"), "words").unwrap();
        place.seen = place.written().unwrap();
        thread::sleep(Duration::from_millis(20));
        std::fs::write(file(".db-wal"), "").unwrap();
        assert!(!place.behind());
        std::fs::write(file(".db-wal"), "more").unwrap();
        assert!(place.behind());
        place.session = "../elsewhere".into();
        assert_eq!(place.written(), None);
        let _ = std::fs::remove_dir_all(root);
    }
}
