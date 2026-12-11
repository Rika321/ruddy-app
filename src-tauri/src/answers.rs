//! One-click answers under a reply that ends on a question, as Claude's own app draws them.
//!
//! When an agent's last reply asks the user something on its last line, a small model reads
//! the end of that reply and gives the few answers the user is most likely to send ("Mock A",
//! "Mock both"). The window draws them as buttons; a click sends the words as the user's
//! message. Each reply is asked about once: its answers are kept in `answers.json`.

use crate::assemble::{json_in, run};
use crate::model::Item;
use crate::{agents, AppState};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use tauri::{AppHandle, Manager, Runtime};

/// The most buttons, and the longest an answer may be, in characters.
const MOST: usize = 4;
const LONGEST: usize = 40;
/// How much of the reply's end the model reads, in characters.
const TAIL: usize = 2500;
/// How many replies' answers are kept.
const KEEP: usize = 1000;

const RULES: &str = "You suggest one-click answers in a chat app. You get the end of a coding agent's reply to its user.\n\
If the reply's last line asks the user something they can answer in a few words (a choice between options it named, yes or no, a go-ahead), \
give the answers the user is most likely to send, most likely first: 2 to 4 of them, each at most 5 words, \
written as the user would type them to the agent, in the reply's language, using the reply's own names for the options. \
If the last line asks for details only the user knows, or asks nothing, give none.\n\
Answer with one JSON object: {\"answers\": [\"...\"]}.";

fn shape() -> Value {
    json!({
        "type": "object",
        "properties": { "answers": { "type": "array", "items": { "type": "string" }, "maxItems": MOST } },
        "required": ["answers"],
        "additionalProperties": false,
    })
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Kept {
    /// The reply's text item id, and its answers. Oldest first.
    replies: Vec<(String, Vec<String>)>,
}

static KEPT: Mutex<Option<Kept>> = Mutex::new(None);

fn kept_file<R: Runtime>(app: &AppHandle<R>) -> Option<PathBuf> {
    Some(app.path().app_data_dir().ok()?.join("answers.json"))
}

fn read_kept(file: Option<&Path>) -> Kept {
    file.and_then(|file| fs::read(file).ok()).and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default()
}

fn kept<R: Runtime>(app: &AppHandle<R>, item_id: &str) -> Option<Vec<String>> {
    let mut kept = KEPT.lock().unwrap();
    let kept = kept.get_or_insert_with(|| read_kept(kept_file(app).as_deref()));
    kept.replies.iter().find(|(id, _)| id == item_id).map(|(_, answers)| answers.clone())
}

fn keep<R: Runtime>(app: &AppHandle<R>, item_id: &str, answers: &[String]) {
    let file = kept_file(app);
    let mut kept = KEPT.lock().unwrap();
    let kept = kept.get_or_insert_with(|| read_kept(file.as_deref()));
    kept.replies.retain(|(id, _)| id != item_id);
    kept.replies.push((item_id.to_string(), answers.to_vec()));
    let over = kept.replies.len().saturating_sub(KEEP);
    kept.replies.drain(..over);
    if let Some(file) = file {
        if let Ok(bytes) = serde_json::to_vec(kept) {
            let _ = fs::write(file, bytes);
        }
    }
}

/// Whether a reply's last line asks the user something: it ends with a question mark, once
/// emphasis, code marks, closing quotes and brackets are off it.
pub fn asks(text: &str) -> bool {
    let Some(last) = text.lines().rev().map(str::trim).find(|line| !line.is_empty()) else {
        return false;
    };
    let last = last.trim_end_matches(|c: char| matches!(c, '*' | '_' | '`' | '"' | '\'' | ')' | ']' | '”' | '’' | '」' | '』' | ' '));
    last.ends_with('?') || last.ends_with('？')
}

/// The model's answers made fit for buttons: trimmed, unquoted, short, each once, at most four.
fn clean(said: &Value) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for answer in said["answers"].as_array().into_iter().flatten().filter_map(Value::as_str) {
        let answer = answer
            .trim()
            .trim_matches(|c: char| matches!(c, '"' | '“' | '”' | '\'' | '`'))
            .trim_end_matches('.')
            .trim()
            .to_string();
        let fits = !answer.is_empty() && answer.chars().count() <= LONGEST && !answer.contains('\n');
        if fits && !out.iter().any(|had| had.to_lowercase() == answer.to_lowercase()) {
            out.push(answer);
        }
        if out.len() == MOST {
            break;
        }
    }
    out
}

