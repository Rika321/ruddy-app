//! What a Claude Code step read, changed, found or returned, and a helper agent's own steps,
//! read from Claude Code's own record of the session when the step is opened in the window.
//!
//! Nothing is copied: the record (`<config>/projects/<folder>/<session>.jsonl`) holds each step's
//! input next to its result, and a helper's steps are in `<session>/subagents/agent-<id>.jsonl`,
//! named by its `.meta.json` (`toolUseId`). So steps of threads from before this was built open too,
//! for as long as Claude Code keeps its record.

use serde::Serialize;
use serde_json::Value;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

use crate::model::{Marks, ToolState};

/// At most this many lines of a file read or written, or of a step's answer.
const LINES: usize = 400;
/// At most this many characters of a step's answer.
const CHARS: usize = 40_000;

#[derive(Debug, Serialize, PartialEq)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Detail {
    /// The lines a step read, from `from`, of a file `total` lines long.
    Read { path: String, from: u64, lines: Vec<String>, total: Option<u64>, cut: bool },
    /// What a step changed: each hunk's lines start with "+", "-" or " ".
    Diff { path: String, added: u32, removed: u32, hunks: Vec<Hunk>, cut: bool },
    /// A helper agent: what it was asked, what it did and said along the way, and its answer.
    Helper { task: String, items: Vec<HelperItem>, said: Option<String>, running: bool },
    /// What any other step returned, as text.
    Text { text: String, cut: bool },
    /// The record has the step but nothing to show for it.
    Nothing,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Hunk {
    pub old_start: u64,
    pub new_start: u64,
    pub lines: Vec<String>,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum HelperItem {
    Note { text: String },
    Step {
        id: String,
        name: String,
        summary: String,
        state: ToolState,
        #[serde(skip_serializing_if = "Option::is_none")]
        marks: Option<Marks>,
    },
}

/// A step as the record has it: what was asked of it, and what came back.
#[derive(Default)]
struct Found {
    name: String,
    input: Value,
    /// The `tool_result` block's content.
    content: Value,
    /// Claude Code's own account of the result (`toolUseResult`).
    result: Value,
    failed: bool,
    answered: bool,
}

/// The step's detail, from the record of `session`. None when the record or the step is not there.
pub fn of_step(session: &str, step: &str, cwd: &str) -> Option<Detail> {
    let record = crate::context::claude_record(session)?;
    let (found, file) = std::iter::once(record.clone())
        .chain(helper_records(&record))
        .find_map(|file| find(&file, step).map(|found| (found, file)))?;
    Some(detail(&found, step, &file, cwd))
}

/// The records of a session's helper agents.
fn helper_records(record: &Path) -> Vec<PathBuf> {
    let folder = record.with_extension("").join("subagents");
    let Ok(entries) = std::fs::read_dir(folder) else { return Vec::new() };
    entries.flatten().map(|entry| entry.path()).filter(|path| path.extension().is_some_and(|ext| ext == "jsonl")).collect()
}

/// The record of the helper a step started, by the step's id.
fn helper_record(record: &Path, step: &str) -> Option<PathBuf> {
    let folder = record.with_extension("").join("subagents");
    let needle = format!("\"toolUseId\":\"{step}\"");
    std::fs::read_dir(&folder).ok()?.flatten().map(|entry| entry.path()).find_map(|meta| {
        let name = meta.file_name()?.to_str()?;
        let agent = name.strip_suffix(".meta.json")?;
        let text = std::fs::read_to_string(&meta).ok()?;
        text.replace(' ', "").contains(&needle).then(|| folder.join(format!("{agent}.jsonl")))
    })
}

/// The lines of a record, each an entry.
fn entries(file: &Path) -> impl Iterator<Item = String> {
    File::open(file).into_iter().flat_map(|file| BufReader::new(file).lines().map_while(Result::ok))
}

fn find(file: &Path, step: &str) -> Option<Found> {
    let mut found: Option<Found> = None;
    for line in entries(file).filter(|line| line.contains(step)) {
        let Ok(entry) = serde_json::from_str::<Value>(&line) else { continue };
        // Only the conversation's own entries: the record also keeps copies of what was sent, without results.
        if !matches!(entry["type"].as_str(), Some("assistant" | "user")) {
            continue;
        }
        let Some(blocks) = entry["message"]["content"].as_array() else { continue };
        for block in blocks {
            if block["type"] == "tool_use" && block["id"] == step {
                let mut was = found.take().unwrap_or_default();
                was.name = block["name"].as_str().unwrap_or("tool").to_string();
                was.input = block["input"].clone();
                found = Some(was);
            } else if block["type"] == "tool_result" && block["tool_use_id"] == step {
                let mut was = found.take().unwrap_or_default();
                was.content = block["content"].clone();
                was.result = entry["toolUseResult"].clone();
                was.failed = block["is_error"] == true;
                was.answered = true;
                found = Some(was);
            }
        }
    }
    found.filter(|found| !found.name.is_empty())
}

fn detail(found: &Found, step: &str, file: &Path, cwd: &str) -> Detail {
    let result = &found.result;
    match found.name.as_str() {
        "Read" if result["type"] == "text" => {
            let file = &result["file"];
            let (lines, cut) = first_lines(file["content"].as_str().unwrap_or_default());
            Detail::Read {
                path: shown_path(file["filePath"].as_str().or(found.input["file_path"].as_str()).unwrap_or_default(), cwd),
                from: file["startLine"].as_u64().unwrap_or(1),
                lines,
                total: file["totalLines"].as_u64(),
                cut,
            }
        }
        // A helper's own record keeps only what the agent was shown: numbered lines.
        "Read" => match numbered(&answer_text(&found.content).unwrap_or_default()) {
            Some((from, lines)) => {
                let cut = lines.len() > LINES;
                let lines = lines.into_iter().take(LINES).collect();
                Detail::Read { path: shown_path(found.input["file_path"].as_str().unwrap_or_default(), cwd), from, lines, total: None, cut }
            }
            None => text_of(found),
        },
        "Edit" | "MultiEdit" | "Write" if result.is_object() => diff(found, cwd),
        "Agent" | "Task" => helper(found, step, file, cwd),
        _ => text_of(found),
    }
}

fn text_of(found: &Found) -> Detail {
    match answer_text(&found.content) {
        Some(text) => {
            let (text, cut) = cut_text(&text);
            Detail::Text { text, cut }
        }
        None => Detail::Nothing,
    }
}

/// A file as Read shows it to the agent, each line after its number and a tab or an arrow: where it starts, and its lines.
fn numbered(text: &str) -> Option<(u64, Vec<String>)> {
    let mut from = None;
    let mut lines = Vec::new();
    for line in text.lines() {
        let digits = line.trim_start();
        let end = digits.find(|c: char| !c.is_ascii_digit()).unwrap_or(digits.len());
        if end == 0 {
            return None;
        }
        let number: u64 = digits[..end].parse().ok()?;
        let rest = &digits[end..];
        let rest = rest.strip_prefix('\t').or_else(|| rest.strip_prefix('→')).or_else(|| (rest.is_empty()).then_some(""))?;
        from.get_or_insert(number);
        lines.push(rest.to_string());
    }
    // The last numbered line may be the empty one after a closing newline.
    if lines.last().is_some_and(|line| line.is_empty()) && lines.len() > 1 {
        lines.pop();
    }
    Some((from?, lines))
}

fn diff(found: &Found, cwd: &str) -> Detail {
    let result = &found.result;
    let path = shown_path(result["filePath"].as_str().or(found.input["file_path"].as_str()).unwrap_or_default(), cwd);
    let mut hunks: Vec<Hunk> = result["structuredPatch"]
        .as_array()
        .map(|hunks| {
            hunks
                .iter()
                .map(|hunk| Hunk {
                    old_start: hunk["oldStart"].as_u64().unwrap_or(1),
                    new_start: hunk["newStart"].as_u64().unwrap_or(1),
                    lines: hunk["lines"].as_array().map(|lines| lines.iter().filter_map(|line| line.as_str().map(str::to_string)).collect()).unwrap_or_default(),
                })
                .collect()
        })
        .unwrap_or_default();
    // A new file comes with no patch: all of it was added.
    if hunks.is_empty() && result["type"] == "create" {
        let content = result["content"].as_str().unwrap_or_default();
        hunks.push(Hunk { old_start: 0, new_start: 1, lines: content.lines().map(|line| format!("+{line}")).collect() });
    }
    let (added, removed) = counted(&hunks);
    // Long changes are cut, the count says the whole.
    let mut left = LINES;
    let mut cut = false;
    for hunk in &mut hunks {
        if hunk.lines.len() > left {
            hunk.lines.truncate(left);
            cut = true;
        }
        left -= hunk.lines.len();
    }
    hunks.retain(|hunk| !hunk.lines.is_empty());
    Detail::Diff { path, added, removed, hunks, cut }
}

fn counted(hunks: &[Hunk]) -> (u32, u32) {
    let count = |sign: char| hunks.iter().flat_map(|hunk| &hunk.lines).filter(|line| line.starts_with(sign)).count() as u32;
    (count('+'), count('-'))
}

fn helper(found: &Found, step: &str, record: &Path, cwd: &str) -> Detail {
    let task = found.input["prompt"].as_str().or(found.input["description"].as_str()).unwrap_or_default().trim().to_string();
    // A helper started by a helper has its record beside its starter's.
    let main = record.parent().filter(|folder| folder.ends_with("subagents")).and_then(Path::parent).map(|folder| folder.with_extension("jsonl"));
    let own = helper_record(main.as_deref().unwrap_or(record), step).or_else(|| {
        let agent = found.result["agentId"].as_str()?;
        Some(main.as_deref().unwrap_or(record).with_extension("").join("subagents").join(format!("agent-{agent}.jsonl")))
    });
    let (items, last) = own.as_deref().map(|file| helper_items(file, cwd)).unwrap_or_default();
    // A helper sent off in the background answers "launched" at once; its
    // real answer is what it handed back, or its last words, in its own record.
    let background = found.result["status"] == "async_launched";
    let said = if background { last.clone() } else { helper_answer(&found.result).or_else(|| answer_text(&found.content)).or(last.clone()) };
    let running = !found.answered || (background && last.is_none());
    Detail::Helper { task, items, said: said.map(|text| cut_text(&text).0), running }
}

/// What a helper said along the way and the steps it took, in order, from its
/// own record, and its answer: the report it handed back, or its last words.
fn helper_items(file: &Path, cwd: &str) -> (Vec<HelperItem>, Option<String>) {
    let mut items: Vec<HelperItem> = Vec::new();
    let mut handed: Option<String> = None;
    let mut results: std::collections::HashMap<String, (bool, Option<Marks>)> = std::collections::HashMap::new();
    let mut first = true;
    for line in entries(file) {
        let Ok(entry) = serde_json::from_str::<Value>(&line) else { continue };
        let Some(blocks) = entry["message"]["content"].as_array() else { continue };
        match entry["type"].as_str() {
            Some("assistant") => {
                for block in blocks {
                    match block["type"].as_str() {
                        Some("text") => {
                            let text = block["text"].as_str().unwrap_or_default().trim();
                            if !text.is_empty() {
                                items.push(HelperItem::Note { text: text.to_string() });
                            }
                        }
                        Some("tool_use") if block["name"] == "SubagentHandback" => {
                            handed = answer_text(&block["input"]["message"]);
                        }
                        Some("tool_use") => {
                            let name = block["name"].as_str().unwrap_or("tool");
                            items.push(HelperItem::Step {
                                id: block["id"].as_str().unwrap_or_default().to_string(),
                                name: name.to_string(),
                                summary: crate::runner::tool_summary(name, &block["input"], cwd),
                                state: ToolState::Running,
                                marks: None,
                            });
                        }
                        _ => {}
                    }
                }
            }
            Some("user") if !first => {
                for block in blocks.iter().filter(|block| block["type"] == "tool_result") {
                    let id = block["tool_use_id"].as_str().unwrap_or_default().to_string();
                    let name = items.iter().find_map(|item| match item {
                        HelperItem::Step { id: step, name, .. } if *step == id => Some(name.clone()),
                        _ => None,
                    });
                    let marks = name.and_then(|name| marks(&name, &entry["toolUseResult"]));
                    results.insert(id, (block["is_error"] == true, marks));
                }
            }
            _ => {}
        }
        // The first entry is the task it was given.
        first = false;
    }
    for item in &mut items {
        if let HelperItem::Step { id, state, marks: shown, .. } = item {
            if let Some((failed, marks)) = results.remove(id) {
                *state = if failed { ToolState::Error } else { ToolState::Ok };
                *shown = marks;
            }
        }
    }
    // Its last words are its answer, shown apart.
    let mut last = None;
    if let Some(HelperItem::Note { text }) = items.last() {
        last = Some(text.clone());
        items.pop();
    }
    (items, handed.or(last))
}

/// A helper's answer as Claude Code reports it.
fn helper_answer(result: &Value) -> Option<String> {
    if let Some(text) = result["handbackReport"]["text"].as_str() {
        return Some(text.trim().to_string());
    }
    answer_text(&result["content"])
}

/// The text of a step's answer: a string, or the text parts of a list.
fn answer_text(content: &Value) -> Option<String> {
    let text = match content {
        Value::String(text) => text.clone(),
        Value::Array(parts) => parts.iter().filter_map(|part| part["text"].as_str()).collect::<Vec<_>>().join("\n"),
        _ => return None,
    };
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_string())
}

