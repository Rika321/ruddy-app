//! Turns made on the phone, or in a terminal, brought into Ruddy's threads.
//!
//! Grok Build's remote control (`crate::phone`) lets a phone work in the conversations on this
//! computer, those of Ruddy's threads among them. Grok lets one process at a time have a
//! conversation open: a run of Ruddy's, or the one the phone reaches. So nothing is followed live.
//! Whole turns hand over, and what was done on the other side is read back.
//!
//! - There is no list that says what is open elsewhere. Grok refuses to open one that is (`held`).
//! - Grok keeps each conversation in a folder of its own. One written since Ruddy last had the
//!   thread is read back with ACP's `session/load`, which starts no turn and costs nothing.
//! - Opening one, to read it or to work in it, writes `meta.json` there anew. When Ruddy does, that
//!   is no news (`opened`, `read_into`).
//! - What is read back has every message in order, with what the agent did after it, when, and
//!   Grok's number and id for the message. Which ones are Ruddy's is told by their words, and by
//!   those ids where the thread has them (`reached`).
//!
//! Checked against grok 2.0.31, with a stand-in model. No phone was paired for it.

use super::side::whole_id;
use super::{bin_in, error_text, has_run, hello, place, points_in, wants_key, worked_out, Borrowed, Opening, Run, Settings, CARRY_OUT, ID, KEY_METHOD, NAME};
use crate::model::{is_resume, new_id, now_ms, ApprovalState, FollowUp, Item, Project, RunOptions, Status, Thread, ToolState};
use crate::side::Process;
use crate::{agents, sys, update_thread, AppState};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, LazyLock, Mutex};
use std::thread;
use std::time::{Duration, Instant, UNIX_EPOCH};
use tauri::{AppHandle, Manager, Runtime};

/// The line above turns made elsewhere.
const AWAY: &str = "While Ruddy was away";
/// What a message from elsewhere came from: Grok does not say which device.
const DEVICE: &str = NAME;
/// A picture in a message from elsewhere, in words.
const PICTURE: &str = "[picture]";
/// What a thread says when its conversation is open elsewhere.
pub(super) const OPEN_ELSEWHERE: &str = "This conversation is open on your phone or in another Grok Build. Close it there or wait a moment, then send again, or turn Grok Build off in Settings › Phone.";
/// What is said when Ruddy was asked to look, or to undo, and could not for the same reason.
const OPEN_STILL: &str = "A conversation is open on your phone or in another Grok Build. Close it there, then try again.";

/// How long a conversation may take to be read back: under 1 s, and longer for a long one. A
/// message waits for it no longer than the second.
const READS_WITHIN: Duration = Duration::from_secs(45);
const READS_BEFORE_SENDING: Duration = Duration::from_secs(20);
/// How long one who asked waits for Ruddy itself to be done with a conversation: a process it has
/// closed takes a moment to go.
const FREE_WITHIN: Duration = Duration::from_secs(5);
/// How often a wait looks whether it is still wanted.
const TICK: Duration = Duration::from_millis(100);
/// How long the watcher leaves a conversation it got nothing from, the first time. Then twice as
/// long each time, up to 64 times this. One that is open elsewhere it tries this often.
const LEAVES_FOR: Duration = Duration::from_secs(30);

/// The updates that say what the agent did. The rest are about the session, which the thread has
/// from its own runs.
const DOES: [&str; 5] = ["agent_message_chunk", "agent_thought_chunk", "tool_call", "tool_call_update", "plan"];

/// Held while an idle thread's conversation is read back: one at a time, as each starts Grok.
static READING: Mutex<()> = Mutex::new(());

/// The conversations the watcher got nothing from, though they had been written: how many times in
/// a row, and until when it leaves them.
static LEFT: LazyLock<Mutex<HashMap<String, (u32, Instant)>>> = LazyLock::new(Default::default);

/// The date (ms) of each conversation's `meta.json` as Ruddy left it, having only opened it.
static OPENED: LazyLock<Mutex<HashMap<String, u64>>> = LazyLock::new(Default::default);

/// Whether the phone is on for Grok Build. It is one setting for all of Ruddy, so a test turns it
/// on for its own folder.
pub(super) fn on(cwd: &str) -> bool {
    #[cfg(test)]
    if tests::ON.lock().unwrap().contains(cwd) {
        return true;
    }
    let _ = cwd;
    crate::phone::grok_on()
}

/// Whether Grok would not open a conversation because another process has it open, or is at work in
/// it. Grok says so as `session '…' is open in another grok process (pid 7)`.
pub(super) fn held(error: &str) -> bool {
    let error = error.to_ascii_lowercase();
    ["open in another grok", "only idle sessions", "heldbyotherprocess", "held_by_other_process", "held by another"].iter().any(|words| error.contains(words))
}

/// The folder Grok keeps its conversations in, each in one of its own.
fn folder(cwd: &str) -> Option<PathBuf> {
    #[cfg(test)]
    if let Some(bin) = super::tests::bin_for(cwd) {
        return Some(bin.with_file_name("sessions"));
    }
    let _ = cwd;
    let home = std::env::var_os("GROK_HOME").filter(|dir| !dir.is_empty()).map(PathBuf::from);
    Some(home.or_else(|| Some(PathBuf::from(sys::home_var()?).join(".grok")))?.join("agent-host").join("sessions"))
}

/// When a file in a conversation's folder was last written (ms). One with nothing in it does not
/// count: a journal is made so when the conversation is only read.
fn dated(cwd: &str, session: &str, name: &str) -> Option<u64> {
    let folder = folder(cwd).filter(|_| whole_id(session))?;
    let about = folder.join(session).join(name).metadata().ok().filter(|about| about.len() > 0)?;
    u64::try_from(about.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_millis()).ok()
}

const META: &str = "meta.json";

