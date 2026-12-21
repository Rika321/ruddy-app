//! Keeping Ruddy's folder (`~/.ruddy`) small: what each part of it takes, rules that put old
//! threads away, clean what their commands printed and delete them, a sweep of files no thread
//! owns, and a thread carried on in a new session of its agent once the old one is gone.
//!
//! Each rule counts in days and can be off (`None`). A sweep runs 30 seconds after Ruddy starts
//! and once a day after that.

use crate::model::{now_ms, Item, Status, Thread};
use crate::{update_thread, AppState};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use tauri::{AppHandle, Emitter, Manager, Runtime};

const DAY_MS: u64 = 24 * 60 * 60 * 1000;
/// A file no thread owns is left alone this long: it may belong to one being made.
const ORPHAN_AGE: Duration = Duration::from_secs(60 * 60);
const FIRST_SWEEP: Duration = Duration::from_secs(30);
const EVERY: Duration = Duration::from_secs(24 * 60 * 60);

/// After how many days without activity a thread is put away, its logs cleaned, and it is
/// deleted. `None` turns a rule off.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RetentionPolicy {
    /// Threads (a Manager with its Workers) with no activity for this long are archived.
    pub auto_archive_days: Option<u32>,
    /// Archived this long, a thread's command output and step details are removed. The chat stays.
    pub clean_logs_days: Option<u32>,
    /// Archived this long, a thread is deleted. Off unless the user turns it on.
    pub auto_delete_days: Option<u32>,
}

impl Default for RetentionPolicy {
    fn default() -> Self {
        Self { auto_archive_days: Some(30), clean_logs_days: Some(30), auto_delete_days: None }
    }
}

impl RetentionPolicy {
    /// 0 days is taken as off.
    fn normalized(self) -> Self {
        let on = |days: Option<u32>| days.filter(|d| *d > 0);
        Self {
            auto_archive_days: on(self.auto_archive_days),
            clean_logs_days: on(self.clean_logs_days),
            auto_delete_days: on(self.auto_delete_days),
        }
    }
}

/// What Ruddy keeps, in bytes, and what the rules would do now.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageStats {
    pub threads_bytes: u64,
    pub outputs_bytes: u64,
    pub pictures_bytes: u64,
    pub attachments_bytes: u64,
    pub active_threads: usize,
    pub archived_threads: usize,
    /// Archived threads whose logs are still kept, and what removing them would free.
    pub cleanable_archived_threads: usize,
    pub cleanable_bytes: u64,
    pub policy: RetentionPolicy,
    pub eligible_archive: usize,
    pub eligible_clean_logs: usize,
    pub eligible_delete: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanResult {
    pub threads_cleaned: usize,
    pub bytes_freed: u64,
}

/// What the rules would do now, thread by thread.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plan {
    pub archive: Vec<String>,
    pub clean: Vec<String>,
    pub delete: Vec<String>,
}

fn busy(thread: &Thread) -> bool {
    matches!(thread.status, Status::Working | Status::Waiting) || thread.asked.as_ref().is_some_and(|a| a.restart.is_some())
}

/// Something keeps the thread going by itself: a loop that counts down, a goal at work.
fn keeps_going(thread: &Thread) -> bool {
    thread.repeat.as_ref().is_some_and(|r| r.held.is_none()) || thread.goal.as_ref().is_some_and(|g| g.state == crate::model::GoalState::Active)
}

/// Since when an archived thread has been put away; for one archived before Ruddy noted it,
/// its last activity.
fn put_away_at(thread: &Thread) -> u64 {
    thread.marks.archived_at.unwrap_or(thread.last_active_at)
}

fn older(at: u64, days: Option<u32>, now: u64) -> bool {
    days.is_some_and(|days| now.saturating_sub(at) > days as u64 * DAY_MS)
}

/// Threads that go together: a Manager and the Workers it asked for. A Worker whose Manager is
/// gone goes alone. Forks are threads of their own.
fn groups(threads: &[Thread]) -> Vec<Vec<usize>> {
    let ids: HashSet<&str> = threads.iter().map(|t| t.id.as_str()).collect();
    let led = |t: &Thread| t.asked.as_ref().is_some_and(|a| a.by != t.id && ids.contains(a.by.as_str()));
    threads
        .iter()
        .enumerate()
        .filter(|(_, t)| !led(t))
        .map(|(at, lead)| {
            let mut group = vec![at];
            group.extend(threads.iter().enumerate().filter(|(_, t)| led(t) && t.asked.as_ref().is_some_and(|a| a.by == lead.id)).map(|(i, _)| i));
            group
        })
        .collect()
}

