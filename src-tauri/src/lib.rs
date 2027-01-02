mod agents;
mod answers;
mod app_update;
mod apps;
mod assemble;
mod attach;
mod browser;
mod chrome;
mod cli_update;
mod codex;
mod commit;
mod context;
mod details;
mod dictation;
mod drafts;
mod agy;
mod draft_prompts;
mod dsh;
mod export;
mod find;
mod kept;
mod pi;
mod git;
mod grok;
mod loops;
mod links;
mod media;
mod model;
mod outputs;
mod pane;
mod phone;
mod pictures;
mod preview;
mod recent;
mod report;
mod retention;
mod runner;
mod sent_files;
mod side;
mod team;
mod texts;
mod signin;
mod store;
// On Windows a job object does the watcher's work.
#[cfg_attr(windows, path = "strays_windows.rs")]
mod strays;
mod sys;
mod threads;
mod titlebar;
mod touched;
mod usage;
mod voice;
mod watch;

#[cfg(test)]
mod e2e;
#[cfg(test)]
mod e2e_codex;
#[cfg(test)]
mod e2e_dsh;
#[cfg(test)]
mod e2e_phone;
// Its stand-ins for Claude Code are shell scripts.
#[cfg(all(test, unix))]
mod e2e_runs;

use crate::sys::RealPath;
use model::{
    new_id, now_ms, summarize, Attachment, FollowUp, Item, Project, RunOptions, Status, Thread, ThreadEvent,
    ThreadSummary,
};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;
use store::Store;
use tauri::{AppHandle, Emitter, Manager, RunEvent, Runtime};

pub struct AppState {
    pub store: Mutex<Store>,
    pub runs: runner::Runs,
    pub dictation: dictation::Dictation,
    /// Where each sent message's attachments are kept, so one that waits for the next turn still has them.
    pub attachments: PathBuf,
    /// Where the pictures that steps returned are kept, one folder per thread.
    pub pictures: PathBuf,
    /// Where what commands printed is kept, one folder per thread.
    pub outputs: PathBuf,
    /// The pages shown in the Page tab.
    pub pane: pane::Pane,
    /// The browser each run is given, once it is ready.
    pub browser: browser::Browser,
}

/// One timer per desktop. A quiet turn (e.g. waiting on a command) gets its last
/// changes saved even if the agent sends nothing else. Never sleep holding the store.
fn start_thread_flusher<R: Runtime>(app: AppHandle<R>, interval: Duration) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let state = app.state::<AppState>();
        loop {
            std::thread::sleep(interval);
            let mut store = state.store.lock().unwrap_or_else(|e| e.into_inner());
            if store.closing {
                break;
            }
            store.flush_dirty();
        }
    })
}

impl AppState {
    /// Readers may still deliver output while the runners are stopping. Do not hold
    /// the store across stop_all, which needs the runners' own locks.
    fn begin_exit(&self) {
        self.store.lock().unwrap_or_else(|e| e.into_inner()).exiting = true;
    }

    fn save_on_exit(&self) {
        let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
        store.save();
        // A late reader cannot write after this final save, even on a quick restart.
        store.closing = true;
    }
}

/// Changes a thread and tells the window about it. Save immediately at turn boundaries
/// and batch the many small changes in the middle of a turn.
pub fn update_thread<R: Runtime>(app: &AppHandle<R>, id: &str, save: bool, change: impl FnOnce(&mut Thread)) {
    update_thread_if(app, id, save, |_| true, change);
}

/// Test the condition under the same lock as the change so shutdown cannot begin
/// between deciding to finish a turn and marking the worker's report as owed.
/// A change that takes the thread out of the archive takes along the threads that come with it.
fn update_thread_if<R: Runtime>(
    app: &AppHandle<R>,
    id: &str,
    save: bool,
    allowed: impl FnOnce(&Store) -> bool,
    change: impl FnOnce(&mut Thread),
) -> bool {
    let state = app.state::<AppState>();
    let done = {
        let mut store = state.store.lock().unwrap_or_else(|e| e.into_inner());
        if store.closing || !allowed(&store) {
            return false;
        }
        let Some(thread) = store.data.threads.iter_mut().find(|t| t.id == id) else {
            return false;
        };
        let was_busy = busy(thread);
        let was_away = thread.marks.archived;
        change(thread);
        // A turn that was being stopped is over: its notice says what was cut off.
        thread.stop_over();
        // A thread Ruddy asked for owes a report once its turn is over (`team.rs`).
        team::after(thread, was_busy);
        let thread = thread.clone();
        let back = if was_away && !thread.marks.archived { threads::unarchive_along(&mut store.data.threads, id, true) } else { Vec::new() };
        if save {
            store.save_thread(id);
        } else {
            store.mark_dirty(id);
        }
        if !back.is_empty() {
            store.save_threads(&back);
        }
        let mut done = vec![changed(&store, was_busy, thread, save)];
        for thread in store.data.threads.iter().filter(|t| back.contains(&t.id)) {
            done.push(changed(&store, busy(thread), thread.clone(), true));
        }
        done
    };
    for one in done {
        announce(app, one);
    }
    true
}

/// Changes several threads the same way, saves once, and tells the window about each. Gives
/// the threads that were there to change.
pub fn update_threads<R: Runtime>(app: &AppHandle<R>, ids: &[String], mut change: impl FnMut(&mut Thread)) -> Vec<String> {
    let state = app.state::<AppState>();
    let done: Vec<Changed> = {
        let mut store = state.store.lock().unwrap_or_else(|e| e.into_inner());
        if store.closing {
            return Vec::new();
        }
        let mut touched = Vec::new();
        for id in ids {
            let Some(thread) = store.data.threads.iter_mut().find(|t| &t.id == id) else {
                continue;
            };
            let was_busy = busy(thread);
            change(thread);
            thread.stop_over();
            team::after(thread, was_busy);
            touched.push((was_busy, thread.clone()));
        }
        if touched.is_empty() {
            return Vec::new();
        }
        let ids: Vec<String> = touched.iter().map(|(_, thread)| thread.id.clone()).collect();
        store.save_threads(&ids);
        touched.into_iter().map(|(was_busy, thread)| changed(&store, was_busy, thread, true)).collect()
    };
    let ids = done.iter().map(|d| d.event.thread.id.clone()).collect();
    for one in done {
        announce(app, one);
    }
    ids
}

/// What a change to a thread tells the window and the team.
struct Changed {
    event: ThreadEvent,
    /// The turn began (with the project's folder) or ended.
    turn: Option<(bool, String)>,
    wakes: bool,
}

fn changed(store: &Store, was_busy: bool, thread: Thread, save: bool) -> Changed {
    // Which files the turn changed is noted once the store is free (`touched.rs`).
    let now_busy = busy(&thread);
    let turn = (was_busy != now_busy)
        .then(|| store.data.projects.iter().find(|p| p.id == thread.project_id).map(|p| (now_busy, p.path.clone())))
        .flatten();
    // A `wait` of the team's looks again at once only where it could find something new
    // (`team.rs`): a worker's turn began or ended, it wants a step allowed, it owes a report, or
    // it asked something in passing, which is saved as it comes; a lead was saved, stopped, or
    // written to. Not for each word an agent streams.
    let wakes = thread
        .asked
        .as_ref()
        .is_some_and(|asked| was_busy != now_busy || thread.status == Status::Waiting || (asked.owes && !now_busy) || (save && team::has_untold_ask(&thread)))
        || thread.team.as_ref().is_some_and(|lead| {
            save || lead.held || matches!(thread.items.last(), Some(Item::User { follow_up: Some(FollowUp::Queued), .. }))
        });
    Changed { event: ThreadEvent { summary: summarize(&thread, &store.data.threads), thread }, turn, wakes }
}

fn announce<R: Runtime>(app: &AppHandle<R>, done: Changed) {
    let id = done.event.thread.id.clone();
    match done.turn {
        Some((true, cwd)) => touched::begin(&id, &cwd),
        Some((false, _)) => touched::end(&id),
        None => {}
    }
    let _ = app.emit("ruddy:thread", done.event);
    if done.wakes {
        team::wake();
    }
}

fn busy(thread: &Thread) -> bool {
    matches!(thread.status, Status::Working | Status::Waiting)
}

