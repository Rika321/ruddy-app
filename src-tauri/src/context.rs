//! How full a thread's context is: the count behind the ring in the box.
//!
//! Each agent says it as it works, and its runner keeps the last count with the thread
//! (`Thread::tokens`), measured the way the agent's own window measures it: Claude Code in
//! each reply's usage and the turn's result (`runner.rs`), Codex after every reply
//! (`codex.rs`), DeepSeek Harness after every reply (`dsh.rs`), Pi at each reply and at the
//! end of a turn (`pi.rs`).
//!
//! A thread from before Ruddy kept count gets one from the agent's own record of the session
//! when Ruddy starts (`backfill`): Claude Code's and Pi's session files, Codex's rollout.
//! Nothing is sent to a model. Where the record cannot say it, Claude Code is asked the way
//! Status asks it, which costs nothing either. The harness's record is read at the end of
//! each of its turns (`dsh/record.rs`), for where it compacts and whether it did.
//!
//! Each agent compacts the conversation by itself; Ruddy never does. It shows where, and says
//! in the thread when it happened.
//!
//! Where Claude Code compacts is Claude Code's to say, and it can move: a window set with
//! `/autocompact` (saved per model in its settings), or a smaller one it picks for the model on
//! "auto" (2.1.334 picks 400k for 1M models on some accounts). So its runner asks it at the end
//! of every turn, which costs nothing, and the window it names is the one the ring measures
//! against, as in Claude's own app (`claude_said`). The model's window from a run's start or
//! result never widens it (`claude_window_known`).

use crate::sys::RealPath;
use crate::model::{Thread, Tokens};
use crate::{pi, runner, update_thread, AppState};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Manager, Runtime};

/// What Claude Code keeps free below the model's window: it compacts once the rest is used.
pub const CLAUDE_BUFFER: u64 = 33_000;

/// What Pi keeps free unless its settings say otherwise: it compacts once the rest is used.
pub const PI_RESERVE: u64 = 16_384;

/// How full the context is, by Claude Code's own measure (its status line's `used_percentage`):
/// all the last request read, from the cache or not. What it wrote is not counted.
pub fn claude_used(usage: &Value) -> Option<u64> {
    let read: u64 = ["input_tokens", "cache_creation_input_tokens", "cache_read_input_tokens"]
        .iter()
        .filter_map(|part| usage[*part].as_u64())
        .sum();
    (read > 0).then_some(read)
}

/// Where Claude Code compacts by itself, when it has not said: its buffer below the window.
pub fn claude_compacts_at(window: u64) -> Option<u64> {
    window.checked_sub(CLAUDE_BUFFER).filter(|at| *at > 0)
}

/// Where Codex compacts by itself. The window it reports is 95% of the model's own, and it
/// compacts at 90% of the model's own: 244.8k of a 258.4k window.
pub fn codex_compacts_at(window: u64) -> u64 {
    (window as f64 / 0.95 * 0.9).round() as u64
}

/// How full the context is, by Pi's own measure (`calculateContextTokens`): all of the last reply.
pub fn pi_used(usage: &Value) -> Option<u64> {
    let total = usage["totalTokens"].as_u64().filter(|total| *total > 0).unwrap_or_else(|| {
        ["input", "output", "cacheRead", "cacheWrite"].iter().filter_map(|part| usage[*part].as_u64()).sum()
    });
    (total > 0).then_some(total)
}

/// Where Pi compacts by itself: once only `reserve` tokens are left.
pub fn pi_compacts_at(window: u64, reserve: u64) -> Option<u64> {
    window.checked_sub(reserve).filter(|at| *at > 0)
}

/// What Pi keeps free before it compacts, on a model (`provider/id`), with its own folder at
/// `home`: its settings for the project laid over the user's, as Pi lays them. Pi reads the
/// project's only when it trusts the project.
pub fn pi_reserve(cwd: &str, home: Option<&Path>, model: Option<&str>) -> u64 {
    let mut files = Vec::new();
    if let Some(home) = home {
        if pi_trusts(Path::new(cwd), home) {
            files.push(Path::new(cwd).join(".pi").join("settings.json"));
        }
        files.push(home.join("settings.json"));
    }
    pi_reserve_in(&files, model)
}

/// Whether Pi trusts the project in `cwd`, and so reads its settings: by its `trust.json`,
/// where the nearest folder named decides, or else by the user's `defaultProjectTrust`. A run
/// of Ruddy's has no one Pi could ask, so Pi takes any other project as one it does not trust.
fn pi_trusts(cwd: &Path, home: &Path) -> bool {
    let read = |name: &str| std::fs::read_to_string(home.join(name)).ok().and_then(|text| serde_json::from_str::<Value>(&text).ok()).unwrap_or_default();
    let decided = read("trust.json");
    let place = cwd.real_path().unwrap_or_else(|_| cwd.to_path_buf());
    let nearest = place.ancestors().find_map(|folder| decided.get(folder.to_string_lossy().as_ref()).and_then(Value::as_bool));
    nearest.unwrap_or_else(|| read("settings.json")["defaultProjectTrust"] == "always")
}

/// As Pi reads it (`getCompactionReserveTokens`), from settings files that come first where they
/// say the same: the model's own entry, then the plain setting, then Pi's default.
fn pi_reserve_in(files: &[PathBuf], model: Option<&str>) -> u64 {
    let said: Vec<Value> = files
        .iter()
        .filter_map(|path| serde_json::from_str::<Value>(&std::fs::read_to_string(path).ok()?).ok())
        .map(|settings| settings["compaction"].clone())
        .collect();
    let own = model.and_then(|model| said.iter().find_map(|compaction| compaction["modelOverrides"][model]["reserveTokens"].as_u64()));
    own.or_else(|| said.iter().find_map(|compaction| compaction["reserveTokens"].as_u64())).unwrap_or(PI_RESERVE)
}

/// How much of its window DeepSeek Harness fills before it compacts by itself
/// (`compaction-basic`'s `thresholdRatio`).
pub const DSH_SHARE: f64 = 0.8;

/// What the harness keeps free beside what a reply may write (`compaction-basic`'s `headroomTokens`).
pub const DSH_HEADROOM: u64 = 65_536;