/// What the rules would do to these threads at `now`.
pub fn plan(threads: &[Thread], policy: &RetentionPolicy, now: u64) -> Plan {
    let mut plan = Plan::default();
    // Archived as the plan stands: a fork put away lets the thread it came from go after it.
    let mut archived: Vec<bool> = threads.iter().map(|t| t.marks.archived).collect();
    if policy.auto_archive_days.is_some() {
        let groups = groups(threads);
        loop {
            let mut changed = false;
            for group in &groups {
                if group.iter().all(|&i| archived[i]) {
                    continue;
                }
                let members: Vec<&Thread> = group.iter().map(|&i| &threads[i]).collect();
                let last = members.iter().map(|t| t.last_active_at).max().unwrap_or(0);
                if !older(last, policy.auto_archive_days, now) || members.iter().any(|t| t.marks.pinned || busy(t) || keeps_going(t)) {
                    continue;
                }
                let ids: HashSet<&str> = members.iter().map(|t| t.id.as_str()).collect();
                let open_fork = threads
                    .iter()
                    .enumerate()
                    .any(|(i, t)| !archived[i] && !ids.contains(t.id.as_str()) && t.parent_id.as_deref().is_some_and(|p| ids.contains(p)));
                if open_fork {
                    continue;
                }
                for &i in group {
                    if !archived[i] {
                        archived[i] = true;
                        plan.archive.push(threads[i].id.clone());
                    }
                }
                changed = true;
            }
            if !changed {
                break;
            }
        }
    }
    for thread in threads.iter().filter(|t| t.marks.archived) {
        if !thread.marks.logs_cleaned && older(put_away_at(thread), policy.clean_logs_days, now) {
            plan.clean.push(thread.id.clone());
        }
    }
    if policy.auto_delete_days.is_some() {
        let due = |t: &Thread| t.marks.archived && !t.marks.pinned && !busy(t) && older(put_away_at(t), policy.auto_delete_days, now);
        for thread in threads.iter().filter(|t| due(t)) {
            // A Manager goes with its Workers: only once each of them is due too.
            let workers_due = threads.iter().filter(|w| w.asked.as_ref().is_some_and(|a| a.by == thread.id)).all(due);
            if workers_due {
                plan.delete.push(thread.id.clone());
            }
        }
    }
    plan
}

fn terminal_dir() -> PathBuf {
    crate::home().join("terminal")
}

/// The Terminal scripts kept for a thread (`threads::open_in_terminal`): `<id>.command`, `<id>.cmd`.
fn terminal_files(dir: &Path, thread_id: &str) -> Vec<PathBuf> {
    if thread_id.is_empty() || !thread_id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Vec::new();
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.file_name().and_then(|n| n.to_str()).and_then(|n| n.split_once('.')).is_some_and(|(stem, _)| stem == thread_id))
        .collect()
}

/// Removes a thread's Terminal scripts. Gives the bytes freed.
pub fn forget_terminal(thread_id: &str) -> u64 {
    forget_terminal_in(&terminal_dir(), thread_id)
}

fn forget_terminal_in(dir: &Path, thread_id: &str) -> u64 {
    terminal_files(dir, thread_id)
        .into_iter()
        .map(|file| {
            let size = fs::metadata(&file).map(|m| m.len()).unwrap_or(0);
            if fs::remove_file(&file).is_ok() {
                size
            } else {
                0
            }
        })
        .sum()
}

/// What a file or folder takes, all of it. Links are not followed.
pub fn size_of(path: &Path) -> u64 {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return 0;
    };
    if !meta.is_dir() {
        return meta.len();
    }
    fs::read_dir(path).map(|entries| entries.flatten().map(|e| size_of(&e.path())).sum()).unwrap_or(0)
}

/// What a thread's logs take: what its commands printed and its steps' details, and its Terminal scripts.
fn logs_size(outputs: &Path, terminal: &Path, thread_id: &str) -> u64 {
    let kept = if crate::pictures::is_name(thread_id) { size_of(&outputs.join(thread_id)) } else { 0 };
    kept + terminal_files(terminal, thread_id).iter().map(|f| size_of(f)).sum::<u64>()
}

/// Of these threads, those with logs on disk to clean: only they are counted, cleaned and marked,
/// so what Storage offers, what the sweep cleans and what the toast says agree. Read off the
/// store's lock.
fn with_logs(ids: Vec<String>, outputs: &Path, terminal: &Path) -> Vec<String> {
    ids.into_iter().filter(|id| logs_size(outputs, terminal, id) > 0).collect()
}

/// Archived threads whose logs are not cleaned yet, whatever they hold on disk.
fn not_cleaned(threads: &[Thread]) -> Vec<String> {
    threads.iter().filter(|t| t.marks.archived && !t.marks.logs_cleaned).map(|t| t.id.clone()).collect()
}


/// Removes the logs of these threads and marks them cleaned. Their chat, pictures and
/// attachments stay. Saved once.
fn clean_logs_in<R: Runtime>(app: &AppHandle<R>, ids: &[String], terminal: &Path) -> CleanResult {
    let state = app.state::<AppState>();
    let mut freed = 0;
    for id in ids {
        freed += logs_size(&state.outputs, terminal, id);
        crate::outputs::forget(&state.outputs, id);
        forget_terminal_in(terminal, id);
    }
    let cleaned = crate::update_threads(app, ids, |thread| thread.marks.logs_cleaned = true);
    CleanResult { threads_cleaned: cleaned.len(), bytes_freed: freed }
}

/// What a sweep did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tidied {
    pub archived: Vec<String>,
    pub cleaned: CleanResult,
    pub deleted: Vec<String>,
}

