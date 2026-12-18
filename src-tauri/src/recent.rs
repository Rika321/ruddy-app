//! Folders the user has run Claude Code in, newest first, for the start screen's folder chip.
//! Claude Code lists them in `.claude.json` (`projects`, keyed by path) and keeps a session
//! folder for each under `projects/`, named after the path; when that folder last changed is
//! when the user last worked there.

use serde::Serialize;
use std::path::{Path, PathBuf};

#[derive(Serialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Folder {
    pub path: String,
    pub name: String,
    /// When Claude Code last ran there, in ms. 0 when it is not known.
    pub at: u64,
}

/// Claude Code's own folder and its settings file: `$CLAUDE_CONFIG_DIR` where set, else `~/.claude` and `~/.claude.json`.
fn claude_places() -> Option<(PathBuf, PathBuf)> {
    if let Some(dir) = std::env::var_os("CLAUDE_CONFIG_DIR").filter(|d| !d.is_empty()) {
        let dir = PathBuf::from(dir);
        return Some((dir.join(".claude.json"), dir));
    }
    let home = PathBuf::from(crate::sys::home_var()?);
    Some((home.join(".claude.json"), home.join(".claude")))
}

/// How Claude Code names a path's session folder: every character but a letter or digit becomes `-`.
fn session_dir_name(path: &str) -> String {
    path.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect()
}

fn modified_ms(path: &Path) -> u64 {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_millis() as u64)
}

/// Up to `limit` folders from `config` (Claude Code's settings file), newest first. The home
/// folder, folders inside hidden ones (worktrees, caches) and folders that are gone are left out.
pub fn from_config(config: &Path, sessions: &Path, home: Option<&Path>, limit: usize) -> Vec<Folder> {
    let Ok(text) = std::fs::read_to_string(config) else { return Vec::new() };
    let Ok(json) = serde_json::from_str::<serde_json::Value>(&text) else { return Vec::new() };
    let Some(projects) = json.get("projects").and_then(|p| p.as_object()) else { return Vec::new() };
    let mut found: Vec<Folder> = projects
        .keys()
        .filter_map(|key| {
            let path = Path::new(key);
            if !path.is_absolute() || path.parent().is_none() || home == Some(path) {
                return None;
            }
            let hidden = path.components().any(|c| c.as_os_str().to_string_lossy().starts_with('.'));
            if hidden || !path.is_dir() {
                return None;
            }
            let name = path.file_name()?.to_string_lossy().into_owned();
            let at = modified_ms(&sessions.join(session_dir_name(key)));
            Some(Folder { path: key.clone(), name, at })
        })
        .collect();
    found.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| a.name.cmp(&b.name)));
    found.truncate(limit);
    found
}

#[tauri::command(async)]
pub fn recent_folders() -> Vec<Folder> {
    let Some((config, dir)) = claude_places() else { return Vec::new() };
    let home = crate::sys::home_var().map(PathBuf::from);
    from_config(&config, &dir.join("projects"), home.as_deref(), 8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_session_folders_as_claude_code_does() {
        assert_eq!(session_dir_name("/Users/me/my.app_x"), "-Users-me-my-app-x");
    }

    #[test]
    fn lists_real_folders_newest_first() {
        let root = std::env::temp_dir().join(format!("ruddy-recent-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (old, new, hidden) = (root.join("old"), root.join("new"), root.join(".codex").join("wt"));
        for dir in [&old, &new, &hidden] {
            std::fs::create_dir_all(dir).unwrap();
        }
        let sessions = root.join("sessions");
        let key = |p: &PathBuf| p.to_string_lossy().into_owned();
        std::fs::create_dir_all(sessions.join(session_dir_name(&key(&old)))).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::create_dir_all(sessions.join(session_dir_name(&key(&new)))).unwrap();
        let config = root.join("claude.json");
        let gone = key(&root.join("gone"));
        let body = serde_json::json!({ "projects": { key(&old): {}, key(&new): {}, key(&hidden): {}, gone: {}, key(&root): {} } });
        std::fs::write(&config, body.to_string()).unwrap();

        let names: Vec<_> = from_config(&config, &sessions, Some(&root), 8).into_iter().map(|f| f.name).collect();
        assert_eq!(names, ["new", "old"]);
        std::fs::remove_dir_all(&root).unwrap();
    }
}