/// Where DeepSeek Harness compacts by itself: at a share of the window, or sooner when what a
/// reply may write (`reserve`) and its headroom would not fit above that. 727,040 of a
/// 1,048,576 window for its DeepSeek models, which may write 256,000.
pub fn dsh_compacts_at(window: u64, reserve: u64) -> Option<u64> {
    let budget = window.checked_sub(reserve)?.checked_sub(DSH_HEADROOM)?;
    let at = ((window as f64 * DSH_SHARE).floor() as u64).min(budget);
    (at > 0).then_some(at)
}

/// The thread's notice after an agent compacted, when it said how full the conversation was before.
pub fn compacted_from(before: Option<u64>) -> String {
    match before.filter(|before| *before > 0) {
        Some(before) => format!("Conversation compacted, down from {} tokens.", runner::tokens(before)),
        None => "Conversation compacted.".to_string(),
    }
}

/// The count in Claude Code's answer to `get_context_usage`: what is in use, the window, and
/// where it compacts by itself (nowhere, when the user turned that off).
pub fn from_claude_report(body: &Value) -> Option<Tokens> {
    let used = body["totalTokens"].as_u64()?;
    let window = body["maxTokens"].as_u64().or(body["rawMaxTokens"].as_u64()).filter(|window| *window > 0)?;
    let compacts_at = if body["isAutoCompactEnabled"] == false {
        None
    } else {
        body["autoCompactThreshold"].as_u64().filter(|at| *at > 0 && *at <= window).or_else(|| claude_compacts_at(window))
    };
    Some(Tokens { context: used, window: Some(window), compacts_at, ..Default::default() })
}

/// Takes a new count for the thread: how full it is, the window and where it compacts. What
/// the thread has read and written over all its turns stays as it was.
pub fn keep(thread: &mut Thread, said: &Tokens) {
    let count = thread.tokens.get_or_insert_with(Tokens::default);
    count.context = said.context;
    if said.window.is_some() {
        count.window = said.window;
        count.compacts_at = said.compacts_at;
    }
}

/// The model's window and where the agent compacts, now that the run has said which model it
/// is on: a change of model brings its own window.
pub fn window_known(thread: &mut Thread, window: u64, compacts_at: Option<u64>) {
    let count = thread.tokens.get_or_insert_with(Tokens::default);
    count.window = Some(window);
    count.compacts_at = compacts_at.filter(|at| *at <= window);
}

/// The window a Claude Code run names for its model, at the run's start or in its result.
/// What Claude Code said at the end of a turn may be smaller (`claude_said`): that stands until
/// the model changes, or Claude Code says another.
pub fn claude_window_known(thread: &mut Thread, window: u64, model_changed: bool) {
    let had = thread.tokens.as_ref().and_then(|count| count.window);
    if !model_changed && had.is_some_and(|had| had < window) {
        return;
    }
    let at = thread.tokens.as_ref().and_then(|count| count.compacts_at).filter(|at| *at < window);
    window_known(thread, window, at.or_else(|| claude_compacts_at(window)));
}

/// Who chose Claude Code's window, in its answer to `get_context_usage`: `settings` (the user,
/// with /autocompact), `model-default`, `env`, or Claude Code itself on "auto".
fn picked_by_claude(source: Option<&str>) -> bool {
    !matches!(source, None | Some("settings" | "model-default" | "env" | "unknown-model"))
}

/// Said once in a thread whose window Claude Code made smaller by itself.
const ON_AUTO: &str = "is on auto, which now";

/// Claude Code's own word at the end of a turn on where it compacts: the window it measures
/// against and the point in it. How full the thread is stays as the replies counted it. When
/// Claude Code made the window smaller by itself, the thread says so once, as Claude's app does.
pub fn claude_said(thread: &mut Thread, said: &Tokens, source: Option<&str>) {
    let Some(now) = said.window else { return };
    let was = thread.tokens.as_ref().and_then(|count| count.window);
    let count = thread.tokens.get_or_insert_with(Tokens::default);
    count.window = Some(now);
    count.compacts_at = said.compacts_at;
    let told = thread.items.iter().any(|item| matches!(item, crate::model::Item::Notice { text, .. } if text.contains(ON_AUTO)));
    if let Some(was) = was.filter(|was| now < *was && picked_by_claude(source) && !told) {
        let (now, was) = (runner::tokens(now), runner::tokens(was));
        thread.notice(format!("This thread {ON_AUTO} compacts near {now} tokens instead of {was}. To opt out, use the Context card or run /autocompact {was}."));
    }
}

/// What Claude Code says in the thread of its own about its window, when it says it: kept once.
pub fn claude_told(thread: &mut Thread, text: &str) {
    if !thread.items.iter().any(|item| matches!(item, crate::model::Item::Notice { text, .. } if text.contains(ON_AUTO))) {
        thread.notice(text.trim());
    }
}

/// The window the agent said for this model on any thread of Ruddy's.
pub fn known_window(threads: &[Thread], agent: &str, model: &str) -> Option<u64> {
    threads
        .iter()
        .filter(|thread| thread.agent == agent && thread.model.as_deref() == Some(model))
        .find_map(|thread| thread.tokens.as_ref().and_then(|count| count.window))
}

/// As `known_window`, from the app's own threads. Holds the store only for the look.
pub fn window_for<R: Runtime>(app: &AppHandle<R>, agent: &str, model: &str) -> Option<u64> {
    let state = app.state::<AppState>();
    let store = state.store.lock().unwrap();
    known_window(&store.data.threads, agent, model)
}

/// The window Claude Code said in a turn's result, for the model the turn ran on. A turn that
/// also used another model for a small job (a title, say) lists both.
pub fn claude_window(result: &Value, model: Option<&str>) -> Option<u64> {
    let models = result["modelUsage"].as_object()?;
    let window_of = |entry: &Value| entry["contextWindow"].as_u64().filter(|window| *window > 0);
    model
        .and_then(|model| models.get(model).and_then(window_of))
        .or_else(|| models.values().filter_map(window_of).max())
}

/// The thread's notice after Claude Code compacted, once it has said how full it is now.
pub fn compacted_note(before: Option<u64>, now: u64) -> String {
    match before {
        Some(before) => format!("Conversation compacted: {} tokens now, down from {}.", runner::tokens(now), runner::tokens(before)),
        None => format!("Conversation compacted: {} tokens now.", runner::tokens(now)),
    }
}