fn title_from(prompt: &str) -> String {
    let line: String = prompt
        .lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or_default()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if line.chars().count() <= 48 {
        return line;
    }
    let cut: String = line.chars().take(48).collect();
    let cut = cut.rsplit_once(' ').map_or(cut.as_str(), |(head, _)| head);
    format!("{cut}…")
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AppData {
    projects: Vec<Project>,
    threads: Vec<ThreadSummary>,
    /// The usual team, and Ruddy's usual words where the user wrote none (`team.rs`).
    team: team::Team,
    /// The projects with a usual team of their own, by project id.
    project_teams: std::collections::BTreeMap<String, team::Team>,
    team_words: team::Words,
}

/// Which thread a message goes to. The user always says, as in Claude Code: a
/// project's home starts a new thread, and the box inside a thread carries that
/// thread on. Ruddy never picks a thread for them.
enum Choice {
    New,
    Resume { thread_id: String },
    /// A new thread that starts from a copy of this one's conversation: all of
    /// it, or what came before the message `at`. This one stays as it is.
    Fork { thread_id: String, at: Option<String> },
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Sent {
    thread_id: String,
}

/// Puts a message in the thread `to` names, and starts the agent on it.
///
/// `options` are the model, thinking level and mode picked under the composer,
/// and the agent a new thread runs on. `attachments` go to the agent with the
/// text.
fn dispatch<R: Runtime>(
    app: &AppHandle<R>,
    project_id: &str,
    text: &str,
    to: Choice,
    options: RunOptions,
    attachments: Vec<Attachment>,
) -> Result<Sent, String> {
    dispatch_as(app, project_id, text, to, options, attachments, How::default())
}

/// What a message is besides its words, when Ruddy does something with it itself.
#[derive(Clone, Debug, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct How {
    /// The command of Ruddy's own it was typed under: `/loop 10m`. Shown with it; the agent never sees it.
    pub lead: Option<String>,
    /// Seconds between sendings: the message starts the thread's loop.
    pub every: Option<u64>,
    /// Who sends it, when that is not the user: the loop itself.
    pub by: Option<String>,
    /// Sent while the agent works, to wait for the turn to end: it starts the next one.
    pub queue: bool,
    /// A command to be run now by an agent at work that takes one only where a message begins:
    /// the agent ends its turn for it. Claude Code's `/compact`, from its queued row.
    pub cut: bool,
    /// The waiting message this one takes the place of: one that is sent after all, or was changed.
    pub replaces: Option<String>,
    /// In a thread Ruddy leads: the team for this message's turn, when it is not the usual one.
    pub team: Option<team::Team>,
    /// `thread` keeps `team` for the thread's later turns too; `usual` takes the thread's own away.
    pub team_scope: Option<String>,
    /// What is different about `team`, as the window words it, to show with the message.
    pub team_note: Vec<String>,
    /// The agent no longer has the thread's session: this message starts a new one, with a
    /// summary of what was said before (`retention::reset_session`).
    pub fresh_session: bool,
    /// The whole of `team`, agent by agent, to show with `team_note`.
    pub team_shown: Vec<team::Shown>,
    /// With `by: "team"`: the threads whose reports the message carries.
    #[serde(skip)]
    pub about: Vec<String>,
    /// What the agent is given in place of the words shown: a brief with what goes before it.
    #[serde(skip)]
    pub told: Option<String>,
    /// The thread is one Ruddy asked for, from another thread.
    #[serde(skip)]
    pub asked: Option<team::AskedBy>,
}

/// As `dispatch`, for a message that is more than its words (`How`).
fn dispatch_as<R: Runtime>(
    app: &AppHandle<R>,
    project_id: &str,
    text: &str,
    to: Choice,
    options: RunOptions,
    attachments: Vec<Attachment>,
    how: How,
) -> Result<Sent, String> {
    let text = text.trim();
    if text.is_empty() && attachments.is_empty() {
        return Err("There is nothing to send.".into());
    }
    // A team sent to a manager at work is in force at once, as Apply puts it (`team.rs`).
    let how = team::with_message(app, &to, text, how);
    attach::check(&attachments)?;
    // With nothing written, a paste's first words name a new thread, or else the file names do.
    let names = attachments.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(" ");
    let pasted = attachments.iter().filter(|a| attach::is_paste(a)).find_map(|a| attach::first_words(&a.data));
    let words = if text.is_empty() { pasted.unwrap_or(names.as_str()) } else { text };
    let state = app.state::<AppState>();

    let (thread_id, start, events, between) = {
        let mut store = state.store.lock().unwrap();
        let project = store
            .data
            .projects
            .iter()
            .find(|p| p.id == project_id)
            .cloned()
            .ok_or("That project is no longer in Ruddy.")?;
        let now = now_ms();
        // The agent picked under the composer. It decides where a new thread runs.
        let picked_agent = match options.agent.as_deref() {
            None | Some("claude") => "claude",
            Some("codex") => "codex",
            Some(agy::ID) => agy::ID,
            Some(grok::ID) => grok::ID,
            Some(dsh::ID) => dsh::ID,
            Some(pi::ID) => pi::ID,
            Some(other) => return Err(format!("Ruddy cannot run “{other}”.")),
        };

        let carry_on = matches!(to, Choice::Resume { .. });
        // The thread the message carries on, or the one a branch is copied from.
        let target = match &to {
            Choice::New => None,
            Choice::Resume { thread_id } | Choice::Fork { thread_id, .. } => Some(
                store
                    .data
                    .threads
                    .iter()
                    .find(|t| &t.id == thread_id && t.project_id == project.id)
                    .cloned()
                    .ok_or("That thread is no longer there.")?,
            ),
        };
        // A message for a thread that is mid-run goes to its running agent,
        // which reads it at its next step. A thread that waits on a plan of
        // Codex's or Antigravity's has no run: there the message starts the next turn.
        let follow_up = carry_on && target.as_ref().is_some_and(|t| busy(t) && !plan_waits(&t.id));
        // Resume, pressed twice or in two places at once: the thread goes on already.
        let resumes = how.by.as_deref() == Some(model::RESUME);
        if let Some(target) = target.as_ref().filter(|_| resumes && follow_up) {
            return Ok(Sent { thread_id: target.id.clone() });
        }
        // A message that takes a waiting one's place needs that one to be waiting still.
        if let Some(old) = how.replaces.as_deref() {
            if !(carry_on && target.as_ref().is_some_and(|t| t.waits(old))) {
                return Err(model::GONE_TO_THE_AGENT.into());
            }
        }

        // The agent that gets the prompt: the thread's own, also for a branch of it.
        let agent = target.as_ref().map_or(picked_agent, |t| t.agent.as_str()).to_string();
        if agent == "codex" {
            codex::check(&attachments)?;
        }
        if agent == agy::ID {
            agy::check(&attachments)?;
        }
        if agent == grok::ID {
            grok::check(&attachments)?;
        }
        if agent == dsh::ID {
            dsh::check(&attachments)?;
        }
        if agent == pi::ID {
            pi::check(&attachments)?;
        }

        // Which thread gets the prompt, and which provider session it continues.
        let (thread_id, resume, fork, fork_at) = match target {
            Some(target) if carry_on => (target.id, target.session_id, false, None),
            // A new thread. Only a fork has a parent: it starts from a copy of the parent's
            // conversation, all of it or what came before one message.
            parent => {
                let at = match &to {
                    Choice::Fork { at, .. } => at.clone(),
                    _ => None,
                };
                let cut = match &parent {
                    Some(parent) => Some(fork_cut(parent, at.as_deref(), &project.path)?),
                    None => None,
                };
                let (items, point, before) = cut.map_or((Vec::new(), None, None), |cut| (cut.items, cut.point, cut.before));
                let thread = Thread {
                    id: new_id(),
                    project_id: project.id.clone(),
                    title: title_from(words),
                    agent,
                    session_id: None,
                    model: None,
                    parent_id: parent.as_ref().map(|p| p.id.clone()),
                    // The message it was asked from, or the one the cut fell before.
                    forked_at: at.filter(|_| parent.is_some()).or(before),
                    carried: items.len(),
                    // The copy's record ends where it was cut, or where the parent's does.
                    leaf: point.clone().or_else(|| parent.as_ref().and_then(|p| p.leaf.clone())),
                    created_at: now,
                    last_active_at: now,
                    status: Status::Idle,
                    items,
                    repeat: None,
                    goal: None,
                    tokens: None,
                    // Led by Ruddy, or asked for by a thread that is: never both.
                    team: (options.ruddy && how.asked.is_none()).then(team::Lead::new),
                    asked: how.asked.as_ref().map(|asked| team::Asked {
                        by: asked.by.clone(),
                        name: asked.name.clone(),
                        brief: text.to_string(),
                        since: now,
                        options: asked.options.clone(),
                        ..Default::default()
                    }),
                    marks: threads::Marks { apps: how.asked.as_ref().map(|asked| asked.apps.clone()).unwrap_or_default(), ..Default::default() },
                    phone: None,
                    compacting: None,
                };
                let id = thread.id.clone();
                if let Some(parent) = &parent {
                    pictures::carry(&state.pictures, &parent.id, &id, &thread.items);
                    outputs::carry(&state.outputs, &parent.id, &id, &thread.items);
                }
                store.data.threads.push(thread);
                let session = parent.and_then(|p| p.session_id);
                let fork = session.is_some();
                (id, session, fork, point)
            }
        };

        // The usual team is the thread's project's, where that project has one.
        let in_project = store.data.threads.iter().find(|t| t.id == thread_id).map(|t| t.project_id.clone());
        let usual = team::usual_for(&store.data, in_project.as_deref());
        // Reports kept while the user had this thread stopped go to its agent with the user's
        // next message in it. A command goes as typed, and leaves them for the one after.
        // Resume is the user's too.
        let from_user = !follow_up && (how.by.is_none() || resumes) && !team::is_command(how.told.as_deref().unwrap_or(text));
        let held_reports = if from_user { team::kept_reports(&mut store.data.threads, &thread_id) } else { None };
        // Handing those reports over changed the workers that owed them: they are saved with it.
        let mut to_save = vec![thread_id.clone()];
        if held_reports.is_some() {
            to_save.extend(store.data.threads.iter().filter(|t| t.asked.as_ref().is_some_and(|a| a.by == thread_id)).map(|t| t.id.clone()));
        }
        // A message brings an archived thread back, with the threads that come along. A fork, or a
        // thread on another agent, leaves the one it came from where it is.
        let back = if carry_on {
            let away = store.data.threads.iter().any(|t| t.id == thread_id && t.marks.archived);
            threads::unarchive_along(&mut store.data.threads, &thread_id, away)
        } else {
            Vec::new()
        };
        to_save.extend(back.iter().filter(|id| **id != thread_id).cloned());
        // A thread started again on a new session tells its agent what was said before, with the
        // first message that starts a turn. A command goes as typed and leaves it for the next.
        let fresh_start = if !follow_up && !team::is_command(how.told.as_deref().unwrap_or(text)) {
            store.data.fresh_starts.remove(&thread_id)
        } else {
            None
        };
        let thread = store
            .data
            .threads
            .iter_mut()
            .find(|t| t.id == thread_id)
            .expect("the thread was just looked up or created");
        let message_id = new_id();
        if !follow_up {
            thread.goes_on();
            thread.marks.ran = Some(options.clone());
        }
        // A thread on DeepSeek Harness from before Ruddy noted where its turns end: the
        // harness's own record says where the last one did.
        if !follow_up && thread.agent == dsh::ID && thread.leaf.is_none() {
            if let Some(session) = &thread.session_id {
                thread.leaf = dsh::leaf(&project.path, session);
            }
        }
        // DeepSeek Harness takes nothing while a turn runs: there a message waits for the turn to end.
        let waits = if thread.agent == dsh::ID { FollowUp::Held } else { FollowUp::Queued };
        // A message that starts a turn starts it where the last one ended. A follow-up
        // is given its place when the agent reads it.
        let after = if follow_up { None } else { thread.leaf.clone() };
        // A message the user queued is not handed to an agent at work: it waits for the turn
        // to end and starts the next one. So does a loop's first message, as every later
        // sending does.
        // A command asked to be run now (`How::cut`): Claude Code ends the turn it is on for it,
        // as it does for a message sent while it writes. Where that cannot be, the command is
        // queued as it was: handed into the turn, it would be read as plain words.
        // Not while Claude Code compacts: that would be given up for it.
        let cuts = how.cut
            && follow_up
            && how.by.is_none()
            && thread.agent == "claude"
            && thread.status == Status::Working
            && thread.compacting.is_none();
        let kept = how.every.is_some() || how.queue || (how.cut && follow_up && !cuts);
        let waits = if kept { FollowUp::Held } else { waits };
        // The agent is on no step: it is thinking, or only writing. Claude Code cuts that short
        // for a message sent now. On a step, it reads the message when the step is over.
        // A request from the team never cuts it short: it waits for the step or the words.
        // Nor is a step left running in the background for one, as it is for a message sent now.
        let at_once = !matches!(how.by.as_deref(), Some("team" | team::CHANGE));
        // Nor while Claude Code compacts the conversation: taken at once, the message would
        // make it give the compacting up. It is read once the compacting is done.
        let writing = thread.status == Status::Working
            && at_once
            && thread.compacting.is_none()
            && !thread.items.iter().any(|item| matches!(item, Item::Tool { state: model::ToolState::Running, .. }));
        // On a step too, for a command to be run now: the step is over first, or is left running.
        let writing = writing || cuts;
        // The waiting message this one takes the place of goes. One that waits in its turn
        // stands where that one stood.
        let place = how.replaces.as_deref().and_then(|old| thread.take_waiting(old));
        // The first message of a fork Ruddy leads: the conversation it was given is another thread's.
        let fork_agents = if follow_up { None } else { team::fork_agents(thread) };
        let item = Item::User {
            id: message_id.clone(),
            at: now,
            text: text.to_string(),
            attachments: attach::refs(&attachments),
            follow_up: follow_up.then_some(waits),
            steered: false,
            after,
            turn_id: None,
            lead: how.lead.clone(),
            by: how.by.clone(),
            device: None,
            about: how.about.clone(),
            team_note: team::clean_note(&how.team_note),
            // The whole team goes with a note only: a message with nothing changed shows none.
            team_shown: if how.team_note.is_empty() { Vec::new() } else { team::clean_shown(&how.team_shown) },
        };
        match place.filter(|at| follow_up && waits == FollowUp::Held && *at <= thread.items.len()) {
            Some(at) => thread.items.insert(at, item),
            None => thread.items.push(item),
        }
        if let Some(every) = how.every {
            loops::begin(thread, text, every, &options, now);
        }
        // A follow-up leaves the run as it is, whether or not it waits on an answer.
        // What the agent is given, where that is more than the words shown: a brief with what
        // goes before it and, in a thread Ruddy leads, the team for the turn and its command.
        let mut told = how.told.clone();
        if let Some(summary) = fresh_start {
            told = Some(format!("{summary}{}", told.as_deref().unwrap_or(text)));
        }
        if !follow_up {
            // A plan the thread was waiting on has its answer in this message: not yet.
            codex::set_plan_aside(thread);
            agy::set_plan_aside(thread);
            grok::set_plan_aside(thread);
            thread.status = Status::Working;
            if let Some(asked) = thread.asked.as_mut() {
                asked.since = now;
                asked.stopped = None;
                asked.restart = None;
                // What it did until it was stopped goes into the report at its end.
                if resumes {
                    asked.owes = false;
                }
            }
            // Ruddy picked for a thread that had no team: it leads from this message on.
            if options.ruddy && thread.team.is_none() && thread.asked.is_none() {
                thread.team = Some(team::Lead::new());
            }
            let agent = thread.agent.clone();
            if let Some(lead) = thread.team.as_mut() {
                let for_thread = how.team_scope.as_deref() == Some("thread");
                // Back on the usual team: the thread has none of its own from now on, and follows
                // the usual one as it changes. The team sent is this turn's.
                if how.team_scope.as_deref() == Some("usual") {
                    lead.own = None;
                }
                let turn = team::for_turn(lead, &usual, how.team.clone(), for_thread, &options, how.by.is_none());
                let words = told.as_deref().unwrap_or(text);
                // A command (`/compact`, `/autocompact 400000`) is read only where a message
                // begins: it goes as typed, and the team's words wait for the next message.
                if !team::is_command(words) {
                    told = Some(format!(
                        "{}{}{}{words}",
                        team::preamble(&turn, &team::call(lead, &agent)),
                        fork_agents.as_deref().map(|agents| team::fork_note(&turn, agents)).unwrap_or_default(),
                        held_reports.as_deref().unwrap_or_default()
                    ));
                }
                // The user's own words lift a hold that Stop put on it.
                if from_user {
                    lead.held = false;
                }
                // The team stays the one the stopped turn had, and the user may have picked
                // another model since: the turns a report starts run on that too.
                if resumes {
                    lead.options = options.clone();
                }
            }
        }
        thread.last_active_at = now;
        let mut thread = thread.clone();
        store.save_threads(&to_save);
        attach::save(&state.attachments, &message_id, &attachments);
        if let Some(old) = how.replaces.as_deref().filter(|_| place.is_some()) {
            attach::forget(&state.attachments, old);
        }

        let message = runner::Message {
            id: message_id,
            text: told.unwrap_or_else(|| text.to_string()),
            attachments,
        };
        // From here on the thread is at work, and its run is listed only once it has started.
        let between = (!follow_up).then(|| runner::Between::new(&thread_id));
        let start = if follow_up {
            // Handed over while the store is still locked: a run that is just
            // ending either takes it now, or finds it waiting when it settles
            // the thread, and starts the next turn with it.
            let handed = !kept && runner::follow_up(app, &thread_id, &message, writing, at_once);
            // An agent that takes a message it would otherwise have waited for has it now.
            if handed && waits == FollowUp::Held {
                thread.handed(&message.id);
                if let Some(live) = store.data.threads.iter_mut().find(|t| t.id == thread_id) {
                    live.handed(&message.id);
                }
            }
            None
        } else {
            Some(runner::StartArgs {
                thread_id: thread_id.clone(),
                cwd: project.path,
                messages: vec![message],
                resume,
                fork,
                fork_at,
                options,
            })
        };
        let told_of = |thread: Thread| ThreadEvent { summary: summarize(&thread, &store.data.threads), thread };
        let mut events = vec![told_of(thread)];
        events.extend(store.data.threads.iter().filter(|t| t.id != thread_id && back.contains(&t.id)).cloned().map(told_of));
        (thread_id, start, events, between)
    };

    let wakes = events.iter().any(|event| event.thread.team.is_some() || event.thread.asked.is_some());
    for event in events {
        let _ = app.emit("ruddy:thread", event);
    }
    if wakes {
        team::wake();
    }
    if let Some(start) = start {
        touched::begin(&thread_id, &start.cwd);
        if let Err(err) = runner::start(app, start) {
            update_thread(app, &thread_id, true, |thread| {
                thread.status = Status::Failed;
                thread.notice(err);
            });
        }
    }
    // Stop was pressed while the run was being started.
    if let Some(between) = between {
        between.over(app);
    }
    Ok(Sent { thread_id })
}

/// What a fork of `parent` takes along, cut before the message `at` or after everything.
/// Whether the thread waits on a plan, which a message for it answers. Codex and Antigravity end
/// their turn on one, and have no run going then; Grok Build waits in its turn.
fn plan_waits(thread_id: &str) -> bool {
    codex::plan_waits(thread_id) || agy::plan_waits(thread_id) || grok::plan_waits(thread_id)
}

/// `cwd` is the project's folder.
fn fork_cut(parent: &Thread, at: Option<&str>, cwd: &str) -> Result<model::Cut, String> {
    let Some(session) = &parent.session_id else {
        return Err("The agent has no record of this thread to copy yet.".into());
    };
    // A thread that waits on a plan has no turn under way.
    let mut running = busy(parent) && !plan_waits(&parent.id);
    if parent.agent != dsh::ID {
        return parent.cut(at, running);
    }
    // DeepSeek Harness is not asked for the copy: Ruddy makes it from the harness's record of
    // the session, and a copy ends where a turn ended. A turn whose process was ended in the
    // middle has no end there. So where the thread's note of its last finished turn is the
    // record's too, a fork of everything leaves such a turn out, as it does a turn under way.
    if at.is_none() && !running {
        running = parent.leaf.is_some() && parent.leaf == dsh::leaf(cwd, session);
    }
    let mut cut = parent.cut(at, running)?;
    // The place is checked against the record, and a fork of everything is given one too:
    // the end of the last turn the record has whole.
    cut.point = Some(dsh::fork_point(cwd, session, cut.point.as_deref())?);
    Ok(cut)
}

#[tauri::command]
fn load(state: tauri::State<AppState>) -> AppData {
    let store = state.store.lock().unwrap();
    AppData {
        projects: store.data.projects.clone(),
        threads: store
            .data
            .threads
            .iter()
            .map(|t| summarize(t, &store.data.threads))
            .collect(),
        team: store.data.team.clone().unwrap_or_else(team::starter),
        project_teams: store.data.project_teams.clone(),
        team_words: team::words(),
    }
}

/// One agent, as the window hears of it (`ruddy:agent-status`) before the slower ones have answered.
#[derive(Clone, Serialize)]
struct AgentHeard<'a> {
    #[serde(flatten)]
    status: &'a agents::AgentStatus,
    /// The window's own number for the check this comes from.
    check: Option<u32>,
}