/// Follows the rules once, as they stand at `now`.
pub fn tidy<R: Runtime>(app: &AppHandle<R>, now: u64) -> Tidied {
    tidy_in(app, now, &terminal_dir())
}

fn tidy_in<R: Runtime>(app: &AppHandle<R>, now: u64, terminal: &Path) -> Tidied {
    let state = app.state::<AppState>();
    let (archive, policy) = {
        let store = state.store.lock().unwrap();
        (plan(&store.data.threads, &store.data.retention, now).archive, store.data.retention.clone())
    };
    let archived = if archive.is_empty() { Vec::new() } else { crate::threads::archive_threads(app.clone(), archive, true, Some(true)) };
    // Planned again: what was just put away is not cleaned or deleted the same day.
    let mut plan = {
        let store = state.store.lock().unwrap();
        plan(&store.data.threads, &policy, now)
    };
    plan.clean = with_logs(plan.clean, &state.outputs, terminal);
    let cleaned = if plan.clean.is_empty() { CleanResult::default() } else { clean_logs_in(app, &plan.clean, terminal) };
    let deleted = if plan.delete.is_empty() { Vec::new() } else { crate::threads::delete_threads(app.clone(), plan.delete) };
    if !deleted.is_empty() {
        let _ = app.emit("ruddy:threads-deleted", &deleted);
    }
    Tidied { archived, cleaned, deleted }
}

/// The folders a sweep looks in, and what the threads own there.
pub struct Sweep {
    pub threads: PathBuf,
    pub outputs: PathBuf,
    pub pictures: PathBuf,
    pub terminal: PathBuf,
    pub attachments: PathBuf,
    /// Thread ids.
    pub live: HashSet<String>,
    /// Ids of messages, whose attachments are kept by them.
    pub messages: HashSet<String>,
}

fn old_enough(path: &Path, now: SystemTime) -> bool {
    fs::symlink_metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|at| now.duration_since(at).ok())
        .is_some_and(|age| age >= ORPHAN_AGE)
}

fn remove(path: &Path) -> u64 {
    let size = size_of(path);
    let gone = match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => fs::remove_dir_all(path),
        Ok(_) => fs::remove_file(path),
        Err(err) => Err(err),
    };
    if gone.is_ok() {
        size
    } else {
        0
    }
}

/// Removes what no thread owns and has stood for an hour: a thread's file, outputs, pictures and
/// Terminal scripts whose thread is gone, and kept attachments of messages no thread has. Files
/// Ruddy could not read (`*.unreadable`) and files pasted to send (`attachments/files`) stay.
/// Gives what was removed and the bytes freed.
pub fn sweep_orphans(sweep: &Sweep, now: SystemTime) -> (Vec<PathBuf>, u64) {
    let mut removed = Vec::new();
    let mut freed = 0;
    let mut take = |path: PathBuf| {
        if old_enough(&path, now) {
            freed += remove(&path);
            removed.push(path);
        }
    };
    let names = |dir: &Path| -> Vec<(PathBuf, String)> {
        fs::read_dir(dir)
            .map(|entries| entries.flatten().filter_map(|e| Some((e.path(), e.file_name().to_str()?.to_string()))).collect())
            .unwrap_or_default()
    };
    for (path, name) in names(&sweep.threads) {
        let owner = name.strip_suffix(".json.tmp").or_else(|| name.strip_suffix(".json"));
        match owner {
            // A half-written file is never read.
            Some(_) if name.ends_with(".tmp") => take(path),
            Some(id) if !sweep.live.contains(id) => take(path),
            _ => {}
        }
    }
    for dir in [&sweep.outputs, &sweep.pictures] {
        for (path, name) in names(dir) {
            if !sweep.live.contains(&name) {
                take(path);
            }
        }
    }
    for (path, name) in names(&sweep.terminal) {
        let stem = name.split_once('.').map_or(name.as_str(), |(stem, _)| stem);
        if !sweep.live.contains(stem) {
            take(path);
        }
    }
    for (path, name) in names(&sweep.attachments) {
        if let Some(id) = name.strip_suffix(".json") {
            if !sweep.messages.contains(id) {
                take(path);
            }
        }
    }
    (removed, freed)
}

/// The sweep for this Ruddy's own folders, with what its threads own now.
fn sweep_of<R: Runtime>(app: &AppHandle<R>) -> Sweep {
    let state = app.state::<AppState>();
    let store = state.store.lock().unwrap();
    Sweep {
        threads: store.threads_dir(),
        outputs: state.outputs.clone(),
        pictures: state.pictures.clone(),
        terminal: terminal_dir(),
        attachments: state.attachments.clone(),
        live: store.data.threads.iter().map(|t| t.id.clone()).collect(),
        messages: crate::threads::message_ids(&store.data.threads),
    }
}