/// One part of what fills the context, for the card that shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Part {
    pub name: String,
    pub tokens: u64,
    /// `used`, or `buffer` for what the agent keeps free to compact in.
    pub kind: String,
}

/// How full a thread's context is, for the card: the count, and what fills it where the agent says.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Figures {
    pub used: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub window: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub compacts_at: Option<u64>,
    pub parts: Vec<Part>,
    /// Who chose the window, where the agent says (Claude Code's `autocompactSource`): the
    /// Context card offers Claude's choice of window by it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

impl Figures {
    pub fn of(count: &Tokens) -> Self {
        Self { used: count.context, window: count.window, compacts_at: count.compacts_at, parts: Vec::new(), source: None }
    }
}

/// What fills Claude Code's context, the largest first, from its answer to `get_context_usage`.
/// Tools it has not loaded take no room, and the free space is the card's own to draw.
pub fn claude_parts(body: &Value) -> Vec<Part> {
    let mut used: Vec<Part> = Vec::new();
    let mut buffer: Vec<Part> = Vec::new();
    for part in body["categories"].as_array().into_iter().flatten() {
        let (Some(name), Some(count)) = (part["name"].as_str(), part["tokens"].as_u64().filter(|count| *count > 0)) else {
            continue;
        };
        let deferred = part["isDeferred"] == true || part["kind"] == "deferred";
        match part["kind"].as_str() {
            _ if deferred => {}
            Some("free") => {}
            Some("buffer") => buffer.push(Part { name: name.to_string(), tokens: count, kind: "buffer".into() }),
            // Older answers had no kind: the free space is the one part that is not in use.
            None if name == "Free space" => {}
            _ => used.push(Part { name: name.to_string(), tokens: count, kind: "used".into() }),
        }
    }
    used.sort_by(|a, b| b.tokens.cmp(&a.tokens));
    used.extend(buffer);
    used
}

/// Calls `each` with the file's lines from the last to the first, until it returns true. A
/// record can run to tens of megabytes, and what is wanted is near its end.
fn lines_back(path: &Path, mut each: impl FnMut(&str) -> bool) -> std::io::Result<()> {
    const STEP: u64 = 1 << 20;
    let mut file = File::open(path)?;
    let mut at = file.metadata()?.len();
    // Bytes from `at` on that have not been handed out: a line cut by the last read, then whole lines.
    let mut held: Vec<u8> = Vec::new();
    loop {
        // Before the first newline is the end of a line that started further back, unless this is the file's start.
        let whole_from = if at == 0 { 0 } else { held.iter().position(|byte| *byte == b'\n').map_or(held.len(), |newline| newline + 1) };
        let mut end = held.len();
        let mut i = end;
        while i > whole_from {
            i -= 1;
            if held[i] == b'\n' {
                if i + 1 < end && each(&String::from_utf8_lossy(&held[i + 1..end])) {
                    return Ok(());
                }
                end = i;
            }
        }
        if end > whole_from && each(&String::from_utf8_lossy(&held[whole_from..end])) {
            return Ok(());
        }
        if at == 0 {
            return Ok(());
        }
        held.truncate(whole_from);
        let take = STEP.min(at);
        at -= take;
        file.seek(SeekFrom::Start(at))?;
        let mut before = vec![0; take as usize];
        file.read_exact(&mut before)?;
        before.extend_from_slice(&held);
        held = before;
    }
}

/// A session id goes into a file name, so it must look like one.
fn plain_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 100 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn home() -> Option<PathBuf> {
    crate::sys::home_var().filter(|home| !home.is_empty()).map(PathBuf::from)
}

/// Claude Code's record of a session: `<config>/projects/<folder>/<session>.jsonl`.
pub(crate) fn claude_record(session: &str) -> Option<PathBuf> {
    if !plain_id(session) {
        return None;
    }
    let config = std::env::var_os("CLAUDE_CONFIG_DIR").filter(|dir| !dir.is_empty()).map(PathBuf::from).or_else(|| home().map(|home| home.join(".claude")))?;
    let name = format!("{session}.jsonl");
    std::fs::read_dir(config.join("projects")).ok()?.flatten().map(|folder| folder.path().join(&name)).find(|path| path.is_file())
}

/// What Claude Code's record says of the context at its end.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct ClaudeEnd {
    /// What the last reply of the main agent read, by Claude Code's measure.
    pub used: Option<u64>,
    /// The model that wrote it.
    pub model: Option<String>,
    /// The conversation was compacted after it, so it no longer says how full it is.
    pub compacted: bool,
}

/// Reads the end of a Claude Code record: its last reply's usage, and whether a compaction came after it.
pub fn claude_end(path: &Path) -> Option<ClaudeEnd> {
    let mut end = ClaudeEnd::default();
    lines_back(path, |line| {
        if line.contains("compact_boundary") {
            if let Ok(entry) = serde_json::from_str::<Value>(line) {
                if entry["subtype"] == "compact_boundary" {
                    end.compacted = true;
                }
            }
            return false;
        }
        if !line.contains("\"assistant\"") {
            return false;
        }
        let Ok(entry) = serde_json::from_str::<Value>(line) else { return false };
        // Helper agents keep records of their own; an error Claude Code wrote itself read nothing.
        if entry["type"] != "assistant" || entry["isSidechain"] == true || entry["message"]["model"] == "<synthetic>" {
            return false;
        }
        match claude_used(&entry["message"]["usage"]) {
            Some(used) => {
                end.used = Some(used);
                end.model = entry["message"]["model"].as_str().map(str::to_string);
                true
            }
            None => false,
        }
    })
    .ok()?;
    (end.used.is_some() || end.compacted).then_some(end)
}

/// Codex's record of a session: `<home>/sessions/<year>/<month>/<day>/rollout-<when>-<session>.jsonl`,
/// or under `archived_sessions` once archived.
fn codex_record(session: &str) -> Option<PathBuf> {
    if !plain_id(session) {
        return None;
    }
    let codex = std::env::var_os("CODEX_HOME").filter(|dir| !dir.is_empty()).map(PathBuf::from).or_else(|| home().map(|home| home.join(".codex")))?;
    let tail = format!("-{session}.jsonl");
    fn find(folder: &Path, tail: &str, depth: u8) -> Option<PathBuf> {
        for entry in std::fs::read_dir(folder).ok()?.flatten() {
            let path = entry.path();
            if path.is_dir() {
                if depth > 0 {
                    if let Some(found) = find(&path, tail, depth - 1) {
                        return Some(found);
                    }
                }
            } else if path.file_name().and_then(|name| name.to_str()).is_some_and(|name| name.starts_with("rollout-") && name.ends_with(tail)) {
                return Some(path);
            }
        }
        None
    }
    find(&codex.join("sessions"), &tail, 3).or_else(|| find(&codex.join("archived_sessions"), &tail, 3))
}

