//! What a Claude Code step read, changed, found or returned, and a helper agent's own steps,
//! read from Claude Code's own record of the session when the step is opened in the window.
//!
//! Nothing is copied: the record (`<config>/projects/<folder>/<session>.jsonl`) holds each step's
//! input next to its result, and a helper's steps are in `<session>/subagents/agent-<id>.jsonl`,
//! named by its `.meta.json` (`toolUseId`). So steps of threads from before this was built open too,
//! for as long as Claude Code keeps its record.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

use crate::model::{Item, Marks, ToolState};
use crate::pictures::is_name;

/// At most this many lines of a file read or written, or of a step's answer.
const LINES: usize = 400;
/// At most this many characters of a step's answer.
const CHARS: usize = 40_000;

#[derive(Debug, Serialize, Deserialize, PartialEq)]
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

#[derive(Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Hunk {
    pub old_start: u64,
    pub new_start: u64,
    pub lines: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum HelperItem {
    Note { text: String },
    /// What it thought, when that came with words.
    Thought { text: String },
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
            } else if is_server_use(block) && block["id"] == step {
                // A step run by Anthropic's servers, or by an MCP server Claude reaches itself.
                let mut was = found.take().unwrap_or_default();
                was.name = server_tool_name(block);
                was.input = block["input"].clone();
                found = Some(was);
            } else if let Some((_, failed)) = server_result(block).filter(|(id, _)| *id == step) {
                // Its answer comes in the same message, not from a step of Claude Code's.
                let mut was = found.take().unwrap_or_default();
                was.content = block["content"].clone();
                was.failed = failed;
                was.answered = true;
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
    let cut = cut_hunks(&mut hunks);
    Detail::Diff { path, added, removed, hunks, cut }
}