/// Ruddy had the conversation open, in a process that has gone by now, and did nothing in it. That
/// is no reason to read it back.
pub(super) fn opened(cwd: &str, session: &str) {
    if let Some(at) = dated(cwd, session, META) {
        OPENED.lock().unwrap().insert(session.to_string(), at);
    }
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

    /// When Grok last wrote in it (ms): the date of its record, of the journal beside that while it
    /// is open, or of what Grok notes about it. `None` where Grok keeps it some other way.
    fn written(&self) -> Option<u64> {
        let dated = |name: &str| dated(&self.cwd, &self.session, name);
        let meta = dated(META).filter(|at| OPENED.lock().unwrap().get(&self.session) != Some(at));
        dated("session.sqlite").max(dated("session.sqlite-wal")).max(meta)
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

/// The thread has all there is of its conversation: what was written until now is its own run's.
pub(super) fn up_to_date(thread: &mut Thread) {
    thread.phone.get_or_insert_with(Default::default).seen = now_ms();
}

/// The messages `pending` never reached Grok: they are kept over the composer, as ones no run took
/// (`settle_follow_ups`), to be sent again.
pub(super) fn not_taken(thread: &mut Thread, pending: &[String]) {
    for item in &mut thread.items {
        if let Item::User { id, by: None, follow_up: follow_up @ None, .. } = item {
            if pending.contains(id) {
                *follow_up = Some(FollowUp::Queued);
            }
        }
    }
}

/// What comes before a run that carries a conversation on, with the phone on. What was done
/// elsewhere comes into the thread first. Nothing is sent into a conversation that is open
/// elsewhere: the messages stay over the composer, and the reason is returned. Where nothing was
/// written there, only the run itself finds out whether it is open (`Run::on_answer`). `wanted`
/// says whether the run still is.
pub(super) fn before_sending<R: Runtime>(app: &AppHandle<R>, cwd: &str, thread_id: &str, pending: &[String], wanted: &dyn Fn() -> bool) -> Result<(), String> {
    if !on(cwd) {
        return Ok(());
    }
    // The thread's own time is that of the message by now. Without a note of how far Ruddy has the
    // conversation it counts as behind from here on, whether or not this run gets to read it.
    if place_of(app, thread_id, |_| true).is_some_and(|place| place.seen == 0) {
        update_thread(app, thread_id, true, |thread| thread.phone.get_or_insert_with(Default::default).seen = 1);
    }
    match catch_up_thread_before(app, thread_id, pending, wanted) {
        Ok(_) => Ok(()),
        Err(why) if held(&why) => {
            update_thread(app, thread_id, false, |thread| not_taken(thread, pending));
            Err(OPEN_ELSEWHERE.to_string())
        }
        // Grok has those turns all the same: only the thread goes without.
        Err(why) => {
            if wanted() {
                update_thread(app, thread_id, true, |thread| thread.notice(format!("What was done on your phone could not be shown: {why}")));
            }
            Ok(())
        }
    }
}

/// Brings what was done elsewhere into a thread that is about to send the messages `pending`, and
/// puts it before them. Returns whether the conversation was read back.
fn catch_up_thread_before<R: Runtime>(app: &AppHandle<R>, thread_id: &str, pending: &[String], wanted: &dyn Fn() -> bool) -> Result<bool, String> {
    let Some(place) = place_of(app, thread_id, |_| true) else { return Ok(false) };
    if place.written().is_none_or(|written| written <= place.seen) {
        return Ok(false);
    }
    // Something that only asks about the conversation may have it for a moment yet.
    let until = Instant::now() + READS_BEFORE_SENDING;
    let borrowed = loop {
        match Borrowed::of(&place.session) {
            Some(borrowed) => break borrowed,
            None if !wanted() => return Err("Stopped.".into()),
            None if Instant::now() >= until => return Err("Ruddy is still busy with this conversation.".into()),
            None => thread::sleep(TICK),
        }
    };
    read_into(app, &place, borrowed, Some(pending), READS_BEFORE_SENDING, wanted).map(|_| true)
}

/// Brings what was done elsewhere into an idle thread. Returns whether there was any.
pub fn catch_up_thread<R: Runtime>(app: &AppHandle<R>, thread_id: &str) -> Result<bool, String> {
    catch_up(app, thread_id, true)
}

/// The same. One that is open elsewhere is left until it is not, and only said to be if it was
/// `asked` for.
fn catch_up<R: Runtime>(app: &AppHandle<R>, thread_id: &str, asked: bool) -> Result<bool, String> {
    let _alone = READING.lock().unwrap_or_else(|err| err.into_inner());
    // Looked up only now: the thread may have been brought up to date while this waited.
    let look = || place_of(app, thread_id, idle).filter(|place| on(&place.cwd) && place.behind());
    let Some(place) = look() else { return Ok(false) };
    // Held before the thread is looked at for good: a run that starts after that waits. One that
    // is asked about the conversation, or takes a turn back, has it now.
    if asked {
        Borrowed::wait_out(&place.session, FREE_WITHIN);
    }
    let Some(borrowed) = Borrowed::of(&place.session) else { return Ok(false) };
    let Some(place) = look() else { return Ok(false) };
    let found = read_into(app, &place, borrowed, None, READS_WITHIN, &|| on(&place.cwd));
    let open = found.as_ref().is_err_and(|why| held(why));
    let mut left = LEFT.lock().unwrap();
    if matches!(found, Ok(true)) {
        left.remove(&place.session);
    } else {
        let times = left.get(&place.session).filter(|_| !open).map_or(0, |(times, _)| *times);
        left.insert(place.session, (times + 1, Instant::now() + LEAVES_FOR * 2u32.pow(times.min(6))));
    }
    match found {
        Err(_) if open && !asked => Ok(false),
        Err(_) if open => Err(OPEN_STILL.into()),
        found => found,
    }
}

/// The turn that stood at `at` in the thread was undone. The line over turns from elsewhere goes
/// with the last of them.
pub(super) fn undone(thread: &mut Thread, at: usize) {
    let line = at.checked_sub(1).filter(|line| matches!(&thread.items[*line], Item::Notice { text, .. } if text == AWAY));
    if let Some(line) = line.filter(|_| !thread.items.get(at).is_some_and(from_elsewhere)) {
        thread.items.remove(line);
    }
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
    borrowed: Borrowed,
    pending: Option<&[String]>,
    patience: Duration,
    wanted: &dyn Fn() -> bool,
) -> Result<bool, String> {
    let at = place.written().unwrap_or_else(now_ms);
    let read = read_back(&bin_in(&place.cwd)?, &place.cwd, &place.session, patience, wanted, borrowed)?;
    // Nothing but Ruddy's process could write in it since it was read. That has gone by now, and
    // the conversation is still held.
    let written = dated(&place.cwd, &place.session, META).max(place.written());
    let told = told(read.updates);
    let state = app.state::<AppState>();
    let Some(mut thread) = state.store.lock().unwrap().data.threads.iter().find(|thread| thread.id == place.thread).cloned() else { return Ok(false) };
    let items = std::mem::take(&mut thread.items);
    let sending = pending.unwrap_or_default();
    // The last turn that came from elsewhere goes along: it may not have been over when it came in.
    let again = last_given(&items, sending).is_some_and(|last| from_elsewhere(&items[last]));
    let first = reached(&items, sending, told.iter()).map_or(usize::MAX, |known| known - usize::from(again));
    let mut before = None;
    let turns: Vec<Outside> = told
        .into_iter()
        .enumerate()
        .map(|(n, told)| {
            let did = (n >= first).then(|| shown(app, &thread, &place.cwd, &place.session, &told.did, told.ended().unwrap_or(at)));
            let here = told.number.map(|number| self::place(number, told.id.as_deref().unwrap_or_default()));
            let after = before.clone();
            before = here.or(before.take());
            Outside { told, after, did }
        })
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
        if let Some(leaf) = read.leaf {
            // The messages about to go follow what came in, and a fork from them takes that along.
            for item in &mut thread.items {
                if let Item::User { id, after, .. } = item {
                    if sending.contains(id) {
                        *after = Some(leaf.clone());
                    }
                }
            }
            thread.leaf = Some(leaf);
        }
        let kept = thread.phone.get_or_insert_with(Default::default);
        kept.seen = kept.seen.max(written.unwrap_or(0));
    });
    drop(read.borrowed);
    Ok(found)
}

