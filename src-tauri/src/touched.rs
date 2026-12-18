//! Which thread changed which file. Threads share one project folder, so the commit card
//! needs to know which of the changed files are the open thread's.
//!
//! When a turn starts, Ruddy notes every changed file's size and time. When it ends, it
//! notes them again: a file that changed in between is the thread's, as it stands then.
//! A file is still the thread's while it stays as the thread left it; once anything else
//! changes it, it is no longer. Threads at work at the same time in one folder both get the
//! files that changed while they ran: Ruddy cannot tell them apart.

use crate::git;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::UNIX_EPOCH;

/// A file as it stands: its size and when it last changed, or "gone".
type Sig = String;
/// The changed files of a folder, by path from the folder.
type Snapshot = HashMap<String, Sig>;

struct Begun {
    serial: u64,
    cwd: String,
    /// None until the snapshot taken off the caller's thread is in.
    before: Option<Snapshot>,
}

static BEGUN: Mutex<BTreeMap<String, Begun>> = Mutex::new(BTreeMap::new());
static SERIAL: Mutex<u64> = Mutex::new(0);
/// What each thread left, by thread and path. Loaded from `touched.json` on first use.
static LEFT: Mutex<Option<Left>> = Mutex::new(None);

#[derive(Default, Serialize, Deserialize)]
struct Left {
    #[serde(default)]
    threads: BTreeMap<String, BTreeMap<String, Sig>>,
}

fn file() -> PathBuf {
    crate::home().join("touched.json")
}

fn with_left<T>(change: impl FnOnce(&mut Left) -> T) -> T {
    let mut left = LEFT.lock().unwrap();
    let left = left.get_or_insert_with(|| {
        std::fs::read(file()).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default()
    });
    change(left)
}

fn save(left: &Left) {
    let path = file();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(bytes) = serde_json::to_vec(left) {
        let _ = std::fs::write(path, bytes);
    }
}

pub fn sig(dir: &Path, path: &str) -> Sig {
    match std::fs::symlink_metadata(dir.join(path)) {
        Ok(meta) => {
            let at = meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos());
            format!("{}:{at}", meta.len())
        }
        Err(_) => "gone".into(),
    }
}

fn snapshot(cwd: &str) -> Option<Snapshot> {
    let dir = Path::new(cwd);
    let paths = git::changed_paths(cwd)?;
    Some(paths.into_iter().map(|path| (sig(dir, &path), path)).map(|(sig, path)| (path, sig)).collect())
}

/// A turn starts in `cwd`. The snapshot is taken on a thread of its own, as git may take a while.
pub fn begin(thread_id: &str, cwd: &str) {
    let serial = {
        let mut serial = SERIAL.lock().unwrap();
        *serial += 1;
        *serial
    };
    // Turns only start from idle, so a note still here is from a turn whose end was missed:
    // the new one takes its place, or every later turn would claim what changed since.
    BEGUN.lock().unwrap().insert(thread_id.to_string(), Begun { serial, cwd: cwd.to_string(), before: None });
    let (thread_id, cwd) = (thread_id.to_string(), cwd.to_string());
    std::thread::spawn(move || {
        let before = snapshot(&cwd).unwrap_or_default();
        if let Some(begun) = BEGUN.lock().unwrap().get_mut(&thread_id).filter(|b| b.serial == serial) {
            begun.before = Some(before);
        }
    });
}

/// The turn is over: what changed since it began is the thread's.
pub fn end(thread_id: &str) {
    let Some(begun) = BEGUN.lock().unwrap().remove(thread_id) else {
        return;
    };
    // Over before the first note was in: nothing to compare with.
    let Some(before) = begun.before else {
        return;
    };
    let thread_id = thread_id.to_string();
    std::thread::spawn(move || {
        let Some(now) = snapshot(&begun.cwd) else {
            return;
        };
        with_left(|left| {
            let mine = left.threads.entry(thread_id).or_default();
            // What is no longer changed, or changed since, is no longer worth keeping.
            mine.retain(|path, sig| now.get(path) == Some(sig));
            for (path, sig) in &now {
                if before.get(path) != Some(sig) {
                    mine.insert(path.clone(), sig.clone());
                }
            }
            left.threads.retain(|_, paths| !paths.is_empty());
            save(left);
        });
    });
}