fn first_lines(text: &str) -> (Vec<String>, bool) {
    let lines: Vec<String> = text.lines().take(LINES + 1).map(str::to_string).collect();
    let cut = lines.len() > LINES;
    (lines.into_iter().take(LINES).collect(), cut)
}

fn cut_text(text: &str) -> (String, bool) {
    let (lines, many) = first_lines(text);
    let joined = lines.join("\n");
    if joined.chars().count() > CHARS {
        (joined.chars().take(CHARS).collect(), true)
    } else {
        (joined, many)
    }
}

/// A path inside the project as the thread shows paths: from the project's folder.
fn shown_path(path: &str, cwd: &str) -> String {
    let inside = path.strip_prefix(cwd).and_then(|rest| rest.strip_prefix('/'));
    inside.unwrap_or(path).to_string()
}

/// The marks a step's line carries, from Claude Code's account of its result.
pub fn marks(name: &str, result: &Value) -> Option<Marks> {
    let marks = match name {
        "Edit" | "MultiEdit" | "Write" => {
            let lines = |sign: char| {
                result["structuredPatch"]
                    .as_array()
                    .map(|hunks| hunks.iter().flat_map(|hunk| hunk["lines"].as_array().into_iter().flatten()).filter(|line| line.as_str().is_some_and(|line| line.starts_with(sign))).count() as u32)
                    .unwrap_or(0)
            };
            let (mut added, removed) = (lines('+'), lines('-'));
            if added == 0 && removed == 0 && result["type"] == "create" {
                added = result["content"].as_str().map_or(0, |content| content.lines().count() as u32);
            }
            if added == 0 && removed == 0 {
                return None;
            }
            Marks { added: Some(added), removed: Some(removed), ..Marks::default() }
        }
        "Read" if result["type"] == "text" => Marks { lines: result["file"]["numLines"].as_u64().map(|n| n as u32), ..Marks::default() },
        "Glob" => Marks { found: result["numFiles"].as_u64().map(|n| n as u32), ..Marks::default() },
        "Grep" => Marks { found: result["numMatches"].as_u64().or(result["numFiles"].as_u64()).map(|n| n as u32), ..Marks::default() },
        "Agent" | "Task" => Marks { steps: result["totalToolUseCount"].as_u64().map(|n| n as u32), ..Marks::default() },
        _ => return None,
    };
    (marks != Marks::default()).then_some(marks)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    struct Dir(PathBuf);
    impl Dir {
        fn path(&self) -> &Path {
            &self.0
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    fn tempdir() -> Dir {
        let dir = std::env::temp_dir().join(format!("ruddy-details-{}", crate::model::new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        Dir(dir)
    }

    fn write(dir: &Path, name: &str, lines: &[Value]) -> PathBuf {
        let path = dir.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, lines.iter().map(|line| line.to_string()).collect::<Vec<_>>().join("\n")).unwrap();
        path
    }

    fn used(id: &str, name: &str, input: Value) -> Value {
        json!({ "type": "assistant", "message": { "content": [{ "type": "tool_use", "id": id, "name": name, "input": input }] } })
    }

    fn answered(id: &str, content: Value, result: Value) -> Value {
        json!({ "type": "user", "message": { "content": [{ "type": "tool_result", "tool_use_id": id, "content": content }] }, "toolUseResult": result })
    }

    #[test]
    fn reads_edits_and_answers_come_from_the_record() {
        let dir = tempdir();
        let record = write(
            dir.path(),
            "s.jsonl",
            &[
                used("r1", "Read", json!({ "file_path": "/p/src/a.ts" })),
                answered("r1", json!("12→one"), json!({ "type": "text", "file": { "filePath": "/p/src/a.ts", "content": "one\ntwo", "numLines": 2, "startLine": 12, "totalLines": 80 } })),
                used("e1", "Edit", json!({ "file_path": "/p/src/a.ts" })),
                answered("e1", json!("ok"), json!({ "filePath": "/p/src/a.ts", "structuredPatch": [{ "oldStart": 3, "newStart": 3, "lines": [" a", "-b", "+B", "+C"] }] })),
                used("w1", "Write", json!({ "file_path": "/p/new.ts" })),
                answered("w1", json!("ok"), json!({ "type": "create", "filePath": "/p/new.ts", "content": "x\ny\n", "structuredPatch": [] })),
                used("f1", "WebFetch", json!({ "url": "https://example.com" })),
                answered("f1", json!([{ "type": "text", "text": "Page words" }]), json!({ "code": 200 })),
            ],
        );
        let look = |step: &str| detail(&find(&record, step).unwrap(), step, &record, "/p");
        assert_eq!(look("r1"), Detail::Read { path: "src/a.ts".into(), from: 12, lines: vec!["one".into(), "two".into()], total: Some(80), cut: false });
        match look("e1") {
            Detail::Diff { path, added, removed, hunks, .. } => {
                assert_eq!((path.as_str(), added, removed, hunks[0].old_start), ("src/a.ts", 2, 1, 3));
            }
            other => panic!("{other:?}"),
        }
        match look("w1") {
            Detail::Diff { added, removed, hunks, .. } => assert_eq!((added, removed, hunks[0].lines.clone()), (2, 0, vec!["+x".to_string(), "+y".to_string()])),
            other => panic!("{other:?}"),
        }
        assert_eq!(look("f1"), Detail::Text { text: "Page words".into(), cut: false });
        assert!(find(&record, "nope").is_none());
    }

    #[test]
    fn a_helper_shows_its_own_steps_and_answer() {
        let dir = tempdir();
        let record = write(
            dir.path(),
            "s.jsonl",
            &[
                used("h1", "Agent", json!({ "description": "Find damage", "prompt": "Find every place damage is added." })),
                answered("h1", json!([{ "type": "text", "text": "Three places." }]), json!({ "status": "completed", "agentId": "abc", "totalToolUseCount": 2 })),
            ],
        );
        std::fs::create_dir_all(dir.path().join("s/subagents")).unwrap();
        std::fs::write(dir.path().join("s/subagents/agent-abc.meta.json"), r#"{"toolUseId":"h1"}"#).unwrap();
        write(
            &dir.path().join("s/subagents"),
            "agent-abc.jsonl",
            &[
                json!({ "type": "user", "message": { "content": "Find every place damage is added." } }),
                json!({ "type": "assistant", "message": { "content": [{ "type": "text", "text": "Looking." }, { "type": "tool_use", "id": "g1", "name": "Read", "input": { "file_path": "/p/combat.ts" } }] } }),
                answered("g1", json!("…"), json!({ "type": "text", "file": { "content": "a", "numLines": 5 } })),
                json!({ "type": "assistant", "message": { "content": [{ "type": "tool_use", "id": "g2", "name": "Bash", "input": { "command": "ls" } }] } }),
                json!({ "type": "user", "message": { "content": [{ "type": "tool_result", "tool_use_id": "g2", "content": "no", "is_error": true }] } }),
                json!({ "type": "assistant", "message": { "content": [{ "type": "text", "text": "Three places." }] } }),
            ],
        );
        let found = find(&record, "h1").unwrap();
        let Detail::Helper { task, items, said, running } = detail(&found, "h1", &record, "/p") else { panic!() };
        assert_eq!((task.as_str(), said.as_deref(), running), ("Find every place damage is added.", Some("Three places."), false));
        assert_eq!(items.len(), 3);
        assert_eq!(items[0], HelperItem::Note { text: "Looking.".into() });
        assert!(matches!(&items[1], HelperItem::Step { summary, state: ToolState::Ok, marks: Some(Marks { lines: Some(5), .. }), .. } if summary == "Read combat.ts"));
        assert!(matches!(&items[2], HelperItem::Step { state: ToolState::Error, .. }));
        // A helper's own step opens from its record too.
        let inner = helper_records(&record).into_iter().find_map(|file| find(&file, "g1").map(|found| (found, file))).unwrap();
        assert!(matches!(detail(&inner.0, "g1", &inner.1, "/p"), Detail::Text { .. } | Detail::Read { .. }));
    }

    #[test]
    fn a_background_helper_answers_with_what_it_handed_back() {
        let dir = tempdir();
        let launched = "Async agent launched successfully.\nagentId: bg1";
        let record = write(
            dir.path(),
            "s.jsonl",
            &[
                used("h1", "Agent", json!({ "prompt": "Research side chats.", "run_in_background": true })),
                answered("h1", json!([{ "type": "text", "text": launched }]), json!({ "status": "async_launched", "agentId": "bg1" })),
            ],
        );
        let helper = |lines: &[Value]| {
            std::fs::create_dir_all(dir.path().join("s/subagents")).unwrap();
            write(&dir.path().join("s/subagents"), "agent-bg1.jsonl", lines);
            let found = find(&record, "h1").unwrap();
            let Detail::Helper { items, said, running, .. } = detail(&found, "h1", &record, "/p") else { panic!() };
            (items.len(), said, running)
        };
        let asked = json!({ "type": "user", "message": { "content": "Research side chats." } });
        let step = json!({ "type": "assistant", "message": { "content": [{ "type": "tool_use", "id": "g1", "name": "WebSearch", "input": { "query": "btw" } }] } });
        // Still at work: no answer yet, and never the "launched" notice.
        assert_eq!(helper(&[asked.clone(), step.clone()]), (1, None, true));
        let handback = json!({ "type": "assistant", "message": { "content": [{ "type": "tool_use", "id": "g2", "name": "SubagentHandback", "input": { "message": "Codex calls it /side." } }] } });
        assert_eq!(helper(&[asked, step, handback]), (1, Some("Codex calls it /side.".into()), false));
    }

    #[test]
    fn a_read_shown_as_numbered_lines_is_read_back() {
        assert_eq!(numbered("1\talpha\n2\tBETA\n3\tgamma\n4"), Some((1, vec!["alpha".into(), "BETA".into(), "gamma".into()])));
        assert_eq!(numbered("    12→one\n    13→two"), Some((12, vec!["one".into(), "two".into()])));
        assert_eq!(numbered("File not found"), None);
    }

    #[test]
    fn marks_count_what_a_step_did() {
        let patch = json!({ "structuredPatch": [{ "lines": [" a", "-b", "+B"] }] });
        assert_eq!(marks("Edit", &patch), Some(Marks { added: Some(1), removed: Some(1), ..Marks::default() }));
        assert_eq!(marks("Write", &json!({ "type": "create", "content": "a\nb\nc", "structuredPatch": [] })).and_then(|m| m.added), Some(3));
        assert_eq!(marks("Read", &json!({ "type": "text", "file": { "numLines": 9 } })).and_then(|m| m.lines), Some(9));
        assert_eq!(marks("Agent", &json!({ "totalToolUseCount": 4 })).and_then(|m| m.steps), Some(4));
        assert_eq!(marks("Bash", &json!({})), None);
        assert_eq!(marks("Read", &json!({ "type": "image" })), None);
    }

    /// Real records on this Mac: `RUDDY_DETAIL=<session>:<step>,<step>… cargo test real_record -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn real_record() {
        let asked = std::env::var("RUDDY_DETAIL").unwrap();
        let (session, steps) = asked.split_once(':').unwrap();
        for step in steps.split(',') {
            let shown = serde_json::to_string(&of_step(session, step, "/")).unwrap();
            println!("{step}: {shown}");
        }
    }
}