/// Sweeps once 30 seconds after Ruddy starts, then follows the rules then and once a day.
pub fn start<R: Runtime>(app: AppHandle<R>) {
    std::thread::spawn(move || {
        std::thread::sleep(FIRST_SWEEP);
        let (removed, freed) = sweep_orphans(&sweep_of(&app), SystemTime::now());
        if !removed.is_empty() {
            eprintln!("ruddy: removed {} files no thread owns ({freed} bytes)", removed.len());
        }
        loop {
            let done = tidy(&app, now_ms());
            if !(done.archived.is_empty() && done.cleaned.threads_cleaned == 0 && done.deleted.is_empty()) {
                eprintln!(
                    "ruddy: tidied: {} archived, {} cleaned ({} bytes), {} deleted",
                    done.archived.len(),
                    done.cleaned.threads_cleaned,
                    done.cleaned.bytes_freed,
                    done.deleted.len()
                );
            }
            std::thread::sleep(EVERY);
        }
    });
}

fn stats_in<R: Runtime>(app: &AppHandle<R>, now: u64, terminal: &Path) -> StorageStats {
    let state = app.state::<AppState>();
    let (threads_dir, index, threads, policy) = {
        let store = state.store.lock().unwrap();
        let threads: Vec<(String, bool, bool)> = store.data.threads.iter().map(|t| (t.id.clone(), t.marks.archived, t.marks.logs_cleaned)).collect();
        let plan = plan(&store.data.threads, &store.data.retention, now);
        (store.threads_dir(), store.dir().join("index.json"), threads, (store.data.retention.clone(), plan))
    };
    let (policy, mut plan) = policy;
    plan.clean = with_logs(plan.clean, &state.outputs, terminal);
    let mut stats = StorageStats {
        threads_bytes: size_of(&threads_dir) + size_of(&index),
        outputs_bytes: size_of(&state.outputs),
        pictures_bytes: size_of(&state.pictures),
        attachments_bytes: size_of(&state.attachments),
        policy,
        eligible_archive: plan.archive.len(),
        eligible_clean_logs: plan.clean.len(),
        eligible_delete: plan.delete.len(),
        ..Default::default()
    };
    for (id, archived, cleaned) in &threads {
        if !archived {
            stats.active_threads += 1;
            continue;
        }
        stats.archived_threads += 1;
        if !cleaned {
            let bytes = logs_size(&state.outputs, terminal, id);
            if bytes > 0 {
                stats.cleanable_archived_threads += 1;
                stats.cleanable_bytes += bytes;
            }
        }
    }
    stats
}

#[tauri::command(async)]
pub fn storage_stats<R: Runtime>(app: AppHandle<R>) -> StorageStats {
    stats_in(&app, now_ms(), &terminal_dir())
}

/// Saves the rules. The next sweep follows them.
#[tauri::command]
pub fn storage_set_policy<R: Runtime>(app: AppHandle<R>, policy: RetentionPolicy) {
    let state = app.state::<AppState>();
    let mut store = state.store.lock().unwrap();
    store.data.retention = policy.normalized();
    store.save_index();
}

/// Removes the logs of every archived thread now, however long it has been put away.
#[tauri::command(async)]
pub fn storage_clean_logs<R: Runtime>(app: AppHandle<R>) -> CleanResult {
    clean_all_in(&app, &terminal_dir())
}

/// Cleans every archived thread that still has logs: the threads `cleanableArchivedThreads` counts.
fn clean_all_in<R: Runtime>(app: &AppHandle<R>, terminal: &Path) -> CleanResult {
    let state = app.state::<AppState>();
    let candidates = not_cleaned(&state.store.lock().unwrap().data.threads);
    let ids = with_logs(candidates, &state.outputs, terminal);
    if ids.is_empty() {
        return CleanResult::default();
    }
    clean_logs_in(app, &ids, terminal)
}

// --- A new session for a thread whose agent no longer has its old one ---

/// Whether the thread's agent has lost its session: Claude Code clears its old records.
pub fn session_expired(thread: &Thread, record_exists: impl Fn(&str) -> bool) -> bool {
    thread.agent == "claude" && thread.session_id.as_deref().is_some_and(|session| !record_exists(session))
}

/// The most a summary of earlier turns says, and the most of it one message takes.
const SUMMARY_MAX: usize = 6000;
const ENTRY_MAX: usize = 700;

pub const FROM_SUMMARY: &str = "Started a new session from a summary.";
pub const FRESH: &str = "Started a fresh session.";

fn clip(text: &str, max: usize) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() <= max {
        return text;
    }
    let cut: String = text.chars().take(max).collect();
    format!("{}…", cut.trim_end())
}