/// The last count in a Codex rollout, as `thread/tokenUsage/updated` would have said it.
pub fn codex_end(path: &Path) -> Option<Tokens> {
    let mut found = None;
    lines_back(path, |line| {
        if !line.contains("token_count") {
            return false;
        }
        let Ok(entry) = serde_json::from_str::<Value>(line) else { return false };
        let info = &entry["payload"]["info"];
        if entry["payload"]["type"] != "token_count" || info.is_null() {
            return false;
        }
        let (total, last) = (&info["total_token_usage"], &info["last_token_usage"]);
        let window = info["model_context_window"].as_u64().filter(|window| *window > 0);
        found = Some(Tokens {
            input: total["input_tokens"].as_u64().unwrap_or(0),
            cached: total["cached_input_tokens"].as_u64().unwrap_or(0),
            output: total["output_tokens"].as_u64().unwrap_or(0),
            context: last["total_tokens"].as_u64().unwrap_or(0),
            window,
            compacts_at: window.map(codex_compacts_at),
        });
        true
    })
    .ok()?;
    found.filter(|count| count.context > 0)
}

/// Pi's record of a session: `<home>/sessions/<folder>/<when>_<session>.jsonl`.
fn pi_record(session: &str) -> Option<PathBuf> {
    if !plain_id(session) {
        return None;
    }
    let tail = format!("_{session}.jsonl");
    let sessions = pi::home()?.join("sessions");
    std::fs::read_dir(sessions).ok()?.flatten().find_map(|folder| {
        std::fs::read_dir(folder.path()).ok()?.flatten().map(|entry| entry.path()).find(|path| {
            path.file_name().and_then(|name| name.to_str()).is_some_and(|name| name.ends_with(&tail))
        })
    })
}

/// What Pi's record says at its end: the last reply's count and its model (`provider/id`), or
/// that a compaction came after it, so the count is not known until the next reply.
pub fn pi_end(path: &Path) -> Option<(Option<u64>, Option<String>)> {
    let mut found = None;
    lines_back(path, |line| {
        let Ok(entry) = serde_json::from_str::<Value>(line) else { return false };
        match entry["type"].as_str() {
            Some("compaction") => {
                found = Some((None, None));
                true
            }
            Some("message") => {
                let message = &entry["message"];
                let broken = matches!(message["stopReason"].as_str(), Some("aborted" | "error"));
                if message["role"] != "assistant" || broken {
                    return false;
                }
                let Some(used) = pi_used(&message["usage"]) else { return false };
                let model = match (message["provider"].as_str(), message["model"].as_str()) {
                    (Some(provider), Some(model)) => Some(format!("{provider}/{model}")),
                    _ => None,
                };
                found = Some((Some(used), model));
                true
            }
            _ => false,
        }
    })
    .ok()?;
    found
}

/// The windows of Pi's models, by `provider/id`, as Pi's own list of models has them.
fn pi_windows() -> HashMap<String, u64> {
    let Ok(launch) = pi::Launch::found() else { return HashMap::new() };
    let Ok(listed) = pi::providers::list(&launch) else { return HashMap::new() };
    let mut windows = HashMap::new();
    for provider in listed.providers.as_array().into_iter().flatten() {
        let Some(id) = provider["id"].as_str() else { continue };
        for model in provider["models"].as_array().into_iter().flatten() {
            if let (Some(model), Some(window)) = (model["id"].as_str(), model["context"].as_u64().filter(|window| *window > 0)) {
                windows.insert(format!("{id}/{model}"), window);
            }
        }
    }
    windows
}

/// A thread that has no count yet, and what is needed to find one.
struct Wanting {
    id: String,
    agent: String,
    session: String,
    model: Option<String>,
    cwd: String,
}

