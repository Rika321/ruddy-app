//! What is typed in a box and not sent yet: each thread's box, and each project's
//! new thread, keeps its words and cards here, so they are still there after
//! switching threads or quitting Ruddy (candidate B of the drafts mocks).
//!
//! One file per place in `drafts/` beside `attachments/`: `<place>.json` holds the
//! words, `<place>.cards.json` the cards (pastes, pictures, files), written only
//! when the cards change, as the words change at every pause in typing.
//! A place is `thread:<thread id>` or `new:<project id>`.

use crate::model::Attachment;
use crate::store::Data;
use crate::AppState;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

/// More words than anyone types: a paste this long becomes a card.
const MAX_TEXT_BYTES: usize = 2 * 1024 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Draft {
    pub key: String,
    pub text: String,
    #[serde(default)]
    pub attachments: Vec<Attachment>,
    /// When it was last changed, in milliseconds.
    #[serde(default)]
    pub at: u64,
}

/// The words of a draft as they sit on disk; the cards have their own file.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Words {
    key: String,
    text: String,
    #[serde(default)]
    at: u64,
}

/// Where drafts are kept: beside the attachments of sent messages.
pub fn dir(state: &AppState) -> PathBuf {
    state.attachments.with_file_name("drafts")
}

/// The file name a place goes by, or `None` for a key that is not one.
fn stem(key: &str) -> Option<String> {
    let (kind, id) = key.split_once(':')?;
    let fine = !id.is_empty() && id.len() <= 100 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    (fine && (kind == "thread" || kind == "new")).then(|| format!("{kind}-{id}"))
}

/// Whether a place is still there: its thread, or its project.
pub fn alive(key: &str, data: &Data) -> bool {
    match key.split_once(':') {
        Some(("thread", id)) => data.threads.iter().any(|t| t.id == id),
        Some(("new", id)) => data.projects.iter().any(|p| p.id == id),
        _ => false,
    }
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Writes a file whole or not at all.
fn write(file: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = file.with_extension("tmp");
    fs::write(&tmp, bytes)?;
    fs::rename(tmp, file)
}

/// Keeps a place's words, and its cards when they are given. Nothing typed and
/// no cards lets the draft go.
pub fn save(dir: &Path, key: &str, text: &str, attachments: Option<&[Attachment]>) -> Result<(), String> {
    let stem = stem(key).ok_or("Not a place a draft can be kept.")?;
    if text.len() > MAX_TEXT_BYTES {
        return Err("The draft is too long to keep.".into());
    }
    let cards_file = dir.join(format!("{stem}.cards.json"));
    let has_cards = match attachments {
        Some(cards) => !cards.is_empty(),
        None => cards_file.exists(),
    };
    if text.trim().is_empty() && !has_cards {
        forget(dir, key);
        return Ok(());
    }
    let keep = || -> std::io::Result<()> {
        fs::create_dir_all(dir)?;
        match attachments {
            Some([]) => {
                let _ = fs::remove_file(&cards_file);
            }
            Some(cards) => write(&cards_file, &serde_json::to_vec(cards)?)?,
            None => {}
        }
        let words = Words { key: key.to_string(), text: text.to_string(), at: now() };
        write(&dir.join(format!("{stem}.json")), &serde_json::to_vec(&words)?)
    };
    keep().map_err(|err| format!("Could not keep the draft: {err}"))
}

/// Lets a place's draft go.
pub fn forget(dir: &Path, key: &str) {
    if let Some(stem) = stem(key) {
        let _ = fs::remove_file(dir.join(format!("{stem}.json")));
        let _ = fs::remove_file(dir.join(format!("{stem}.cards.json")));
    }
}

/// Every draft kept, with its cards. Those whose thread or project is gone are let go.
pub fn load(dir: &Path, alive: impl Fn(&str) -> bool) -> Vec<Draft> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut drafts = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !name.ends_with(".json") || name.ends_with(".cards.json") {
            // A card file whose words are gone, or a write cut short, goes with the place it belonged to.
            if name.ends_with(".tmp") {
                let _ = fs::remove_file(&path);
            }
            continue;
        }
        let Some(words) = fs::read(&path).ok().and_then(|bytes| serde_json::from_slice::<Words>(&bytes).ok()) else {
            continue;
        };
        let Some(stem) = stem(&words.key) else {
            continue;
        };
        // A file renamed by hand, or one that names another place than its own, is left alone.
        if name != format!("{stem}.json") {
            continue;
        }
        if !alive(&words.key) {
            forget(dir, &words.key);
            continue;
        }
        let attachments = fs::read(dir.join(format!("{stem}.cards.json")))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        drafts.push(Draft { key: words.key, text: words.text, attachments, at: words.at });
    }
    // Cards left behind by a place whose words were let go.
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if let Some(stem) = name.strip_suffix(".cards.json") {
                if !dir.join(format!("{stem}.json")).exists() {
                    let _ = fs::remove_file(&path);
                }
            }
        }
    }
    drafts.sort_by(|a, b| b.at.cmp(&a.at));
    drafts
}