/// What was said in the thread, in plain words, for an agent that starts it again on a new
/// session. The first message (what the thread is for) and as many of the last as fit. Empty
/// when nothing was said.
pub fn summary_of(thread: &Thread) -> String {
    let said: Vec<String> = thread
        .items
        .iter()
        .filter_map(|item| match item {
            Item::User { .. } if crate::model::is_change(item) => None,
            Item::User { text, by, .. } if !text.trim().is_empty() => {
                let who = match by.as_deref() {
                    Some("team") => "Reports from the team",
                    Some("ruddy") => "Brief",
                    _ => "User",
                };
                Some(format!("{who}: {}", clip(text, ENTRY_MAX)))
            }
            Item::Text { text, .. } if !text.trim().is_empty() => Some(format!("You: {}", clip(text, ENTRY_MAX))),
            _ => None,
        })
        .collect();
    if said.is_empty() {
        return String::new();
    }
    let head = "Your earlier session of this conversation is no longer available, so this is a new one. \
                What was said before, in short:\n\n";
    let tail = "\n\n(End of the earlier conversation. The new message follows.)\n\n";
    let budget = SUMMARY_MAX.saturating_sub(head.len() + tail.len());
    let first = &said[0];
    let mut used = first.chars().count();
    let mut last: Vec<&String> = Vec::new();
    for entry in said[1..].iter().rev() {
        let size = entry.chars().count() + 2;
        if used + size > budget {
            break;
        }
        used += size;
        last.push(entry);
    }
    last.reverse();
    let left_out = said.len() - 1 - last.len();
    let mut body = vec![first.clone()];
    if left_out > 0 {
        body.push(format!("[… {left_out} earlier messages left out …]"));
    }
    body.extend(last.into_iter().cloned());
    format!("{head}{}{tail}", body.join("\n\n"))
}