/// The end of a reply, cut at a character boundary.
fn tail(text: &str) -> &str {
    let count = text.chars().count();
    if count <= TAIL {
        return text;
    }
    let start = text.char_indices().nth(count - TAIL).map_or(0, |(at, _)| at);
    &text[start..]
}

/// Asks a small model of the thread's own agent, or of Claude Code when that agent has no
/// one-off mode or is not installed. Claude Code runs on Haiku.
fn ask(agent: &str, text: &str) -> Result<Value, String> {
    let dir = std::env::temp_dir().join(format!("ruddy-answers-{}", crate::model::new_id()));
    fs::create_dir_all(&dir).map_err(|err| err.to_string())?;
    let order: &[&str] = match agent {
        "codex" => &["codex", "claude"],
        "pi" => &["pi", "claude"],
        _ => &["claude", "codex"],
    };
    let helper = order.iter().copied().find(|name| agents::find_bin(name).is_some());
    let said = match helper {
        Some("codex") => {
            let bin = agents::find_bin("codex").ok_or("Codex is not installed.")?;
            let shape_file = dir.join("shape.json");
            let last = dir.join("last.txt");
            fs::write(&shape_file, shape().to_string()).map_err(|err| err.to_string())?;
            let mut command = Command::new(bin);
            command
                .current_dir(&dir)
                .args(["exec", "--ephemeral", "--skip-git-repo-check", "-s", "read-only", "-c", "model_reasoning_effort=\"low\""])
                .arg("--output-schema")
                .arg(&shape_file)
                .arg("-o")
                .arg(&last)
                .arg("-");
            let ran = run(command, &format!("{RULES}\n\n{text}"), "Codex");
            let said = fs::read_to_string(&last).unwrap_or_default();
            if said.trim().is_empty() {
                ran?;
                Err("Codex did not answer.".to_string())
            } else {
                json_in(&said).ok_or_else(|| "Codex’s answer could not be read.".to_string())
            }
        }
        Some("pi") => {
            let bin = crate::pi::find().ok_or("Pi is not installed.")?;
            let rules = format!("{RULES}\n\nThe object has this JSON Schema:\n{}", shape());
            let mut command = Command::new(bin);
            command.current_dir(&dir).args(["-p", "--no-tools", "--no-session", "--thinking", "low", "--system-prompt"]).arg(rules).arg(text);
            run(command, "", "Pi").and_then(|said| json_in(&said).ok_or_else(|| "Pi’s answer could not be read.".to_string()))
        }
        Some(_) => {
            let bin = agents::find_bin("claude").ok_or("Claude Code is not installed.")?;
            let mut command = Command::new(bin);
            command
                .current_dir(&dir)
                .args(["-p", "--output-format", "json", "--json-schema"])
                .arg(shape().to_string())
                .args(["--model", "haiku", "--effort", "low", "--tools", "", "--strict-mcp-config", "--no-session-persistence", "--disable-slash-commands", "--system-prompt"])
                .arg(RULES);
            run(command, text, "Claude Code").and_then(|said| {
                let out: Value = serde_json::from_str(said.trim()).map_err(|_| "Claude Code’s answer could not be read.".to_string())?;
                if out["is_error"].as_bool() == Some(true) {
                    return Err(format!("Claude Code: {}", out["result"].as_str().unwrap_or("it failed")));
                }
                if out["structured_output"].is_object() {
                    return Ok(out["structured_output"].clone());
                }
                out["result"].as_str().and_then(json_in).ok_or_else(|| "Claude Code’s answer could not be read.".to_string())
            })
        }
        None => Err("No agent is installed to suggest answers.".to_string()),
    };
    let _ = fs::remove_dir_all(&dir);
    said
}

fn answers_for<R: Runtime>(app: &AppHandle<R>, thread_id: &str, item_id: &str) -> Result<Vec<String>, String> {
    if let Some(answers) = kept(app, item_id) {
        return Ok(answers);
    }
    let (agent, text) = {
        let state = app.state::<AppState>();
        let store = state.store.lock().unwrap();
        let thread = store.data.threads.iter().find(|thread| thread.id == thread_id).ok_or("That thread is gone.")?;
        let text = thread.items.iter().find_map(|item| match item {
            Item::Text { id, text, .. } if id == item_id => Some(text.clone()),
            _ => None,
        });
        (thread.agent.clone(), text.ok_or("That reply is gone.")?)
    };
    if !asks(&text) {
        return Ok(Vec::new());
    }
    let answers = clean(&ask(&agent, tail(&text))?);
    keep(app, item_id, &answers);
    Ok(answers)
}