/// Every agent and where its command is. `fresh` (Check again) asks the login shell for its PATH again.
/// Each agent goes to the window as soon as it has answered, too, with the window's number for this check.
#[tauri::command(async)]
fn agents_status(app: AppHandle, fresh: Option<bool>, check: Option<u32>) -> Vec<agents::AgentStatus> {
    agents::status(fresh.unwrap_or(false), |status| {
        // To the main window only: it says who is signed in.
        let _ = app.emit_to("main", "ruddy:agent-status", AgentHeard { status, check });
    })
}

/// Keeps the command chosen for an agent in Settings, or (no path) goes back to finding it.
#[tauri::command(async)]
fn agent_command_set(agent: String, path: Option<String>) -> Result<(), String> {
    find::choose(&agent, path.as_deref())
}

/// Runs the agent's command with `--version`: the version it says, or why it said none.
#[tauri::command(async)]
fn agent_command_test(agent: String) -> Result<String, String> {
    agents::test_command(&agent)
}

/// The models, thinking levels and modes to offer under the composer, for one
/// agent. Claude Code's, when none is named. `fresh` (Check again) asks the agent again.
/// With a project named, only the commands the agent has there, and nothing else is asked for:
/// the window puts them with the ones it has, and need not list the models again.
#[tauri::command(async)]
fn agent_options(
    state: tauri::State<AppState>,
    agent: Option<String>,
    fresh: Option<bool>,
    project_id: Option<String>,
) -> Result<agents::Options, String> {
    if let Some(project_id) = project_id {
        let commands = project_commands(agent.as_deref(), &project_path(&state, &project_id)?)?;
        return Ok(agents::Options {
            models: Vec::new(),
            modes: Vec::new(),
            default_mode: None,
            commands,
            default_model: None,
            default_effort: None,
            default_source: None,
        });
    }
    let fresh = fresh.unwrap_or(false);
    match agent.as_deref() {
        Some("codex") => codex::options(),
        Some(agy::ID) => agy::options(fresh),
        Some(grok::ID) => grok::options(fresh),
        Some(dsh::ID) => dsh::options_with_refresh(fresh),
        Some(pi::ID) => pi::options(fresh),
        _ => agents::options(fresh),
    }
}

/// The commands, skills and prompts an agent has in the project in `cwd`.
fn project_commands(agent: Option<&str>, cwd: &str) -> Result<Vec<agents::CommandOption>, String> {
    match agent {
        Some("codex") => codex::project_commands(cwd),
        Some(agy::ID) => Ok(agy::project_commands(cwd)),
        Some(grok::ID) => Ok(grok::project_commands(cwd)),
        Some(pi::ID) => pi::project_commands(cwd),
        // The harness runs two of its own commands for a thread, in any project.
        Some(dsh::ID) => Ok(Vec::new()),
        _ => Ok(agents::project_commands(Path::new(cwd))),
    }
}

/// Whether agents get a browser on their next run, and what is missing if not.
#[tauri::command]
fn browser_status(state: tauri::State<AppState>) -> browser::Status {
    state.browser.status()
}

#[tauri::command]
fn add_project(state: tauri::State<AppState>, path: String) -> Result<Project, String> {
    let dir = Path::new(&path)
        .real_path()
        .map_err(|_| "That folder could not be opened.".to_string())?;
    if !dir.is_dir() {
        return Err("Pick a folder, not a file.".into());
    }
    let path = dir.to_string_lossy().into_owned();
    let mut store = state.store.lock().unwrap();
    if let Some(existing) = store.data.projects.iter().find(|p| p.path == path) {
        return Ok(existing.clone());
    }
    let project = Project {
        id: new_id(),
        name: dir
            .file_name()
            .map_or_else(|| path.clone(), |n| n.to_string_lossy().into_owned()),
        path,
        added_at: now_ms(),
    };
    store.data.projects.push(project.clone());
    store.save_index();
    Ok(project)
}

/// Forgets a project and its threads. The folder itself is not touched.
#[tauri::command]
fn remove_project<R: Runtime>(app: AppHandle<R>, state: tauri::State<AppState>, project_id: String) {
    let (gone, kept_messages) = {
        let mut store = state.store.lock().unwrap();
        let (gone, kept): (Vec<Thread>, Vec<Thread>) =
            std::mem::take(&mut store.data.threads).into_iter().partition(|t| t.project_id == project_id);
        store.data.threads = kept;
        store.data.projects.retain(|p| p.id != project_id);
        // A summary waiting for a thread that is gone waits for nothing.
        for thread in &gone {
            store.data.fresh_starts.remove(&thread.id);
        }
        // The threads left are as they were: only the index changes, and the files of those that went.
        store.save_index();
        (gone, threads::message_ids(&store.data.threads))
    };
    for thread in &gone {
        let id = &thread.id;
        runner::stop(&app, id);
        touched::forget(id);
        state.browser.forget(id);
        pictures::forget(&state.pictures, id);
        outputs::forget(&state.outputs, id);
        drafts::forget(&drafts::dir(&state), &format!("thread:{id}"));
        side::forget(&app, id);
        retention::forget_terminal(id);
        for message in threads::message_ids(std::slice::from_ref(thread)).difference(&kept_messages) {
            attach::forget(&state.attachments, message);
        }
    }
    drafts::forget(&drafts::dir(&state), &format!("new:{project_id}"));
}

/// A thread as the window opens it. What was done on the phone in one of Antigravity's or Grok
/// Build's comes in after, by itself.
#[tauri::command]
fn get_thread<R: Runtime>(app: AppHandle<R>, state: tauri::State<AppState>, thread_id: String) -> Result<Thread, String> {
    let thread = thread_of(&state, &thread_id)?;
    if thread.agent == agy::ID && thread.session_id.is_some() {
        agy::maybe_catch_up_on_open(app, thread_id);
    } else if thread.agent == grok::ID && thread.session_id.is_some() {
        grok::maybe_catch_up_on_open(app, thread_id);
    }
    Ok(thread)
}

fn thread_of(state: &AppState, thread_id: &str) -> Result<Thread, String> {
    let store = state.store.lock().unwrap();
    store
        .data
        .threads
        .iter()
        .find(|t| t.id == thread_id)
        .cloned()
        .ok_or_else(|| "That thread is no longer there.".to_string())
}

/// A message from a project's home: it starts a new thread, on the agent picked under the composer.
#[tauri::command]
fn send<R: Runtime>(
    app: AppHandle<R>,
    project_id: String,
    text: String,
    options: Option<RunOptions>,
    attachments: Option<Vec<Attachment>>,
    how: Option<How>,
) -> Result<Sent, String> {
    // A project's home has no turn to wait for, and no waiting message to stand in for.
    let how = How { queue: false, replaces: None, ..from_the_window(how) };
    dispatch_as(&app, &project_id, &text, Choice::New, options.unwrap_or_default(), attachments.unwrap_or_default(), how)
}

/// What the window may say of a message. Only the loop says a message is its own.
fn from_the_window(how: Option<How>) -> How {
    let mut how = how.unwrap_or_default();
    how.by = None;
    how.about = Vec::new();
    how.told = None;
    how.asked = None;
    how.lead = how.lead.map(|lead| lead.trim().chars().take(60).collect::<String>()).filter(|lead| !lead.is_empty());
    how
}

/// A reply typed inside a thread: it stays in that thread, unless a model of
/// another agent was picked for it. That agent cannot join this conversation,
/// so the message starts a thread of its own.
#[tauri::command]
fn reply<R: Runtime>(
    app: AppHandle<R>,
    state: tauri::State<AppState>,
    thread_id: String,
    text: String,
    options: Option<RunOptions>,
    attachments: Option<Vec<Attachment>>,
    how: Option<How>,
) -> Result<Sent, String> {
    let thread = thread_of(&state, &thread_id)?;
    let options = options.unwrap_or_default();
    let elsewhere = options.agent.as_deref().is_some_and(|agent| agent != thread.agent);
    let how = from_the_window(how);
    // The agent lost the session: the message starts a new one, told what was said before.
    if how.fresh_session && !elsewhere {
        retention::reset_session(&app, &thread_id, true)?;
    }
    if !elsewhere {
        let to = Choice::Resume { thread_id };
        return dispatch_as(&app, &thread.project_id, &text, to, options, attachments.unwrap_or_default(), how);
    }
    // In a thread of its own there is no turn to wait for. A waiting message it stood in for
    // goes from this thread once the other has it.
    let replaced = how.replaces.clone().filter(|old| thread.waits(old));
    let how = How { queue: false, replaces: None, ..how };
    let sent = dispatch_as(&app, &thread.project_id, &text, Choice::New, options, attachments.unwrap_or_default(), how)?;
    if let Some(old) = replaced {
        update_thread(&app, &thread_id, true, |thread| {
            thread.take_waiting(&old);
        });
        attach::forget(&app.state::<AppState>().attachments, &old);
    }
    Ok(sent)
}

/// A fork before anything is sent: the conversation it would take along, and the
/// message it is cut before, to send as it is or changed.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ForkDraft {
    /// The thread as the fork would have it: its items up to the cut.
    thread: Thread,
    text: String,
    /// The files and pastes that message carried, read back from where they are kept.
    attachments: Vec<Attachment>,
    /// The message the cut fell before, when it fell before one. Sent back with the
    /// fork's first message, it cuts the fork where this draft was.
    at: Option<String>,
}