/// Starts the thread on a new session of its agent: the old one is let go, and its next message
/// starts a new one. `with_summary` gives the agent what was said before with that message.
pub fn reset_session<R: Runtime>(app: &AppHandle<R>, thread_id: &str, with_summary: bool) -> Result<(), String> {
    let state = app.state::<AppState>();
    {
        let mut store = state.store.lock().unwrap();
        let thread = store.data.threads.iter().find(|t| t.id == thread_id).ok_or("That thread is no longer there.")?;
        if matches!(thread.status, Status::Working | Status::Waiting) {
            return Err("Stop the agent before starting a new session.".into());
        }
        let summary = if with_summary { summary_of(thread) } else { String::new() };
        if summary.is_empty() {
            store.data.fresh_starts.remove(thread_id);
        } else {
            store.data.fresh_starts.insert(thread_id.to_string(), summary);
        }
    }
    update_thread(app, thread_id, true, |thread| {
        thread.session_id = None;
        thread.leaf = None;
        // The new session's context starts empty.
        if let Some(tokens) = thread.tokens.as_mut() {
            tokens.context = 0;
        }
        thread.notice(if with_summary { FROM_SUMMARY } else { FRESH });
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tauri::test::MockRuntime;

    const NOW: u64 = 1_000 * DAY_MS;

    fn thread(id: &str, active_days_ago: u64) -> Thread {
        serde_json::from_value(serde_json::json!({
            "id": id, "projectId": "p", "title": id, "agent": "claude", "sessionId": format!("s-{id}"),
            "parentId": null, "createdAt": 0, "lastActiveAt": NOW - active_days_ago * DAY_MS, "status": "idle",
            "items": [{ "kind": "user", "id": format!("m-{id}"), "at": 0, "text": format!("hello {id}") }]
        }))
        .unwrap()
    }

    fn worker(id: &str, by: &str, days: u64) -> Thread {
        let mut t = thread(id, days);
        t.asked = Some(crate::team::Asked { by: by.into(), name: id.into(), ..Default::default() });
        t
    }

    fn archived(mut t: Thread, days_ago: Option<u64>) -> Thread {
        t.marks.archived = true;
        t.marks.archived_at = days_ago.map(|d| NOW - d * DAY_MS);
        t
    }

    fn policy(archive: Option<u32>, clean: Option<u32>, delete: Option<u32>) -> RetentionPolicy {
        RetentionPolicy { auto_archive_days: archive, clean_logs_days: clean, auto_delete_days: delete }
    }

    #[test]
    fn the_rules_default_to_a_month_and_never_delete() {
        let p = RetentionPolicy::default();
        assert_eq!(p, policy(Some(30), Some(30), None));
        let json = serde_json::to_value(&p).unwrap();
        assert_eq!(json, serde_json::json!({ "autoArchiveDays": 30, "cleanLogsDays": 30, "autoDeleteDays": null }));
        let off: RetentionPolicy = serde_json::from_str(r#"{"autoArchiveDays":null}"#).unwrap();
        assert_eq!(off, policy(None, Some(30), None), "null is off; missing is the default");
        assert_eq!(policy(Some(0), Some(7), Some(0)).normalized(), policy(None, Some(7), None));
    }

    #[test]
    fn a_manager_and_its_workers_are_archived_together_by_their_latest_activity() {
        let threads = vec![
            thread("lead", 40),
            worker("w-old", "lead", 45),
            worker("w-new", "lead", 3),
            thread("old", 31),
            thread("new", 29),
            worker("stray", "gone", 60),
        ];
        let got = plan(&threads, &policy(Some(30), None, None), NOW);
        assert_eq!(got.archive, ["old", "stray"], "the lead's group is active through w-new");
        let threads = vec![thread("lead", 40), worker("w1", "lead", 45), worker("w2", "lead", 35)];
        assert_eq!(plan(&threads, &policy(Some(30), None, None), NOW).archive, ["lead", "w1", "w2"]);
        assert!(plan(&threads, &policy(None, None, None), NOW).archive.is_empty(), "off");
    }

    #[test]
    fn pinned_busy_looping_and_forked_threads_stay_out() {
        let mut pinned = thread("pinned", 90);
        pinned.marks.pinned = true;
        let mut busy = thread("busy", 90);
        busy.status = Status::Working;
        let mut looping = thread("looping", 90);
        looping.repeat = Some(crate::model::Repeat {
            text: "again".into(),
            every: 60,
            next_at: 0,
            runs: 1,
            since: 0,
            held: None,
            options: Default::default(),
        });
        let mut held = looping.clone();
        held.id = "held".into();
        held.repeat.as_mut().unwrap().held = Some("Stopped".into());
        // A worker that is pinned keeps its manager out too.
        let mut pinned_worker = worker("pw", "lead", 90);
        pinned_worker.marks.pinned = true;
        // A parent with an open fork stays until the fork is put away; a fork in use keeps it.
        let parent = thread("parent", 90);
        let mut fork = thread("fork", 5);
        fork.parent_id = Some("parent".into());
        let parent2 = thread("parent2", 90);
        let mut old_fork = thread("oldfork", 60);
        old_fork.parent_id = Some("parent2".into());
        let threads = vec![pinned, busy, looping, held, thread("lead", 90), pinned_worker, parent, fork, parent2, old_fork];
        let got = plan(&threads, &policy(Some(30), None, None), NOW);
        assert_eq!(got.archive, ["held", "oldfork", "parent2"]);
    }

    #[test]
    fn logs_are_cleaned_and_threads_deleted_after_being_put_away() {
        let mut cleaned = archived(thread("cleaned", 100), Some(100));
        cleaned.marks.logs_cleaned = true;
        let mut pinned = archived(thread("pinned", 100), Some(100));
        pinned.marks.pinned = true;
        let threads = vec![
            archived(thread("a", 100), Some(40)),
            archived(thread("b", 100), Some(10)),
            // Archived before Ruddy noted when: its last activity stands in.
            archived(thread("c", 100), None),
            cleaned,
            pinned,
            archived(thread("lead", 100), Some(100)),
            archived(worker("w", "lead", 100), Some(5)),
            thread("active", 100),
        ];
        let got = plan(&threads, &policy(None, Some(30), Some(60)), NOW);
        assert_eq!(got.clean, ["a", "c", "pinned", "lead"]);
        assert_eq!(got.delete, ["c", "cleaned"], "pinned stays; the lead waits for its worker");
        assert!(got.archive.is_empty());
    }

    // --- against a store ---

    fn app_with(threads: Vec<Thread>) -> (AppHandle<MockRuntime>, PathBuf) {
        let (app, root) = crate::e2e::app_with_a_project();
        {
            let state = app.state::<AppState>();
            let mut store = state.store.lock().unwrap();
            store.data.threads.extend(threads);
            store.save();
        }
        (app, root)
    }

    fn find(app: &AppHandle<MockRuntime>, id: &str) -> Option<Thread> {
        app.state::<AppState>().store.lock().unwrap().data.threads.iter().find(|t| t.id == id).cloned()
    }

    fn keep_output(app: &AppHandle<MockRuntime>, id: &str) {
        let state = app.state::<AppState>();
        fs::create_dir_all(state.outputs.join(id)).unwrap();
        fs::write(state.outputs.join(id).join("toolu_1.txt"), "printed").unwrap();
        fs::create_dir_all(state.pictures.join(id)).unwrap();
        fs::write(state.pictures.join(id).join("shot.png"), "png").unwrap();
    }

    #[test]
    fn a_sweep_archives_cleans_and_deletes_as_the_rules_say() {
        let (app, root) = app_with(vec![
            thread("idle", 40),
            archived(thread("put-away", 100), Some(40)),
            archived(thread("ancient", 400), Some(400)),
            thread("fresh", 1),
        ]);
        let terminal = root.join("terminal");
        fs::create_dir_all(&terminal).unwrap();
        fs::write(terminal.join("put-away.command"), "#!/bin/zsh").unwrap();
        keep_output(&app, "put-away");
        keep_output(&app, "idle");
        {
            let state = app.state::<AppState>();
            state.store.lock().unwrap().data.retention = policy(Some(30), Some(30), Some(365));
        }
        let done = tidy_in(&app, NOW, &terminal);
        assert_eq!(done.archived, ["idle"]);
        assert_eq!(done.deleted, ["ancient"]);
        // `ancient` was due for cleaning too, but had no logs to clean: only `put-away` counts.
        assert_eq!(done.cleaned.threads_cleaned, 1);
        assert_eq!(done.cleaned.bytes_freed, "printed".len() as u64 + "#!/bin/zsh".len() as u64);

        let idle = find(&app, "idle").unwrap();
        assert!(idle.marks.archived && idle.marks.archived_at.is_some());
        assert!(!idle.marks.logs_cleaned, "put away today, cleaned later");
        let state = app.state::<AppState>();
        assert!(state.outputs.join("idle").exists());

        let put_away = find(&app, "put-away").unwrap();
        assert!(put_away.marks.logs_cleaned);
        assert!(!state.outputs.join("put-away").exists());
        assert!(!terminal.join("put-away.command").exists());
        assert!(state.pictures.join("put-away").exists(), "pictures stay");
        assert_eq!(put_away.items.len(), 1, "the chat stays");

        assert!(find(&app, "ancient").is_none());
        assert!(!root.join("threads/ancient.json").exists());
        assert!(!find(&app, "fresh").unwrap().marks.archived);

        // Saved: read back as it is now.
        let back = crate::store::Store::load(root.join("state.json"));
        let t = back.data.threads.iter().find(|t| t.id == "put-away").unwrap();
        assert!(t.marks.logs_cleaned);
        assert!(back.data.threads.iter().find(|t| t.id == "idle").unwrap().marks.archived);
        // A second sweep at once does nothing more.
        let again = tidy_in(&app, NOW, &terminal);
        assert!(again.archived.is_empty() && again.deleted.is_empty() && again.cleaned.threads_cleaned == 0);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn stats_count_what_is_kept_and_what_the_rules_would_do() {
        let (app, root) = app_with(vec![thread("live", 1), thread("idle", 40), archived(thread("away", 100), Some(40))]);
        keep_output(&app, "away");
        let terminal = root.join("terminal");
        let stats = stats_in(&app, NOW, &terminal);
        assert_eq!((stats.active_threads, stats.archived_threads), (2, 1));
        assert_eq!(stats.cleanable_archived_threads, 1);
        assert_eq!(stats.cleanable_bytes, "printed".len() as u64);
        assert_eq!(stats.outputs_bytes, "printed".len() as u64);
        assert_eq!(stats.pictures_bytes, 3);
        assert!(stats.threads_bytes > 0);
        assert_eq!((stats.eligible_archive, stats.eligible_clean_logs, stats.eligible_delete), (1, 1, 0));
        assert_eq!(stats.policy, RetentionPolicy::default());
        let json = serde_json::to_value(&stats).unwrap();
        for key in ["threadsBytes", "cleanableArchivedThreads", "eligibleDelete", "policy"] {
            assert!(json.get(key).is_some(), "{key}");
        }

        // A new rule is saved in the index.
        storage_set_policy(app.clone(), policy(Some(7), None, Some(0)));
        let back = crate::store::Store::load(root.join("state.json"));
        assert_eq!(back.data.retention, policy(Some(7), None, None));

        // Cleaning by hand takes every archived thread's logs.
        let done = clean_logs_in(&app, &["away".to_string()], &terminal);
        assert_eq!(done, CleanResult { threads_cleaned: 1, bytes_freed: "printed".len() as u64 });
        assert_eq!(stats_in(&app, NOW, &terminal).cleanable_archived_threads, 0);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn cleaning_skips_threads_already_cleaned_or_with_nothing_kept_and_counts_agree() {
        let mut done_before = archived(thread("done-before", 100), Some(100));
        done_before.marks.logs_cleaned = true;
        let (app, root) = app_with(vec![
            archived(thread("has-logs", 100), Some(100)),
            // Logs back on disk after it was cleaned (a fork's carry, say): it is not cleaned twice.
            done_before,
            archived(thread("empty", 100), Some(100)),
            thread("live", 1),
        ]);
        keep_output(&app, "has-logs");
        keep_output(&app, "done-before");
        keep_output(&app, "live");
        let terminal = root.join("terminal");
        let stats = stats_in(&app, NOW, &terminal);
        assert_eq!(stats.cleanable_archived_threads, 1);
        assert_eq!(stats.eligible_clean_logs, 1, "the rule counts what the dialog does");

        let done = clean_all_in(&app, &terminal);
        assert_eq!(done, CleanResult { threads_cleaned: stats.cleanable_archived_threads, bytes_freed: stats.cleanable_bytes });
        assert!(find(&app, "has-logs").unwrap().marks.logs_cleaned);
        assert!(!find(&app, "empty").unwrap().marks.logs_cleaned, "nothing to clean, so not marked");
        assert!(!find(&app, "live").unwrap().marks.logs_cleaned);
        let state = app.state::<AppState>();
        assert!(state.outputs.join("live").exists());
        assert!(state.outputs.join("done-before").exists(), "an already-cleaned thread is left alone");

        // Nothing is left to clean, and the sweep agrees.
        assert_eq!(clean_all_in(&app, &terminal), CleanResult::default());
        let after = stats_in(&app, NOW, &terminal);
        assert_eq!((after.cleanable_archived_threads, after.eligible_clean_logs), (0, 0));
        assert_eq!(tidy_in(&app, NOW, &terminal).cleaned, CleanResult::default());
        assert!(!find(&app, "empty").unwrap().marks.logs_cleaned);
        let _ = fs::remove_dir_all(root);
    }

    fn age(path: &Path, hours: u64) {
        let at = SystemTime::now() - Duration::from_secs(hours * 3600);
        let file = fs::File::options().read(true).open(path).unwrap();
        file.set_modified(at).unwrap();
    }

    #[test]
    fn the_orphan_sweep_takes_only_old_files_no_thread_owns() {
        let root = std::env::temp_dir().join(format!("ruddy-sweep-{}", crate::model::new_id()));
        let sweep = Sweep {
            threads: root.join("threads"),
            outputs: root.join("outputs"),
            pictures: root.join("pictures"),
            terminal: root.join("terminal"),
            attachments: root.join("attachments"),
            live: ["live".to_string()].into(),
            messages: ["m-live".to_string()].into(),
        };
        let file = |dir: &Path, name: &str, hours: u64| {
            fs::create_dir_all(dir).unwrap();
            let path = dir.join(name);
            fs::write(&path, "x").unwrap();
            age(&path, hours);
            path
        };
        let folder = |dir: &Path, name: &str, hours: u64| {
            let path = dir.join(name);
            fs::create_dir_all(&path).unwrap();
            fs::write(path.join("a.txt"), "x").unwrap();
            age(&path, hours);
            path
        };
        let keep = vec![
            file(&sweep.threads, "live.json", 5),
            file(&sweep.threads, "new.json", 0),
            file(&sweep.threads, "bad.json.unreadable", 5),
            folder(&sweep.outputs, "live", 5),
            folder(&sweep.pictures, "young", 0),
            file(&sweep.terminal, "live.command", 5),
            file(&sweep.attachments, "m-live.json", 5),
            folder(&sweep.attachments, "files", 5),
        ];
        let gone = vec![
            file(&sweep.threads, "dead.json", 5),
            file(&sweep.threads, "live.json.tmp", 5),
            folder(&sweep.outputs, "dead", 5),
            folder(&sweep.pictures, "dead", 2),
            file(&sweep.terminal, "dead.command", 5),
            file(&sweep.attachments, "m-dead.json", 5),
        ];
        let (removed, freed) = sweep_orphans(&sweep, SystemTime::now());
        for path in &keep {
            assert!(path.exists(), "{} was kept", path.display());
        }
        for path in &gone {
            assert!(!path.exists(), "{} was removed", path.display());
        }
        assert_eq!(removed.len(), gone.len());
        assert_eq!(freed, gone.len() as u64);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn an_expired_session_is_only_claudes_with_no_record() {
        let t = thread("t", 0);
        assert!(session_expired(&t, |_| false));
        assert!(!session_expired(&t, |_| true));
        let mut codex = t.clone();
        codex.agent = "codex".into();
        assert!(!session_expired(&codex, |_| false));
        let mut none = t.clone();
        none.session_id = None;
        assert!(!session_expired(&none, |_| false));
    }

    #[test]
    fn a_summary_keeps_the_first_message_and_the_last_that_fit() {
        let mut t = thread("t", 0);
        t.items.clear();
        let user = |id: &str, text: &str| -> Item { serde_json::from_value(serde_json::json!({ "kind": "user", "id": id, "at": 0, "text": text })).unwrap() };
        t.items.push(user("u0", "Build the   landing page"));
        for n in 0..40 {
            t.items.push(Item::Text { id: format!("a{n}"), at: 0, text: format!("reply {n} {}", "word ".repeat(60)) });
            t.items.push(Item::Notice { id: format!("n{n}"), at: 0, text: "not in the summary".into() });
        }
        t.items.push(Item::Text { id: "last".into(), at: 0, text: "the very last reply".into() });
        let summary = summary_of(&t);
        assert!(summary.chars().count() <= SUMMARY_MAX, "{}", summary.chars().count());
        assert!(summary.contains("User: Build the landing page"));
        assert!(summary.contains("You: the very last reply"));
        assert!(summary.contains("earlier messages left out"));
        assert!(!summary.contains("not in the summary"));
        assert!(!summary.contains("reply 0 "), "the oldest replies go first");
        let mut empty = thread("e", 0);
        empty.items.clear();
        assert_eq!(summary_of(&empty), "");
        let long = clip(&"x".repeat(2000), ENTRY_MAX);
        assert_eq!(long.chars().count(), ENTRY_MAX + 1);
    }

    #[test]
    fn a_reset_lets_the_session_go_and_keeps_a_summary_for_the_next_message() {
        let mut t = thread("t", 0);
        t.leaf = Some("leaf-1".into());
        t.items.push(Item::Text { id: "r".into(), at: 0, text: "I made the page.".into() });
        let (app, root) = app_with(vec![t]);
        reset_session(&app, "t", true).unwrap();
        let t = find(&app, "t").unwrap();
        assert!(t.session_id.is_none() && t.leaf.is_none());
        assert!(matches!(t.items.last(), Some(Item::Notice { text, .. }) if text == FROM_SUMMARY));
        let kept = app.state::<AppState>().store.lock().unwrap().data.fresh_starts.get("t").cloned().unwrap();
        assert!(kept.contains("User: hello t") && kept.contains("You: I made the page."));
        // Kept on disk, for a message sent after a restart.
        let back = crate::store::Store::load(root.join("state.json"));
        assert!(back.data.fresh_starts.contains_key("t"));
        assert!(back.data.threads[0].session_id.is_none());

        // A plain fresh start drops it.
        reset_session(&app, "t", false).unwrap();
        assert!(app.state::<AppState>().store.lock().unwrap().data.fresh_starts.is_empty());
        assert!(matches!(find(&app, "t").unwrap().items.last(), Some(Item::Notice { text, .. }) if text == FRESH));
        assert!(reset_session(&app, "gone", true).is_err());
        let _ = fs::remove_dir_all(root);
    }
}