/// Gives a count to threads that have none, from the agents' own records of their sessions.
/// Run once, off the main thread, as Ruddy starts. A thread that runs meanwhile counts for itself.
pub fn backfill<R: Runtime>(app: AppHandle<R>) {
    std::thread::spawn(move || {
        let (wanting, mut windows, placed) = {
            let state = app.state::<AppState>();
            let store = state.store.lock().unwrap();
            let data = &store.data;
            // Codex's rollout is its own count, newer than a saved one when a run was cut short: it is always read.
            let wanting: Vec<Wanting> = data
                .threads
                .iter()
                .filter(|thread| thread.agent == "codex" || thread.tokens.as_ref().is_none_or(|count| count.context == 0 && count.window.is_none()))
                .filter_map(|thread| {
                    Some(Wanting {
                        id: thread.id.clone(),
                        agent: thread.agent.clone(),
                        session: thread.session_id.clone()?,
                        model: thread.model.clone(),
                        cwd: data.projects.iter().find(|project| project.id == thread.project_id)?.path.clone(),
                    })
                })
                .collect();
            let mut windows: HashMap<(String, String), u64> = HashMap::new();
            for thread in &data.threads {
                if let (Some(model), Some(window)) = (&thread.model, thread.tokens.as_ref().and_then(|count| count.window)) {
                    windows.insert((thread.agent.clone(), model.clone()), window);
                }
            }
            // Counts kept before Ruddy knew where each agent compacts get that too.
            let placed: Vec<(String, Tokens)> = data
                .threads
                .iter()
                .filter_map(|thread| {
                    let count = thread.tokens.as_ref().filter(|count| count.compacts_at.is_none())?;
                    let window = count.window?;
                    let at = match thread.agent.as_str() {
                        "claude" => claude_compacts_at(window),
                        "codex" => Some(codex_compacts_at(window)),
                        "pi" => pi_compacts_at(window, PI_RESERVE),
                        _ => None,
                    }?;
                    Some((thread.id.clone(), Tokens { context: count.context, window: Some(window), compacts_at: Some(at), ..Default::default() }))
                })
                .collect();
            (wanting, windows, placed)
        };
        let mut pi_known: Option<HashMap<String, u64>> = None;
        let mut found: Vec<(String, Tokens)> = placed;
        // A compacted Claude Code thread is asked, and the window it says serves the others on its model.
        let mut claude: Vec<(&Wanting, ClaudeEnd)> = wanting
            .iter()
            .filter(|thread| thread.agent == "claude")
            .filter_map(|thread| Some((thread, claude_end(&claude_record(&thread.session)?)?)))
            .collect();
        claude.sort_by_key(|(_, end)| !end.compacted);
        for (thread, end) in claude {
            let model = end.model.clone().or_else(|| thread.model.clone());
            let window = model.as_ref().and_then(|model| windows.get(&("claude".to_string(), model.clone()))).copied();
            let count = match (end.used.filter(|_| !end.compacted), window) {
                (Some(used), Some(window)) => Some(Tokens { context: used, window: Some(window), compacts_at: claude_compacts_at(window), ..Default::default() }),
                // Asking costs nothing: Claude Code reads its record and answers, as it does for Status.
                _ => runner::ask(&app, Some(&thread.id), &thread.cwd, Some(&thread.session), model.as_deref(), &[json!({ "subtype": "get_context_usage" })])
                    .pop()
                    .and_then(Result::ok)
                    .and_then(|said| from_claude_report(&said)),
            };
            if let Some(count) = count {
                if let (Some(model), Some(window)) = (model, count.window) {
                    windows.insert(("claude".to_string(), model), window);
                }
                found.push((thread.id.clone(), count));
            }
        }
        for thread in &wanting {
            match thread.agent.as_str() {
                "codex" => {
                    if let Some(count) = codex_record(&thread.session).and_then(|path| codex_end(&path)) {
                        found.push((thread.id.clone(), count));
                    }
                }
                "pi" => {
                    let Some((used, model)) = pi_record(&thread.session).and_then(|path| pi_end(&path)) else { continue };
                    let Some(model) = model.or_else(|| thread.model.clone()) else { continue };
                    let window = windows.get(&("pi".to_string(), model.clone())).copied().or_else(|| pi_known.get_or_insert_with(pi_windows).get(&model).copied());
                    if let Some(window) = window {
                        let compacts_at = pi_compacts_at(window, pi_reserve(&thread.cwd, pi::home().as_deref(), Some(&model)));
                        found.push((thread.id.clone(), Tokens { context: used.unwrap_or(0), window: Some(window), compacts_at, ..Default::default() }));
                    }
                }
                _ => {}
            }
        }
        if found.is_empty() {
            return;
        }
        for (id, count) in &found {
            update_thread(&app, id, false, |thread| {
                // A run since Ruddy started counts for itself.
                if thread.status != crate::model::Status::Working && thread.status != crate::model::Status::Waiting {
                    if count.input > 0 || count.output > 0 {
                        thread.tokens = Some(count.clone());
                    } else {
                        keep(thread, count);
                    }
                }
            });
        }
        app.state::<AppState>().store.lock().unwrap().save();
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn each_agent_is_measured_its_own_way() {
        // Claude Code counts what the request read, the cache included, and not what it wrote.
        let usage = json!({ "input_tokens": 2, "cache_creation_input_tokens": 1472, "cache_read_input_tokens": 847_838, "output_tokens": 1567 });
        assert_eq!(claude_used(&usage), Some(849_312));
        assert_eq!(claude_used(&json!({ "input_tokens": 0, "output_tokens": 4 })), None);
        assert_eq!(claude_compacts_at(1_000_000), Some(967_000));
        // Codex's window is 95% of the model's, and it compacts at 90% of the model's.
        assert_eq!(codex_compacts_at(258_400), 244_800);
        // Pi counts all of the last reply, or its parts when there is no total.
        assert_eq!(pi_used(&json!({ "input": 257, "output": 297, "cacheRead": 36_096, "cacheWrite": 0, "totalTokens": 36_650 })), Some(36_650));
        assert_eq!(pi_used(&json!({ "input": 10, "output": 5, "cacheRead": 0, "cacheWrite": 1 })), Some(16));
        assert_eq!(pi_compacts_at(272_000, PI_RESERVE), Some(255_616));
        // The harness fills 80% of its window, less when what a reply may write would not fit.
        assert_eq!(dsh_compacts_at(1_048_576, 256_000), Some(727_040));
        assert_eq!(dsh_compacts_at(2_000_000, 100_000), Some(1_600_000));
        assert_eq!(dsh_compacts_at(100_000, 1_000), Some(33_464));
        assert_eq!(dsh_compacts_at(20_000, 1_000), None);
        assert_eq!(compacted_from(Some(245_013)), "Conversation compacted, down from 245k tokens.");
        assert_eq!(compacted_from(Some(0)), "Conversation compacted.");
        assert_eq!(compacted_from(None), "Conversation compacted.");
    }

    fn a_claude_thread(window: u64, compacts_at: u64) -> Thread {
        let mut thread: Thread = serde_json::from_value(json!({
            "id": "t", "projectId": "p", "title": "t", "agent": "claude", "sessionId": "s", "model": "claude-opus-5-5", "parentId": null,
            "createdAt": 0, "lastActiveAt": 0, "status": "idle", "items": [],
        }))
        .unwrap();
        thread.tokens = Some(Tokens { context: 120_000, window: Some(window), compacts_at: Some(compacts_at), ..Default::default() });
        thread
    }

    fn notices(thread: &Thread) -> Vec<&str> {
        thread.items.iter().filter_map(|item| match item { crate::model::Item::Notice { text, .. } => Some(text.as_str()), _ => None }).collect()
    }

    #[test]
    fn claude_codes_own_window_is_the_one_measured_and_a_lower_one_on_auto_is_said_once() {
        // Set with /autocompact: measured against, not said (the user set it, and Claude Code replied).
        let mut thread = a_claude_thread(1_000_000, 967_000);
        let said = Tokens { context: 13_342, window: Some(400_000), compacts_at: Some(367_000), ..Default::default() };
        claude_said(&mut thread, &said, Some("settings"));
        let count = thread.tokens.clone().unwrap();
        assert_eq!((count.context, count.window, count.compacts_at), (120_000, Some(400_000), Some(367_000)), "the replies' count stays");
        assert!(notices(&thread).is_empty());
        // The model's window from the next run does not widen it; another model's does.
        claude_window_known(&mut thread, 1_000_000, false);
        assert_eq!(thread.tokens.as_ref().map(|count| (count.window, count.compacts_at)), Some((Some(400_000), Some(367_000))));
        claude_window_known(&mut thread, 200_000, false);
        assert_eq!(thread.tokens.as_ref().map(|count| (count.window, count.compacts_at)), Some((Some(200_000), Some(167_000))), "a smaller window narrows it");
        claude_window_known(&mut thread, 1_000_000, true);
        assert_eq!(thread.tokens.as_ref().map(|count| (count.window, count.compacts_at)), Some((Some(1_000_000), Some(167_000))));
        // Back on auto: Claude Code's own word widens it again.
        claude_said(&mut thread, &Tokens { window: Some(1_000_000), compacts_at: Some(967_000), ..Default::default() }, Some("model-default"));
        assert_eq!(thread.tokens.as_ref().map(|count| (count.window, count.compacts_at)), Some((Some(1_000_000), Some(967_000))));
        assert!(notices(&thread).is_empty());

        // Made smaller by Claude Code itself on auto: said once, in the words of Claude's app.
        let mut thread = a_claude_thread(1_000_000, 967_000);
        claude_said(&mut thread, &said, Some("experiment"));
        claude_said(&mut thread, &said, Some("experiment"));
        assert_eq!(
            notices(&thread),
            ["This thread is on auto, which now compacts near 400k tokens instead of 1m. To opt out, use the Context card or run /autocompact 1m."]
        );
        // What Claude Code says of it itself is not said a second time.
        claude_told(&mut thread, "This session is on auto, which now autocompacts near 400k tokens instead of 1m.");
        assert_eq!(notices(&thread).len(), 1);
        let mut fresh = a_claude_thread(1_000_000, 967_000);
        claude_told(&mut fresh, "This session is on auto, which now autocompacts near 400k tokens instead of 1m. ");
        assert_eq!(notices(&fresh), ["This session is on auto, which now autocompacts near 400k tokens instead of 1m."]);
        // A thread with no window yet, or no answer, says nothing.
        let mut new: Thread = a_claude_thread(1, 1);
        new.tokens = None;
        claude_said(&mut new, &said, Some("experiment"));
        assert!(notices(&new).is_empty());
        claude_said(&mut new, &Tokens::default(), Some("experiment"));
        assert_eq!(new.tokens.as_ref().and_then(|count| count.window), Some(400_000));
    }

    #[test]
    fn pi_keeps_a_models_own_reserve_before_the_plain_one() {
        let dir = tempfile_like::Dir::new();
        let (project, user) = (dir.0.join("project.json"), dir.0.join("user.json"));
        let files = [project.clone(), user.clone()];
        // Nothing said: Pi's own default.
        assert_eq!(pi_reserve_in(&files, Some("openai/gpt-6")), PI_RESERVE);
        std::fs::write(&user, r#"{ "compaction": { "reserveTokens": 20000, "modelOverrides": { "openai/gpt-6": { "reserveTokens": 40000 } } } }"#).unwrap();
        assert_eq!(pi_reserve_in(&files, Some("openai/gpt-6")), 40_000);
        assert_eq!(pi_reserve_in(&files, Some("openai/gpt-5")), 20_000);
        assert_eq!(pi_reserve_in(&files, None), 20_000);
        // The project's plain setting comes after the model's own entry in the user's, as in Pi.
        std::fs::write(&project, r#"{ "compaction": { "reserveTokens": 0 } }"#).unwrap();
        assert_eq!(pi_reserve_in(&files, Some("openai/gpt-6")), 40_000);
        assert_eq!(pi_reserve_in(&files, Some("openai/gpt-5")), 0);
        std::fs::write(&project, r#"{ "compaction": { "modelOverrides": { "openai/gpt-6": { "keepRecentTokens": 1 } } } }"#).unwrap();
        assert_eq!(pi_reserve_in(&files, Some("openai/gpt-6")), 40_000);
    }

    #[test]
    fn pi_reads_a_projects_settings_only_when_it_trusts_the_project() {
        let dir = tempfile_like::Dir::new();
        let (home, project) = (dir.0.join("pi-home"), dir.0.join("work").join("project"));
        std::fs::create_dir_all(project.join(".pi")).unwrap();
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(project.join(".pi").join("settings.json"), r#"{ "compaction": { "reserveTokens": 4000 } }"#).unwrap();
        let cwd = project.to_string_lossy().into_owned();
        // Nobody said: not trusted, and the project's setting is not Pi's.
        assert!(!pi_trusts(&project, &home));
        assert_eq!(pi_reserve(&cwd, Some(&home), None), PI_RESERVE);
        // A folder above it trusted, as Pi saves it.
        let work = dir.0.join("work").real_path().unwrap();
        std::fs::write(home.join("trust.json"), json!({ work.to_string_lossy(): true }).to_string()).unwrap();
        assert_eq!(pi_reserve(&cwd, Some(&home), None), 4000);
        // The nearest folder decides.
        let place = project.real_path().unwrap();
        std::fs::write(home.join("trust.json"), json!({ work.to_string_lossy(): true, place.to_string_lossy(): false }).to_string()).unwrap();
        assert_eq!(pi_reserve(&cwd, Some(&home), None), PI_RESERVE);
        // With no decision, the user's default.
        std::fs::remove_file(home.join("trust.json")).unwrap();
        std::fs::write(home.join("settings.json"), r#"{ "defaultProjectTrust": "always", "compaction": { "reserveTokens": 9000 } }"#).unwrap();
        assert_eq!(pi_reserve(&cwd, Some(&home), None), 4000);
        std::fs::write(home.join("settings.json"), r#"{ "defaultProjectTrust": "ask", "compaction": { "reserveTokens": 9000 } }"#).unwrap();
        assert_eq!(pi_reserve(&cwd, Some(&home), None), 9000);
        // With no folder of Pi's, nothing is read.
        assert_eq!(pi_reserve(&cwd, None, None), PI_RESERVE);
    }

    #[test]
    fn claude_codes_own_count_names_the_window_and_where_it_compacts() {
        let body = json!({ "totalTokens": 42_113, "maxTokens": 1_000_000, "rawMaxTokens": 1_000_000, "autoCompactThreshold": 967_000, "isAutoCompactEnabled": true,
            "categories": [
                { "name": "System prompt", "tokens": 2970, "kind": "used" },
                { "name": "System tools", "tokens": 16_055, "kind": "used" },
                { "name": "System tools (deferred)", "tokens": 20_636, "kind": "deferred", "isDeferred": true },
                { "name": "MCP tools", "tokens": 0, "kind": "used" },
                { "name": "Skills", "tokens": 6620, "kind": "used" },
                { "name": "Messages", "tokens": 16_355, "kind": "used" },
                { "name": "Autocompact buffer", "tokens": 33_000, "kind": "buffer" },
                { "name": "Free space", "tokens": 924_887, "kind": "free" } ] });
        assert_eq!(from_claude_report(&body), Some(Tokens { context: 42_113, window: Some(1_000_000), compacts_at: Some(967_000), ..Default::default() }));
        let parts = claude_parts(&body);
        let names: Vec<(&str, u64, &str)> = parts.iter().map(|part| (part.name.as_str(), part.tokens, part.kind.as_str())).collect();
        assert_eq!(names, [("Messages", 16_355, "used"), ("System tools", 16_055, "used"), ("Skills", 6620, "used"), ("System prompt", 2970, "used"), ("Autocompact buffer", 33_000, "buffer")]);
        // With compaction turned off, it does not compact anywhere.
        // A window set with /autocompact: Claude Code names it in both, and measures against it.
        let set = json!({ "totalTokens": 13_342, "maxTokens": 400_000, "rawMaxTokens": 400_000, "autoCompactThreshold": 367_000, "autocompactSource": "settings" });
        assert_eq!(from_claude_report(&set), Some(Tokens { context: 13_342, window: Some(400_000), compacts_at: Some(367_000), ..Default::default() }));
        let off = json!({ "totalTokens": 10, "maxTokens": 200_000, "autoCompactThreshold": 167_000, "isAutoCompactEnabled": false });
        assert_eq!(from_claude_report(&off).unwrap().compacts_at, None);
        // An older answer without a threshold gets Claude Code's buffer.
        assert_eq!(from_claude_report(&json!({ "totalTokens": 10, "maxTokens": 200_000 })).unwrap().compacts_at, Some(167_000));
        assert_eq!(from_claude_report(&json!({ "totalTokens": 10 })), None);
    }

    #[test]
    fn a_turns_result_names_the_window_of_the_model_it_ran_on() {
        let result = json!({ "modelUsage": {
            "claude-haiku-5-5": { "inputTokens": 4, "contextWindow": 200_000 },
            "claude-opus-5-5": { "inputTokens": 1000, "contextWindow": 1_000_000 } } });
        assert_eq!(claude_window(&result, Some("claude-haiku-5-5")), Some(200_000));
        assert_eq!(claude_window(&result, Some("claude-opus-5-5")), Some(1_000_000));
        // A model it does not list: the largest window, which is the main agent's.
        assert_eq!(claude_window(&result, Some("claude-sonnet-5-5")), Some(1_000_000));
        assert_eq!(claude_window(&json!({ "result": "done" }), None), None);
    }

    #[test]
    fn a_new_count_keeps_what_the_thread_used_and_a_new_model_brings_its_window() {
        let mut thread: Thread = serde_json::from_value(json!({ "id": "t", "projectId": "p", "title": "x", "agent": "codex", "sessionId": null,
            "parentId": null, "createdAt": 0, "lastActiveAt": 0, "status": "idle",
            "tokens": { "input": 500, "cached": 100, "output": 50, "context": 400, "window": 258_400, "compactsAt": 244_800 } })).unwrap();
        keep(&mut thread, &Tokens { context: 42, ..Default::default() });
        assert_eq!(thread.tokens, Some(Tokens { input: 500, cached: 100, output: 50, context: 42, window: Some(258_400), compacts_at: Some(244_800) }));
        window_known(&mut thread, 200_000, Some(967_000));
        assert_eq!(thread.tokens.as_ref().map(|count| (count.window, count.compacts_at)), Some((Some(200_000), None)));
        assert_eq!(compacted_note(Some(851_447), 42_113), "Conversation compacted: 42.1k tokens now, down from 851.4k.");
    }

    fn written(lines: &[String]) -> (tempfile_like::Dir, PathBuf) {
        let dir = tempfile_like::Dir::new();
        let path = dir.0.join("record.jsonl");
        let mut file = File::create(&path).unwrap();
        for line in lines {
            writeln!(file, "{line}").unwrap();
        }
        (dir, path)
    }

    /// A folder of its own for one test, removed afterwards.
    mod tempfile_like {
        pub struct Dir(pub std::path::PathBuf);
        impl Dir {
            pub fn new() -> Self {
                let path = std::env::temp_dir().join(format!("ruddy-context-{}", crate::model::new_id()));
                std::fs::create_dir_all(&path).unwrap();
                Self(path)
            }
        }
        impl Drop for Dir {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
    }

    #[test]
    fn a_record_is_read_from_its_end_across_long_lines() {
        // Lines longer than a read, so the reading has to join them up.
        let big = "x".repeat(3 << 20);
        let lines: Vec<String> = (0..5).map(|n| json!({ "n": n, "pad": big }).to_string()).chain(["{\"n\":5}".to_string()]).collect();
        let (_dir, path) = written(&lines);
        let mut seen = Vec::new();
        lines_back(&path, |line| {
            seen.push(serde_json::from_str::<Value>(line).unwrap()["n"].as_u64().unwrap());
            false
        })
        .unwrap();
        assert_eq!(seen, [5, 4, 3, 2, 1, 0]);
    }

    #[test]
    fn claude_codes_record_says_its_last_count_and_a_compaction_after_it() {
        let reply = |used: u64, side: bool| json!({ "type": "assistant", "isSidechain": side, "message": { "model": "claude-opus-5-5",
            "usage": { "input_tokens": 2, "cache_read_input_tokens": used, "output_tokens": 10 } } }).to_string();
        let error = json!({ "type": "assistant", "isSidechain": false, "message": { "model": "<synthetic>", "usage": { "input_tokens": 0 } } }).to_string();
        let (_dir, path) = written(&[reply(1000, false), reply(5000, false), reply(9000, true), error.clone(), json!({ "type": "user" }).to_string()]);
        assert_eq!(claude_end(&path), Some(ClaudeEnd { used: Some(5002), model: Some("claude-opus-5-5".into()), compacted: false }));
        let compact = json!({ "type": "system", "subtype": "compact_boundary", "compactMetadata": { "preTokens": 5002, "postTokens": 800 } }).to_string();
        let (_dir, path) = written(&[reply(5000, false), compact]);
        assert_eq!(claude_end(&path), Some(ClaudeEnd { used: Some(5002), model: Some("claude-opus-5-5".into()), compacted: true }));
    }

    #[test]
    fn codexs_rollout_gives_the_thread_its_count() {
        let count = |last: u64| json!({ "type": "event_msg", "payload": { "type": "token_count", "info": {
            "total_token_usage": { "input_tokens": 93_447_268, "cached_input_tokens": 92_106_496, "output_tokens": 590_164 },
            "last_token_usage": { "input_tokens": last - 200, "output_tokens": 200, "total_tokens": last },
            "model_context_window": 258_400 } } }).to_string();
        let empty = json!({ "type": "event_msg", "payload": { "type": "token_count", "info": null } }).to_string();
        let (_dir, path) = written(&[count(152_024), count(202_271), empty, json!({ "type": "response_item" }).to_string()]);
        assert_eq!(codex_end(&path), Some(Tokens { input: 93_447_268, cached: 92_106_496, output: 590_164, context: 202_271, window: Some(258_400), compacts_at: Some(244_800) }));
    }

    #[test]
    fn pis_record_says_its_last_count_unless_it_compacted_since() {
        let reply = |total: u64, stop: &str| json!({ "type": "message", "message": { "role": "assistant", "provider": "openai-codex", "model": "gpt-6-astra",
            "stopReason": stop, "usage": { "input": 1, "output": 1, "cacheRead": 1, "cacheWrite": 0, "totalTokens": total } } }).to_string();
        let (_dir, path) = written(&[reply(30_000, "stop"), reply(36_650, "toolUse"), reply(99, "aborted"), json!({ "type": "message", "message": { "role": "user" } }).to_string()]);
        assert_eq!(pi_end(&path), Some((Some(36_650), Some("openai-codex/gpt-6-astra".into()))));
        let (_dir, path) = written(&[reply(36_650, "stop"), json!({ "type": "compaction", "tokensBefore": 36_650 }).to_string()]);
        assert_eq!(pi_end(&path), Some((None, None)));
    }

    /// Reads the records of the user's own sessions named in RUDDY_RECORDS ("agent:session,…"), and nothing else.
    #[test]
    #[ignore]
    fn the_users_own_records_are_read() {
        let Ok(named) = std::env::var("RUDDY_RECORDS") else { return };
        for one in named.split(',') {
            let (agent, session) = one.split_once(':').unwrap();
            match agent {
                "claude" => println!("claude {session}: {:?}", claude_record(session).and_then(|path| claude_end(&path))),
                "codex" => println!("codex {session}: {:?}", codex_record(session).and_then(|path| codex_end(&path))),
                "pi" => println!("pi {session}: {:?}", pi_record(session).and_then(|path| pi_end(&path))),
                _ => {}
            }
        }
        if named.contains("pi:") {
            let windows = pi_windows();
            println!("pi windows: {} models, openai-codex/gpt-6-astra = {:?}", windows.len(), windows.get("openai-codex/gpt-6-astra"));
        }
    }

    /// Gives counts to the threads in a copy of the user's saved state (RUDDY_STATE_COPY), from the
    /// agents' own records. Claude Code is asked once for a thread compacted since its last reply.
    #[test]
    #[ignore]
    fn the_users_threads_get_their_counts() {
        use crate::store::Store;
        use std::sync::Mutex;
        use std::time::{Duration, Instant};
        let Ok(copy) = std::env::var("RUDDY_STATE_COPY") else { return };
        let app = tauri::test::mock_app();
        let root = std::env::temp_dir().join(format!("ruddy-context-{}", crate::model::new_id()));
        app.manage(AppState {
            store: Mutex::new(Store::load(PathBuf::from(copy))),
            runs: Default::default(),
            dictation: Default::default(),
            attachments: root.join("attachments"),
            pictures: root.join("pictures"),
            outputs: root.join("outputs"),
            pane: Default::default(),
            browser: Default::default(),
        });
        let app = app.handle().clone();
        let started = Instant::now();
        backfill(app.clone());
        let wanted = |app: &AppHandle<tauri::test::MockRuntime>| app.state::<AppState>().store.lock().unwrap().data.threads.iter().filter(|t| t.tokens.as_ref().is_none_or(|c| c.window.is_none())).count();
        let before = wanted(&app);
        while started.elapsed() < Duration::from_secs(40) {
            std::thread::sleep(Duration::from_millis(500));
            if wanted(&app) < before && started.elapsed() > Duration::from_secs(8) {
                break;
            }
        }
        println!("took {:.1}s", started.elapsed().as_secs_f64());
        for thread in &app.state::<AppState>().store.lock().unwrap().data.threads {
            let count = thread.tokens.as_ref();
            let shown = count.and_then(|c| c.window.map(|w| format!("{} of {} ({}%), compacts at {:?}", runner::tokens(c.context), runner::tokens(w), (c.context as f64 / w as f64 * 100.0).round(), c.compacts_at.map(runner::tokens))));
            println!("{:6} {:42} {}", thread.agent, thread.title.chars().take(40).collect::<String>(), shown.unwrap_or_else(|| "no count".into()));
        }
    }

    #[test]
    fn a_window_said_for_a_model_serves_its_other_threads() {
        let thread = |agent: &str, model: &str, window: Option<u64>| -> Thread {
            serde_json::from_value(json!({ "id": "t", "projectId": "p", "title": "x", "agent": agent, "sessionId": null, "model": model,
                "parentId": null, "createdAt": 0, "lastActiveAt": 0, "status": "idle",
                "tokens": window.map(|window| json!({ "input": 0, "output": 0, "context": 5, "window": window })) })).unwrap()
        };
        let threads = [thread("claude", "claude-opus-5-5", None), thread("codex", "claude-opus-5-5", Some(9)), thread("claude", "claude-opus-5-5", Some(1_000_000))];
        assert_eq!(known_window(&threads, "claude", "claude-opus-5-5"), Some(1_000_000));
        assert_eq!(known_window(&threads, "claude", "claude-haiku-5-5"), None);
    }
}