/// Shows what a fork of a thread would start with: all of it, or what came before
/// the message `at`. Nothing is made until the fork's first message is sent (`fork`).
#[tauri::command(async)]
fn fork_draft(state: tauri::State<AppState>, thread_id: String, at: Option<String>) -> Result<ForkDraft, String> {
    let (mut thread, cwd) = {
        let store = state.store.lock().unwrap();
        let thread = store.data.threads.iter().find(|t| t.id == thread_id).cloned().ok_or("That thread is no longer there.")?;
        let project = store.data.projects.iter().find(|p| p.id == thread.project_id);
        let cwd = project.map(|p| p.path.clone()).ok_or("That project is no longer in Ruddy.")?;
        (thread, cwd)
    };
    let cut = fork_cut(&thread, at.as_deref(), &cwd)?;
    let (text, carried) = thread
        .items
        .iter()
        .find_map(|item| match item {
            Item::User { id, text, attachments, .. } if Some(id) == at.as_ref() => Some((text.clone(), !attachments.is_empty())),
            _ => None,
        })
        .unwrap_or_default();
    // The message goes back in the box as it was sent: its files and pastes too, where still kept.
    let attachments = match &at {
        Some(id) if carried => attach::load(&state.attachments, id).unwrap_or_default(),
        _ => Vec::new(),
    };
    thread.carried = cut.items.len();
    thread.items = cut.items;
    thread.status = Status::Idle;
    Ok(ForkDraft { thread, text, attachments, at: at.or(cut.before) })
}

/// A message that starts a fork: a new thread with the thread's conversation, all of
/// it or what came before the message `at`. The thread itself stays as it is. With a
/// model of another agent picked it starts a plain new thread there, as a reply would.
#[tauri::command]
fn fork<R: Runtime>(
    app: AppHandle<R>,
    state: tauri::State<AppState>,
    thread_id: String,
    at: Option<String>,
    text: String,
    options: Option<RunOptions>,
    attachments: Option<Vec<Attachment>>,
) -> Result<Sent, String> {
    let thread = thread_of(&state, &thread_id)?;
    let options = options.unwrap_or_default();
    let elsewhere = options.agent.as_deref().is_some_and(|agent| agent != thread.agent);
    let to = if elsewhere { Choice::New } else { Choice::Fork { thread_id, at } };
    dispatch(&app, &thread.project_id, &text, to, options, attachments.unwrap_or_default())
}

/// Reads a file the user picked or dropped, ready to attach.
#[tauri::command(async)]
fn read_attachment(path: String) -> Result<Attachment, String> {
    attach::read(Path::new(&path))
}

/// A file pasted into the box that cannot go inline (a song, a video): its bytes are the request's
/// body and its name the `ruddy-name` header, percent-encoded. Kept in Ruddy's folder, sent by path.
#[tauri::command(async)]
fn keep_file(state: tauri::State<AppState>, request: tauri::ipc::Request) -> Result<Attachment, String> {
    let tauri::ipc::InvokeBody::Raw(bytes) = request.body() else {
        return Err("Ruddy was handed no file to keep.".into());
    };
    let name = request.headers().get("ruddy-name").and_then(|v| v.to_str().ok()).map(unpercent).unwrap_or_default();
    attach::keep(&state.attachments, &name, bytes)
}

