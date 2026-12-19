//! Review follows the open project's folder. A file saved there by anyone (an agent, an
//! editor, an export, Finder) tells the page, which reads the review again; before, Review
//! only looked again on a thread's events or when the window came back to the front.

use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use std::path::{Component, Path};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};

/// The event the page listens for; its payload is the project's id.
pub const EVENT: &str = "ruddy:files";

/// After a change, this long without another before the page is told (an export writes a
/// file in many pieces) ...
const SETTLE: Duration = Duration::from_millis(400);
/// ... but no longer than this while changes keep coming, so a long render still shows.
const AT_MOST: Duration = Duration::from_millis(1500);

/// The folder watched: one, the open project's.
static WATCHING: Mutex<Option<(String, RecommendedWatcher)>> = Mutex::new(None);

/// Folders whose changes never alter what Review shows: git's own files (except where a
/// commit or a branch switch lands) and build output that git ignores.
const QUIET: [&str; 5] = ["node_modules", "target", "__pycache__", ".venv", "venv"];

/// Whether a change to this path (relative to the project) can alter the review.
pub fn matters(relative: &Path) -> bool {
    let parts: Vec<&str> = relative
        .components()
        .filter_map(|c| match c {
            Component::Normal(name) => name.to_str(),
            _ => None,
        })
        .collect();
    let Some(first) = parts.first() else { return false };
    if *first == ".git" {
        // HEAD, refs/ and packed-refs move on a commit, a checkout or a reset. The index is
        // left out: `git diff` itself rewrites it, which would tell the page again and again.
        return matches!(parts.get(1), Some(&"HEAD") | Some(&"refs") | Some(&"packed-refs"));
    }
    if parts.last() == Some(&".DS_Store") {
        return false;
    }
    !parts.iter().any(|part| QUIET.contains(part))
}

fn relevant(root: &Path, event: &Event) -> bool {
    if matches!(event.kind, EventKind::Access(_)) {
        return false;
    }
    // A rescan request (events were dropped) has no paths: take it as a change.
    event.paths.is_empty()
        || event.paths.iter().any(|path| path.strip_prefix(root).map_or(true, matters))
}

/// Watches `dir` for the project `project_id`, in place of whatever was watched; `None`
/// stops watching. Watching the same folder again keeps the watcher it has.
pub fn watch(app: &AppHandle, project_id: Option<String>, dir: Option<String>) -> Result<(), String> {
    let mut watching = WATCHING.lock().unwrap();
    let (Some(id), Some(dir)) = (project_id, dir) else {
        *watching = None;
        return Ok(());
    };
    let key = format!("{id}\n{dir}");
    if watching.as_ref().is_some_and(|(known, _)| *known == key) {
        return Ok(());
    }
    // The old watcher goes first; its thread ends when its sender is dropped with it.
    *watching = None;
    // FSEvents reports real paths (/private/var for /var), so compare against the real one.
    let root = dunce::canonicalize(&dir).unwrap_or_else(|_| dir.clone().into());
    let (send, receive) = mpsc::channel::<notify::Result<Event>>();
    let mut watcher = notify::recommended_watcher(send).map_err(|e| e.to_string())?;
    watcher.watch(Path::new(&dir), RecursiveMode::Recursive).map_err(|e| e.to_string())?;
    let app = app.clone();
    std::thread::spawn(move || {
        let wanted = |got: &notify::Result<Event>| match got {
            Ok(event) => relevant(&root, event),
            Err(_) => true,
        };
        // Wait for a change that matters, then for the burst it belongs to to end.
        while let Ok(got) = receive.recv() {
            if !wanted(&got) {
                continue;
            }
            let began = Instant::now();
            loop {
                let left = AT_MOST.saturating_sub(began.elapsed());
                if left.is_zero() {
                    break;
                }
                match receive.recv_timeout(SETTLE.min(left)) {
                    Ok(_) => continue,
                    Err(RecvTimeoutError::Timeout) => break,
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            }
            let _ = app.emit(EVENT, &id);
        }
    });
    *watching = Some((key, watcher));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_changes_review_can_show_count() {
        assert!(matters(Path::new("media/song.mp3")));
        assert!(matters(Path::new("clip.mp4")));
        assert!(matters(Path::new(".github/workflows/release.yml")));
        assert!(matters(Path::new(".git/HEAD")));
        assert!(matters(Path::new(".git/refs/heads/main")));
        assert!(!matters(Path::new(".git/index")));
        assert!(!matters(Path::new(".git/objects/ab/cdef")));
        assert!(!matters(Path::new("node_modules/vite/index.js")));
        assert!(!matters(Path::new("src-tauri/target/debug/ruddy")));
        assert!(!matters(Path::new("media/.DS_Store")));
        assert!(!matters(Path::new("")));
    }

    #[test]
    fn a_saved_file_is_seen() {
        let dir = std::env::temp_dir().join(format!("ruddy-watch-{}", std::process::id()));
        let _ = fs_reset(&dir);
        let root = dunce::canonicalize(&dir).unwrap();
        let (send, receive) = mpsc::channel::<notify::Result<Event>>();
        let mut watcher = notify::recommended_watcher(send).unwrap();
        watcher.watch(&dir, RecursiveMode::Recursive).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        std::fs::write(dir.join("song.mp3"), [1u8, 2, 3]).unwrap();
        let until = Instant::now() + Duration::from_secs(5);
        let mut seen = false;
        while Instant::now() < until && !seen {
            if let Ok(Ok(event)) = receive.recv_timeout(Duration::from_millis(200)) {
                seen = relevant(&root, &event);
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
        assert!(seen, "saving a song in the folder was not seen");
    }

    fn fs_reset(dir: &Path) -> std::io::Result<()> {
        let _ = std::fs::remove_dir_all(dir);
        std::fs::create_dir_all(dir)
    }
}