/// Long changes are cut, the count says the whole. Whether any was.
fn cut_hunks(hunks: &mut Vec<Hunk>) -> bool {
    let mut left = LINES;
    let mut cut = false;
    for hunk in hunks.iter_mut() {
        if hunk.lines.len() > left {
            hunk.lines.truncate(left);
            cut = true;
        }
        left -= hunk.lines.len();
    }
    hunks.retain(|hunk| !hunk.lines.is_empty());
    cut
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
                        Some("thinking") => {
                            let text = block["thinking"].as_str().unwrap_or_default().trim();
                            if !text.is_empty() {
                                items.push(HelperItem::Thought { text: text.to_string() });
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
    // Its last words are its answer, shown apart: unless it handed back another answer, and
    // they stay among its notes.
    let mut last = None;
    if let Some(HelperItem::Note { text }) = items.last()
        && handed.as_ref().is_none_or(|handed| handed == text)
    {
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

/// The text of a step's answer: a string, or the text parts of a list. A server step's answer
/// is structured: pages found (`title`, `url`), what code printed (`stdout`, `stderr`), an error.
fn answer_text(content: &Value) -> Option<String> {
    let text = match content {
        Value::String(text) => text.clone(),
        Value::Array(parts) => parts.iter().filter_map(part_text).collect::<Vec<_>>().join("\n"),
        Value::Object(_) => part_text(content).unwrap_or_default(),
        _ => return None,
    };
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_string())
}

/// One part of an answer, as text.
fn part_text(part: &Value) -> Option<String> {
    let text = |key: &str| part[key].as_str().map(str::trim).filter(|text| !text.is_empty());
    if let Some(said) = text("text") {
        return Some(said.to_string());
    }
    // A page found or fetched: its title and where it is, and what was fetched of it.
    if let Some(url) = text("url") {
        let title = text("title").or_else(|| part["content"]["title"].as_str().map(str::trim).filter(|title| !title.is_empty()));
        let mut said = match title {
            Some(title) => format!("{title}\n{url}"),
            None => url.to_string(),
        };
        if let Some(fetched) = part["content"]["source"]["data"].as_str().map(str::trim).filter(|data| !data.is_empty()) {
            said = format!("{said}\n\n{fetched}");
        }
        return Some(said);
    }
    // What code printed, and how it ended.
    if part.get("stdout").is_some() || part.get("stderr").is_some() || part.get("return_code").is_some() {
        let mut said: Vec<String> = [text("stdout"), text("stderr")].into_iter().flatten().map(str::to_string).collect();
        if let Some(code) = part["return_code"].as_i64().filter(|code| *code != 0) {
            said.push(format!("Exit code {code}"));
        }
        // Files it made, by id.
        let made = part["content"].as_array().into_iter().flatten().filter_map(|file| file["file_id"].as_str()).collect::<Vec<_>>();
        if !made.is_empty() {
            said.push(format!("Files: {}", made.join(", ")));
        }
        return (!said.is_empty()).then(|| said.join("\n"));
    }
    // Tools a search found.
    if let Some(tools) = part["tool_references"].as_array() {
        let names: Vec<&str> = tools.iter().filter_map(|tool| tool["tool_name"].as_str()).collect();
        return (!names.is_empty()).then(|| names.join("\n"));
    }
    // A file the sandbox's editor read.
    if let Some(file) = text("content") {
        return Some(file.to_string());
    }
    if let Some(code) = text("error_code") {
        return Some(format!("Error: {code}"));
    }
    // A list of these, nested (`code_execution_result.content`, an MCP answer's parts).
    part["content"].as_array().map(|parts| parts.iter().filter_map(part_text).collect::<Vec<_>>().join("\n")).filter(|text| !text.is_empty())
}

/// A step that a server runs and answers in the same message: one of Anthropic's own tools
/// (`server_tool_use`), or a tool of an MCP server the model reaches itself (`mcp_tool_use`).
/// Neither asks Ruddy first.
pub fn is_server_use(block: &Value) -> bool {
    matches!(block["type"].as_str(), Some("server_tool_use" | "mcp_tool_use"))
}

/// The name a server step goes by in the thread: as Claude Code's own tool that does the same,
/// or, for an MCP server's, as Claude Code names those (`mcp__<server>__<tool>`).
pub fn server_tool_name(block: &Value) -> String {
    let name = block["name"].as_str().unwrap_or("tool");
    if block["type"] == "mcp_tool_use" {
        let server = block["server_name"].as_str().unwrap_or("server");
        return format!("mcp__{server}__{name}");
    }
    match name {
        "web_search" => "WebSearch",
        "web_fetch" => "WebFetch",
        "code_execution" | "bash_code_execution" => "Bash",
        "text_editor_code_execution" => "Edit",
        name if name.starts_with("tool_search") => "ToolSearch",
        other => other,
    }
    .to_string()
}

/// A server step's answer, in the message that ran it: the step's id, and whether it failed.
pub fn server_result(block: &Value) -> Option<(&str, bool)> {
    let kind = block["type"].as_str()?;
    if kind != "mcp_tool_result" && !kind.ends_with("_tool_result") {
        return None;
    }
    let id = block["tool_use_id"].as_str()?;
    let content = &block["content"];
    let failed = block["is_error"] == true
        || content["type"].as_str().is_some_and(|kind| kind.ends_with("_error"))
        || content["return_code"].as_i64().is_some_and(|code| code != 0);
    Some((id, failed))
}

/// Where a step's detail is kept, for agents whose own records Ruddy cannot read back: in the
/// thread's folder beside what its commands printed (`outputs.rs`), so it goes with the thread.
fn stored(dir: &Path, thread_id: &str, step_id: &str) -> Option<PathBuf> {
    let stem: String = step_id.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-')).take(80).collect();
    (is_name(thread_id) && !stem.is_empty()).then(|| dir.join(thread_id).join(format!("{stem}.detail.json")))
}

/// Keeps a step's detail for when it is opened. Nothing to show is not kept.
pub fn keep(dir: &Path, thread_id: &str, step_id: &str, detail: &Detail) {
    if *detail == Detail::Nothing {
        return;
    }
    let Some(path) = stored(dir, thread_id, step_id) else { return };
    let written = serde_json::to_vec(detail)
        .map_err(std::io::Error::other)
        .and_then(|bytes| path.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|_| std::fs::write(&path, bytes)));
    if let Err(err) = written {
        eprintln!("ruddy: could not keep what {step_id} did: {err}");
    }
}

/// A step's detail, as kept.
pub fn read(dir: &Path, thread_id: &str, step_id: &str) -> Option<Detail> {
    let bytes = std::fs::read(stored(dir, thread_id, step_id)?).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// Gives a fork copies of the details of the steps it takes along.
pub fn carry(dir: &Path, from: &str, to: &str, items: &[Item]) {
    for item in items {
        let Item::Tool { id, .. } = item else { continue };
        let (Some(source), Some(target)) = (stored(dir, from, id), stored(dir, to, id)) else { continue };
        if !source.is_file() {
            continue;
        }
        let copied = target.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|_| std::fs::copy(&source, &target));
        if let Err(err) = copied {
            eprintln!("ruddy: could not keep what {id} did for {to}: {err}");
        }
    }
}

/// What a step returned, as text. None when it returned nothing.
pub fn text(raw: &str) -> Option<Detail> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    let (text, cut) = cut_text(raw);
    Some(Detail::Text { text, cut })
}

/// The lines a step read, as its agent was shown them: after an optional
/// "Showing lines X-Y of Z" line, numbered lines or plain ones. The marks count the lines.
pub fn read_text(path: &str, raw: &str, cwd: &str) -> Option<(Detail, Option<Marks>)> {
    if raw.trim().is_empty() {
        return None;
    }
    let (shown, rest) = match raw.split_once('\n') {
        Some((first, rest)) => match showing(first) {
            Some(shown) => (Some(shown), rest),
            None => (None, raw),
        },
        None => (showing(raw), if showing(raw).is_some() { "" } else { raw }),
    };
    let (from, lines) = match numbered(rest) {
        Some((from, lines)) => (from, lines),
        None => {
            let mut lines: Vec<String> = rest.lines().map(str::to_string).collect();
            if lines.last().is_some_and(|line| line.is_empty()) {
                lines.pop();
            }
            (shown.map_or(1, |(from, _)| from), lines)
        }
    };
    let count = lines.len() as u32;
    let cut = lines.len() > LINES;
    let lines = lines.into_iter().take(LINES).collect();
    let marks = (count > 0).then(|| Marks { lines: Some(count), ..Marks::default() });
    Some((Detail::Read { path: shown_path(path, cwd), from, lines, total: shown.and_then(|(_, total)| total), cut }, marks))
}

/// "Showing lines 12-40 of 80": where the lines start, and how long the file is.
fn showing(line: &str) -> Option<(u64, Option<u64>)> {
    let rest = line.trim().strip_prefix("Showing lines ")?;
    let (range, total) = match rest.split_once(" of ") {
        Some((range, total)) => (range, total.trim().trim_end_matches(|c: char| !c.is_ascii_digit()).parse().ok()),
        None => (rest, None),
    };
    let from = range.split(['-', '–']).next()?.trim().parse().ok()?;
    Some((from, total))
}

/// A change as a unified diff (`@@ -a,b +c,d @@` and lines that start with "+", "-" or " ").
/// File headers are passed over; lines before any `@@` start at line 1. The marks count the
/// whole change, before a long one is cut.
pub fn unified_diff(path: &str, raw_diff: &str, cwd: &str) -> Option<(Detail, Option<Marks>)> {
    let mut hunks: Vec<Hunk> = Vec::new();
    // Lines the current hunk has still to come, old and new, when its head said.
    let mut left: (u64, u64) = (0, 0);
    for line in raw_diff.lines() {
        if left != (0, 0) {
            let Some(hunk) = hunks.last_mut() else { break };
            let line = match line.chars().next() {
                Some('\\') => continue,
                Some('+') => {
                    left.1 = left.1.saturating_sub(1);
                    line.to_string()
                }
                Some('-') => {
                    left.0 = left.0.saturating_sub(1);
                    line.to_string()
                }
                // A context line whose space an editor took off.
                Some(' ') | None => {
                    left = (left.0.saturating_sub(1), left.1.saturating_sub(1));
                    format!(" {}", line.strip_prefix(' ').unwrap_or(line))
                }
                Some(_) => {
                    left = (left.0.saturating_sub(1), left.1.saturating_sub(1));
                    format!(" {line}")
                }
            };
            hunk.lines.push(line);
            continue;
        }
        if let Some((old_start, old_count, new_start, new_count)) = hunk_head(line) {
            hunks.push(Hunk { old_start, new_start, lines: Vec::new() });
            left = (old_count, new_count);
            continue;
        }
        let header = ["--- ", "+++ ", "diff ", "index ", "new file mode", "deleted file mode", "similarity ", "rename ", "\\"];
        if header.iter().any(|head| line.starts_with(head)) {
            continue;
        }
        if line.starts_with(['+', '-', ' ']) {
            if hunks.is_empty() {
                hunks.push(Hunk { old_start: 1, new_start: 1, lines: Vec::new() });
            }
            hunks.last_mut()?.lines.push(line.to_string());
        }
    }
    hunks.retain(|hunk| !hunk.lines.is_empty());
    if hunks.is_empty() {
        return None;
    }
    let (added, removed) = counted(&hunks);
    let cut = cut_hunks(&mut hunks);
    let marks = (added > 0 || removed > 0).then(|| Marks { added: Some(added), removed: Some(removed), ..Marks::default() });
    Some((Detail::Diff { path: shown_path(path, cwd), added, removed, hunks, cut }, marks))
}

/// `@@ -12,3 +12,4 @@`: where a hunk starts in the old file and the new, and how many lines of each.
fn hunk_head(line: &str) -> Option<(u64, u64, u64, u64)> {
    let rest = line.strip_prefix("@@ -")?;
    let (ranges, _) = rest.split_once(" @@")?;
    let (old, new) = ranges.split_once(" +")?;
    let range = |range: &str| -> Option<(u64, u64)> {
        match range.split_once(',') {
            Some((start, count)) => Some((start.parse().ok()?, count.parse().ok()?)),
            None => Some((range.parse().ok()?, 1)),
        }
    };
    let ((old_start, old_count), (new_start, new_count)) = (range(old)?, range(new)?);
    Some((old_start, old_count, new_start, new_count))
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
    fn a_helper_s_thoughts_are_among_its_work_and_a_handback_keeps_its_last_note() {
        let dir = tempdir();
        let record = write(
            dir.path(),
            "s.jsonl",
            &[
                used("h1", "Agent", json!({ "prompt": "Count the tests.", "run_in_background": true })),
                answered("h1", json!([{ "type": "text", "text": "launched" }]), json!({ "status": "async_launched", "agentId": "th" })),
            ],
        );
        std::fs::create_dir_all(dir.path().join("s/subagents")).unwrap();
        write(
            &dir.path().join("s/subagents"),
            "agent-th.jsonl",
            &[
                json!({ "type": "user", "message": { "content": "Count the tests." } }),
                json!({ "type": "assistant", "message": { "content": [
                    { "type": "thinking", "thinking": "", "signature": "x" },
                    { "type": "thinking", "thinking": " Look in tests/ first. ", "signature": "x" },
                    { "type": "text", "text": "Found 12." },
                    { "type": "tool_use", "id": "g1", "name": "SubagentHandback", "input": { "message": "There are 12 tests." } },
                ] } }),
            ],
        );
        let found = find(&record, "h1").unwrap();
        let Detail::Helper { items, said, .. } = detail(&found, "h1", &record, "/p") else { panic!() };
        assert_eq!(items, vec![HelperItem::Thought { text: "Look in tests/ first.".into() }, HelperItem::Note { text: "Found 12.".into() }]);
        assert_eq!(said.as_deref(), Some("There are 12 tests."));
        assert_eq!(serde_json::to_value(&items[0]).unwrap(), json!({ "kind": "thought", "text": "Look in tests/ first." }));
    }

    /// A server step and its answer are in one assistant entry: found by the step's id, its
    /// structured answer read as text.
    #[test]
    fn a_server_step_opens_with_its_answer() {
        let dir = tempdir();
        let record = write(
            dir.path(),
            "s.jsonl",
            &[
                json!({ "type": "assistant", "message": { "content": [
                    { "type": "server_tool_use", "id": "srv1", "name": "web_search", "input": { "query": "tauri" } },
                    { "type": "web_search_tool_result", "tool_use_id": "srv1", "content": [
                        { "type": "web_search_result", "title": "Tauri 3", "url": "https://tauri.app/blog", "encrypted_content": "xx" },
                        { "type": "web_search_result", "url": "https://v2.tauri.app" },
                    ] },
                    { "type": "server_tool_use", "id": "srv2", "name": "code_execution", "input": { "code": "print(1)" } },
                    { "type": "code_execution_tool_result", "tool_use_id": "srv2", "content": { "type": "code_execution_result", "stdout": "1\n", "stderr": "warn", "return_code": 2, "content": [] } },
                    { "type": "server_tool_use", "id": "srv3", "name": "web_fetch", "input": { "url": "https://x.test" } },
                    { "type": "web_fetch_tool_result", "tool_use_id": "srv3", "content": { "type": "web_fetch_tool_result_error", "error_code": "url_not_accessible" } },
                ] } }),
                json!({ "type": "assistant", "message": { "content": [
                    { "type": "mcp_tool_use", "id": "mcp1", "name": "lookup", "server_name": "docs", "input": {} },
                    { "type": "mcp_tool_result", "tool_use_id": "mcp1", "is_error": false, "content": [{ "type": "text", "text": "Found it." }] },
                ] } }),
            ],
        );
        let found = find(&record, "srv1").unwrap();
        assert_eq!((found.name.as_str(), found.answered, found.failed), ("WebSearch", true, false));
        let look = |step: &str| detail(&find(&record, step).unwrap(), step, &record, "/p");
        assert_eq!(look("srv1"), Detail::Text { text: "Tauri 3\nhttps://tauri.app/blog\nhttps://v2.tauri.app".into(), cut: false });
        assert_eq!(look("srv2"), Detail::Text { text: "1\nwarn\nExit code 2".into(), cut: false });
        assert!(find(&record, "srv2").unwrap().failed);
        assert!(find(&record, "srv3").unwrap().failed);
        assert_eq!(look("srv3"), Detail::Text { text: "Error: url_not_accessible".into(), cut: false });
        let mcp = find(&record, "mcp1").unwrap();
        assert_eq!((mcp.name.as_str(), mcp.failed), ("mcp__docs__lookup", false));
        assert_eq!(look("mcp1"), Detail::Text { text: "Found it.".into(), cut: false });
        // A step of Claude Code's own is not taken for a server's answer.
        assert_eq!(server_result(&json!({ "type": "tool_result", "tool_use_id": "x" })), None);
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

    fn tool(id: &str) -> Item {
        Item::Tool {
            id: id.into(),
            at: 0,
            name: "Edit".into(),
            summary: "Edited a.ts".into(),
            state: ToolState::Ok,
            pictures: Vec::new(),
            sent_files: None,
            page: None,
            app: None,
            run: None,
            marks: None,
        }
    }

    #[test]
    fn a_kept_detail_is_read_back_and_carried_to_a_fork() {
        let dir = tempdir();
        let diff = Detail::Diff {
            path: "a.ts".into(),
            added: 1,
            removed: 1,
            hunks: vec![Hunk { old_start: 3, new_start: 3, lines: vec!["-b".into(), "+B".into()] }],
            cut: false,
        };
        let helper = Detail::Helper {
            task: "Look".into(),
            items: vec![
                HelperItem::Thought { text: "Hm".into() },
                HelperItem::Step { id: "s1".into(), name: "Read".into(), summary: "Read a".into(), state: ToolState::Ok, marks: None },
            ],
            said: Some("Done".into()),
            running: false,
        };
        keep(dir.path(), "t1", "call_1", &diff);
        keep(dir.path(), "t1", "call_2", &helper);
        keep(dir.path(), "t1", "call_3", &Detail::Nothing);
        assert_eq!(read(dir.path(), "t1", "call_1"), Some(diff));
        assert_eq!(read(dir.path(), "t1", "call_2"), Some(helper));
        assert_eq!(read(dir.path(), "t1", "call_3"), None);
        assert!(dir.path().join("t1/call_1.detail.json").is_file());

        carry(dir.path(), "t1", "t2", &[tool("call_1"), tool("call_3")]);
        assert!(matches!(read(dir.path(), "t2", "call_1"), Some(Detail::Diff { .. })));
        assert!(!dir.path().join("t2/call_3.detail.json").exists());
        // Kept beside what commands printed: forgetting the thread forgets them too.
        crate::outputs::forget(dir.path(), "t1");
        assert!(read(dir.path(), "t1", "call_1").is_none() && read(dir.path(), "t2", "call_1").is_some());
    }

    #[test]
    fn names_that_are_not_names_keep_and_read_nothing() {
        let dir = tempdir();
        let text = Detail::Text { text: "x".into(), cut: false };
        keep(dir.path(), "../t1", "call_1", &text);
        keep(dir.path(), "t1", "///", &text);
        assert!(std::fs::read_dir(dir.path()).unwrap().next().is_none());
        // A step's id is cut down to its safe letters: it cannot climb out of the folder.
        keep(dir.path(), "t1", "../../evil", &text);
        assert!(dir.path().join("t1/evil.detail.json").is_file());
        assert_eq!(read(dir.path(), "t1", "../../evil"), Some(text));
        assert_eq!(read(dir.path(), "..", "evil"), None);
        carry(dir.path(), "t1", "../t9", &[tool("evil")]);
        assert!(!dir.path().parent().unwrap().join("t9").exists());
    }

    #[test]
    fn a_unified_diff_becomes_hunks_and_counts_all_of_it() {
        let raw = "diff --git a/src/a.ts b/src/a.ts\nindex 1..2 100644\n--- a/src/a.ts\n+++ b/src/a.ts\n@@ -3,3 +3,4 @@ fn x\n a\n--b\n+B\n+C\n\n@@ -20 +21 @@\n-old\n+new\n\\ No newline at end of file\n";
        let (detail, marks) = unified_diff("/p/src/a.ts", raw, "/p").unwrap();
        assert_eq!(
            detail,
            Detail::Diff {
                path: "src/a.ts".into(),
                added: 3,
                removed: 2,
                hunks: vec![
                    Hunk { old_start: 3, new_start: 3, lines: vec![" a".into(), "--b".into(), "+B".into(), "+C".into(), " ".into()] },
                    Hunk { old_start: 20, new_start: 21, lines: vec!["-old".into(), "+new".into()] },
                ],
                cut: false,
            }
        );
        assert_eq!(marks, Some(Marks { added: Some(3), removed: Some(2), ..Marks::default() }));
        // Lines with no hunk head start at line 1.
        let (detail, _) = unified_diff("b.ts", "+x\n y\n", "/p").unwrap();
        assert!(matches!(detail, Detail::Diff { added: 1, removed: 0, ref hunks, .. } if hunks[0].new_start == 1 && hunks[0].lines.len() == 2));
        assert_eq!(unified_diff("b.ts", "nothing changed", "/p"), None);
        // A long change is cut; the marks still count all of it.
        let long = format!("@@ -0,0 +1,{n} @@\n{}", "+l\n".repeat(LINES + 10), n = LINES + 10);
        let (detail, marks) = unified_diff("c.ts", &long, "/p").unwrap();
        let Detail::Diff { added, hunks, cut, .. } = detail else { panic!() };
        assert_eq!((added, hunks[0].lines.len(), cut), ((LINES + 10) as u32, LINES, true));
        assert_eq!(marks.and_then(|marks| marks.added), Some((LINES + 10) as u32));
    }

    #[test]
    fn a_read_is_read_from_numbered_or_plain_lines() {
        let (detail, marks) = read_text("/p/a.rs", "Showing lines 12-13 of 80\n    12\tone\n    13\ttwo\n", "/p").unwrap();
        assert_eq!(detail, Detail::Read { path: "a.rs".into(), from: 12, lines: vec!["one".into(), "two".into()], total: Some(80), cut: false });
        assert_eq!(marks, Some(Marks { lines: Some(2), ..Marks::default() }));
        let (detail, _) = read_text("a.rs", "Showing lines 5-6 of 9\nfive\nsix", "/p").unwrap();
        assert_eq!(detail, Detail::Read { path: "a.rs".into(), from: 5, lines: vec!["five".into(), "six".into()], total: Some(9), cut: false });
        let (detail, marks) = read_text("a.rs", "plain\nwords\n", "/p").unwrap();
        assert_eq!(detail, Detail::Read { path: "a.rs".into(), from: 1, lines: vec!["plain".into(), "words".into()], total: None, cut: false });
        assert_eq!(marks.and_then(|marks| marks.lines), Some(2));
        assert_eq!(read_text("a.rs", "  \n", "/p"), None);
        assert_eq!(text(" said \n"), Some(Detail::Text { text: "said".into(), cut: false }));
        assert_eq!(text(""), None);
    }
}