/// A thread was deleted: it owns nothing any more.
pub fn forget(thread_id: &str) {
    BEGUN.lock().unwrap().remove(thread_id);
    with_left(|left| {
        if left.threads.remove(thread_id).is_some() {
            save(left);
        }
    });
}

/// For each of `paths` in `dir`, the threads among `threads` that changed it: those that left
/// it as it is now, and those at work now that changed it since their turn began.
pub fn owners(dir: &str, paths: &[&str], threads: &[&str]) -> BTreeMap<String, Vec<String>> {
    let root = Path::new(dir);
    let now: HashMap<&str, Sig> = paths.iter().map(|path| (*path, sig(root, path))).collect();
    let mut owners: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut own = |path: &str, thread: &str| {
        let list = owners.entry(path.to_string()).or_default();
        if !list.iter().any(|t| t == thread) {
            list.push(thread.to_string());
        }
    };
    with_left(|left| {
        for thread in threads {
            let Some(mine) = left.threads.get(*thread) else { continue };
            for (path, sig) in &now {
                if mine.get(*path) == Some(sig) {
                    own(path, thread);
                }
            }
        }
    });
    let begun = BEGUN.lock().unwrap();
    for thread in threads {
        let Some(before) = begun.get(*thread).filter(|b| b.cwd == dir).and_then(|b| b.before.as_ref()) else { continue };
        for (path, sig) in &now {
            if before.get(*path) != Some(sig) {
                own(path, thread);
            }
        }
    }
    owners
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;
    use std::time::{Duration, Instant};

    fn repo() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ruddy-touched-{}-{}", std::process::id(), crate::model::new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let git = |args: &[&str]| assert!(Command::new("git").args(args).current_dir(&dir).output().unwrap().status.success());
        git(&["init", "-q"]);
        git(&["config", "user.email", "t@example.com"]);
        git(&["config", "user.name", "T"]);
        std::fs::write(dir.join("a.txt"), "a\n").unwrap();
        std::fs::write(dir.join("b.txt"), "b\n").unwrap();
        git(&["add", "."]);
        git(&["commit", "-qm", "first"]);
        dir
    }

    fn settle(thread: &str) {
        let until = Instant::now() + Duration::from_secs(10);
        while BEGUN.lock().unwrap().get(thread).is_some_and(|b| b.before.is_none()) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn owned(dir: &str, thread: &str) -> Vec<String> {
        let until = Instant::now() + Duration::from_secs(10);
        loop {
            let paths = git::changed_paths(dir).unwrap();
            let refs: Vec<&str> = paths.iter().map(String::as_str).collect();
            let found: Vec<String> = owners(dir, &refs, &[thread]).into_iter().map(|(path, _)| path).collect();
            if !found.is_empty() || Instant::now() > until {
                return found;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn a_turn_owns_what_it_changed_and_not_what_was_changed_before() {
        let dir = repo();
        let cwd = dir.to_str().unwrap();
        // Changed before the turn: not the thread's.
        std::fs::write(dir.join("a.txt"), "before\n").unwrap();
        let thread = format!("t-{}", crate::model::new_id());
        begin(&thread, cwd);
        settle(&thread);
        std::fs::write(dir.join("b.txt"), "mine\n").unwrap();
        std::fs::write(dir.join("new.txt"), "new\n").unwrap();
        // While it works, what it changed is already its own.
        let mut working = owners(cwd, &["a.txt", "b.txt", "new.txt"], &[thread.as_str()]).into_keys().collect::<Vec<_>>();
        working.sort();
        assert_eq!(working, ["b.txt", "new.txt"]);
        end(&thread);
        let mut after = owned(cwd, &thread);
        after.sort();
        assert_eq!(after, ["b.txt", "new.txt"]);
        // Changed again by someone else: no longer the thread's.
        std::thread::sleep(Duration::from_millis(20));
        std::fs::write(dir.join("b.txt"), "someone else's\n").unwrap();
        assert_eq!(owners(cwd, &["b.txt"], &[thread.as_str()]).len(), 0);
        forget(&thread);
        let _ = std::fs::remove_dir_all(dir);
    }
}