/// The answers to offer under a reply that ends on a question. None when it asks nothing, or
/// nothing that a few words answer. The first time for a reply this asks a small model, which
/// takes a few seconds.
#[tauri::command]
pub async fn reply_answers<R: Runtime>(app: AppHandle<R>, thread_id: String, item_id: String) -> Result<Vec<String>, String> {
    tauri::async_runtime::spawn_blocking(move || answers_for(&app, &thread_id, &item_id))
        .await
        .map_err(|err| err.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The reply the user met this in (Ruddy's "Debug" thread, 2026-12-11), its end.
    const ASKED: &str = "**Fix options** (nothing built yet):\n\
- **A (my pick):** the note shows the whole team for the thread: the Claude and Codex marks, and a faded whale for \"not asked\".\n\
- **B:** keep showing only changes, but reword: \"Not asked\" instead of \"Off\", and a label like \"Team changes · This thread\".\n\n\
Separately, your working tree already has an uncommitted change from Dec 10, 02:17 in `src/components/TeamCards.tsx` and `src/teamcards.css`. It isn't in the installed app, and I left it alone.\n\n\
Want a mock of A, B or both?";

    #[test]
    fn only_a_last_line_that_asks_is_a_question() {
        assert!(asks(ASKED));
        assert!(asks("Done.\n\n**Want me to commit it?**\n\n"));
        assert!(asks("要我提交吗？"));
        assert!(asks("Which one should I build (A or B)?)"));
        assert!(!asks("Is this right? I checked it.\n\nIt is built and installed."));
        assert!(!asks("```\nwhat?\n```"));
        assert!(!asks(""));
    }

    #[test]
    fn answers_are_made_short_and_each_once() {
        let said = json!({ "answers": ["  \"Mock A\" ", "mock a", "Mock both.", "", "This one is far too long to fit on any button at all", "Mock B", "Neither", "More"] });
        assert_eq!(clean(&said), ["Mock A", "Mock both", "Mock B", "Neither"]);
        assert!(clean(&json!({})).is_empty());
        assert!(clean(&json!({ "answers": "Mock A" })).is_empty());
    }

    #[test]
    fn a_long_reply_is_cut_to_its_end_on_a_character() {
        let long = format!("{}{}", "é".repeat(TAIL), "Want a mock?");
        let cut = tail(&long);
        assert_eq!(cut.chars().count(), TAIL);
        assert!(cut.ends_with("Want a mock?"));
        assert_eq!(tail("short"), "short");
    }

    #[test]
    fn kept_answers_read_back_and_the_oldest_go_first() {
        let file = std::env::temp_dir().join(format!("ruddy-answers-test-{}.json", crate::model::new_id()));
        let mut kept = Kept::default();
        for n in 0..3 {
            kept.replies.push((format!("t{n}"), vec![format!("Answer {n}")]));
        }
        fs::write(&file, serde_json::to_vec(&kept).unwrap()).unwrap();
        let back = read_kept(Some(&file));
        assert_eq!(back.replies.len(), 3);
        assert_eq!(back.replies[2], ("t2".to_string(), vec!["Answer 2".to_string()]));
        assert!(read_kept(Some(&file.with_extension("missing"))).replies.is_empty());
        let _ = fs::remove_file(file);
    }

    /// The real thing: Haiku reads the user's reply and offers answers. Costs a fraction of a cent.
    /// `cargo test -- --ignored answers_from_a_real_model` (RUDDY_AGENT=codex or pi for another helper)
    #[test]
    #[ignore]
    fn answers_from_a_real_model() {
        let agent = std::env::var("RUDDY_AGENT").unwrap_or_else(|_| "claude".into());
        let said = ask(&agent, ASKED).unwrap();
        let answers = clean(&said);
        eprintln!("{agent}: {said} -> {answers:?}");
        assert!((2..=MOST).contains(&answers.len()), "{answers:?}");
        let none = clean(&ask(&agent, "It is built and installed. Restart Ruddy to see it.\n\nWhat would you like the new name to be?").unwrap());
        eprintln!("{agent}, open question: {none:?}");
    }
}
