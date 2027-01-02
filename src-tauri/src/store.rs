//! Projects and threads, kept in Ruddy’s folder (`~/.ruddy`): `index.json` holds the projects,
//! the usual teams, the storage rules and each thread's few words for lists, in order; each
//! thread's whole conversation is a file of its own in `threads/`. A change to one thread
//! rewrites that thread's file, and the index only when what it holds changed.
//!
//! Ruddy kept everything in one `state.json` before. Found with no index beside it, that file is
//! split into the new ones once, and kept as `state.json.bak`.

use crate::model::{ApprovalState, GoalState, Item, Project, Status, Thread, ToolState};
use crate::retention::RetentionPolicy;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

#[derive(Default, Serialize, Deserialize)]
pub struct Data {
    #[serde(default)]
    pub projects: Vec<Project>,
    #[serde(default)]
    pub threads: Vec<Thread>,
    /// The usual team: who Ruddy may ask and for what (`team.rs`). None until the user sets one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team: Option<crate::team::Team>,
    /// A project's own usual team, by project id, where it has one. Others use `team`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub project_teams: BTreeMap<String, crate::team::Team>,
    /// When threads are put away, their logs cleaned, and they are deleted (`retention.rs`).
    #[serde(default)]
    pub retention: RetentionPolicy,
    /// What a thread started on a new session of its agent tells the agent of its earlier turns,
    /// by thread id, until its next message goes (`thread_reset_session`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub fresh_starts: BTreeMap<String, String>,
    /// Where Antigravity compacts, by model (its base id, `gemini-4-neon`), where the user picked
    /// it on the Context card. A model not named here compacts where Antigravity says.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub agy_auto_compact: BTreeMap<String, u64>,
    /// Where Grok Build compacts, by model (`grok-4.7`), where the user picked it on the Context
    /// card. A model not named here compacts at Grok's own share of its window.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub grok_auto_compact: BTreeMap<String, u64>,
    /// Where Codex compacts, by model (`gpt-6.3-astra`), where the user picked it on the Context
    /// card. Passed to Codex as `model_auto_compact_token_limit` when a thread is opened.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub codex_auto_compact: BTreeMap<String, u64>,
}

/// A thread as `index.json` lists it: enough for a list, without its conversation.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ThreadMeta {
    pub id: String,
    pub project_id: String,
    pub title: String,
    pub agent: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<String>,
    pub created_at: u64,
    pub last_active_at: u64,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub pinned: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub archived: bool,
}

impl ThreadMeta {
    fn of(thread: &Thread) -> Self {
        Self {
            id: thread.id.clone(),
            project_id: thread.project_id.clone(),
            title: thread.title.clone(),
            agent: thread.agent.clone(),
            parent_id: thread.parent_id.clone(),
            created_at: thread.created_at,
            last_active_at: thread.last_active_at,
            pinned: thread.marks.pinned,
            archived: thread.marks.archived,
        }
    }
}

/// What `index.json` holds.
#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Index {
    version: u32,
    projects: Vec<Project>,
    #[serde(skip_serializing_if = "Option::is_none")]
    team: Option<crate::team::Team>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    project_teams: BTreeMap<String, crate::team::Team>,
    retention: RetentionPolicy,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    fresh_starts: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    agy_auto_compact: BTreeMap<String, u64>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    grok_auto_compact: BTreeMap<String, u64>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    codex_auto_compact: BTreeMap<String, u64>,
    /// Every thread, in the order Ruddy keeps them. Only a thread listed here is read back.
    threads: Vec<ThreadMeta>,
}

const INDEX_VERSION: u32 = 1;

