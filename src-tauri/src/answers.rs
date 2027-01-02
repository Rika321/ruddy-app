//! One-click answers under a reply that ends on a question, as Claude's own app draws them.
//!
//! When an agent's last reply asks the user something on its last line, or right above a list of
//! options it ends on, a small model reads the end of that reply and gives the few answers the
//! user is most likely to send ("Mock A", "Mock both"). The window draws them as buttons; a click
//! sends the words as the user's message. Each reply is asked about once: its answers are kept in
//! `answers.json`.

use crate::assemble::{json_in, run};
use crate::model::Item;
use crate::{agents, AppState};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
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
The reply's question is its last line, or, where the reply ends with a list of options, the line right above that list.\n\
If it asks the user something they can answer in a few words (a choice between options it named or listed, yes or no, a go-ahead), \
give the answers the user is most likely to send, most likely first: 2 to 4 of them, each at most 5 words, \
written as the user would type them to the agent, in the reply's language, using the reply's own names for the options. \
If it asks for details only the user knows, or asks nothing, or the list under it is its answer and not a choice (\"What changed?\" over what was done), give none.\n\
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

fn kept_file<R: Runtime>(_app: &AppHandle<R>) -> Option<PathBuf> {
    Some(crate::home().join("answers.json"))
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

/// Whether a reply ends by asking the user something: its last line is a question, or it ends on a
/// list of options and the line right above the list is one. Nothing in fenced code counts.
/// The window asks the same before it asks for answers (`asksUser` in `answers.ts`): the two are
/// kept alike, step by step.
pub fn asks(text: &str) -> bool {
    let lines = outside_code(text);
    let question = |at: usize| lines[at].is_some_and(is_question);
    let Some(last) = lines.len().checked_sub(1) else { return false };
    if question(last) {
        return true;
    }
    // Up the list the reply ends on, to its first option.
    let mut first = None;
    for (at, line) in lines.iter().enumerate().rev() {
        match line {
            Some(line) if is_option(line) => first = Some(at),
            // More words of the option above, under it.
            Some(line) if line.starts_with("  ") || line.starts_with('\t') => {}
            _ => break,
        }
    }
    first.is_some_and(|first| first > 0 && question(first - 1))
}

/// A line that ends with a question mark, once emphasis, code marks, closing quotes and brackets are off it.
fn is_question(line: &str) -> bool {
    let line = line.trim().trim_end_matches(|c: char| matches!(c, '*' | '_' | '`' | '"' | '\'' | ')' | ']' | '”' | '’' | '」' | '』' | ' '));
    line.ends_with('?') || line.ends_with('？')
}

/// The lines of a reply that are not blank, with None for each one of a fenced code block.
fn outside_code(text: &str) -> Vec<Option<&str>> {
    let mut lines = Vec::new();
    // The mark the block under way was opened with, and how many of it.
    let mut open: Option<(char, usize)> = None;
    for line in text.lines().filter(|line| !line.trim().is_empty()) {
        let bare = line.trim();
        if let Some((mark, count)) = open {
            // It closes on a line of nothing but the same mark, as many or more.
            if bare.chars().all(|c| c == mark) && bare.len() >= count {
                open = None;
            }
            lines.push(None);
            continue;
        }
        // A block may begin right after the marker of a list.
        open = fence(bare).or_else(|| after_marker(bare).and_then(fence));
        lines.push(open.is_none().then_some(line));
    }
    lines
}

/// The mark a line opens a code block with, and how many of it. Three backticks with more later in
/// the line are code within the line.
fn fence(line: &str) -> Option<(char, usize)> {
    let mark = line.chars().next().filter(|mark| matches!(mark, '`' | '~'))?;
    let after = line.trim_start_matches(mark);
    let count = line.len() - after.len();
    (count >= 3 && !(mark == '`' && after.contains('`'))).then_some((mark, count))
}

/// An option of a list. `- - -` and `* * *` are lines across the page.
fn is_option(line: &str) -> bool {
    after_marker(line.trim()).is_some_and(|said| said.chars().any(|c| !matches!(c, '-' | '*' | '_' | '`') && !c.is_whitespace()))
}

/// What a line says after the marker it has as an option of a list: a bullet, or a number of up to
/// two digits or a letter, as in `1.`, `1)`, `[1]`, `(1)`, `A.`, `**A)**`, `1、`, `（1）`, `【1】`.
/// `A:` is none: that is how an answer to `Q:` begins. None for a line without one.
fn after_marker(line: &str) -> Option<&str> {
    let spaced = |rest: &str| rest.starts_with(char::is_whitespace);
    let emphasis = |c: char| matches!(c, '*' | '_' | '`');
    if let Some(rest) = line.strip_prefix(['-', '*', '+', '•']).filter(|rest| spaced(rest)) {
        return Some(rest.trim_start());
    }
    let line = line.trim_start_matches(emphasis);
    let (close, line) = match line.chars().next()? {
        '[' => (Some(']'), &line['['.len_utf8()..]),
        '(' => (Some(')'), &line['('.len_utf8()..]),
        '（' => (Some('）'), &line['（'.len_utf8()..]),
        '【' => (Some('】'), &line['【'.len_utf8()..]),
        _ => (None, line),
    };
    let label = match line.bytes().take_while(u8::is_ascii_digit).count() {
        0 if line.starts_with(|c: char| c.is_ascii_alphabetic()) => 1,
        digits @ (1 | 2) => digits,
        _ => return None,
    };
    let mut after = line[label..].chars();
    let end = after.next()?;
    if !close.map_or(matches!(end, '.' | ')' | '、' | '．' | '）'), |close| end == close) {
        return None;
    }
    let rest = after.as_str().trim_start_matches(emphasis);
    // Chinese marks take no space after them.
    (!end.is_ascii() || spaced(rest)).then(|| rest.trim_start())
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
            let mut command = crate::sys::command(bin);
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
            let mut command = crate::sys::command(bin);
            command.current_dir(&dir).args(["-p", "--no-tools", "--no-session", "--thinking", "low", "--system-prompt"]).arg(rules).arg(text);
            run(command, "", "Pi").and_then(|said| json_in(&said).ok_or_else(|| "Pi’s answer could not be read.".to_string()))
        }
        Some(_) => {
            let bin = agents::find_bin("claude").ok_or("Claude Code is not installed.")?;
            let mut command = crate::sys::command(bin);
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

    // The next four are checked of the window's `asksUser` too, in `scripts/answers.test.mjs`.

    #[test]
    fn a_question_right_above_the_options_a_reply_ends_on_is_one() {
        let chinese = "两个问题都查清楚了，代码还没有改。\n\n你想先做哪一个？\n\n- [1] 先修 Antigravity 的提问卡片\n- [2] 先修列表结尾的提问识别\n- [3] 两个一起做，然后跑测试";
        assert!(asks(chinese));
        for options in [
            "- [1] Fix it\n- [2] Leave it",
            "- A Fix it\n- B Leave it",
            "- **A (my pick):** fix it\n- **B:** leave it",
            "* Fix it\n* Leave it",
            "+ Fix it\n+ Leave it",
            "• Fix it\n• Leave it",
            "1. Fix it\n2. Leave it",
            "9. Fix it\n10. Leave it",
            "1) Fix it\n2) Leave it",
            "[1] Fix it\n[2] Leave it",
            "(1) Fix it\n(2) Leave it",
            "(a) Fix it\n(b) Leave it",
            "A. Fix it\nB. Leave it",
            "A) Fix it\nB) Leave it",
            "**A.** Fix it\n**B)** Leave it",
            "**[1]** Fix it\n**[2]** Leave it",
            "1、修好它\n2、先不动",
            "（1）修好它\n（2）先不动",
            "【A】修好它\n【B】先不动",
            "- Fix it\n\n- Leave it\n\n",
            "- Fix it\n  now, in this thread\n- Leave it\n  for later",
            "1. Fix it\n   - here\n   - and there\n2. Leave it",
            "- Fix it",
        ] {
            for question in ["Which one?", "**Which one?**", "Which one (A or B?)", "要哪一个？"] {
                assert!(asks(&format!("Done.\n\n{question}\n{options}")), "{question} {options}");
                assert!(asks(&format!("{question}\r\n\r\n{}", options.replace('\n', "\r\n"))), "{question} {options}");
                // The same list under words that ask nothing.
                assert!(!asks(&format!("{question}\n\nI did both:\n{options}")), "{question} {options}");
            }
            assert!(!asks(options), "{options}");
        }
    }

    #[test]
    fn a_list_that_answers_or_sums_up_is_no_question() {
        for told in [
            "Done.\n- Fixed A\n- Fixed B",
            "**Done**\n\n1. Fixed A\n2. Fixed B",
            "Is this right? I checked it.\n\nIt is built.",
            "Is this right? I checked it.\n- It is built.",
            "Is this right?\n\nI checked it:\n- It is built.",
            "Is this right?\n- Yes\n- No\n\nI went with yes.",
            "Is this right?\nYes, it is.",
            "Is this right?\n  I checked it.\n- It is built.",
            "Is this right?\n  I checked it.",
            "Q: Is this right?\nA: It is.",
            "Is this right?\n---",
            "Is this right?\n- - -",
            "Is this right?\n1.5 is the number.",
            "Is this right?\n2026. That was the year.",
            "Is this right?\n[docs](https://example.com) say so.",
            "Is this right?\ne.g. this one",
        ] {
            assert!(!asks(told), "{told}");
        }
    }

    #[test]
    fn nothing_in_fenced_code_asks_or_is_an_option() {
        for code in [
            "```\nwhat?\n```",
            "```\nwhat?\n- A\n- B\n```",
            "~~~\nwhat?\n~~~",
            "````md\n```\nwhat?\n```\n- A\n````",
            "```\nwhat?\n```\n- Fixed A\n- Fixed B",
            "Which one?\n```\n- A\n- B\n```",
            "Which one?\n```\n- A\n```\n- B",
            // Never closed: the rest of it is code.
            "```\nwhat?",
        ] {
            assert!(!asks(code), "{code}");
        }
        for asked in [
            "```\n- A\n```\nWhich one?",
            "```\n- A\n```\nWhich one?\n- A\n- B",
            "1. ```sh\n   npm test\n   ```\n\nShall I run it?",
            "- ```\n  npm test\n  ```\n\nShall I run it?\n- Yes\n- No",
            "```npm test``` passes.\n\nShall I commit?\n- Yes\n- No",
            "Shall I run `npm test`?\n- `yes`\n- `no`",
        ] {
            assert!(asks(asked), "{asked}");
        }
    }

    #[test]
    fn the_helper_knows_where_the_question_may_stand() {
        assert!(RULES.contains("the line right above that list"));
        assert!(RULES.contains("its last line"));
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

    /// The same for a question with its options listed under it, and for lists that are no choice.
    #[test]
    #[ignore]
    fn answers_from_a_real_model_to_a_list() {
        let agent = std::env::var("RUDDY_AGENT").unwrap_or_else(|_| "claude".into());
        let chinese = "两个问题都查清楚了，代码还没有改。\n\n你想先做哪一个？\n\n- [1] 先修 Antigravity 的提问卡片\n- [2] 先修列表结尾的提问识别\n- [3] 两个一起做，然后跑测试";
        let told = "All tests pass.\n\n**What changed?**\n\n- The card shows each question with its options\n- A skipped question no longer ends the turn";
        let english = "I found two ways to fix it.\n\nWhich one should I build?\n\n1. Keep the card and add a Skip button\n2. Replace the card with plain text";
        let [chinese, english, told] = [chinese, english, told].map(|text| {
            assert!(asks(text), "{text}");
            let agent = agent.clone();
            std::thread::spawn(move || clean(&ask(&agent, text).unwrap()))
        }).map(|asked| asked.join().unwrap());
        eprintln!("{agent}: {chinese:?}, {english:?}, a list that answers: {told:?}");
        assert!((2..=MOST).contains(&chinese.len()) && (2..=MOST).contains(&english.len()));
        assert!(told.is_empty());
    }
}