/// A conversation as it was read back.
struct ReadBack {
    /// Every update Grok told it with, in order.
    updates: Vec<Value>,
    /// The place of its last prompt, if Grok said.
    leaf: Option<String>,
    /// Ruddy's process has let go of it. No other of Ruddy's has it until this is dropped.
    borrowed: Borrowed,
}

/// Has Grok read a conversation back (`session/load`), which starts no turn. Gives up after
/// `patience`, or once it is no longer wanted. The process is closed, not killed, so that it leaves
/// no journal. Read to the end, the conversation is free again by the time this returns; given up
/// on, nothing waits for that here, and `borrowed` is kept until it is.
fn read_back(bin: &Path, cwd: &str, session: &str, patience: Duration, wanted: &dyn Fn() -> bool, borrowed: Borrowed) -> Result<ReadBack, String> {
    let mut command = sys::command(bin);
    command.args(["agent", "--no-leader", "stdio"]).current_dir(cwd).env("PATH", agents::child_path());
    let mut process = Process::start(command, NAME)?;
    let (out, heard) = process.talk();
    let mut talk = Reading { out, heard, until: Instant::now() + patience, wanted, next: 1 };
    let read = talk.read(cwd, session);
    let closing = thread::spawn(move || {
        process.end();
        borrowed
    });
    let (updates, leaf) = read?;
    let borrowed = closing.join().map_err(|_| "Ruddy could not close Grok Build.".to_string())?;
    Ok(ReadBack { updates, leaf, borrowed })
}

/// Ruddy's end of that talk.
struct Reading<'a> {
    out: &'a mut dyn Write,
    heard: &'a mpsc::Receiver<Value>,
    until: Instant,
    wanted: &'a dyn Fn() -> bool,
    next: u64,
}

impl Reading<'_> {
    fn read(&mut self, cwd: &str, session: &str) -> Result<(Vec<Value>, Option<String>), String> {
        let (greeting, _) = self.ask("initialize", hello())?;
        if wants_key(&greeting) {
            self.ask("authenticate", json!({ "methodId": KEY_METHOD }))?;
        }
        let (_, updates) = self.ask("session/load", json!({ "sessionId": session, "cwd": cwd, "mcpServers": [] }))?;
        // Should it not say, the thread keeps the last place it knows.
        let points = self.ask("_x.ai/rewind/points", json!({ "sessionId": session })).map(|(points, _)| points_in(&points)).unwrap_or_default();
        Ok((updates, points.last().map(|last| place(last.index, &last.message))))
    }

    /// Asks Grok something, and returns its answer with the updates that came before it.
    fn ask(&mut self, method: &str, params: Value) -> Result<(Value, Vec<Value>), String> {
        let id = self.next;
        self.next += 1;
        self.send(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))?;
        let mut updates = Vec::new();
        loop {
            let left = self.until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err("Grok Build took too long to read the conversation back.".into());
            }
            if !(self.wanted)() {
                return Err("Stopped.".into());
            }
            match self.heard.recv_timeout(left.min(TICK)) {
                Ok(mut message) if message["method"] == "session/update" => updates.push(message["params"].take()),
                Ok(message) if message["method"].is_null() && message["id"] == id => {
                    return match message.get("error").filter(|error| !error.is_null()) {
                        Some(error) => Err(super::why(&error_text(error))),
                        None => Ok((message["result"].clone(), updates)),
                    };
                }
                // No turn runs here, so nothing it asks is for the user. Unanswered, it would wait.
                Ok(message) if message["method"].is_string() && !message["id"].is_null() => {
                    self.send(&json!({ "jsonrpc": "2.0", "id": message["id"], "error": { "code": -32601, "message": "Not supported by Ruddy." } }))?;
                }
                Ok(_) | Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => return Err("Grok Build closed before it had read the conversation back.".into()),
            }
        }
    }

    fn send(&mut self, message: &Value) -> Result<(), String> {
        writeln!(self.out, "{message}").and_then(|()| self.out.flush()).map_err(|err| format!("Could not reach {NAME}: {err}"))
    }
}

/// A message as it was read back, and the updates of what the agent did after it.
#[derive(Debug, Default)]
struct Told {
    said: String,
    /// Grok's id of it, and its number in the session. Grok's own commands have none.
    id: Option<String>,
    number: Option<u64>,
    /// When it was sent (ms).
    at: Option<u64>,
    did: Vec<Value>,
}

impl Told {
    /// When the agent last did something about it.
    fn ended(&self) -> Option<u64> {
        self.did.iter().rev().find_map(told_at).or(self.at)
    }
}

/// When an update that is read back first came (ms).
fn told_at(params: &Value) -> Option<u64> {
    params["_meta"]["agentTimestampMs"].as_u64()
}