pub struct Store {
    /// The folder the files are kept in.
    dir: PathBuf,
    pub data: Data,
    /// Streamed changes waiting for the next periodic save. The same AppState mutex
    /// protects these IDs and the conversations, including during a save.
    dirty: HashSet<String>,
    /// Shutdown has begun. Keep accepting final chunks until the desktop saves.
    pub(crate) exiting: bool,
    /// The desktop has made its final save. No further writes to this store.
    pub(crate) closing: bool,
    /// A fingerprint of what each thread's file holds, as last written or read: a thread whose
    /// fingerprint has not changed is not written again.
    written: HashMap<String, u64>,
    /// The same, for the index.
    index_written: Option<u64>,
    /// Set when a file Ruddy keeps could not be read at load: the threads in memory may then be
    /// fewer than the files on disk, so nothing on disk may be taken for an orphan.
    damaged: bool,
}

/// What a thread that was at work says once Ruddy opens again: its run ended with Ruddy, not by itself.
pub const CLOSED: &str = "Ruddy was closed while this was running.";

fn fingerprint(bytes: &[u8]) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut hasher);
    hasher.finish()
}

/// Whether a name is one Ruddy would give a thread's file: no folder, no dots.
fn plain(id: &str) -> bool {
    !id.is_empty() && id.len() <= 128 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Writes a file whole or not at all: to a file beside it first, then moved into place.
fn write_atomic(file: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = file.parent() {
        fs::create_dir_all(dir)?;
    }
    let mut tmp = file.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    fs::write(&tmp, bytes)?;
    fs::rename(tmp, file)
}

/// Keeps a file Ruddy could not read beside it, so nothing is lost by the next save.
fn keep_unreadable(file: &Path, err: impl std::fmt::Display) {
    let mut backup = file.as_os_str().to_owned();
    backup.push(".unreadable");
    eprintln!("ruddy: {} is unreadable ({err}); kept as {}", file.display(), Path::new(&backup).display());
    let _ = fs::copy(file, backup);
}

impl Store {
    /// Loads Ruddy's store. `file` names the old single file, `state.json`: the new files are
    /// kept in its folder, and it is read only when no `index.json` is there yet.
    pub fn load(file: PathBuf) -> Self {
        let dir = file.parent().map(Path::to_path_buf).unwrap_or_default();
        let mut store = Self {
            dir,
            data: Data::default(),
            dirty: HashSet::new(),
            exiting: false,
            closing: false,
            written: HashMap::new(),
            index_written: None,
            damaged: false,
        };
        if store.index_file().exists() {
            store.read_split();
        } else if file.exists() {
            store.migrate(&file);
        }
        store.settle();
        store
    }

    /// Whether every file was read at load: false when the index, the old `state.json` or a
    /// thread's file could not be.
    pub fn loaded_cleanly(&self) -> bool {
        !self.damaged
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn index_file(&self) -> PathBuf {
        self.dir.join("index.json")
    }

    pub fn threads_dir(&self) -> PathBuf {
        self.dir.join("threads")
    }

    pub fn thread_file(&self, id: &str) -> Option<PathBuf> {
        plain(id).then(|| self.threads_dir().join(format!("{id}.json")))
    }

    fn read_split(&mut self) {
        let index_file = self.index_file();
        let index: Index = match fs::read(&index_file).map(|bytes| (serde_json::from_slice::<Index>(&bytes), bytes)) {
            Ok((Ok(index), bytes)) => {
                self.index_written = Some(fingerprint(&bytes));
                index
            }
            Ok((Err(err), _)) => {
                keep_unreadable(&index_file, err);
                self.damaged = true;
                Index::default()
            }
            Err(err) => {
                eprintln!("ruddy: {} could not be read ({err})", index_file.display());
                self.damaged = true;
                Index::default()
            }
        };
        let mut threads = Vec::with_capacity(index.threads.len());
        let mut seen = HashSet::new();
        for meta in &index.threads {
            let Some(file) = self.thread_file(&meta.id) else { continue };
            if !seen.insert(meta.id.clone()) {
                continue;
            }
            let Ok(bytes) = fs::read(&file) else {
                // Listed, but its file went first: it was being deleted.
                continue;
            };
            match serde_json::from_slice::<Thread>(&bytes) {
                Ok(thread) if thread.id == meta.id => {
                    self.written.insert(thread.id.clone(), fingerprint(&bytes));
                    threads.push(thread);
                }
                Ok(_) => {
                    keep_unreadable(&file, "it holds another thread");
                    self.damaged = true;
                }
                Err(err) => {
                    keep_unreadable(&file, err);
                    self.damaged = true;
                }
            }
        }
        self.data = Data {
            projects: index.projects,
            threads,
            team: index.team,
            project_teams: index.project_teams,
            retention: index.retention,
            fresh_starts: index.fresh_starts,
            agy_auto_compact: index.agy_auto_compact,
            grok_auto_compact: index.grok_auto_compact,
            codex_auto_compact: index.codex_auto_compact,
        };
    }

    /// Splits the old single file into the index and the threads' own files, and keeps it as
    /// `state.json.bak`. What could not be read stays as it was, as `state.json.unreadable`.
    fn migrate(&mut self, file: &Path) {
        let data: Data = match fs::read(file).map(|bytes| serde_json::from_slice::<Data>(&bytes)) {
            Ok(Ok(data)) => data,
            Ok(Err(err)) => {
                keep_unreadable(file, err);
                self.damaged = true;
                return;
            }
            Err(err) => {
                eprintln!("ruddy: {} could not be read ({err})", file.display());
                self.damaged = true;
                return;
            }
        };
        self.data = data;
        // As it was read: what loading changes is written by the next save.
        let all_written = self.write_all();
        if all_written {
            let mut backup = file.as_os_str().to_owned();
            backup.push(".bak");
            if let Err(err) = fs::rename(file, PathBuf::from(&backup)) {
                eprintln!("ruddy: could not keep {} as {}: {err}", file.display(), Path::new(&backup).display());
            }
        } else {
            // Kept where it is: the next start splits it again.
            let _ = fs::remove_file(self.index_file());
        }
    }

    /// What a restart changes: nothing is at work or waiting any more.
    fn settle(&mut self) {
        let data = &mut self.data;
        for thread in &mut data.threads {
            if matches!(thread.status, Status::Working | Status::Waiting) {
                thread.status = Status::Idle;
                // A checkpoint can include a tool whose process went away with Ruddy.
                for item in &mut thread.items {
                    if let Item::Tool { state: state @ ToolState::Running, .. } = item {
                        *state = ToolState::Error;
                    }
                }
                thread.notice(CLOSED);
            }
            expire_approvals(thread);
            // What an agent left running in the background went with its run.
            thread.background_gone(crate::model::now_ms());
            // ...so nothing still waiting for the agent will be read.
            thread.settle_follow_ups(false);
            // A loop counts down only while Ruddy is open, and a goal needs its agent at work.
            // Both are kept, held, and say why.
            crate::loops::hold(thread, crate::loops::CLOSED);
            if let Some(goal) = thread.goal.as_mut().filter(|goal| goal.state == GoalState::Active) {
                goal.state = GoalState::Paused;
                goal.note = Some("Ruddy was closed while the agent was at work on it.".into());
            }
        }
        // A usual team saved before an agent came to Ruddy never said what that agent is for.
        if let Some(team) = data.team.as_mut() {
            crate::team::add_new_agents(team);
        }
        for team in data.project_teams.values_mut() {
            crate::team::add_new_agents(team);
        }
        // A summary waiting for a thread that is gone waits for nothing.
        let ids: HashSet<&str> = data.threads.iter().map(|t| t.id.as_str()).collect();
        data.fresh_starts.retain(|id, _| ids.contains(id.as_str()));
    }

    /// Writes every thread's file and the index. Whether all of it was written.
    fn write_all(&mut self) -> bool {
        let mut ok = true;
        for at in 0..self.data.threads.len() {
            ok &= self.write_at(at, true);
        }
        ok &= self.write_index(true);
        ok
    }

    /// Queue an in-progress thread once, however many chunks arrive before the next save.
    pub(crate) fn mark_dirty(&mut self, id: &str) {
        if !self.dirty.contains(id) {
            self.dirty.insert(id.to_owned());
        }
    }

    pub(crate) fn flush_dirty(&mut self) {
        if !self.dirty.is_empty() {
            let ids: Vec<_> = self.dirty.iter().cloned().collect();
            self.save_threads(&ids);
        }
    }

    /// Writes what changed: each thread whose file no longer matches it, the removal of the
    /// files of threads that are gone, and the index. Threads first, so the index never lists
    /// a thread before its file is there. Every thread is serialized to see whether it changed:
    /// where the threads changed are known, `save_threads` is the cheaper call.
    pub fn save(&mut self) {
        if self.closing {
            return;
        }
        for at in 0..self.data.threads.len() {
            self.write_at(at, false);
        }
        self.drop_gone();
        self.write_index(false);
    }

    /// Writes one thread's file, if it changed, and the index, if what it lists changed.
    pub fn save_thread(&mut self, id: &str) {
        if self.closing {
            return;
        }
        if let Some(at) = self.data.threads.iter().position(|t| t.id == id) {
            self.write_at(at, false);
        }
        self.write_index(false);
    }

    /// Writes these threads' files, where they changed, and the index. Others are not looked at.
    pub fn save_threads(&mut self, ids: &[String]) {
        if self.closing {
            return;
        }
        let wanted: HashSet<&str> = ids.iter().map(String::as_str).collect();
        let places: Vec<usize> = self.data.threads.iter().enumerate().filter(|(_, t)| wanted.contains(t.id.as_str())).map(|(at, _)| at).collect();
        for at in places {
            self.write_at(at, false);
        }
        self.write_index(false);
    }

    /// Writes the index, if what it holds changed. For a change to the projects, the teams or
    /// the storage rules, which no thread's file holds.
    pub fn save_index(&mut self) {
        if self.closing {
            return;
        }
        self.drop_gone();
        self.write_index(false);
    }

    /// Removes the files of threads no longer in the store.
    fn drop_gone(&mut self) {
        let live: HashSet<&str> = self.data.threads.iter().map(|t| t.id.as_str()).collect();
        self.dirty.retain(|id| live.contains(id.as_str()));
        let gone: Vec<String> = self.written.keys().filter(|id| !live.contains(id.as_str())).cloned().collect();
        for id in gone {
            if let Some(file) = self.thread_file(&id) {
                match fs::remove_file(&file) {
                    Ok(()) => {}
                    Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                    Err(err) => eprintln!("ruddy: could not remove {}: {err}", file.display()),
                }
            }
            self.written.remove(&id);
        }
    }

    /// Writes the thread at `at` in the list, if it changed since it was last written or read.
    fn write_at(&mut self, at: usize, force: bool) -> bool {
        let Some(thread) = self.data.threads.get(at) else {
            return true;
        };
        let id = thread.id.as_str();
        let Some(file) = self.thread_file(id) else {
            return false;
        };
        let bytes = match serde_json::to_vec(thread) {
            Ok(bytes) => bytes,
            Err(err) => {
                eprintln!("ruddy: could not save thread {id}: {err}");
                return false;
            }
        };
        let print = fingerprint(&bytes);
        // All save paths come through here. Leave a failed write dirty for the next tick.
        if !force && self.written.get(id) == Some(&print) {
            self.dirty.remove(id);
            return true;
        }
        let id = id.to_string();
        match write_atomic(&file, &bytes) {
            Ok(()) => {
                self.dirty.remove(&id);
                self.written.insert(id, print);
                true
            }
            Err(err) => {
                eprintln!("ruddy: could not save {}: {err}", file.display());
                false
            }
        }
    }

    fn write_index(&mut self, force: bool) -> bool {
        // The index never lists a thread whose file is not there: one never written is written
        // first. Only those are serialized here.
        let unwritten: Vec<usize> = self.data.threads.iter().enumerate().filter(|(_, t)| !self.written.contains_key(&t.id)).map(|(at, _)| at).collect();
        for at in unwritten {
            self.write_at(at, false);
        }
        let data = &self.data;
        let index = Index {
            version: INDEX_VERSION,
            projects: data.projects.clone(),
            team: data.team.clone(),
            project_teams: data.project_teams.clone(),
            retention: data.retention.clone(),
            fresh_starts: data.fresh_starts.clone(),
            agy_auto_compact: data.agy_auto_compact.clone(),
            grok_auto_compact: data.grok_auto_compact.clone(),
            codex_auto_compact: data.codex_auto_compact.clone(),
            threads: data.threads.iter().filter(|t| plain(&t.id)).map(ThreadMeta::of).collect(),
        };
        let bytes = match serde_json::to_vec_pretty(&index) {
            Ok(bytes) => bytes,
            Err(err) => {
                eprintln!("ruddy: could not save the index: {err}");
                return false;
            }
        };
        let print = fingerprint(&bytes);
        if !force && self.index_written == Some(print) {
            return true;
        }
        let file = self.index_file();
        match write_atomic(&file, &bytes) {
            Ok(()) => {
                self.index_written = Some(print);
                true
            }
            Err(err) => {
                eprintln!("ruddy: could not save {}: {err}", file.display());
                false
            }
        }
    }
}

pub fn expire_approvals(thread: &mut Thread) {
    for item in &mut thread.items {
        if let Item::Approval { state, .. } = item {
            if *state == ApprovalState::Pending {
                *state = ApprovalState::Expired;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ruddy-store-{}", crate::model::new_id()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn thread(id: &str, status: &str, text: &str) -> serde_json::Value {
        serde_json::json!({
            "id": id, "projectId": "p", "title": id, "agent": "claude", "sessionId": format!("s-{id}"),
            "parentId": null, "createdAt": 1, "lastActiveAt": 2, "status": status,
            "items": [{ "kind": "user", "id": format!("m-{id}"), "at": 0, "text": text }]
        })
    }

    fn old_file(dir: &Path) -> PathBuf {
        let state = serde_json::json!({
            "projects": [{ "id": "p", "name": "proj", "path": "/tmp/proj", "addedAt": 0 }],
            "threads": [thread("a", "idle", "hello"), thread("b", "working", "busy one")],
        });
        let file = dir.join("state.json");
        fs::write(&file, serde_json::to_vec_pretty(&state).unwrap()).unwrap();
        file
    }

    #[test]
    fn an_old_state_file_is_split_and_kept_as_a_backup() {
        let dir = root();
        let file = old_file(&dir);
        let store = Store::load(file.clone());
        assert_eq!(store.data.projects.len(), 1);
        let ids: Vec<&str> = store.data.threads.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, ["a", "b"]);
        // The working one was settled as before.
        assert_eq!(store.data.threads[1].status, Status::Idle);
        assert!(!file.exists(), "state.json is moved aside");
        assert!(dir.join("state.json.bak").exists());
        assert!(dir.join("index.json").exists());
        assert!(dir.join("threads/a.json").exists() && dir.join("threads/b.json").exists());
        let index: serde_json::Value = serde_json::from_slice(&fs::read(dir.join("index.json")).unwrap()).unwrap();
        assert_eq!(index["threads"][0]["id"], "a");
        assert!(index["threads"][0].get("items").is_none(), "the index holds no conversation");
        assert_eq!(index["retention"]["autoArchiveDays"], 30);
        assert_eq!(index["retention"]["autoDeleteDays"], serde_json::Value::Null);
        // Read back from the split files, the same.
        let again = Store::load(file.clone());
        let ids: Vec<&str> = again.data.threads.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, ["a", "b"]);
        assert_eq!(again.data.projects[0].id, "p");
        // A state.json that turns up again is passed over once the index is there.
        fs::write(&file, b"{\"threads\":[]}").unwrap();
        assert_eq!(Store::load(file).data.threads.len(), 2);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn antigravity_compaction_picks_are_kept_in_the_index_only_when_there_are_some() {
        let dir = root();
        let file = old_file(&dir);
        let mut store = Store::load(file.clone());
        store.save();
        let index = || serde_json::from_slice::<serde_json::Value>(&fs::read(dir.join("index.json")).unwrap()).unwrap();
        assert!(index().get("agyAutoCompact").is_none(), "none picked, nothing written");
        store.data.agy_auto_compact.insert("gemini-4-neon".into(), 400_000);
        store.save_index();
        assert_eq!(index()["agyAutoCompact"], serde_json::json!({ "gemini-4-neon": 400_000 }));
        let again = Store::load(file.clone());
        assert_eq!(again.data.agy_auto_compact.get("gemini-4-neon"), Some(&400_000));
        drop(again);
        store.data.agy_auto_compact.clear();
        store.save_index();
        assert!(index().get("agyAutoCompact").is_none());
        assert!(Store::load(file).data.agy_auto_compact.is_empty());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn grok_compaction_picks_are_kept_in_the_index_only_when_there_are_some() {
        let dir = root();
        let file = old_file(&dir);
        let mut store = Store::load(file.clone());
        store.save();
        let index = || serde_json::from_slice::<serde_json::Value>(&fs::read(dir.join("index.json")).unwrap()).unwrap();
        assert!(index().get("grokAutoCompact").is_none(), "none picked, nothing written");
        store.data.grok_auto_compact.insert("grok-4.7".into(), 200_000);
        store.save_index();
        assert_eq!(index()["grokAutoCompact"], serde_json::json!({ "grok-4.7": 200_000 }));
        assert_eq!(Store::load(file.clone()).data.grok_auto_compact.get("grok-4.7"), Some(&200_000));
        store.data.grok_auto_compact.clear();
        store.save_index();
        assert!(index().get("grokAutoCompact").is_none());
        assert!(Store::load(file).data.grok_auto_compact.is_empty());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn codex_compaction_picks_are_kept_in_the_index_only_when_there_are_some() {
        let dir = root();
        let file = old_file(&dir);
        let mut store = Store::load(file.clone());
        store.save();
        let index = || serde_json::from_slice::<serde_json::Value>(&fs::read(dir.join("index.json")).unwrap()).unwrap();
        assert!(index().get("codexAutoCompact").is_none(), "none picked, nothing written");
        store.data.codex_auto_compact.insert("gpt-6.3-astra".into(), 200_000);
        store.save_index();
        assert_eq!(index()["codexAutoCompact"], serde_json::json!({ "gpt-6.3-astra": 200_000 }));
        assert!(index().get("agyAutoCompact").is_none(), "each agent's picks apart");
        let again = Store::load(file.clone());
        assert_eq!(again.data.codex_auto_compact.get("gpt-6.3-astra"), Some(&200_000));
        drop(again);
        store.data.codex_auto_compact.clear();
        store.save_index();
        assert!(index().get("codexAutoCompact").is_none());
        assert!(Store::load(file).data.codex_auto_compact.is_empty());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn what_loading_settles_is_written_by_the_next_save_only_once() {
        let dir = root();
        let file = old_file(&dir);
        let mut store = Store::load(file.clone());
        store.save();
        let first = Store::load(file.clone());
        let closed = |s: &Store| s.data.threads[1].items.iter().filter(|i| matches!(i, Item::Notice { text, .. } if text == CLOSED)).count();
        assert_eq!(closed(&first), 1, "the notice was saved");
        assert_eq!(first.data.threads[1].status, Status::Idle);
        drop(first);
        let second = Store::load(file);
        assert_eq!(closed(&second), 1, "and not added again");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn saving_one_thread_writes_only_its_file() {
        let dir = root();
        let file = old_file(&dir);
        let mut store = Store::load(file.clone());
        store.save();
        let a = dir.join("threads/a.json");
        let b = dir.join("threads/b.json");
        let index = dir.join("index.json");
        // Mark the files, to see which are written again.
        let stamp = |p: &Path| fs::metadata(p).unwrap().modified().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        let (a0, b0, i0) = (stamp(&a), stamp(&b), stamp(&index));
        std::thread::sleep(std::time::Duration::from_millis(20));
        store.data.threads[0].items.push(Item::Text { id: "r".into(), at: 3, text: "reply".into(), ask: None });
        store.save_thread("a");
        assert_ne!(stamp(&a), a0, "a is written");
        assert_eq!(stamp(&b), b0, "b is not");
        assert_eq!(stamp(&index), i0, "nothing the index lists changed");
        // A title is in the index.
        store.data.threads[0].title = "renamed".into();
        store.save_thread("a");
        assert_ne!(stamp(&index), i0);
        // save() writes only what changed too.
        let b1 = stamp(&b);
        std::thread::sleep(std::time::Duration::from_millis(20));
        store.save();
        assert_eq!(stamp(&b), b1);
        let back = Store::load(file);
        assert_eq!(back.data.threads[0].title, "renamed");
        assert_eq!(back.data.threads[0].items.len(), 2);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn saving_some_threads_writes_those_and_no_others() {
        let dir = root();
        let file = old_file(&dir);
        let mut store = Store::load(file.clone());
        store.save();
        let stamp = |p: &Path| fs::metadata(p).unwrap().modified().unwrap();
        let (a, b) = (dir.join("threads/a.json"), dir.join("threads/b.json"));
        std::thread::sleep(std::time::Duration::from_millis(20));
        let (a0, b0) = (stamp(&a), stamp(&b));
        std::thread::sleep(std::time::Duration::from_millis(20));
        // Both change, only `a` is named: only `a` is written.
        for thread in &mut store.data.threads {
            thread.items.push(Item::Text { id: "r".into(), at: 3, text: "more".into(), ask: None });
        }
        store.save_threads(&["a".to_string(), "not-there".to_string()]);
        assert_ne!(stamp(&a), a0);
        assert_eq!(stamp(&b), b0);
        // A later full save still finds `b` changed.
        store.save();
        assert_ne!(stamp(&b), b0);
        let back = Store::load(file);
        assert!(back.data.threads.iter().all(|t| t.items.iter().any(|i| matches!(i, Item::Text { text, .. } if text == "more"))));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn dirty_threads_are_batched_and_an_immediate_save_clears_only_its_thread() {
        let dir = root();
        let file = old_file(&dir);
        let mut store = Store::load(file.clone());
        store.save();
        for id in ["a", "b", "a"] {
            let thread = store.data.threads.iter_mut().find(|thread| thread.id == id).unwrap();
            thread.notice("streamed");
            store.mark_dirty(id);
        }
        assert_eq!(store.dirty.len(), 2);
        store.save_thread("b");
        assert_eq!(store.dirty, HashSet::from(["a".to_string()]));
        let count = || {
            let back = Store::load(file.clone());
            back.data.threads.iter().map(|thread| {
                thread.items.iter().filter(|item| matches!(item, Item::Notice { text, .. } if text == "streamed")).count()
            }).collect::<Vec<_>>()
        };
        assert_eq!(count(), [0, 1]);
        store.data.threads[1].notice("streamed");
        store.flush_dirty();
        assert!(store.dirty.is_empty());
        assert_eq!(count(), [2, 1], "only the pending thread was written");
        store.mark_dirty("b");
        store.flush_dirty();
        assert_eq!(count(), [2, 2]);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_failed_checkpoint_retries_even_if_the_agent_has_gone_quiet() {
        let dir = root();
        let file = old_file(&dir);
        let mut store = Store::load(file.clone());
        store.data.threads[0].notice("still here");
        store.mark_dirty("a");
        // Prevent the atomic write, leaving the last good file in place.
        let blocked = dir.join("threads/a.json.tmp");
        fs::create_dir(&blocked).unwrap();
        store.flush_dirty();
        assert!(store.dirty.contains("a"));
        fs::remove_dir(blocked).unwrap();
        store.flush_dirty();
        assert!(store.dirty.is_empty());
        let back = Store::load(file);
        assert!(matches!(back.data.threads[0].items.last(), Some(Item::Notice { text, .. }) if text == "still here"));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn saving_the_index_removes_the_files_of_threads_taken_out() {
        let dir = root();
        let file = old_file(&dir);
        let mut store = Store::load(file.clone());
        store.data.threads.retain(|t| t.id != "b");
        store.save_index();
        assert!(!dir.join("threads/b.json").exists());
        assert!(dir.join("threads/a.json").exists());
        assert_eq!(Store::load(file).data.threads.len(), 1);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn the_index_never_lists_a_thread_without_its_file() {
        let dir = root();
        let file = old_file(&dir);
        let mut store = Store::load(file.clone());
        let mut new: Thread = serde_json::from_value(thread("c", "idle", "new one")).unwrap();
        new.title = "c".into();
        store.data.threads.push(new);
        // Saved through the index alone, as a delete or a project change saves.
        store.save_index();
        assert!(dir.join("threads/c.json").exists());
        let ids: Vec<String> = Store::load(file).data.threads.iter().map(|t| t.id.clone()).collect();
        assert_eq!(ids, ["a", "b", "c"]);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_thread_taken_out_loses_its_file() {
        let dir = root();
        let file = old_file(&dir);
        let mut store = Store::load(file.clone());
        store.data.threads.retain(|t| t.id != "a");
        store.save();
        assert!(!dir.join("threads/a.json").exists());
        assert!(dir.join("threads/b.json").exists());
        let back = Store::load(file);
        assert_eq!(back.data.threads.len(), 1);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_fresh_folder_starts_empty_and_saves_split() {
        let dir = root();
        let file = dir.join("state.json");
        let mut store = Store::load(file.clone());
        assert!(store.data.threads.is_empty());
        store.data.projects.push(Project { id: "p".into(), name: "p".into(), path: "/p".into(), added_at: 0 });
        store.save_index();
        assert!(dir.join("index.json").exists());
        assert!(!file.exists());
        assert_eq!(Store::load(file).data.projects.len(), 1);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn an_unreadable_thread_file_is_kept_aside_and_the_rest_load() {
        let dir = root();
        let file = old_file(&dir);
        drop(Store::load(file.clone()));
        fs::write(dir.join("threads/a.json"), b"{ not json").unwrap();
        let store = Store::load(file);
        let ids: Vec<&str> = store.data.threads.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, ["b"]);
        assert!(dir.join("threads/a.json.unreadable").exists());
        assert!(!store.loaded_cleanly());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn an_unreadable_state_file_is_kept_and_not_moved() {
        let dir = root();
        let file = dir.join("state.json");
        fs::write(&file, b"{ broken").unwrap();
        let store = Store::load(file.clone());
        assert!(store.data.threads.is_empty());
        assert!(file.exists());
        assert!(dir.join("state.json.unreadable").exists());
        assert!(!store.loaded_cleanly());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn an_unreadable_index_is_kept_and_marks_the_load_unclean() {
        let dir = root();
        let file = old_file(&dir);
        drop(Store::load(file.clone()));
        assert!(Store::load(file.clone()).loaded_cleanly());
        fs::write(dir.join("index.json"), b"{ broken").unwrap();
        let store = Store::load(file);
        assert!(store.data.threads.is_empty());
        assert!(!store.loaded_cleanly());
        assert!(dir.join("index.json.unreadable").exists());
        assert!(dir.join("threads/a.json").exists() && dir.join("threads/b.json").exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_clean_load_and_a_fresh_folder_are_clean() {
        let dir = root();
        assert!(Store::load(dir.join("state.json")).loaded_cleanly());
        let file = old_file(&dir);
        assert!(Store::load(file.clone()).loaded_cleanly(), "migrated");
        assert!(Store::load(file).loaded_cleanly(), "read split");
        let _ = fs::remove_dir_all(dir);
    }
}