/// `encodeURIComponent` undone.
fn unpercent(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |at: usize| bytes.get(at).and_then(|b| (*b as char).to_digit(16));
        match (bytes[i], hex(i + 1), hex(i + 2)) {
            (b'%', Some(high), Some(low)) => {
                out.push((high * 16 + low) as u8);
                i += 3;
            }
            (byte, ..) => {
                out.push(byte);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// What a sent message carried, read back whole from where it was kept: for the
/// window to show a paste, copy it, or put it back in the box.
#[tauri::command(async)]
fn message_attachments(state: tauri::State<AppState>, message_id: String) -> Result<Vec<Attachment>, String> {
    attachments_of(&state, &message_id)
}

fn attachments_of(state: &AppState, message_id: &str) -> Result<Vec<Attachment>, String> {
    // Only a message Ruddy has, so the id can name no other file.
    let known = {
        let store = state.store.lock().unwrap();
        store.data.threads.iter().any(|thread| {
            thread.items.iter().any(|item| {
                matches!(item, Item::User { id, attachments, .. } if *id == message_id && !attachments.is_empty())
            })
        })
    };
    if !known {
        return Err("That message is no longer in Ruddy.".into());
    }
    attach::load(&state.attachments, message_id).ok_or_else(|| "What this message carried is no longer kept.".into())
}

/// Lets the user take a screenshot to attach. `None` if they pressed Escape.
#[tauri::command(async)]
fn take_screenshot() -> Result<Option<Attachment>, attach::NoScreenshot> {
    attach::screenshot()
}

/// Starts listening. Returns the session id the `ruddy:dictation` events carry.
#[tauri::command]
fn start_dictation<R: Runtime>(app: AppHandle<R>, locale: Option<dictation::Locale>) -> Result<u64, String> {
    dictation::start(&app, locale)
}

#[tauri::command]
fn stop_dictation<R: Runtime>(app: AppHandle<R>) {
    dictation::stop(&app);
}

#[tauri::command]
fn cancel_dictation<R: Runtime>(app: AppHandle<R>) {
    dictation::cancel(&app);
}

#[tauri::command]
fn voice_typing() -> Result<(), String> {
    dictation::voice_typing()
}

/// Everything Settings › Voice shows. Off the window's thread: the login shell is asked for keys too.
#[tauri::command(async)]
fn voice_view() -> voice::View {
    voice::view()
}

/// Who turns speech into text now, for the box.
#[tauri::command]
fn voice_active() -> voice::Active {
    voice::active()
}

#[tauri::command(async)]
fn voice_use(id: String) -> Result<(), String> {
    voice::pick(&id)
}

#[tauri::command(async)]
fn voice_model(id: String, model: String) -> Result<(), String> {
    voice::pick_model(&id, &model)
}

/// Asks the provider whether the key is good; only then is it saved.
#[tauri::command]
async fn voice_save_key(id: String, key: String) -> Result<(), voice::Refusal> {
    voice::save_key(&id, &key).await
}

#[tauri::command]
async fn voice_save_custom(url: String, model: String, key: String) -> Result<(), voice::Refusal> {
    voice::save_custom(&url, &model, &key).await
}

#[tauri::command(async)]
fn voice_remove(id: String) -> Result<(), String> {
    voice::remove(&id)
}

/// Opens the privacy pane where the user can let Ruddy use the microphone or the screen.
#[tauri::command]
fn open_privacy_settings(pane: String) -> Result<(), String> {
    #[cfg(windows)]
    {
        let page = match pane.as_str() {
            "microphone" => "ms-settings:privacy-microphone",
            // Windows asks nothing for screenshots.
            "screen" => "ms-settings:privacy",
            _ => return Err("Ruddy does not know that settings page.".into()),
        };
        return sys::open_url(page).map_err(|err| format!("Could not open Settings: {err}"));
    }
    #[cfg(not(windows))]
    {
        let anchor = match pane.as_str() {
            "microphone" => "Privacy_Microphone",
            "screen" => "Privacy_ScreenCapture",
            _ => return Err("Ruddy does not know that settings pane.".into()),
        };
        crate::sys::command("open")
            .arg(format!("x-apple.systempreferences:com.apple.preference.security?{anchor}"))
            .status()
            .map(|_| ())
            .map_err(|err| format!("Could not open System Settings: {err}"))
    }
}

#[tauri::command]
fn answer_approval<R: Runtime>(
    app: AppHandle<R>,
    thread_id: String,
    approval_id: String,
    answer: runner::Answer,
) -> Result<(), String> {
    runner::answer(&app, &thread_id, &approval_id, answer)?;
    threads::unarchive(&app, &thread_id);
    team::answered_by_user(&app, &thread_id, &approval_id, !matches!(answer, runner::Answer::Deny));
    Ok(())
}

/// The user answered an agent's questions on their card: one answer per question, in order.
#[tauri::command]
fn answer_questions<R: Runtime>(app: AppHandle<R>, thread_id: String, approval_id: String, answers: Vec<String>) -> Result<(), String> {
    runner::answer_questions(&app, &thread_id, &approval_id, answers)?;
    threads::unarchive(&app, &thread_id);
    team::answered_by_user(&app, &thread_id, &approval_id, true);
    Ok(())
}

/// The Stop button, ⌘. and the menus. Pressed once, the agent is asked to end its turn, which
/// keeps its session as it stands; pressed again while it does, it is ended at once.
#[tauri::command]
fn stop<R: Runtime>(app: AppHandle<R>, thread_id: String) {
    // First, so that nothing its agents report starts its next turn: the user's next message does.
    team::stopping(&app, &thread_id);
    runner::stop(&app, &thread_id);
    // The agents it asked stop with it.
    team::stop_asked(&app, &thread_id);
    // Stop means stop: a loop would send its message again when its time came.
    update_thread(&app, &thread_id, true, |thread| loops::hold(thread, loops::STOPPED));
}

/// A thread at work with no run behind it and no plan that waits is at work for good: its messages
/// would go to a run that never reads them. Stop settles it as any stopped turn is settled.
pub(crate) fn settle_left<R: Runtime>(app: &AppHandle<R>, thread_id: &str) {
    if runner::lives(app, thread_id) || plan_waits(thread_id) {
        return;
    }
    update_thread(app, thread_id, true, |thread| {
        if !busy(thread) {
            return;
        }
        store::expire_approvals(thread);
        for item in &mut thread.items {
            if let Item::Tool { state: state @ model::ToolState::Running, .. } = item {
                *state = model::ToolState::Error;
            }
        }
        let now = now_ms();
        thread.background_gone(now);
        thread.compacting = None;
        if let Some(goal) = thread.goal.as_mut().filter(|goal| goal.state == model::GoalState::Active) {
            goal.state = model::GoalState::Paused;
            goal.note = Some(model::STOPPED.into());
        }
        thread.status = Status::Idle;
        thread.notice(model::STOPPED);
        thread.settle_follow_ups(false);
        thread.last_active_at = now;
    });
}

/// How what a stopped thread is told as it goes on begins.
const GOES_ON: &str = "[From Ruddy: the user stopped you, and now lets you go on.";

/// What a stopped thread is told as it goes on. `along` says how its own agents stand, in a
/// thread Ruddy leads.
fn going_on(thread: &Thread, along: &str) -> String {
    let during = thread.halted().and_then(|halt| halt.during).map(|step| format!(" The step you were on did not finish: {step}")).unwrap_or_default();
    format!("{GOES_ON}{during}{along}]\nGo on where you left off.")
}

/// Lets a stopped thread go on, without a message of the user's: its agent is told so, in the
/// session it has. `options` are the ones picked in the window, where it shows the thread; else
/// the turn runs on what the last one ran on. `along` goes into what it is told (`going_on`).
fn resume<R: Runtime>(app: &AppHandle<R>, thread_id: &str, options: Option<RunOptions>, along: &str) -> Result<(), String> {
    let state = app.state::<AppState>();
    let (project, options, told, with) = {
        let mut store = state.store.lock().unwrap();
        let thread = store.data.threads.iter().find(|t| t.id == thread_id).cloned().ok_or("That thread is no longer there.")?;
        // Pressed twice: it goes on already.
        if busy(&thread) {
            return Ok(());
        }
        let theirs = |item: &Item| matches!(item, Item::User { follow_up: None, .. }) && !model::is_resume(item) && !model::is_change(item);
        let last = thread.items.iter().rposition(theirs).ok_or("There is nothing to go on with here yet.")?;
        let Item::User { id, text, by, steered, .. } = &thread.items[last] else { unreachable!("the place of a message") };
        let answered = thread.items[last + 1..].iter().any(|item| !matches!(item, Item::User { .. } | Item::Notice { .. } | Item::Woke { .. }));
        // It was read in the middle of a turn that had begun with another message.
        let joined = *steered || last.checked_sub(1).is_some_and(|before| mid_turn(&thread.items[before]));
        let options = options.filter(|picked| picked.agent.as_deref().is_none_or(|agent| agent == thread.agent)).unwrap_or_else(|| last_options(&thread));
        let summary = |upto: usize| retention::summary_of(&Thread { items: thread.items[..upto].to_vec(), ..thread.clone() });
        // With its session gone, the agent is told what was said, as in any new session.
        let gone = thread.session_id.is_none();
        let (said_before, told, with) = if answered || joined {
            let mut told = going_on(&thread, along);
            if !answered {
                told += &format!("\n\nThe user’s last message, which you may not have read:\n{text}");
            }
            ((gone && !store.data.fresh_starts.contains_key(thread_id)).then(|| summary(thread.items.len())), told, (!answered).then(|| id.clone()))
        } else {
            // Stopped before the agent did anything about the message: it may never have had it.
            // It goes again, whole.
            let told = match by.as_deref() {
                Some("ruddy") => team::brief_again(&store.data.threads, &thread, text),
                _ => text.clone(),
            };
            (gone.then(|| summary(last)), told, Some(id.clone()))
        };
        match said_before {
            Some(said) if said.is_empty() => drop(store.data.fresh_starts.remove(thread_id)),
            Some(said) => drop(store.data.fresh_starts.insert(thread_id.to_string(), said)),
            None => {}
        }
        (thread.project_id.clone(), options, told, with)
    };
    let attachments = with.and_then(|message| attach::load(&state.attachments, &message)).unwrap_or_default();
    let how = How { by: Some(model::RESUME.into()), told: Some(told), ..Default::default() };
    dispatch_as(app, &project, "Resume", Choice::Resume { thread_id: thread_id.to_string() }, options, attachments, how).map(|_| ())
}

/// Whether an agent was in the middle of a turn at this item, when it read the message after it.
fn mid_turn(before: &Item) -> bool {
    match before {
        Item::Tool { .. } | Item::Checklist { .. } | Item::Thought { .. } | Item::Approval { plan: false, .. } => true,
        Item::Notice { text, .. } => text == runner::CUT_SHORT || text == runner::LEFT_RUNNING,
        _ => false,
    }
}

/// What the thread's last turn ran on. One from before Ruddy kept it stays on its model.
fn last_options(thread: &Thread) -> RunOptions {
    let asked = thread.asked.as_ref().map(|asked| &asked.options);
    let led = thread.team.as_ref().map(|lead| &lead.options);
    let known = thread.marks.ran.as_ref().or(asked).or(led).cloned();
    known.unwrap_or_else(|| RunOptions { agent: Some(thread.agent.clone()), model: thread.model.clone(), ..Default::default() })
}

/// Resume in a thread Ruddy leads. With `workers`, the agents the user's stop paused go on
/// first, so that the thread that asked for them finds them at work. Without, they stay
/// stopped, and it is told so. In any other thread it is Resume.
fn resume_led<R: Runtime>(app: &AppHandle<R>, thread_id: &str, options: Option<RunOptions>, workers: bool) -> Result<(), String> {
    let paused = team::paused(&app.state::<AppState>().store.lock().unwrap().data.threads, thread_id);
    let mut on = Vec::new();
    let mut off = Vec::new();
    let mut failed = Vec::new();
    // Before its Workers go on, which would bring back the Manager without the others it leads.
    if workers && !paused.is_empty() {
        threads::unarchive(app, thread_id);
    }
    for (id, name) in paused {
        match workers.then(|| resume(app, &id, None, "")) {
            Some(Ok(())) => on.push(name),
            Some(Err(err)) => {
                failed.push(format!("{name} did not go on: {err}"));
                off.push(name);
            }
            None => off.push(name),
        }
    }
    let mut along = String::new();
    if !on.is_empty() {
        along += &format!(" So do the agents that were stopped with you: {}.", on.join(", "));
    }
    if !off.is_empty() {
        along += &format!(" These agents stay stopped until the user lets them go on: {}.", off.join(", "));
    }
    resume(app, thread_id, options, &along)?;
    // `resume` sends nothing to one that is at work already.
    threads::unarchive(app, thread_id);
    if failed.is_empty() { Ok(()) } else { Err(failed.join("\n")) }
}

/// Whether the thread's agent no longer has its session: Claude Code clears old records, and
/// `--resume` of one that is gone fails. Any agent may have said so itself.
#[tauri::command(async)]
fn thread_session_expired(state: tauri::State<AppState>, thread_id: String) -> bool {
    let thread = state.store.lock().unwrap().data.threads.iter().find(|t| t.id == thread_id).cloned();
    thread.is_some_and(|thread| thread.marks.session_lost || retention::session_expired(&thread, |session| context::claude_record(session).is_some()))
}

/// Starts the thread on a new session of its agent; `with_summary` tells the agent what was
/// said before with the next message.
#[tauri::command]
fn thread_reset_session<R: Runtime>(app: AppHandle<R>, thread_id: String, with_summary: bool) -> Result<(), String> {
    retention::reset_session(&app, &thread_id, with_summary)
}

/// What a step's command printed, as kept (`outputs.rs`). None when nothing was.
#[tauri::command(async)]
fn step_output(state: tauri::State<AppState>, thread_id: String, step_id: String) -> Option<String> {
    outputs::read(&state.outputs, &thread_id, &step_id)
}

/// What a Claude Code step read, changed or returned, or a helper's own steps, from Claude Code's record
/// (`details.rs`). None when the thread is not Claude Code's, or the record no longer has the step.
#[tauri::command(async)]
fn step_detail<R: Runtime>(app: AppHandle<R>, thread_id: String, step_id: String) -> Option<details::Detail> {
    let state = app.state::<AppState>();
    let outputs = state.outputs.clone();
    let claude = {
        let store = state.store.lock().unwrap();
        let thread = store.data.threads.iter().find(|thread| thread.id == thread_id)?;
        // Claude Code's steps are read from its own record; other agents' were kept as they ended.
        (thread.agent == "claude").then(|| {
            let cwd = store.data.projects.iter().find(|project| project.id == thread.project_id).map(|project| project.path.clone()).unwrap_or_default();
            (thread.session_id.clone(), cwd)
        })
    };
    match claude {
        Some((session, cwd)) => session.and_then(|session| details::of_step(&session, &step_id, &cwd)).or_else(|| details::read(&outputs, &thread_id, &step_id)),
        None => details::read(&outputs, &thread_id, &step_id),
    }
}

/// The agent a thread is on.
fn agent_of<R: Runtime>(app: &AppHandle<R>, thread_id: &str) -> Option<String> {
    app.state::<AppState>().store.lock().unwrap().data.threads.iter().find(|thread| thread.id == thread_id).map(|thread| thread.agent.clone())
}

/// What the strip over the composer does to the thread's loop or goal, `/undo` to its last turn,
/// and Resume to a thread that was stopped: `resume`, and in one Ruddy leads `resume-all` (its
/// stopped agents too) and `resume-manager` (not them). `options` are Resume's, as picked in the window.
#[tauri::command(async)]
fn thread_do<R: Runtime>(app: AppHandle<R>, thread_id: String, action: String, options: Option<RunOptions>) -> Result<(), String> {
    let done = match action.as_str() {
        "resume" | "resume-manager" => resume_led(&app, &thread_id, options, false),
        "resume-all" => resume_led(&app, &thread_id, options, true),
        "loop-stop" | "loop-now" | "loop-resume" => {
            let mut done = Err("That thread is no longer there.".to_string());
            update_thread(&app, &thread_id, true, |thread| done = loops::act(thread, &action, now_ms()));
            done
        }
        "goal-clear" | "goal-resume" | "goal-dismiss" if dsh::runs(&app, &thread_id) => dsh::goal_do(&app, &thread_id, &action),
        "goal-clear" | "goal-resume" | "goal-dismiss" if agy::runs(&app, &thread_id) => agy::goal_do(&app, &thread_id, &action),
        "goal-clear" | "goal-resume" | "goal-dismiss" if grok::runs(&app, &thread_id) => grok::goal_do(&app, &thread_id, &action),
        "goal-clear" | "goal-resume" | "goal-dismiss" if agent_of(&app, &thread_id).as_deref() == Some("claude") => runner::goal_do(&app, &thread_id, &action),
        "goal-clear" | "goal-resume" | "goal-dismiss" => codex::goal_do(&app, &thread_id, &action),
        "undo" => match agent_of(&app, &thread_id).as_deref() {
            Some("codex") => codex::undo(&app, &thread_id),
            Some(grok::ID) => grok::undo(&app, &thread_id),
            Some(_) => Err("Only a Codex thread can undo its last turn.".into()),
            None => Err("That thread is no longer there.".into()),
        },
        _ if action.starts_with("waiting-") => waiting_do(&app, &thread_id, &action),
        // Stop on a card for something the agent left running in the background.
        _ if action.starts_with("background-stop:") => runner::stop_background(&app, &thread_id, &action["background-stop:".len()..]),
        _ => Err("Ruddy does not know that.".into()),
    };
    // A goal or a loop that goes on does not do so out of sight.
    if done.is_ok() && matches!(action.as_str(), "goal-resume" | "loop-resume" | "loop-now") {
        threads::unarchive(&app, &thread_id);
    }
    done
}

/// What the rows over the composer do to a message that waits there: `waiting-drop:<id>` takes
/// it out, `waiting-hold:<id>` keeps it from being sent while it is changed, `waiting-free:<id>`
/// lets it wait again (`Thread::waiting_do`).
fn waiting_do<R: Runtime>(app: &AppHandle<R>, thread_id: &str, action: &str) -> Result<(), String> {
    let (what, id) = action.split_once(':').ok_or("Ruddy does not know that.")?;
    let mut done = Err("That thread is no longer there.".to_string());
    update_thread(app, thread_id, true, |thread| done = thread.waiting_do(what, id));
    if done.is_ok() && what == "waiting-drop" {
        attach::forget(&app.state::<AppState>().attachments, id);
    }
    done
}

/// The longest title a thread is given by hand.
const TITLE_AT_MOST: usize = 80;

/// Gives a thread another title. The agent's own record of the conversation takes the name
/// too, where the agent has a way to: it is then found by that name in the agent's own apps.
/// If the agent does not take it, Ruddy's title stands all the same.
#[tauri::command(async)]
fn rename_thread<R: Runtime>(app: AppHandle<R>, thread_id: String, title: String) -> Result<(), String> {
    let title: String = title.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(TITLE_AT_MOST).collect();
    let title = title.trim().to_string();
    if title.is_empty() {
        return Err("Write the new title after /rename.".into());
    }
    let (agent, session, cwd) = {
        let state = app.state::<AppState>();
        let store = state.store.lock().unwrap();
        let thread = store.data.threads.iter().find(|t| t.id == thread_id).ok_or("That thread is no longer there.")?;
        let cwd = store.data.projects.iter().find(|p| p.id == thread.project_id).map(|p| p.path.clone());
        (thread.agent.clone(), thread.session_id.clone(), cwd)
    };
    let named = title.clone();
    update_thread(&app, &thread_id, true, move |thread| thread.title = named);
    if let (Some(session), Some(cwd)) = (session, cwd) {
        let _ = match agent.as_str() {
            "claude" => runner::rename(&app, &thread_id, &cwd, &session, &title),
            "codex" => codex::rename(&thread_id, &cwd, &session, &title),
            pi::ID => pi::rename(&thread_id, &cwd, &session, &title),
            grok::ID => grok::rename(&thread_id, &cwd, &session, &title),
            _ => Ok(()),
        };
    }
    Ok(())
}

/// The folder of a project Ruddy knows about.
fn project_path(state: &AppState, project_id: &str) -> Result<String, String> {
    let store = state.store.lock().unwrap();
    store
        .data
        .projects
        .iter()
        .find(|p| p.id == project_id)
        .map(|p| p.path.clone())
        .ok_or_else(|| "That project is no longer in Ruddy.".to_string())
}

/// What changed in the project. `limit` is how many of its own new files to list
/// (Review's "Show 500 more" raises it).
#[tauri::command(async)]
fn review(state: tauri::State<AppState>, project_id: String, limit: Option<u32>) -> Result<git::Review, String> {
    let own = limit.map_or(git::NEW_FILES_AT_ONCE, |n| n as usize);
    let dir = project_path(&state, &project_id)?;
    let mut review = git::review(&dir, own);
    if review.is_repo {
        review.state = Some(commit::state(&dir));
        let threads: Vec<String> = {
            let store = state.store.lock().unwrap();
            store.data.threads.iter().filter(|t| t.project_id == project_id).map(|t| t.id.clone()).collect()
        };
        let threads: Vec<&str> = threads.iter().map(String::as_str).collect();
        let paths: Vec<&str> = review.files.iter().map(|f| f.path.as_str()).collect();
        review.owners = touched::owners(&dir, &paths, &threads);
    }
    Ok(review)
}

/// Commits the files ticked in the commit card, and nothing else; on a new branch first
/// when one is named. Gives the commit's short hash.
#[tauri::command(async)]
fn git_commit(
    state: tauri::State<AppState>,
    project_id: String,
    paths: Vec<String>,
    message: String,
    branch: Option<String>,
) -> Result<String, String> {
    let dir = project_path(&state, &project_id)?;
    commit::repo(&dir)?;
    commit::commit(&dir, &paths, &message, branch.as_deref().filter(|b| !b.trim().is_empty()))
}

/// Pushes the project's branch.
#[tauri::command(async)]
fn git_push(state: tauri::State<AppState>, project_id: String) -> Result<(), String> {
    let dir = project_path(&state, &project_id)?;
    commit::repo(&dir)?;
    commit::push(&dir)
}

/// Opens a pull request for the project's branch. Gives its address.
#[tauri::command(async)]
fn git_create_pr(state: tauri::State<AppState>, project_id: String) -> Result<String, String> {
    let dir = project_path(&state, &project_id)?;
    commit::repo(&dir)?;
    commit::create_pr(&dir)
}

/// The pull request of the project's branch, if it has one.
#[tauri::command(async)]
fn git_pr(state: tauri::State<AppState>, project_id: String) -> Result<Option<commit::PullRequest>, String> {
    Ok(commit::pr(&project_path(&state, &project_id)?))
}

/// Takes back the commit the card made, while it is the last and no remote has it. Gives its message.
#[tauri::command(async)]
fn git_undo_commit(state: tauri::State<AppState>, project_id: String, hash: String) -> Result<String, String> {
    let dir = project_path(&state, &project_id)?;
    commit::repo(&dir)?;
    commit::undo(&dir, &hash)
}

/// The new files of one installed package, read when its row in Review is opened.
#[tauri::command(async)]
fn review_package(
    state: tauri::State<AppState>,
    project_id: String,
    folder: String,
    name: String,
) -> Result<git::PackageFiles, String> {
    git::package_files(&project_path(&state, &project_id)?, &folder, &name)
}

/// Watches the open project's folder, so Review reads it again when a file is saved there
/// (watch.rs); with no project, stops watching.
#[tauri::command(async)]
fn watch_project(app: tauri::AppHandle, state: tauri::State<AppState>, project_id: Option<String>) -> Result<(), String> {
    let dir = match &project_id {
        Some(id) => Some(project_path(&state, id)?),
        None => None,
    };
    watch::watch(&app, project_id, dir)
}

/// Unchanged lines of a changed file, for the Review panel's "⋯ 12 unmodified lines".
#[tauri::command(async)]
fn review_lines(
    state: tauri::State<AppState>,
    project_id: String,
    path: String,
    start: u32,
    end: u32,
) -> Result<Vec<String>, String> {
    git::lines(&project_path(&state, &project_id)?, &path, start, end)
}

/// A changed picture as a data URL, now or at the last commit.
#[tauri::command(async)]
fn review_image(
    state: tauri::State<AppState>,
    project_id: String,
    path: String,
    before: bool,
) -> Result<String, String> {
    git::image(&project_path(&state, &project_id)?, &path, before)
}

/// The id of the sidebar's item in the View menu.
const SIDEBAR_ITEM: &str = "sidebar";
const PASTE_TEXT_ITEM: &str = "paste-text";

/// The standard menu, plus the Thread menu (`threads::submenu`), Settings…,
/// View › Hide Sidebar, View › Side Chat and View › Usage.
/// With pages living beside it in the window, the interface no longer hears ⌘.
/// as a key press (macOS takes it as Cancel), so the shortcut has to be a menu
/// item. ⌘B is one too, so it works while a page has the keys.
fn menu<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<()> {
    use tauri::menu::{Menu, PredefinedMenuItem, SubmenuBuilder};
    let menu = Menu::default(app)?;
    // New Thread opens the project's home, where a thread starts. The rest is the open thread's.
    let thread = threads::submenu(app)?;
    menu.append(&thread)?;
    // Settings… goes where macOS apps keep it: in the app's own menu, under About.
    let settings = sys::menu_item("settings", "Settings…", Some("CmdOrCtrl+,")).build(app)?;
    match menu.items()?.first().and_then(|first| first.as_submenu()) {
        Some(own) => {
            own.insert(&PredefinedMenuItem::separator(app)?, 1)?;
            own.insert(&settings, 2)?;
        }
        None => menu.append(&settings)?,
    }
    // Apple's View menu has Show or Hide Sidebar above Enter Full Screen. The window
    // renames it as the sidebar opens and closes (`sidebar_shown`).
    let sidebar = sys::menu_item(SIDEBAR_ITEM, "Hide Sidebar", Some("CmdOrCtrl+B")).build(app)?;
    // The open thread's side chat (`side.rs`), on the key Claude gives it.
    let side_chat = sys::menu_item("side-chat", "Side Chat", Some("CmdOrCtrl+;")).build(app)?;
    // How much of each agent's plan is used (`usage.rs`), over the projects' foot.
    let usage = sys::menu_item("usage", "Usage", Some("CmdOrCtrl+L")).build(app)?;
    let view = menu.items()?.into_iter().find_map(|item| {
        item.as_submenu().filter(|sub| sub.text().is_ok_and(|text| text == "View")).cloned()
    });
    match view {
        Some(view) => {
            view.insert(&sidebar, 0)?;
            view.insert(&side_chat, 1)?;
            view.insert(&usage, 2)?;
            view.insert(&PredefinedMenuItem::separator(app)?, 3)?;
        }
        None => menu.append(&SubmenuBuilder::new(app, "View").item(&sidebar).item(&side_chat).item(&usage).build()?)?,
    }
    // Edit › Paste as Text (⌘⇧V) puts a long paste in the box as it is, where ⌘V
    // makes it a card. A page cannot read the clipboard without asking, so the text
    // is read here and sent to the window.
    let paste_text = sys::menu_item(PASTE_TEXT_ITEM, "Paste as Text", Some("CmdOrCtrl+Shift+V")).build(app)?;
    let edit = menu.items()?.into_iter().find_map(|item| {
        item.as_submenu().filter(|sub| sub.text().is_ok_and(|text| text == "Edit")).cloned()
    });
    if let Some(edit) = edit {
        let items = edit.items()?;
        let after_paste = items
            .iter()
            .position(|item| item.as_predefined_menuitem().and_then(|p| p.text().ok()).is_some_and(|text| text == "Paste"))
            .map_or(items.len(), |at| at + 1);
        edit.insert(&paste_text, after_paste)?;
    }
    app.set_menu(menu)?;
    app.on_menu_event(|app, event| {
        if event.id().0 == PASTE_TEXT_ITEM {
            let app = app.clone();
            std::thread::spawn(move || {
                if let Some(text) = clipboard_text() {
                    let _ = app.emit_to("main", "ruddy:paste-text", text);
                }
            });
            return;
        }
        let _ = app.emit_to("main", "ruddy:menu", event.id().0.as_str());
    });
    Ok(())
}

/// The clipboard's text, as plain text: through `pbpaste` on macOS, from the clipboard itself
/// on Windows.
fn clipboard_text() -> Option<String> {
    #[cfg(windows)]
    {
        sys::paste_text()
    }
    #[cfg(target_os = "macos")]
    {
        let out = crate::sys::command("/usr/bin/pbpaste")
            .args(["-Prefer", "txt"])
            // pbpaste writes in the locale's encoding, and an app opened from the Dock may have none.
            .env("LANG", "en_US.UTF-8")
            .output()
            .ok()?;
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        (out.status.success() && !text.is_empty()).then_some(text)
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        None
    }
}

/// Names the sidebar's item in the View menu after what choosing it does now:
/// Hide Sidebar while the projects show, Show Sidebar while they are hidden.
#[tauri::command]
fn sidebar_shown<R: Runtime>(app: AppHandle<R>, shown: bool) -> Result<(), String> {
    let text = if shown { "Hide Sidebar" } else { "Show Sidebar" };
    let Some(menu) = app.menu() else {
        return Ok(());
    };
    for item in menu.items().map_err(|e| e.to_string())? {
        let found = item.as_submenu().and_then(|sub| sub.get(SIDEBAR_ITEM));
        if let Some(entry) = found.as_ref().and_then(|found| found.as_menuitem()) {
            entry.set_text(sys::menu_text(text, Some("CmdOrCtrl+B"))).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// Cargo and the app bundle place both executables in the same directory.
fn cli_path() -> PathBuf {
    let exe = std::env::current_exe().expect("could not locate Ruddy's executable");
    // Cargo puts the unit test executable one directory lower, in deps/.
    #[cfg(test)]
    let exe = exe.parent().expect("test executable has a parent directory");
    exe.with_file_name(format!("ruddy-cli{}", std::env::consts::EXE_SUFFIX))
}

/// The command-line entry point. Only the desktop binary can start the window.
pub fn cli(args: &[String]) -> i32 {
    const USAGE: &str = "Usage: ruddy-cli swarm <pass> <command> [args...]\nUse the pass from the manager's latest message. Run `ruddy-cli swarm --help` for commands.";
    match args.split_first().map(|(command, rest)| (command.as_str(), rest)) {
        // `team` is the older name: threads told before the rename still call it.
        Some(("swarm" | "team", rest)) => team::cli(rest),
        Some(("guard", rest)) => strays::guard(rest),
        Some(("--help" | "-h" | "help", [])) => {
            println!("{USAGE}");
            0
        }
        Some(("--version" | "-V", [])) => {
            println!("ruddy-cli {}", env!("CARGO_PKG_VERSION"));
            0
        }
        _ => {
            eprintln!("{USAGE}");
            2
        }
    }
}

/// Where Ruddy keeps everything of its own: `$RUDDY_HOME` where set, else `~/.ruddy`. Tests
/// keep theirs in a folder of their own, so they never write to the user's.
pub fn home() -> std::path::PathBuf {
    if let Some(dir) = std::env::var_os("RUDDY_HOME").filter(|dir| !dir.is_empty()) {
        return std::path::PathBuf::from(dir);
    }
    if cfg!(test) {
        return std::env::temp_dir().join(format!("ruddy-test-home-{}", std::process::id()));
    }
    std::path::PathBuf::from(sys::home_var().expect("could not find the home folder")).join(".ruddy")
}

/// One desktop process owns a data folder, including its team socket and thread store.
/// Keep the file in place so simultaneous launches always lock the same inode.
fn desktop_lock(data: &Path) -> std::io::Result<Option<std::fs::File>> {
    use std::fs::{self, File, TryLockError};
    fs::create_dir_all(data)?;
    let file = File::options().write(true).create(true).truncate(false).open(data.join("desktop.lock"))?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(err)) => Err(err),
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(pane::links())
        // The opener's own link handler is left out: it would also run inside the
        // pages of the Page tab, where it has no right to open anything.
        .plugin(tauri_plugin_opener::Builder::new().open_js_links_on_click(false).build())
        // Updates are checked and installed by the backend alone; the window has no updater permission.
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(app_update::AppUpdateState::default())
        .setup(|app| {
            let data = home();
            // The commands chosen in Settings, before anything looks for an agent; and the login
            // shell's PATH, asked now so the first look does not wait on it.
            find::settle(&data);
            voice::settle(&data);
            std::thread::spawn(find::warm);
            app.manage(AppState {
                store: Mutex::new(Store::load(data.join("state.json"))),
                runs: Default::default(),
                dictation: Default::default(),
                attachments: data.join("attachments"),
                pictures: data.join("pictures"),
                outputs: data.join("outputs"),
                pane: Default::default(),
                browser: Default::default(),
            });
            // What each plan said last, for the window's first look.
            app.manage(usage::Usage::at(data.join("usage-cache.json")));
            {
                let state = app.state::<AppState>();
                let mut store = state.store.lock().unwrap();
                // What an earlier Ruddy left running is ended before any thread is carried on, and a
                // watcher ends this one's agents if it goes without its clean-up (`strays.rs`).
                let sessions: Vec<String> = store.data.threads.iter().filter_map(|thread| thread.session_id.clone()).collect();
                let running = data.join("running.json");
                strays::settle(running.clone(), &sessions);
                strays::watch(&cli_path(), &running);
                // A lead's pass is good for this Ruddy alone: an agent an earlier one started cannot
                // drive the team.
                let mut renewed = false;
                for lead in store.data.threads.iter_mut().filter_map(|thread| thread.team.as_mut()).filter(|lead| !lead.pass.is_empty()) {
                    lead.pass = team::Lead::new().pass;
                    renewed = true;
                }
                if renewed {
                    store.save();
                }
            }
            menu(app.handle())?;
            start_thread_flusher(app.handle().clone(), Duration::from_secs(2));
            // Where the little Ruddy writes for DeepSeek Harness goes.
            dsh::settle(&data.join("dsh"));
            agy::settle(&data.join("agy"));
            grok::settle(&data.join("grok"));
            // And for Pi: the extension each run loads, and the script that reads its providers.
            pi::settle(&data.join("pi"));
            // Runs started before the browser is ready go without it.
            browser::start(app.handle(), data.join("browser"));
            // The loops' messages go out while Ruddy runs.
            loops::start(app.handle().clone());
            // The way in for the command of a thread Ruddy leads, and its reports.
            team::start(app.handle().clone(), &data);
            // Threads carried on from a phone: the watcher of Codex's server, once the phone is on.
            phone::start(app.handle().clone(), &data);
            // Threads from before Ruddy kept count get one from the agents' own records.
            context::backfill(app.handle().clone());
            sent_files::backfill(app.handle().clone());
            // Files no thread owns are swept, and the storage rules followed, once a day.
            retention::start(app.handle().clone());
            Ok(())
        })
        // A project's HTML and SVG files reach the Page tab through their own scheme.
        .register_uri_scheme_protocol(pane::SCHEME, |context, request| {
            match context.app_handle().try_state::<AppState>() {
                Some(state) => pane::serve(&state.pane, &request),
                None => pane::serve(&Default::default(), &request),
            }
        })
        // The window loads the pictures that steps returned straight from their files.
        .register_uri_scheme_protocol(pictures::SCHEME, |context, request| {
            match context.app_handle().try_state::<AppState>() {
                Some(state) => pictures::respond(&state.pictures, request.uri().path()),
                None => pictures::respond(Path::new(""), ""),
            }
        })
        // A project's pictures, videos and sound files, shown as themselves. Read off
        // the main thread, since a player asks for a file piece after piece.
        .register_asynchronous_uri_scheme_protocol(media::SCHEME, |context, request, responder| {
            let app = context.app_handle().clone();
            let webview = context.webview_label().to_string();
            tauri::async_runtime::spawn_blocking(move || {
                let response = media::respond(&app, &webview, &request);
                // WebKit can cancel a request when a player seeks or closes. Deliver the
                // response on the same thread as cancellation so the two cannot race.
                let _ = app.run_on_main_thread(move || responder.respond(response));
            });
        })
        // The files the Page tab draws itself: pictures, players and PDFs.
        .register_asynchronous_uri_scheme_protocol(preview::SCHEME, |context, request, responder| {
            let app = context.app_handle().clone();
            let webview = context.webview_label().to_string();
            tauri::async_runtime::spawn_blocking(move || {
                let response = preview::respond(&app, &webview, &request);
                // On the same thread as cancellation, as for media above.
                let _ = app.run_on_main_thread(move || responder.respond(response));
            });
        })
        .invoke_handler(tauri::generate_handler![
            load,
            kept::kept_load,
            kept::kept_save,
            agents_status,
            agent_command_set,
            agent_command_test,
            agent_options,
            agy::agy_usage,
            usage::usage_cached,
            usage::usage_refresh,
            browser_status,
            browser::browser_switches,
            browser::browser_switch,
            browser::open::open_browsers,
            browser::open::close_browser,
            browser::open::close_browsers_after,
            browser::open::open_pages,
            add_project,
            recent::recent_folders,
            remove_project,
            get_thread,
            send,
            reply,
            fork_draft,
            fork,
            answer_approval,
            answer_questions,
            stop,
            thread_do,
            step_output,
            step_detail,
            team::team_set,
            team::team_carried,
            team::team_apply,
            assemble::team_assemble,
            draft_prompts::team_draft_prompts,
            side::side_ask,
            side::side_chats,
            side::side_clear,
            report::report,
            report::set_agy_auto_compact,
            report::set_grok_auto_compact,
            report::set_codex_auto_compact,
            report::set_pi_auto_compact,
            rename_thread,
            export::export_thread,
            export::open_export,
            threads::pin_threads,
            threads::mark_unread,
            threads::archive_threads,
            threads::delete_threads,
            threads::copy_session_id,
            threads::open_in_terminal,
            threads::thread_menu,
            retention::storage_stats,
            retention::storage_set_policy,
            retention::storage_clean_logs,
            retention::storage_clean,
            thread_session_expired,
            thread_reset_session,
            review,
            watch_project,
            review_package,
            review_lines,
            review_image,
            git_commit,
            git_push,
            git_create_pr,
            git_pr,
            git_undo_commit,
            read_attachment,
            keep_file,
            message_attachments,
            apps::always_apps,
            apps::forget_app,
            apps::codex_computer_use_status,
            drafts::drafts_load,
            drafts::draft_save,
            drafts::draft_clear,
            take_screenshot,
            start_dictation,
            stop_dictation,
            cancel_dictation,
            voice_typing,
            voice_view,
            voice_active,
            voice_use,
            voice_model,
            voice_save_key,
            voice_save_custom,
            voice_remove,
            open_privacy_settings,
            sidebar_shown,
            titlebar::title_bar_double_click,
            signin::agent_sign_in,
            signin::agent_sign_in_reply,
            signin::agent_sign_in_cancel,
            signin::agent_sign_out,
            pane::pane_open,
            pane::pane_bounds,
            pane::pane_show,
            pane::pane_reload,
            pane::pane_close,
            media::media_find,
            answers::reply_answers,
            links::links_about,
            links::link_app,
            links::link_open,
            links::link_reveal,
            preview::preview_file,
            preview::preview_path,
            texts::text_editor,
            texts::text_open,
            texts::text_read,
            texts::text_write,
            pi::providers::pi_providers,
            pi::providers::pi_provider_sign_in,
            pi::providers::pi_provider_reply,
            pi::providers::pi_provider_cancel,
            pi::providers::pi_provider_sign_out,
            phone::phone_status,
            phone::phone_set,
            phone::phone_keep_going,
            phone::phone_agy_keep_going,
            phone::phone_agy_pair,
            phone::phone_agy_sync,
            phone::phone_grok_answer,
            phone::phone_grok_unpair,
            phone::phone_grok_take_over,
            phone::phone_grok_sync,
            phone::phone_pair,
            phone::phone_paired,
            phone::phone_revoke,
            phone::phone_update_server,
            app_update::prepare_app_update,
            app_update::restart_to_update,
            cli_update::cli_updates,
            cli_update::cli_update,
            cli_update::cli_update_cancel,
            cli_update::cli_update_open_app,
        ])
        .build(tauri::generate_context!())
        .expect("error while building ruddy");
    // Tauri creates the windows and runs setup when the event loop starts.
    let data = home();
    let Some(lock) = desktop_lock(&data).expect("could not lock Ruddy's data folder") else {
        return;
    };
    let mut lock = Some(lock);
    app.run(move |app, event| {
        // Agents and the microphone must not outlive the window that shows them.
        if let RunEvent::Exit = event {
            app.state::<AppState>().begin_exit();
            phone::quit();
            runner::stop_all(app);
            dictation::stop_all(app);
            signin::stop_all();
            cli_update::stop_all();
            pi::providers::stop_all();
            // Finish the write after the runners release their locks and before
            // installing an update or allowing a restart.
            app.state::<AppState>().save_on_exit();
            // A downloaded update goes in now, for the next launch.
            app_update::install_on_exit(app);
            // Let go of the data folder before a restart into an update starts the next Ruddy.
            drop(lock.take());
        }
    });
}

#[cfg(test)]
mod tests {
    use super::title_from;
    use super::{dispatch_as, model, waiting_do, Choice, How};
    use model::{FollowUp, Item, RunOptions, Status, Thread};

    #[test]
    fn only_one_desktop_can_own_a_data_folder_until_it_exits() {
        let data = std::env::temp_dir().join(format!("ruddy-lock-{}", model::new_id()));
        let first = super::desktop_lock(&data).unwrap().unwrap();
        assert!(super::desktop_lock(&data).unwrap().is_none());
        let other = super::desktop_lock(&data.join("other")).unwrap().unwrap();
        drop(first);
        // Another test may be starting a process just now, which has a copy of the lock until it runs.
        let freed = (0..200).any(|_| {
            let free = super::desktop_lock(&data).unwrap().is_some();
            if !free {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            free
        });
        assert!(freed);
        drop(other);
        std::fs::remove_dir_all(data).unwrap();
    }

    /// A thread whose agent is at work, as far as Ruddy can tell: no run is behind it, so
    /// nothing here reaches an agent. It has one message the agent read and two that wait.
    fn a_thread_at_work() -> (tauri::AppHandle<tauri::test::MockRuntime>, std::path::PathBuf) {
        use tauri::Manager;
        let (app, root) = super::e2e::app_with_a_project();
        let message = |id: &str, follow_up| Item::User {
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
        };
        let state = app.state::<super::AppState>();
        state.store.lock().unwrap().data.threads.push(Thread {
            id: "t".into(),
            project_id: "p".into(),
            title: "At work".into(),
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
            items: vec![message("a", None), message("q1", Some(FollowUp::Held)), message("q2", Some(FollowUp::Held))],
            repeat: None,
            goal: None,
            tokens: None,
            marks: Default::default(),
            phone: None,
            compacting: None,
            team: None,
            asked: None,
        });
        (app, root)
    }

    fn waiting(app: &tauri::AppHandle<tauri::test::MockRuntime>) -> Vec<(String, Option<FollowUp>)> {
        super::e2e::current(app, "t")
            .items
            .iter()
            .filter_map(|item| match item {
                Item::User { text, follow_up, .. } => Some((text.clone(), *follow_up)),
                _ => None,
            })
            .collect()
    }

    /// At work, or waiting for an answer, with nothing behind it (a run that went without a word,
    /// a plan that was lost): its messages would go to a run that never reads them. Stop frees it.
    #[test]
    fn stop_settles_a_thread_that_was_left_at_work() {
        use tauri::Manager;
        for left in [Status::Working, Status::Waiting] {
            let (app, root) = a_thread_at_work();
            super::update_thread(&app, "t", false, |thread| {
                thread.status = left;
                let more = serde_json::json!([
                    { "kind": "tool", "id": "step", "at": 1, "name": "Bash", "summary": "Ran npm test", "state": "running" },
                    { "kind": "approval", "id": "ask", "at": 2, "tool": "Bash", "title": "Run a command", "detail": "ls", "canAlways": false, "state": "pending" },
                ]);
                thread.items.extend(serde_json::from_value::<Vec<Item>>(more).unwrap());
            });
            super::stop(app.clone(), "t".into());
            let thread = super::e2e::current(&app, "t");
            assert_eq!(thread.status, Status::Idle, "{thread:#?}");
            assert_eq!(thread.halted().and_then(|halt| halt.during).as_deref(), Some("Ran npm test"), "{thread:#?}");
            assert!(thread.marks.stopping.is_none());
            assert!(thread.items.iter().any(|item| matches!(item, Item::Tool { state: super::model::ToolState::Error, .. })), "{thread:#?}");
            assert!(thread.items.iter().any(|item| matches!(item, Item::Approval { state: super::model::ApprovalState::Expired, .. })), "{thread:#?}");
            assert_eq!(waiting(&app).iter().map(|(_, follow_up)| *follow_up).collect::<Vec<_>>(), [None, Some(FollowUp::NotSent), Some(FollowUp::NotSent)]);
            // Once is enough: pressed again, nothing is added.
            let said = thread.items.len();
            super::stop(app.clone(), "t".into());
            assert_eq!(super::e2e::current(&app, "t").items.len(), said);
            // And it is that on disk.
            app.state::<super::AppState>().store.lock().unwrap().save();
            assert_eq!(super::Store::load(root.join("state.json")).data.threads[0].status, Status::Idle);
            let _ = std::fs::remove_dir_all(root);
        }
    }

    /// A run that is only being started, or whose end is being written down, is in no list. The
    /// thread is at work all the same, and Stop is seen to by whoever holds its place.
    #[test]
    fn stop_leaves_a_thread_whose_run_is_about_to_be_listed() {
        let (app, root) = a_thread_at_work();
        let between = super::runner::Between::new("t");
        super::runner::stop(&app, "t");
        let thread = super::e2e::current(&app, "t");
        assert_eq!((thread.status, thread.marks.stopping.is_some()), (Status::Working, true), "{thread:#?}");
        drop(between);
        super::runner::stop(&app, "t");
        assert!(super::e2e::current(&app, "t").halted().is_some());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn what_a_stopped_thread_is_told_and_runs_on() {
        let (app, root) = a_thread_at_work();
        let mut thread = super::e2e::current(&app, "t");
        thread.items.truncate(1);
        thread.status = Status::Idle;
        thread.notice(super::model::STOPPED);
        assert_eq!(super::going_on(&thread, ""), "[From Ruddy: the user stopped you, and now lets you go on.]\nGo on where you left off.");
        if let Some(Item::Notice { halt, .. }) = thread.items.last_mut() {
            *halt = Some(super::model::Halt { during: Some("Ran npm test".into()), ..Default::default() });
        }
        assert_eq!(
            super::going_on(&thread, " So do they."),
            "[From Ruddy: the user stopped you, and now lets you go on. The step you were on did not finish: Ran npm test So do they.]\nGo on where you left off."
        );
        // One from before Ruddy kept what a turn ran on stays on its model, in its agent's own mode.
        thread.model = Some("opus".into());
        let old = super::last_options(&thread);
        assert_eq!((old.agent.as_deref(), old.model.as_deref(), old.mode), (Some("claude"), Some("opus"), None));
        thread.marks.ran = Some(RunOptions { model: Some("sonnet".into()), mode: Some("plan".into()), ..Default::default() });
        assert_eq!(super::last_options(&thread).mode.as_deref(), Some("plan"));

        // With nothing said in it there is nothing to go on with, and what is not there says so.
        super::update_thread(&app, "t", false, |thread| {
            thread.items.clear();
            thread.status = Status::Idle;
        });
        assert!(super::thread_do(app.clone(), "t".into(), "resume".into(), None).is_err());
        assert!(super::thread_do(app.clone(), "nope".into(), "resume".into(), None).is_err());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn exit_saves_the_last_chunk_without_waiting_for_a_tick() {
        use tauri::Manager;
        let (app, root) = a_thread_at_work();
        let state = app.state::<super::AppState>();
        let reload = || super::Store::load(root.join("state.json")).data.threads.remove(0);
        super::update_thread(&app, "t", true, |thread| thread.notice("saved"));
        super::update_thread(&app, "t", false, |thread| {
            thread.items.push(Item::Text { id: "last".into(), at: 10, text: "just arrived".into(), ask: None });
        });
        assert!(!reload().items.iter().any(|item| matches!(item, Item::Text { .. })));
        state.save_on_exit();
        let back = reload();
        assert_eq!(back.status, Status::Idle);
        assert!(back.items.iter().any(|item| matches!(item, Item::Text { text, .. } if text == "just arrived")));
        assert!(back.items.iter().any(|item| matches!(item, Item::Notice { text, .. } if text == super::store::CLOSED)));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn exit_still_saves_when_a_reader_poisoned_the_store_lock() {
        use tauri::Manager;
        let (app, root) = a_thread_at_work();
        let state = app.state::<super::AppState>();
        let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut store = state.store.lock().unwrap();
            store.data.threads[0].notice("last words");
            panic!("reader stopped while holding the store");
        }));
        assert!(panic.is_err() && state.store.is_poisoned());
        state.begin_exit();
        state.save_on_exit();
        let back = super::Store::load(root.join("state.json"));
        assert!(back.data.threads[0].items.iter().any(|item| matches!(item, Item::Notice { text, .. } if text == "last words")));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn late_readers_cannot_overwrite_the_next_desktops_thread() {
        use tauri::Manager;
        let (app, root) = a_thread_at_work();
        let state = app.state::<super::AppState>();
        state.begin_exit();
        state.save_on_exit();
        let file = root.join("state.json");
        let mut next = super::Store::load(file.clone());
        next.data.threads[0].title = "After restart".into();
        next.save_thread("t");

        super::update_thread(&app, "t", true, |thread| thread.title = "Late reply".into());
        super::update_thread(&app, "t", false, |thread| thread.notice("Late chunk"));
        assert!(super::update_threads(&app, &["t".into()], |thread| thread.notice("Late batch")).is_empty());
        {
            let mut old = state.store.lock().unwrap();
            old.data.threads[0].title = "Late direct save".into();
            old.save_thread("t");
            old.flush_dirty();
            old.save();
        }
        let back = super::Store::load(file);
        assert_eq!(back.data.threads[0].title, "After restart");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_queued_message_waits_and_a_changed_one_stands_where_it_stood() {
        let (app, root) = a_thread_at_work();
        let to = || Choice::Resume { thread_id: "t".into() };
        let queued = |replaces: Option<&str>| How { queue: true, replaces: replaces.map(str::to_string), ..Default::default() };
        let held = Some(FollowUp::Held);

        // Queued, a message is kept in the thread and handed to nobody.
        dispatch_as(&app, "p", "third", to(), RunOptions::default(), Vec::new(), queued(None)).unwrap();
        let all = |words: &[&str]| words.iter().map(|w| (w.to_string(), if *w == "text a" { None } else { held })).collect::<Vec<_>>();
        assert_eq!(waiting(&app), all(&["text a", "text q1", "text q2", "third"]));

        // Changed, it keeps its place in the queue.
        dispatch_as(&app, "p", "first, changed", to(), RunOptions::default(), Vec::new(), queued(Some("q1"))).unwrap();
        assert_eq!(waiting(&app), all(&["text a", "first, changed", "text q2", "third"]));

        // What the agent has cannot be stood in for, and nothing is added then.
        let refused = dispatch_as(&app, "p", "no", to(), RunOptions::default(), Vec::new(), queued(Some("a")));
        assert_eq!(refused.err().as_deref(), Some(model::GONE_TO_THE_AGENT));
        assert_eq!(waiting(&app).len(), 4);

        // Held back while it is changed, let go again, and taken out.
        waiting_do(&app, "t", "waiting-hold:q2").unwrap();
        assert_eq!(waiting(&app)[2], ("text q2".to_string(), Some(FollowUp::NotSent)));
        waiting_do(&app, "t", "waiting-free:q2").unwrap();
        assert_eq!(waiting(&app)[2], ("text q2".to_string(), held));
        waiting_do(&app, "t", "waiting-drop:q2").unwrap();
        assert_eq!(waiting(&app), all(&["text a", "first, changed", "third"]));
        assert!(waiting_do(&app, "t", "waiting-drop:a").is_err());
        assert!(waiting_do(&app, "t", "waiting-drop").is_err());
        let _ = std::fs::remove_dir_all(root);
    }

    /// An app on the stand-in for Codex with archived threads, each with an id no other test has:
    /// a manager, two workers of its and a fork of it. Given in that order.
    #[cfg(unix)]
    fn an_archived_team() -> (tauri::AppHandle<tauri::test::MockRuntime>, std::path::PathBuf, [String; 4]) {
        use tauri::Manager;
        let (app, root) = super::codex::tests::app_with_a_stand_in();
        let ids: [String; 4] = std::array::from_fn(|_| model::new_id());
        let asked = |name: &str| serde_json::json!({ "by": ids[0], "name": name, "brief": "Draw" });
        for (at, id) in ids.iter().enumerate() {
            let mut thread = serde_json::json!({
                "id": id, "projectId": "p", "title": "Away", "agent": "codex", "sessionId": "stand-in-thread",
                "createdAt": 0, "lastActiveAt": 0, "status": "idle",
                "items": [{ "kind": "user", "id": format!("m-{id}"), "at": 0, "text": "Hello." }],
            });
            match at {
                1 => thread["asked"] = asked("art"),
                2 => thread["asked"] = asked("code"),
                3 => thread["parentId"] = ids[0].clone().into(),
                _ => {}
            }
            let mut thread: Thread = serde_json::from_value(thread).unwrap();
            thread.marks.archived = true;
            thread.marks.archived_at = Some(1);
            app.state::<super::AppState>().store.lock().unwrap().data.threads.push(thread);
        }
        app.state::<super::AppState>().store.lock().unwrap().save();
        (app, root, ids)
    }

    #[cfg(unix)]
    fn on_codex() -> RunOptions {
        RunOptions { agent: Some("codex".into()), ..Default::default() }
    }

    /// Replies in one of the archived threads as the window does, and tells which of the four are
    /// still archived: in Ruddy, as saved, and as the window was told.
    #[cfg(unix)]
    fn still_away_after_a_reply_in(at: usize) -> Vec<usize> {
        use tauri::{Listener, Manager};
        let (app, root, ids) = an_archived_team();
        let told = std::sync::Arc::new(std::sync::Mutex::new(std::collections::HashMap::new()));
        let heard = told.clone();
        app.listen_any("ruddy:thread", move |event| {
            let event: serde_json::Value = serde_json::from_str(event.payload()).unwrap();
            let summary = &event["summary"];
            heard.lock().unwrap().insert(summary["id"].as_str().unwrap().to_string(), summary["archived"] == true);
        });
        let sent = super::reply(app.clone(), app.state(), ids[at].clone(), "Name a fruit.".into(), Some(on_codex()), None, None).unwrap();
        assert_eq!(sent.thread_id, ids[at]);
        let places = |away: &dyn Fn(&String) -> bool| (0..4).filter(|n| away(&ids[*n])).collect::<Vec<_>>();
        let here = places(&|id| {
            let marks = super::e2e::current(&app, id).marks;
            assert_eq!(marks.archived, marks.archived_at.is_some());
            marks.archived
        });
        let saved = super::Store::load(root.join("state.json")).data.threads;
        assert_eq!(places(&|id| saved.iter().any(|t| &t.id == id && t.marks.archived)), here, "as saved");
        let told = told.lock().unwrap().clone();
        assert_eq!(places(&|id| told.get(id).copied().unwrap_or(true)), here, "as the window was told");
        super::e2e::settled(&app, &ids[at]);
        let _ = std::fs::remove_dir_all(root);
        here
    }

    #[cfg(unix)]
    #[test]
    fn a_reply_brings_an_archived_thread_back_with_its_manager_or_workers() {
        assert_eq!(still_away_after_a_reply_in(3), [0, 1, 2], "a thread of its own: nothing it was forked from");
        assert_eq!(still_away_after_a_reply_in(0), [3], "a manager: its workers, not its fork");
        assert_eq!(still_away_after_a_reply_in(1), [2, 3], "a worker: its manager, not the other worker");
    }

    /// Resume and a message that only waits in an archived thread bring it back too.
    #[cfg(unix)]
    #[test]
    fn resume_and_a_queued_message_bring_an_archived_thread_back() {
        let (app, root, ids) = an_archived_team();
        super::thread_do(app.clone(), ids[0].clone(), "resume".into(), None).unwrap();
        let away = |id: &String| super::e2e::current(&app, id).marks.archived;
        assert_eq!(ids.iter().map(away).collect::<Vec<_>>(), [false, false, false, true]);
        super::e2e::settled(&app, &ids[0]);
        super::update_thread(&app, &ids[3], false, |thread| thread.status = Status::Working);
        let queued = How { queue: true, ..Default::default() };
        dispatch_as(&app, "p", "later", Choice::Resume { thread_id: ids[3].clone() }, on_codex(), Vec::new(), queued).unwrap();
        assert!(!away(&ids[3]));
        let _ = std::fs::remove_dir_all(root);
    }

    #[cfg(unix)]
    #[test]
    fn a_fork_or_another_agent_leaves_the_thread_it_came_from_archived() {
        use tauri::Manager;
        let (app, root, ids) = an_archived_team();
        let all_away = || ids.iter().all(|id| super::e2e::current(&app, id).marks.archived);
        let fork = Choice::Fork { thread_id: ids[0].clone(), at: None };
        let forked = super::dispatch(&app, "p", "Name a fruit.", fork, on_codex(), Vec::new()).unwrap().thread_id;
        assert!(all_away() && !super::e2e::current(&app, &forked).marks.archived);
        super::e2e::settled(&app, &forked);
        // The thread is on another agent than the one picked: the message starts one of its own.
        super::update_thread(&app, &ids[0], false, |thread| thread.agent = "claude".into());
        let sent = super::reply(app.clone(), app.state(), ids[0].clone(), "Name a fruit.".into(), Some(on_codex()), None, None).unwrap().thread_id;
        assert!(!ids.contains(&sent) && all_away());
        super::e2e::settled(&app, &sent);
        // What cannot be sent brings nothing back either.
        let nothing = Choice::Resume { thread_id: ids[1].clone() };
        assert!(super::dispatch(&app, "p", " ", nothing, on_codex(), Vec::new()).is_err() && all_away());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_summary_for_a_new_session_waits_for_the_message_that_starts_a_turn() {
        use tauri::Manager;
        let (app, root) = a_thread_at_work();
        let state = app.state::<super::AppState>();
        state.store.lock().unwrap().data.fresh_starts.insert("t".into(), "Earlier: hello.\n\n".into());
        // Queued while the agent works: it is no turn's first message, so the summary stays.
        let queued = How { queue: true, ..Default::default() };
        dispatch_as(&app, "p", "later", Choice::Resume { thread_id: "t".into() }, RunOptions::default(), Vec::new(), queued).unwrap();
        assert!(state.store.lock().unwrap().data.fresh_starts.contains_key("t"));
        // A new session is not started under a run.
        let refused = super::retention::reset_session(&app, "t", true);
        assert_eq!(refused.err().as_deref(), Some("Stop the agent before starting a new session."));
        assert!(!super::e2e::current(&app, "t").items.iter().any(|item| matches!(item, Item::Notice { .. })), "nothing was noted");
        // The window's word for it is read.
        let how: How = serde_json::from_value(serde_json::json!({ "freshSession": true })).unwrap();
        assert!(how.fresh_session);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn removing_a_project_drops_its_threads_files_and_waiting_summaries() {
        use tauri::Manager;
        let (app, root) = a_thread_at_work();
        let state = app.state::<super::AppState>();
        {
            let mut store = state.store.lock().unwrap();
            store.data.threads[0].status = Status::Idle;
            store.save();
            store.data.fresh_starts.insert("t".into(), "summary".into());
            store.save_index();
        }
        assert!(root.join("threads/t.json").exists());
        super::remove_project(app.clone(), app.state(), "p".into());
        let store = state.store.lock().unwrap();
        assert!(store.data.threads.is_empty() && store.data.projects.is_empty());
        assert!(store.data.fresh_starts.is_empty());
        drop(store);
        assert!(!root.join("threads/t.json").exists());
        let back = super::store::Store::load(root.join("state.json"));
        assert!(back.data.fresh_starts.is_empty() && back.data.threads.is_empty() && back.data.projects.is_empty());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn titles_are_one_short_line() {
        assert_eq!(title_from("  Fix the\tlogin   bug \nmore detail"), "Fix the login bug");
        let long = title_from("Refactor the session router so that it reads cards from disk lazily");
        assert_eq!(long, "Refactor the session router so that it reads…");
    }

    /// A command the window calls is named in three places. Leave one out and the call
    /// is refused, which nobody sees until they press the button it was for.
    #[test]
    fn every_command_is_named_handled_and_granted() {
        use std::collections::BTreeSet;

        fn entries<'a>(source: &'a str, marker: &str) -> impl Iterator<Item = &'a str> {
            let (_, rest) = source.split_once(marker).unwrap_or_else(|| panic!("missing {marker}"));
            let (list, _) = rest.split_once(']').expect("unterminated command list");
            list.lines()
                .map(|line| line.split("//").next().unwrap())
                .flat_map(|line| line.split(','))
                .map(str::trim)
                .filter(|entry| !entry.is_empty())
        }

        let named: BTreeSet<_> = entries(include_str!("../build.rs"), ".commands(&[")
            .map(|entry| entry.trim_matches('"'))
            .collect();
        let handled: BTreeSet<_> = entries(include_str!("lib.rs"), "tauri::generate_handler![")
            .map(|entry| entry.rsplit("::").next().unwrap())
            .collect();
        assert!(handled.len() > 20, "found only {handled:?}");
        let capability: serde_json::Value = serde_json::from_str(include_str!("../capabilities/default.json")).unwrap();
        let granted: BTreeSet<_> = capability["permissions"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|p| p.as_str())
            .filter(|id| id.starts_with("allow-"))
            .map(str::to_owned)
            .collect();
        let expected: BTreeSet<_> = handled.iter().map(|name| format!("allow-{}", name.replace('_', "-"))).collect();
        assert!(
            named == handled && granted == expected,
            "build.rs missing {:?}, extra {:?}\ncapabilities/default.json missing {:?}, extra {:?}",
            handled.difference(&named).collect::<Vec<_>>(),
            named.difference(&handled).collect::<Vec<_>>(),
            expected.difference(&granted).collect::<Vec<_>>(),
            granted.difference(&expected).collect::<Vec<_>>(),
        );
    }
}