/// The conversation as it was read back, a message at a time. Whatever went to the agent at once,
/// several messages too, comes as one.
fn told(updates: Vec<Value>) -> Vec<Told> {
    let mut told: Vec<Told> = Vec::new();
    for params in updates {
        let update = &params["update"];
        let kind = update["sessionUpdate"].as_str().unwrap_or_default();
        if kind == "user_message_chunk" {
            let about = &update["_meta"];
            // What Grok tells its agent itself, as of a command that has ended. What the agent does
            // about it is more of the turn before.
            if about["hideFromScrollback"] == true {
                continue;
            }
            let said = match update["content"]["type"].as_str() {
                Some("image") => PICTURE,
                _ => update["content"]["text"].as_str().unwrap_or_default().trim(),
            };
            let id = about["messageId"].as_str().map(str::to_string);
            // A picture and the words with it come one after the other, under one id.
            match told.last_mut().filter(|last| id.is_some() && last.id == id && last.did.is_empty()) {
                Some(last) => last.said = [last.said.as_str(), said].into_iter().filter(|said| !said.is_empty()).collect::<Vec<_>>().join("\n\n"),
                None => told.push(Told { said: said.to_string(), id, number: about["promptIndex"].as_u64(), at: told_at(&params), did: Vec::new() }),
            }
        } else if DOES.contains(&kind) {
            if let Some(turn) = told.last_mut() {
                turn.did.push(params);
            }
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
    /// The user's yes to a plan that waited with no turn under way, which is no message in the thread.
    Approved,
}

impl Given<'_> {
    fn is(&self, said: &str) -> bool {
        match self {
            Given::Words(words) => ends_with(said, words),
            Given::File(name) => only_pictures(said) || said.contains(&format!("<attachment name=\"{}\"", name.replace('"', "'"))),
            Given::GoesOn(before) => said.contains(crate::GOES_ON) || ends_with(said, before),
            Given::Approved => said == CARRY_OUT,
        }
    }
}

fn only_pictures(said: &str) -> bool {
    !said.is_empty() && said.lines().all(|line| line.is_empty() || line == PICTURE)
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

/// The same, for the messages of a thread: by their words, or up to the last that the thread has
/// Grok's id of. It has one for a turn that ended well, and for a message that joined one.
fn reached<'a>(items: &[Item], pending: &[String], turns: impl Iterator<Item = &'a Told>) -> Option<usize> {
    let (words, sent): (Vec<&str>, Vec<Option<&str>>) = turns.map(|turn| (turn.said.as_str(), turn.id.as_deref())).unzip();
    let ids: HashSet<&str> = items
        .iter()
        .filter_map(|item| match item {
            Item::User { id, turn_id, follow_up: None, .. } if !pending.contains(id) => Some([Some(id.as_str()), turn_id.as_deref()]),
            _ => None,
        })
        .flatten()
        .flatten()
        .collect();
    let named = sent.iter().rposition(|id| id.is_some_and(|id| ids.contains(id))).map(|last| last + 1);
    known(&given(items, pending), &words).max(named)
}

/// A turn read back, as the thread would have it.
struct Outside {
    told: Told,
    /// The place of the prompt before it, where a fork from its message is cut.
    after: Option<String>,
    /// What the agent did, worked out only from the last turn on that the thread has.
    did: Option<Vec<Item>>,
}

/// What the agent did in a turn that ended `at`, as items. A run that would have shown it live is
/// given the same updates, so it reads the same, and what its steps printed and changed is kept to
/// open them on.
fn shown<R: Runtime>(app: &AppHandle<R>, thread: &Thread, cwd: &str, session: &str, did: &[Value], at: u64) -> Vec<Item> {
    let options = RunOptions::default();
    let Ok(settings) = Settings::from(&options) else { return Vec::new() };
    let mut run = Run::new(cwd, settings, Opening::New, Vec::new(), options);
    // A run shows nothing of a session before it has it open.
    run.session = Some(session.to_string());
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
    // How long each took is not told.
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
    let Some(known) = reached(&thread.items, pending, turns.iter().map(|turn| &turn.told)) else { return false };
    let last = last_given(&thread.items, pending).filter(|last| from_elsewhere(&thread.items[*last]));
    let mut found = false;

    // The last turn that came in may not have been over then: it is shown as far as it is now.
    if let (Some(last), Some(did)) = (last, turns[known - 1].did.take()) {
        let same = matches!(&thread.items[last], Item::User { text, .. } if *text == turns[known - 1].told.said);
        let did_then = |item: &&Item| matches!(item, Item::Text { .. } | Item::Thought { .. } | Item::Tool { .. } | Item::Checklist { .. });
        let end = last + 1 + thread.items[last + 1..].iter().take_while(did_then).count();
        if same && much(&did) > much(&thread.items[last + 1..end]) {
            thread.items.splice(last + 1..end, did);
            found = true;
        }
    }

    let mut new: Vec<Item> = Vec::new();
    for Outside { told, after, did } in turns.drain(known..) {
        let Some(did) = did.filter(|did| !did.is_empty() || !told.said.is_empty()) else { continue };
        new.push(message(told, after, at));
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
fn message(told: Told, after: Option<String>, at: u64) -> Item {
    Item::User {
        id: new_id(),
        at: told.at.unwrap_or(at),
        text: told.said,
        attachments: Vec::new(),
        follow_up: None,
        steered: false,
        after,
        turn_id: told.id,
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
    use crate::e2e::app_with_a_project;
    #[cfg(unix)]
    use crate::{
        dispatch,
        e2e::{current, settled},
        grok::undo,
        Choice,
    };
    #[cfg(unix)]
    use tauri::test::MockRuntime;

    /// The folders of the tests that have the phone on.
    pub(super) static ON: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(Default::default);

    const SESSION: &str = "11111111-2222-4333-8444-555555555555";

    /// What Grok says of a conversation another process has open, as it said it (2.0.31).
    const OPEN: &str = "session '11111111-2222-4333-8444-555555555555' is open in another grok process (pid 71632). Switch to that grok to use it, or quit that grok, then try again here.";

    fn item(value: Value) -> Item {
        serde_json::from_value(value).unwrap()
    }

    fn user(id: &str, text: &str) -> Item {
        item(json!({ "kind": "user", "id": id, "at": 1, "text": text }))
    }

    fn waits(id: &str, text: &str) -> Item {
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

    /// Turns read back: what was said, and what was done. Each has the id `m0`, `m1`, … of Grok's.
    fn outside(turns: &[(&str, &[&str])]) -> Vec<Outside> {
        let turn = |(n, (said, did)): (usize, &(&str, &[&str]))| Outside {
            told: Told { said: said.to_string(), id: Some(format!("m{n}")), number: Some(n as u64), at: None, did: Vec::new() },
            after: n.checked_sub(1).map(|before| format!("{before}:m{before}")),
            did: Some(did.iter().map(|text| reply(text)).collect()),
        };
        turns.iter().enumerate().map(turn).collect()
    }

    #[test]
    fn grok_says_when_a_conversation_is_open_elsewhere() {
        let refused = json!({ "code": -32600, "message": "Invalid request", "data": { "code": "held_by_other_process", "heldBy": "other_window", "message": OPEN } });
        assert!(held(&super::super::why(&error_text(&refused))));
        for said in ["The session is open in another Grok.", "only IDLE sessions can be resumed", "HeldByOtherProcess", "the lock is held by another process"] {
            assert!(held(said), "{said}");
        }
        for said in ["no such session", "Grok Build did not answer.", "Not signed in"] {
            assert!(!held(said), "{said}");
        }
    }

    /// Everything up to the last message of Ruddy's is known, whatever is missing on either side.
    #[test]
    fn what_follows_the_threads_own_messages_is_new() {
        use Given::*;
        let team = "[From Ruddy, the app this thread runs in.]\nThe swarm: …\n\nBuild it.";
        assert_eq!(known(&[Words("Build it.")], &[team, "From the phone"]), Some(1), "what Ruddy adds stands before the words");
        assert_eq!(known(&[Words("one"), Words("two")], &["one\n\ntwo", "From the phone"]), Some(1), "two that went at once");
        assert_eq!(known(&[File("a.txt"), Words("look")], &["<attachment name=\"a.txt\">\nhi\n</attachment>\n\n look", "From the phone"]), Some(1), "Grok puts a space between parts");
        assert_eq!(known(&[Words("one"), Words("lost")], &["one", "From the phone"]), Some(1), "one that never reached the agent");
        assert_eq!(known(&[Words("old"), Words("new")], &["new", "From the phone"]), Some(1), "a conversation begun again");
        assert_eq!(known(&[Words("go on"), Words("x"), Words("go on")], &["go on", "x", "go on", "go on"]), Some(3), "the same words again are new");
        assert_eq!(known(&[Words("on")], &["go on"]), None, "the end of a sentence is not a message");
        assert_eq!(known(&[Words("one")], &["other", "another"]), None, "nothing says which are Ruddy's");
        assert_eq!(known(&[], &["From the phone"]), None);
        // What Ruddy tells the agent that is no message, or reads otherwise in the thread.
        assert_eq!(known(&[Words("Plan it"), Approved], &["Plan it", CARRY_OUT, "From the phone"]), Some(2));
        let go_on = format!("{}]\nGo on where you left off.", crate::GOES_ON);
        assert_eq!(known(&[Words("Build it."), GoesOn("Build it.")], &["Build it.", &go_on, "From the phone"]), Some(2));
        assert_eq!(known(&[File("a \"b\".txt")], &["<attachment name=\"a 'b'.txt\">\nhi\n</attachment>", "From the phone"]), Some(1));
        assert_eq!(known(&[File("a.png")], &[PICTURE, "From the phone"]), Some(1));
        assert_eq!(known(&[Words("like this")], &["[picture]\n\nlike this", "From the phone"]), Some(1));
    }

    #[test]
    fn a_message_is_known_by_grok_s_id_too() {
        let told = |turns: &[(&str, &[&str])]| outside(turns).into_iter().map(|turn| turn.told).collect::<Vec<_>>();
        // Ruddy's own words in the thread are not those it gave the agent.
        let mut own = user("a", "Build it.");
        if let Item::User { turn_id, .. } = &mut own {
            *turn_id = Some("m1".into());
        }
        let turns = told(&[("before", &[]), ("something else", &[]), ("From the phone", &[])]);
        assert_eq!(reached(&[own.clone()], &[], turns.iter()), Some(2));
        // One that joined a turn goes by Ruddy's own id.
        assert_eq!(reached(&[user("m2", "Also this")], &[], turns.iter()), Some(3));
        assert_eq!(reached(&[user("m2", "Also this")], &["m2".into()], turns.iter()), None, "not yet sent");
        assert_eq!(reached(&[own, user("b", "From the phone")], &[], turns.iter()), Some(3), "whichever reaches further");
    }

    #[test]
    fn only_messages_the_agent_was_given_count() {
        let plan = |id: &str, state: &str| item(json!({ "kind": "approval", "id": id, "at": 1, "tool": "Plan", "title": "", "detail": "", "canAlways": false, "plan": true, "state": state }));
        let items = [
            user("a", "one"),
            waits("b", "never went"),
            item(json!({ "kind": "user", "id": "c", "at": 1, "text": "", "attachments": [{ "kind": "text", "name": "a.txt", "detail": "" }] })),
            plan("d", "allowed"),
            plan("e", "denied"),
            item(json!({ "kind": "user", "id": "f", "at": 1, "text": "Resume", "by": "resume" })),
            user("g", "about to go"),
        ];
        assert_eq!(given(&items, &["g".into()]), [Given::Words("one"), Given::File("a.txt"), Given::Approved, Given::GoesOn("one")]);
    }

    #[test]
    fn turns_from_elsewhere_come_in_once_and_before_what_waits() {
        let turns = || outside(&[("Hello", &["Hi there"]), ("From the phone", &["Done there"])]);
        let mut thread = a_thread(vec![user("a", "Hello"), reply("Hi there"), waits("b", "Later"), user("c", "Back here")]);
        let pending = ["c".to_string()];
        assert!(bring_in(&mut thread, turns(), &pending, 7));
        let now = ["you: Hello", "Hi there", "(While Ruddy was away)", "phone: From the phone", "Done there", "not sent: Later", "you: Back here"];
        assert_eq!(words(&thread.items), now);
        // It can be forked from and undone as one of Ruddy's own.
        let Item::User { at: 7, device: Some(device), after: Some(after), turn_id: Some(turn), .. } = &thread.items[3] else { panic!("{:#?}", thread.items[3]) };
        assert_eq!((device.as_str(), after.as_str(), turn.as_str()), ("Grok Build", "0:m0", "m1"));
        assert!(!bring_in(&mut thread, turns(), &pending, 8), "read back again, it adds nothing");
        assert_eq!(words(&thread.items), now);

        // More from elsewhere goes under the same line, until Ruddy has had a turn in between.
        thread.items.truncate(5);
        let more = |last: &'static str| outside(&[("Hello", &["Hi there"]), ("From the phone", &["Done there"]), ("Again", &["Sure"]), ("Here", &["Yes"]), (last, &["Ok"])]);
        assert!(bring_in(&mut thread, more("Here").drain(..3).collect(), &[], 9));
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
        thread.items.push(waits("b", "Later"));
        let whole = || outside(&[("Hello", &["Hi there"]), ("From the phone", &["Looking", "Done there"])]);
        assert!(bring_in(&mut thread, whole(), &[], 8));
        assert_eq!(words(&thread.items)[2..], ["(While Ruddy was away)", "phone: From the phone", "Looking", "Done there", "not sent: Later"]);
        assert!(!bring_in(&mut thread, whole(), &[], 9));
        // A turn of Ruddy's own stays as the thread has it.
        let mut own = a_thread(vec![user("a", "Hello"), reply("Hi")]);
        assert!(!bring_in(&mut own, outside(&[("Hello", &["Hi there", "and more"])]), &[], 7));
        assert_eq!(words(&own.items), ["you: Hello", "Hi"]);
    }

    fn update(at: u64, update: Value) -> Value {
        json!({ "sessionId": SESSION, "update": update, "_meta": { "agentTimestampMs": at, "isReplay": true } })
    }

    fn said(at: u64, content: Value, about: Value) -> Value {
        update(at, json!({ "sessionUpdate": "user_message_chunk", "content": content, "_meta": about }))
    }

    fn text(text: &str) -> Value {
        json!({ "type": "text", "text": text })
    }

    /// As Grok 2.0.31 reads a conversation back.
    #[test]
    fn a_turn_read_back_reads_as_it_would_have_live() {
        let (app, root) = app_with_a_project();
        let step = |at: u64, id: &str, command: &str, status: &str, printed: &str| {
            let tool = json!({ "version": 1, "name": "run_terminal_command", "kind": "execute", "namespace": "grok_build", "label": "Run Command" });
            update(at, json!({ "sessionUpdate": "tool_call", "toolCallId": id, "title": format!("Execute `{command}`"), "kind": "execute", "status": status,
                "content": [{ "type": "content", "content": text(printed) }], "rawInput": { "command": command, "description": "Do it" }, "_meta": { "x.ai/tool": tool } }))
        };
        let updates = vec![
            update(1, json!({ "sessionUpdate": "available_commands_update", "availableCommands": [] })),
            said(10, json!({ "type": "image", "data": "", "mimeType": "image/png" }), json!({ "messageId": "m0", "promptIndex": 0 })),
            said(10, text("Test it.\n"), json!({ "messageId": "m0", "promptIndex": 0 })),
            update(20, json!({ "sessionUpdate": "agent_thought_chunk", "content": text("Hm.") })),
            // A step comes whole, as it ended.
            step(40, "c1", "npm test", "completed", "1 failed"),
            // What Grok tells its agent of a command that has ended is no message of the user's.
            said(50, text("<system_notification>it ended</system_notification>"), json!({ "hideFromScrollback": true })),
            update(60, json!({ "sessionUpdate": "agent_message_chunk", "content": text("One fails.") })),
            step(70, "c2", "npm run dev", "in_progress", ""),
            said(80, text("/compact"), json!({ "hostTurn": true })),
            said(90, text("Thanks"), json!({ "messageId": "m1", "promptIndex": 1 })),
        ];
        let turns = told(updates);
        let heads: Vec<_> = turns.iter().map(|turn| (turn.said.as_str(), turn.id.as_deref(), turn.number, turn.at, turn.did.len())).collect();
        assert_eq!(heads, [("[picture]\n\nTest it.", Some("m0"), Some(0), Some(10), 4), ("/compact", None, None, Some(80), 0), ("Thanks", Some("m1"), Some(1), Some(90), 0)]);
        assert_eq!((turns[0].ended(), turns[1].ended()), (Some(70), Some(80)));
        let did = shown(&app, &a_thread(Vec::new()), "/work", SESSION, &turns[0].did, 70);
        assert_eq!(words(&did)[1..], ["Ran npm test [Ok]", "One fails."], "one still going is left for later: {did:#?}");
        assert!(matches!(&did[0], Item::Thought { text, ms: None, at: 70, .. } if text == "Hm."), "{did:#?}");
        let Item::Tool { id, run: Some(run), at: 70, .. } = &did[1] else { panic!("{did:#?}") };
        assert_eq!((run.command.as_str(), run.ms), ("npm test", None));
        let printed = crate::outputs::read(&app.state::<AppState>().outputs, "t", id);
        assert!(printed.is_some_and(|printed| printed.contains("1 failed")), "the step opens on what it printed");
        let _ = std::fs::remove_dir_all(root);
    }

    /// Plays `grok`: the files beside it say what it answers, and it writes down what it was asked.
    /// Each has a conversation of its own in place of `SESSION`. As Grok does, it writes `meta.json`
    /// whenever it has had a conversation open, and the record only where it worked in it.
    #[cfg(unix)]
    const GROK: &str = r##"#!/bin/sh
note() { echo "$1" >> "$0.log"; }
answer() { echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":$1}"; }
refuse() { echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"error\":{\"code\":-32600,\"message\":\"Invalid request\",\"data\":{\"message\":\"$1\"}}}"; }
[ "$1" = agent ] || case "$*" in *agent*) ;; *) exit ;; esac
folder="${0%/*}/sessions/11111111-2222-4333-8444-555555555555"
opened='{"modes":{"currentModeId":"default"},"configOptions":[],"models":{"currentModelId":"stood-in","availableModels":[]}}'
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$line" in
    *'"initialize"'*) answer '{"protocolVersion":1,"authMethods":[{"id":"cached_token"}]}' ;;
    *'"session/new"'*) note new; open=yes; mkdir -p "$folder"; answer "{\"sessionId\":\"11111111-2222-4333-8444-555555555555\",${opened#?}" ;;
    *'"session/load"'*)
      note load
      [ -f "$0.silent" ] && continue
      if [ -f "$0.broken" ]; then refuse 'no such session'; continue; fi
      if [ -f "$0.held" ]; then refuse "$(cat "$0.held")"; continue; fi
      open=yes; cat "$0.replay"; answer "$opened" ;;
    *'"session/resume"'*)
      note resume
      if [ -f "$0.held" ]; then refuse "$(cat "$0.held")"; continue; fi
      open=yes; answer "$opened" ;;
    *'"_x.ai/rewind/points"'*) answer "{\"rewind_points\":[$(cat "$0.points")]}" ;;
    *'"_x.ai/rewind/execute"'*) note back; wrote=yes; answer '{"success":true}' ;;
    *'"session/prompt"'*)
      note prompt
      wrote=yes
      n=$(wc -l < "$0.turns" | tr -d ' '); echo >> "$0.turns"
      echo '{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"11111111-2222-4333-8444-555555555555","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"Done here."}}}}'
      answer "{\"stopReason\":\"end_turn\",\"_meta\":{\"totalTokens\":10,\"promptId\":\"q$n\"}}" ;;
    *) [ -n "$id" ] && answer '{}' ;;
  esac
