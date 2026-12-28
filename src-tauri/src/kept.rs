//! What the window keeps between runs, as files in Ruddy's folder (`~/.ruddy`): `window.json`,
//! what it would otherwise keep in its own storage, `kinds.json`, the kinds of work you kept, and
//! `models.json`, what each agent listed last, so the pickers are there before it lists them again.
//! Ruddy reads none of them: it keeps them for the window, as the window wrote them.

use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};

/// The files the window may keep, and nothing else.
const NAMES: [&str; 3] = ["window", "kinds", "models"];

fn file(dir: &Path, name: &str) -> Result<PathBuf, String> {
    if NAMES.contains(&name) {
        Ok(dir.join(format!("{name}.json")))
    } else {
        Err(format!("Ruddy keeps no file called {name}"))
    }
}

/// Each kept file, by name; one that is missing or unreadable is null.
fn load_in(dir: &Path) -> serde_json::Map<String, Value> {
    NAMES
        .iter()
        .map(|name| {
            let value = fs::read(dir.join(format!("{name}.json"))).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok());
            (name.to_string(), value.unwrap_or(Value::Null))
        })
        .collect()
}

/// Writes the whole file anew, through a file beside it, so a crash leaves the old one whole.
fn save_in(dir: &Path, name: &str, value: &Value) -> Result<(), String> {
    let path = file(dir, name)?;
    let write = || -> std::io::Result<()> {
        fs::create_dir_all(dir)?;
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, serde_json::to_vec_pretty(value)?)?;
        fs::rename(&tmp, &path)
    };
    write().map_err(|err| format!("Could not keep {}: {err}", path.display()))
}

#[tauri::command]
pub fn kept_load() -> serde_json::Map<String, Value> {
    load_in(&crate::home())
}

#[tauri::command]
pub fn kept_save(name: String, value: Value) -> Result<(), String> {
    save_in(&crate::home(), &name, &value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_what_the_window_wrote_and_only_its_own_files() {
        let dir = std::env::temp_dir().join(format!("ruddy-kept-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        assert_eq!(load_in(&dir)["kinds"], Value::Null);
        save_in(&dir, "kinds", &serde_json::json!({ "own": [{ "name": "Movie2" }] })).unwrap();
        save_in(&dir, "window", &serde_json::json!({ "ruddy:theme": "dark" })).unwrap();
        let kept = load_in(&dir);
        assert_eq!(kept["kinds"]["own"][0]["name"], "Movie2");
        assert_eq!(kept["window"]["ruddy:theme"], "dark");
        assert!(save_in(&dir, "../state", &Value::Null).is_err());
        assert!(!dir.join("state.json").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_models_listed_last_are_replaced_whole_and_a_torn_file_reads_as_none() {
        let dir = std::env::temp_dir().join(format!("ruddy-kept-models-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        assert_eq!(load_in(&dir)["models"], Value::Null);
        let listed = |agents: Value| serde_json::json!({ "v": 1, "agents": agents });
        let first = listed(serde_json::json!({
            "claude": { "options": { "models": [{ "value": "opus" }] }, "command": "~/.local/bin/claude", "savedAt": 1 },
            "codex": { "options": { "models": [{ "value": null }] }, "command": null, "savedAt": 2 },
        }));
        save_in(&dir, "models", &first).unwrap();
        assert_eq!(load_in(&dir)["models"], first);
        // An agent signed out of is gone from it, and nothing is left of how it was written.
        let second = listed(serde_json::json!({ "claude": first["agents"]["claude"] }));
        save_in(&dir, "models", &second).unwrap();
        assert_eq!(load_in(&dir)["models"], second);
        let files: Vec<_> = fs::read_dir(&dir).unwrap().map(|file| file.unwrap().file_name()).collect();
        assert_eq!(files, ["models.json"]);
        // A crash while the next one is written leaves this one whole.
        fs::write(dir.join("models.json.tmp"), "{ \"v\": 1, \"age").unwrap();
        assert_eq!(load_in(&dir)["models"], second);
        fs::write(dir.join("models.json"), "{ \"v\": 1, \"age").unwrap();
        assert_eq!(load_in(&dir)["models"], Value::Null);
        let _ = fs::remove_dir_all(&dir);
    }
}