#[tauri::command]
pub fn drafts_load(state: tauri::State<AppState>) -> Vec<Draft> {
    let store = state.store.lock().unwrap();
    load(&dir(&state), |key| alive(key, &store.data))
}

/// `attachments` is left out when only the words changed.
#[tauri::command]
pub fn draft_save(state: tauri::State<AppState>, key: String, text: String, attachments: Option<Vec<Attachment>>) -> Result<(), String> {
    save(&dir(&state), &key, &text, attachments.as_deref())
}

#[tauri::command]
pub fn draft_clear(state: tauri::State<AppState>, key: String) {
    forget(&dir(&state), &key);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::AttachmentKind;

    fn temp() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ruddy-drafts-{}", crate::model::new_id()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn picture() -> Attachment {
        Attachment {
            kind: AttachmentKind::Image,
            name: "shot.png".into(),
            media_type: "image/png".into(),
            data: "iVBORw0KGgo=".into(),
            detail: String::new(),
            thumb: None,
        }
    }

    /// Only thread `t1` and project `p1` are still there.
    fn here(key: &str) -> bool {
        key == "thread:t1" || key == "new:p1"
    }

    #[test]
    fn keys_are_places() {
        assert_eq!(stem("thread:2b1f-aa_9").as_deref(), Some("thread-2b1f-aa_9"));
        assert_eq!(stem("new:abc").as_deref(), Some("new-abc"));
        assert_eq!(stem("new:"), None);
        assert_eq!(stem("new:../x"), None);
        assert_eq!(stem("thread:a/b"), None);
        assert_eq!(stem("other:abc"), None);
        assert_eq!(stem("abc"), None);
    }

    #[test]
    fn words_and_cards_come_back() {
        let dir = temp();
        save(&dir, "thread:t1", "fix the login", Some(&[picture()])).unwrap();
        save(&dir, "new:p1", "a new idea", None).unwrap();
        // Only the words change: the cards stay as they were.
        save(&dir, "thread:t1", "fix the login page", None).unwrap();
        let drafts = load(&dir, here);
        assert_eq!(drafts.len(), 2);
        let thread = drafts.iter().find(|d| d.key == "thread:t1").unwrap();
        assert_eq!(thread.text, "fix the login page");
        assert_eq!(thread.attachments.len(), 1);
        assert_eq!(thread.attachments[0].name, "shot.png");
        let new = drafts.iter().find(|d| d.key == "new:p1").unwrap();
        assert!(new.attachments.is_empty());
        // Cards taken off: their file goes.
        save(&dir, "thread:t1", "fix the login page", Some(&[])).unwrap();
        assert!(!dir.join("thread-t1.cards.json").exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_card_alone_is_a_draft_and_nothing_lets_it_go() {
        let dir = temp();
        save(&dir, "new:p1", "", Some(&[picture()])).unwrap();
        assert_eq!(load(&dir, here).len(), 1);
        // Words cleared, cards unchanged: still a draft.
        save(&dir, "new:p1", "  ", None).unwrap();
        assert_eq!(load(&dir, here).len(), 1);
        save(&dir, "new:p1", "  ", Some(&[])).unwrap();
        assert!(load(&dir, here).is_empty());
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn gone_places_are_let_go() {
        let dir = temp();
        save(&dir, "thread:t1", "kept", None).unwrap();
        save(&dir, "thread:gone", "lost", Some(&[picture()])).unwrap();
        save(&dir, "new:gone", "lost", None).unwrap();
        fs::write(dir.join("new-x.cards.json"), b"[]").unwrap();
        fs::write(dir.join("thread-t1.tmp"), b"half").unwrap();
        let drafts = load(&dir, here);
        assert_eq!(drafts.iter().map(|d| d.key.as_str()).collect::<Vec<_>>(), ["thread:t1"]);
        let mut left: Vec<String> = fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        left.sort();
        assert_eq!(left, ["thread-t1.json"]);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn forget_and_bad_keys() {
        let dir = temp();
        save(&dir, "thread:t1", "x", Some(&[picture()])).unwrap();
        forget(&dir, "thread:t1");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
        assert!(save(&dir, "thread:../../etc", "x", None).is_err());
        assert!(save(&dir, "new:p1", &"x".repeat(MAX_TEXT_BYTES + 1), None).is_err());
        let _ = fs::remove_dir_all(dir);
    }
}