done
sleep 0.15
[ -n "$wrote" ] && echo written >> "$folder/session.sqlite"
[ -n "$open" ] && echo '{}' > "$folder/meta.json"
note gone
"##;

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
            let bin = root.join("grok.sh");
            std::fs::write(&bin, GROK.replace(SESSION, &session)).unwrap();
            std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
            std::fs::create_dir(root.join("sessions")).unwrap();
            let cwd = root.join("project").real_path().unwrap().to_string_lossy().into_owned();
            STAND_INS.lock().unwrap().insert(cwd.clone(), bin.clone());
            let mut played = Self { app, root, bin, cwd, thread: String::new(), session };
            played.put("turns", "");
            played.put("points", r#"{"prompt_index":0,"messageId":"q0"}"#);
            ON.lock().unwrap().insert(played.cwd.clone());
            played.thread = played.send("Build it.", Choice::New);
            assert_eq!(played.asked(), ["new", "prompt", "gone"]);
            assert!(played.now().phone.is_some_and(|kept| kept.seen > 0), "the thread has all of its own turn");
            played
        }

        /// Sends a message and waits until its run has gone.
        fn send(&self, text: &str, to: Choice) -> String {
            let options = RunOptions { agent: Some(ID.into()), ..Default::default() };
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
                assert!(Instant::now() < until, "never: {what}: {:?} {:#?}", self.asked(), self.words());
                thread::sleep(Duration::from_millis(20));
            }
        }

        fn beside(&self, name: &str) -> PathBuf {
            PathBuf::from(format!("{}.{name}", self.bin.display()))
        }

        fn put(&self, name: &str, text: &str) {
            std::fs::write(self.beside(name), text).unwrap();
        }

        fn remove(&self, name: &str) {
            std::fs::remove_file(self.beside(name)).unwrap();
        }

        fn kept(&self, name: &str) -> PathBuf {
            self.root.join("sessions").join(&self.session).join(name)
        }

        /// The conversation is open on the phone, or in another Grok Build.
        fn is_open(&self) {
            self.put("held", OPEN);
        }

        /// The conversation goes on elsewhere, and is these turns now.
        fn goes_on(&self, turns: &[(&str, &str)]) {
            let mut lines = String::new();
            let mut points = Vec::new();
            for (n, (user, agent)) in turns.iter().enumerate() {
                let id = format!("q{n}");
                let did = json!({ "sessionUpdate": "agent_message_chunk", "content": text(agent) });
                for params in [said(n as u64 * 10 + 1, text(user), json!({ "messageId": id, "promptIndex": n })), update(n as u64 * 10 + 5, did)] {
                    lines += &(json!({ "jsonrpc": "2.0", "method": "session/update", "params": params }).to_string().replace(SESSION, &self.session) + "\n");
                }
                points.push(json!({ "prompt_index": n, "messageId": id }).to_string());
            }
            self.put("replay", &lines);
            self.put("points", &points.join(","));
            thread::sleep(Duration::from_millis(5));
            std::fs::write(self.kept("session.sqlite"), "written").unwrap();
        }

        /// What the stand-in was asked since the last time, once it has gone.
        fn asked(&self) -> Vec<String> {
            let gone = || std::fs::read_to_string(self.beside("log")).map_or(true, |log| log.is_empty() || log.ends_with("gone\n"));
            let until = Instant::now() + Duration::from_secs(5);
            while !gone() && Instant::now() < until {
                thread::sleep(Duration::from_millis(10));
            }
            let log = std::fs::read_to_string(self.beside("log")).unwrap_or_default();
            let _ = std::fs::remove_file(self.beside("log"));
            log.lines().map(str::to_string).collect()
        }

        fn has_asked(&self, what: &str) -> bool {
            std::fs::read_to_string(self.beside("log")).is_ok_and(|log| log.lines().any(|line| line == what))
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
    const HERE: (&str, &str) = ("Build it.", "Done here.");
    #[cfg(unix)]
    const THERE: (&str, &str) = ("From the phone", "Done there.");

    #[cfg(unix)]
    #[test]
    fn a_message_goes_once_the_phone_is_done_and_after_what_it_did() {
        let it = Played::new();
        // Open on the phone, which has done nothing yet: Ruddy's run finds out. Nothing is sent into
        // it, and the message is kept to send again.
        it.is_open();
        it.reply("And test it.");
        assert_eq!(it.asked(), ["resume", "gone"]);
        let refused = format!("({OPEN_ELSEWHERE})");
        assert_eq!(it.now().status, Status::Failed);
        assert_eq!(it.words(), ["you: Build it.", "Done here.", &refused, "not sent: And test it."]);

        // The phone is at work in it: that is known before a run is started.
        it.goes_on(&[HERE, THERE]);
        it.reply("Now?");
        assert_eq!(it.asked(), ["load", "gone"]);
        assert_eq!(it.words()[2..], [&refused, "not sent: And test it.", &refused, "not sent: Now?"]);

        // Left there: what the phone did comes first. The run waits until the process that read it
        // has gone, as Grok lets one have it open.
        it.remove("held");
        it.reply("Go on.");
        assert_eq!(it.asked(), ["load", "gone", "resume", "prompt", "gone"]);
        let now = it.now();
        assert_eq!(now.status, Status::Idle, "{now:#?}");
        let words = it.words();
        let came = ["(While Ruddy was away)", "phone: From the phone", "Done there."];
        assert!(words.windows(3).any(|three| three == came) && words.ends_with(&["you: Go on.".into(), "Done here.".into()]), "{words:#?}");
        // Its place in the conversation, and that of the message that follows it.
        let about = |item| match item {
            Item::User { text, at, after, turn_id, follow_up: None, .. } => Some((text, at, after, turn_id)),
            _ => None,
        };
        let users: Vec<_> = now.items.iter().cloned().filter_map(about).collect();
        assert_eq!(users[1], ("From the phone".into(), 11, Some("0:q0".into()), Some("q1".into())));
        assert_eq!((users[2].0.as_str(), users[2].2.as_deref()), ("Go on.", Some("1:q1")));

        // Nothing was done elsewhere since: nothing is read back, though Ruddy had it open.
        it.reply("More.");
        assert_eq!(it.asked(), ["resume", "prompt", "gone"]);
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
            it.goes_on(&[HERE, THERE]);
            it.is_open();
            it.reply("Go on.");
            it.remove("held");
            it.until("it is free again", || Borrowed::of(&it.session).is_some());
            assert_eq!(catch_up_all(&it.app, false), Ok(1), "noted: {noted}");
            let words = it.words();
            let came = ["(While Ruddy was away)", "phone: From the phone", "Done there."];
            assert!(words.windows(3).any(|three| three == came) && words.contains(&"not sent: Go on.".into()), "{words:#?}");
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
        it.goes_on(&[HERE, THERE]);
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
        it.goes_on(&[HERE, THERE]);
        it.put("broken", "");
        it.reply("Go on.");
        assert_eq!(it.asked(), ["load", "gone", "resume", "prompt", "gone"]);
        assert_eq!(it.words()[2..], ["you: Go on.", "(What was done on your phone could not be shown: no such session)", "Done here."]);
        assert_eq!(it.now().status, Status::Idle);
    }

    /// Grok that never answers holds nothing up for longer than it is given, and Stop ends the wait
    /// at once. It is closed, not killed.
    #[cfg(unix)]
    #[test]
    fn a_silent_grok_is_given_up_on() {
        let it = Played::new();
        update_thread(&it.app, &it.thread, false, |thread| thread.phone = None);
        it.goes_on(&[HERE, THERE]);
        it.put("silent", "");
        let began = Instant::now();
        let borrowed = Borrowed::of(&it.session).unwrap();
        let read = read_back(&it.bin, &it.cwd, &it.session, Duration::from_millis(400), &|| true, borrowed);
        assert!(read.is_err_and(|why| why.contains("too long")) && began.elapsed() < Duration::from_secs(3), "{:?}", began.elapsed());
        it.until("it is closed", || it.has_asked("gone"));
        it.until("it is free again", || Borrowed::of(&it.session).is_some());
        it.asked();

        let options = RunOptions { agent: Some(ID.into()), ..Default::default() };
        dispatch(&it.app, "p", "Go on.", Choice::Resume { thread_id: it.thread.clone() }, options, Vec::new()).unwrap();
        it.until("it is asked", || it.has_asked("load"));
        let pressed = Instant::now();
        crate::stop(it.app.clone(), it.thread.clone());
        settled(&it.app, &it.thread);
        it.until("the run goes", || !has_run(&it.thread));
        assert!(pressed.elapsed() < Duration::from_secs(3), "{:?}", pressed.elapsed());
        it.until("it is closed", || it.has_asked("gone"));
        assert_eq!(it.asked(), ["load", "gone"], "no run was started");
        assert!(it.now().halted().is_some(), "{:#?}", it.now());
        it.remove("silent");
        it.until("it is free again", || Borrowed::of(&it.session).is_some());
        assert_eq!(catch_up_all(&it.app, false), Ok(1), "what the phone did is not lost by it");
    }

    #[cfg(unix)]
    #[test]
    fn an_idle_thread_catches_up_by_itself() {
        let it = Played::new();
        assert!(place_of(&it.app, &it.thread, idle).is_some_and(|place| place.written().is_some()));
        assert_eq!(catch_up_all(&it.app, false), Ok(0));
        assert!(it.asked().is_empty(), "what Ruddy's own run wrote, up to its end, is no news");

        // The phone is at it: it is left alone until it is free. Only one who asked is told.
        it.goes_on(&[HERE, ("From the phone", "Looking.")]);
        it.is_open();
        assert_eq!(catch_up_all(&it.app, false), Ok(0));
        assert_eq!(it.asked(), ["load", "gone"]);
        assert_eq!(catch_up_all(&it.app, false), Ok(0));
        assert!(it.asked().is_empty(), "not again at once");
        assert_eq!(catch_up_all(&it.app, true), Err(OPEN_STILL.into()));
        assert_eq!(it.words().len(), 2);
        // Asked at once, it waits for the process that was refused to be gone.
        assert_eq!(catch_up_all(&it.app, true), Err(OPEN_STILL.into()));
        it.remove("held");
        assert_eq!(catch_up_all(&it.app, true), Ok(1));
        assert_eq!(it.asked(), ["load", "gone", "load", "gone", "load", "gone"]);
        assert_eq!(it.words()[2..], ["(While Ruddy was away)", "phone: From the phone", "Looking."]);
        assert_eq!(it.now().leaf.as_deref(), Some("1:q1"));
        // Reading it wrote `meta.json` there.
        assert_eq!(catch_up_all(&it.app, true), Ok(0));
        assert!(it.asked().is_empty(), "it is up to date");

        // Opened in the window once there is more, the thread has the rest of the turn.
        it.goes_on(&[HERE, ("From the phone", "Looking. Done there.")]);
        maybe_catch_up_on_open(it.app.clone(), it.thread.clone());
        it.until("the rest", || it.words()[2..] == ["(While Ruddy was away)", "phone: From the phone", "Looking. Done there."]);

        // One that is at work is its run's, and one that is being asked about is not touched.
        it.goes_on(&[HERE, ("From the phone", "Looking. Done there."), ("Once more", "Yes.")]);
        update_thread(&it.app, &it.thread, false, |thread| thread.status = Status::Working);
        it.asked();
        assert_eq!((catch_up_all(&it.app, true), catch_up_thread(&it.app, &it.thread)), (Ok(0), Ok(false)));
        update_thread(&it.app, &it.thread, false, |thread| thread.status = Status::Failed);
        let borrowed = Borrowed::of(&it.session).unwrap();
        LEFT.lock().unwrap().remove(&it.session);
        assert_eq!(catch_up_all(&it.app, false), Ok(0));
        drop(borrowed);
        update_thread(&it.app, &it.thread, false, |thread| thread.marks.archived = true);
        assert_eq!(catch_up_all(&it.app, true), Ok(0));
        update_thread(&it.app, &it.thread, false, |thread| thread.marks.archived = false);
        assert!(it.asked().is_empty());

        // One that cannot be read says why when asked for, and the watcher leaves it for a while.
        it.put("broken", "");
        assert_eq!(catch_up_all(&it.app, true), Err("no such session".into()));
        it.asked();
        assert_eq!(catch_up_all(&it.app, false), Ok(0));
        assert!(it.asked().is_empty(), "not again at once");
        it.remove("broken");
        it.until("it is free again", || Borrowed::of(&it.session).is_some());
        assert_eq!(catch_up_thread(&it.app, &it.thread), Ok(true));
        assert_eq!((it.now().status, it.words().last().unwrap().as_str()), (Status::Idle, "Yes."));

        // Turned off, Ruddy looks no more.
        ON.lock().unwrap().remove(&it.cwd);
        it.goes_on(&[HERE]);
        it.asked();
        assert_eq!(catch_up_all(&it.app, true), Ok(0));
        maybe_catch_up_on_open(it.app.clone(), it.thread.clone());
        it.reply("Go on.");
        assert_eq!(it.asked(), ["resume", "prompt", "gone"]);
        it.is_open();
        it.reply("Still there?");
        assert!(it.words().iter().any(|line| line.contains("is open in another grok process")), "without the phone, Grok's own words: {:#?}", it.words());
    }

    /// The turn that would go is not the one the user has seen last.
    #[cfg(unix)]
    #[test]
    fn a_turn_from_the_phone_is_not_undone_unseen() {
        let it = Played::new();
        it.goes_on(&[HERE, THERE]);
        assert!(undo(&it.app, &it.thread).is_err_and(|why| why.contains("just come in")));
        assert_eq!(it.asked(), ["load", "gone"]);
        assert_eq!(it.words()[3..], ["phone: From the phone", "Done there."]);
        assert_eq!(undo(&it.app, &it.thread), Ok(()));
        assert_eq!(it.asked(), ["resume", "back", "gone"]);
        assert_eq!(it.words()[..2], ["you: Build it.", "Done here."]);
        assert!(!it.words().iter().any(|line| line.starts_with("phone:") || line.contains(AWAY)), "{:#?}", it.words());
        // What Ruddy itself wrote there is no news.
        assert_eq!(catch_up_all(&it.app, true), Ok(0));
        assert!(it.asked().is_empty());
    }

    /// An empty journal is there while a conversation is open, and says nothing was done. Nor does
    /// what Grok notes about it as Ruddy only opens it.
    #[test]
    fn a_conversation_that_was_only_opened_is_not_behind() {
        let root = std::env::temp_dir().join(format!("ruddy-grok-journal-{}", new_id()));
        let cwd = root.join("project").to_string_lossy().into_owned();
        let session = new_id();
        let folder = root.join("sessions").join(&session);
        std::fs::create_dir_all(&folder).unwrap();
        STAND_INS.lock().unwrap().insert(cwd.clone(), root.join("grok.sh"));
        let mut place = Place { thread: "t".into(), session: session.clone(), cwd: cwd.clone(), seen: 0, active: 0 };
        assert_eq!((place.written(), place.behind()), (None, false), "kept some other way");
        let write = |name: &str, text: &str| {
            thread::sleep(Duration::from_millis(20));
            std::fs::write(folder.join(name), text).unwrap();
        };
        write("session.sqlite", "words");
        place.seen = place.written().unwrap();
        write("session.sqlite-wal", "");
        assert!(!place.behind());
        write("session.sqlite-wal", "more");
        assert!(place.behind());
        place.seen = place.written().unwrap();
        write(META, "{}");
        assert!(place.behind());
        opened(&cwd, &session);
        assert!(!place.behind());
        write(META, "{ }");
        assert!(place.behind(), "someone else had it open since");
        place.session = "../elsewhere".into();
        assert_eq!(place.written(), None);
        let _ = std::fs::remove_dir_all(root);
    }
}
