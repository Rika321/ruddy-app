//! Assemble: the manager picks its workers again. One call to the manager's own agent and model,
//! with no tools and a low reasoning level, given the kind of work, the message in the box, a short
//! look at the project and what each worker offers. The answer is checked here against those
//! offers; the window puts it on the team as a draft, as it does a ready-made team.

use crate::{agents, model::new_id, runner::is_model_name, team, AppState};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager, Runtime};

/// How long the manager may take. Opus took 4 to 9 s, Codex 11 to 14 s.
const PATIENCE: Duration = Duration::from_secs(120);

/// The phrases a tag should be, where one fits (the window's `CAPABILITIES`).
const LISTED: &[&str] = &[
    "writes code", "fixes bugs", "writes tests", "reviews code", "refactors", "designs systems", "optimizes code", "builds frontends", "automates tasks",
    "reviews video", "reviews visuals", "playtests", "tests the app", "fact-checks", "spots sabotage", "trims bloat", "audits security", "reviews copy",
    "makes pictures", "makes diagrams", "makes video", "makes sound", "makes 3D models", "designs UI", "makes SVGs", "makes animations", "makes slides", "makes charts",
    "searches the web", "reads long files", "analyses data", "explores codebases", "watches video",
    "uses the computer", "uses apps", "uses a browser", "takes screenshots", "clicks and types", "records screen",
    "writes articles", "writes docs", "plans the work", "translates", "edits writing", "brainstorms", "writes copy", "writes specs",
    "fast", "cheap", "careful", "creative",
];

/// What the window asks: who manages, where, for what, and what each worker can be given.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Ask {
    /// The agent and model Ruddy leads with. Without them, Claude Code on its own default.
    #[serde(default)]
    pub lead_agent: Option<String>,
    #[serde(default)]
    pub lead_model: Option<String>,
    pub project_id: String,
    #[serde(default)]
    pub thread_id: Option<String>,
    /// The kind of work picked in Start from, if any.
    #[serde(default)]
    pub kind: Option<String>,
    /// The words in the box.
    #[serde(default)]
    pub message: String,
    /// The picker's own prompt that the kind of work keeps, if it does.
    #[serde(default)]
    pub system: Option<String>,
    /// The workers that can be asked now, as the team has them.
    pub workers: Vec<Offer>,
}

/// One worker: its place on the team now, and the models it lists.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Offer {
    pub id: String,
    pub name: String,
    pub on: bool,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub effort: Option<String>,
    #[serde(default)]
    pub models: Vec<OfferModel>,
    /// The levels and fast output of the agent's own default model.
    #[serde(default)]
    pub default_efforts: Vec<String>,
    #[serde(default)]
    pub default_fast: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OfferModel {
    pub value: String,
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub efforts: Vec<String>,
    #[serde(default)]
    pub fast: bool,
}

/// What the manager gave one worker, checked: a model it lists, a level that model takes.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Pick {
    pub agent: String,
    pub on: bool,
    pub tags: Vec<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub fast: bool,
    /// A few words for the user, shown on the worker's name.
    pub why: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Assembled {
    /// The workers the manager answered for. One it left out stays as it was.
    pub workers: Vec<Pick>,
    /// What was put right in the answer, for the log.
    pub problems: Vec<String>,
    pub ms: u64,
}

/// What the manager is told, unless the user wrote their own (`Team::assemble_system`).
pub const SYSTEM: &str = "You are Ruddy, a manager. You do not do the work yourself: you hand parts of it to coding agents, your workers. \
Pick the workers for the task: which ones to ask, what each is asked for, and the model, reasoning level and speed each runs on.

Rules:
- Ask only the workers the task needs, and switch the others off. Fewer is better: one worker is fine for a small task.
- Give each worker you ask 1 to 4 tags: short lower-case phrases saying what you will ask it for. Use these exact phrases where one fits: {LISTED}. Otherwise two or three words of your own.
- Play to each agent's strengths. Two workers should not get the same job unless one checks the other.
- model: a value from that worker's list, or null to leave it on its own default. effort: one of that model's levels, or null. Bigger models and higher levels for hard, long or creative work; smaller and lower for quick or routine work.
- fast: true only where that model says fast, and only when speed matters more than cost.
- why: at most 8 words, for the user.
- When a kind of work is named, pick the swarm that kind of work needs here, and fit the task to it if there is one.
- With no task and no kind of work, pick a swarm for the kind of work this project shows.
- If the kind of work makes no sense, change nothing: answer every worker as it is now, with why \"unclear\".
- Keep what is there now where it still fits.
Answer with the JSON only.";

/// The rules with the listed tags in their place: the kind of work's, else the usual team's, else Ruddy's own.
fn system(kind: Option<&str>, usual: &team::Team) -> String {
    let kind = kind.map(|said| said.trim().chars().take(team::ASSEMBLE_MOST).collect::<String>());
    team::said_or(&kind, team::said_or(&usual.assemble_system, SYSTEM)).replace("{LISTED}", &LISTED.join(", "))
}

/// The answer's shape, for the agents that hold their answer to one.
fn schema(ids: &[String]) -> Value {
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["workers"],
        "properties": {
            "workers": {
                "type": "array",
                "items": {
                    "type": "object",
                    "additionalProperties": false,
                    "required": ["agent", "on", "tags", "model", "effort", "fast", "why"],
                    "properties": {
                        "agent": { "type": "string", "enum": ids },
                        "on": { "type": "boolean" },
                        "tags": { "type": "array", "items": { "type": "string" } },
                        "model": { "type": ["string", "null"] },
                        "effort": { "type": ["string", "null"] },
                        "fast": { "type": "boolean" },
                        "why": { "type": "string" }
                    }
                }
            }
        }
    })
}

/// A short look at a project: its top folder, the start of its readme, its recent threads.
pub(crate) fn project_look(path: &Path, titles: &[String]) -> String {
    let mut entries: Vec<String> = fs::read_dir(path)
        .map(|dir| {
            dir.flatten()
                .filter_map(|entry| {
                    let name = entry.file_name().to_string_lossy().to_string();
                    if name.starts_with('.') || name == "node_modules" {
                        return None;
                    }
                    Some(if entry.path().is_dir() { format!("{name}/") } else { name })
                })
                .collect()
        })
        .unwrap_or_default();
    entries.sort();
    entries.truncate(40);
    let readme = ["README.md", "CLAUDE.md", "AGENTS.md"]
        .iter()
        .find_map(|name| fs::read_to_string(path.join(name)).ok())
        .map(|text| text.lines().take(30).collect::<Vec<_>>().join("\n").chars().take(3000).collect::<String>())
        .unwrap_or_default();
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let mut out = vec![format!("Project: {name}"), format!("Top folder: {}", entries.join(", "))];
    if !readme.trim().is_empty() {
        out.push(format!("Readme:\n{readme}"));
    }
    if !titles.is_empty() {
        out.push(format!("Recent threads here:\n{}", titles.iter().map(|t| format!("- {t}")).collect::<Vec<_>>().join("\n")));
    }
    out.join("\n")
}

/// The workers as the manager reads them: each one's place now and the models it lists.
fn workers_block(offers: &[Offer]) -> String {
    offers
        .iter()
        .map(|offer| {
            let now = if offer.on {
                let tags = if offer.tags.is_empty() { "anything".to_string() } else { offer.tags.join(", ") };
                match &offer.model {
                    Some(model) => format!("asked for {tags}, on {model} {}", offer.effort.as_deref().unwrap_or("")).trim_end().to_string(),
                    None => format!("asked for {tags}, on its default model"),
                }
            } else {
                "not asked".to_string()
            };
            let models: Vec<String> = offer
                .models
                .iter()
                .map(|m| {
                    let about = m.description.as_deref().filter(|d| !d.is_empty()).map(|d| format!(": {}", d.chars().take(70).collect::<String>())).unwrap_or_default();
                    let levels = if m.efforts.is_empty() { "none".to_string() } else { m.efforts.join("/") };
                    format!("    - {} ({}{about}) levels {levels}{}", m.value, m.name, if m.fast { ", fast" } else { "" })
                })
                .collect();
            format!("- {} ({}). Now: {now}.\n  Models:\n{}", offer.id, offer.name, models.join("\n"))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Everything the manager is told, after its rules.
fn prompt(ask: &Ask, thread_title: Option<&str>, look: &str) -> String {
    let mut out = Vec::new();
    if let Some(kind) = ask.kind.as_deref().map(str::trim).filter(|k| !k.is_empty()) {
        out.push(format!("Kind of work the user wants a swarm for: {kind}"));
    }
    if let Some(title) = thread_title {
        out.push(format!("This thread is about: {title}"));
    }
    let task = ask.message.trim();
    out.push(format!("Task: {}", if task.is_empty() { "(none yet: the user has not written one)" } else { task }));
    out.push(String::new());
    out.push(look.to_string());
    out.push(String::new());
    out.push(format!("Workers:\n{}", workers_block(&ask.workers)));
    out.join("\n")
}

/// A tag as the team keeps it: a listed one as it is spelled, any other in lower case, single spaces, a few words.
fn tag_of(words: &str) -> String {
    let tag: String = words.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase().chars().take(48).collect();
    LISTED.iter().find(|cap| cap.to_lowercase() == tag).map_or(tag, |cap| cap.to_string())
}

/// The manager's answer, held to what each worker offers. A model it does not list keeps the one
/// the worker has; a level or fast output the model lacks is dropped.
fn check(answer: &Value, offers: &[Offer]) -> (Vec<Pick>, Vec<String>) {
    let mut picks: Vec<Pick> = Vec::new();
    let mut problems = Vec::new();
    for said in answer["workers"].as_array().into_iter().flatten() {
        let agent = said["agent"].as_str().unwrap_or_default();
        let Some(offer) = offers.iter().find(|o| o.id == agent) else {
            problems.push(format!("{agent}: not a worker that can be asked"));
            continue;
        };
        if picks.iter().any(|p| p.agent == agent) {
            problems.push(format!("{agent}: answered twice"));
            continue;
        }
        let on = said["on"].as_bool().unwrap_or(offer.on);
        let mut tags: Vec<String> = Vec::new();
        for tag in said["tags"].as_array().into_iter().flatten().filter_map(Value::as_str).map(tag_of) {
            if !tag.is_empty() && !tags.contains(&tag) {
                tags.push(tag);
            }
        }
        if tags.len() > 4 {
            problems.push(format!("{agent}: {} tags, kept 4", tags.len()));
            tags.truncate(4);
        }
        if on && tags.is_empty() {
            problems.push(format!("{agent}: asked for nothing, kept its tags"));
            tags = offer.tags.clone();
        }
        let mut model = said["model"].as_str().map(str::to_string);
        let mut effort = said["effort"].as_str().map(str::to_string);
        if let Some(value) = &model {
            if !offer.models.iter().any(|m| &m.value == value) {
                problems.push(format!("{agent}: model {value} is not listed, kept its own"));
                model = offer.model.clone();
                effort = offer.effort.clone();
            }
        }
        let listed = model.as_ref().and_then(|value| offer.models.iter().find(|m| &m.value == value));
        let levels = listed.map(|m| &m.efforts).unwrap_or(&offer.default_efforts);
        if let Some(level) = &effort {
            if !levels.contains(level) {
                problems.push(format!("{agent}: level {level} is not one {} takes, dropped", model.as_deref().unwrap_or("its default")));
                effort = None;
            }
        }
        let can_be_fast = listed.map(|m| m.fast).unwrap_or(offer.default_fast);
        let fast = said["fast"].as_bool().unwrap_or(false) && can_be_fast;
        let why: String = said["why"].as_str().unwrap_or_default().trim().chars().take(80).collect();
        picks.push(Pick { agent: agent.to_string(), on, tags, model, effort, fast, why });
    }
    (picks, problems)
}

/// JSON out of an agent's words: the whole text, or the object in it, fences and all.
pub(crate) fn json_in(text: &str) -> Option<Value> {
    let text = text.trim().trim_start_matches("```json").trim_start_matches("```").trim_end_matches("```").trim();
    serde_json::from_str(text).ok().or_else(|| {
        let start = text.find('{')?;
        let end = text.rfind('}')?;
        serde_json::from_str(&text[start..=end]).ok()
    })
}

/// Runs a command to its end, with `input` on stdin, and gives back what it wrote. It is stopped
/// at the deadline.
pub(crate) fn run(command: Command, input: &str, who: &str) -> Result<String, String> {
    run_for(command, input, who, PATIENCE)
}

/// The same, stopped after `patience`.
pub(crate) fn run_for(mut command: Command, input: &str, who: &str, patience: Duration) -> Result<String, String> {
    let mut child: Child = command
        .env("PATH", agents::child_path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| format!("Could not start {who}: {err}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(input.as_bytes());
    }
    let (Some(mut stdout), Some(mut stderr)) = (child.stdout.take(), child.stderr.take()) else {
        let _ = child.kill();
        return Err(format!("Could not connect to {who}."));
    };
    let (said, out) = mpsc::channel();
    thread::spawn(move || {
        let mut text = String::new();
        let _ = stdout.read_to_string(&mut text);
        let _ = said.send(text);
    });
    let (moaned, err) = mpsc::channel();
    thread::spawn(move || {
        let mut text = String::new();
        let _ = stderr.read_to_string(&mut text);
        let _ = moaned.send(text);
    });
    let deadline = Instant::now() + patience;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(50)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("{who} did not answer in time."));
            }
        }
    }
    let text = out.recv_timeout(Duration::from_secs(5)).unwrap_or_default();
    if text.trim().is_empty() {
        let moan = err.recv_timeout(Duration::from_secs(1)).unwrap_or_default();
        let last = moan.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("").trim();
        return Err(if last.is_empty() { format!("{who} did not answer.") } else { format!("{who}: {last}") });
    }
    Ok(text)
}

/// Asks the manager, and gives back its answer as JSON.
fn ask_manager(agent: &str, model: Option<&str>, cwd: &Path, ids: &[String], system: &str, text: &str) -> Result<Value, String> {
    let model = model.filter(|m| is_model_name(m));
    match agent {
        "codex" => {
            let bin = agents::find_bin("codex").ok_or("Codex is not installed.")?;
            let dir = std::env::temp_dir().join(format!("ruddy-assemble-{}", new_id()));
            fs::create_dir_all(&dir).map_err(|err| err.to_string())?;
            let shape = dir.join("schema.json");
            let last = dir.join("last.txt");
            let _ = fs::write(&shape, schema(ids).to_string());
            let mut command = crate::sys::command(bin);
            command.current_dir(cwd).args(["exec", "--ephemeral", "--skip-git-repo-check", "-s", "read-only"]);
            if let Some(model) = model {
                command.args(["-m", model]);
            }
            command.args(["-c", "model_reasoning_effort=\"low\""]).arg("--output-schema").arg(&shape).arg("-o").arg(&last).arg("-");
            let ran = run(command, &format!("{system}\n\n{text}"), "Codex");
            let said = fs::read_to_string(&last).unwrap_or_default();
            let _ = fs::remove_dir_all(&dir);
            if said.trim().is_empty() {
                ran?;
                return Err("Codex did not answer.".into());
            }
            json_in(&said).ok_or_else(|| "Codex’s answer could not be read.".into())
        }
        "pi" => {
            let bin = crate::pi::find().ok_or("Pi is not installed.")?;
            // Pi has no answer shape of its own: the shape goes with the rules.
            let rules = format!("{}\n\nAnswer with one JSON object of this JSON Schema and nothing else:\n{}", system, schema(ids));
            let mut command = crate::sys::command(bin);
            command.current_dir(cwd).args(["-p", "--no-tools", "--no-session", "--thinking", "low"]);
            if let Some(model) = model {
                command.args(["--model", model]);
            }
            command.arg("--system-prompt").arg(rules).arg(text);
            let said = run(command, "", "Pi")?;
            json_in(&said).ok_or_else(|| "Pi’s answer could not be read.".into())
        }
        // Claude Code, and the manager for an agent that has no one-off mode (DeepSeek Harness).
        _ => {
            let bin = agents::find_bin("claude").ok_or("Claude Code is not installed.")?;
            let mut command = crate::sys::command(bin);
            command.current_dir(cwd).args(["-p", "--output-format", "json", "--json-schema"]).arg(schema(ids).to_string());
            if let Some(model) = model.filter(|_| agent == "claude") {
                command.args(["--model", model]);
            }
            command
                .args(["--effort", "low", "--tools", "", "--strict-mcp-config", "--no-session-persistence", "--disable-slash-commands", "--system-prompt"])
                .arg(system);
            let said = run(command, text, "Claude Code")?;
            let out: Value = serde_json::from_str(said.trim()).map_err(|_| "Claude Code’s answer could not be read.".to_string())?;
            if out["is_error"].as_bool() == Some(true) {
                let why = out["result"].as_str().unwrap_or("it failed");
                return Err(format!("Claude Code: {why}"));
            }
            if out["structured_output"].is_object() {
                return Ok(out["structured_output"].clone());
            }
            out["result"].as_str().and_then(json_in).ok_or_else(|| "Claude Code’s answer could not be read.".into())
        }
    }
}

/// Where the project is, the thread's title, and the project's recent thread titles.
fn place<R: Runtime>(app: &AppHandle<R>, ask: &Ask) -> Result<(PathBuf, Option<String>, Vec<String>), String> {
    let state = app.state::<AppState>();
    let store = state.store.lock().unwrap();
    let project = store.data.projects.iter().find(|p| p.id == ask.project_id).ok_or("That project is no longer in Ruddy.")?;
    let named = |title: &str| !title.trim().is_empty() && !(title.len() == 36 && title.chars().all(|c| c.is_ascii_hexdigit() || c == '-'));
    let thread_title = ask
        .thread_id
        .as_deref()
        .and_then(|id| store.data.threads.iter().find(|t| t.id == id))
        .map(|t| t.title.clone())
        .filter(|title| named(title));
    let mut titles: Vec<String> = store
        .data
        .threads
        .iter()
        .filter(|t| t.project_id == project.id && named(&t.title))
        .map(|t| format!("{}: {}", t.agent, t.title.chars().take(100).collect::<String>()))
        .collect();
    let from = titles.len().saturating_sub(10);
    titles.drain(..from);
    Ok((PathBuf::from(&project.path), thread_title, titles))
}

fn assemble<R: Runtime>(app: &AppHandle<R>, ask: &Ask) -> Result<Assembled, String> {
    if ask.workers.is_empty() {
        return Err("No worker can be asked.".into());
    }
    let (cwd, thread_title, titles) = place(app, ask)?;
    let text = prompt(ask, thread_title.as_deref(), &project_look(&cwd, &titles));
    let ids: Vec<String> = ask.workers.iter().map(|w| w.id.clone()).collect();
    let agent = ask.lead_agent.as_deref().unwrap_or("claude");
    let usual = team::usual_for(&app.state::<AppState>().store.lock().unwrap().data, Some(&ask.project_id));
    let system = system(ask.system.as_deref(), &usual);
    let started = Instant::now();
    let answer = ask_manager(agent, ask.lead_model.as_deref(), &cwd, &ids, &system, &text)?;
    let (workers, problems) = check(&answer, &ask.workers);
    if workers.is_empty() {
        return Err("The manager gave no worker anything.".into());
    }
    for problem in &problems {
        eprintln!("ruddy: assemble: {problem}");
    }
    Ok(Assembled { workers, problems, ms: started.elapsed().as_millis() as u64 })
}

/// Has the manager pick the workers for the kind of work and the message, and waits for it.
#[tauri::command]
pub async fn team_assemble<R: Runtime>(app: AppHandle<R>, ask: Ask) -> Result<Assembled, String> {
    tauri::async_runtime::spawn_blocking(move || assemble(&app, &ask)).await.map_err(|err| err.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    fn offers() -> Vec<Offer> {
        let model = |value: &str, efforts: &[&str], fast: bool| OfferModel {
            value: value.into(),
            name: value.to_uppercase(),
            description: None,
            efforts: efforts.iter().map(|e| e.to_string()).collect(),
            fast,
        };
        vec![
            Offer {
                id: "claude".into(),
                name: "Claude Code".into(),
                on: true,
                tags: vec!["writes code".into()],
                model: Some("sonnet".into()),
                effort: Some("high".into()),
                models: vec![model("opus", &["low", "medium", "high", "xhigh", "max"], true), model("sonnet", &["low", "medium", "high"], false)],
                default_efforts: vec!["low".into(), "medium".into(), "high".into()],
                default_fast: false,
            },
            Offer {
                id: "codex".into(),
                name: "Codex".into(),
                on: false,
                tags: vec![],
                model: None,
                effort: None,
                models: vec![model("gpt-6.3-astra", &["low", "medium", "high", "xhigh"], false)],
                default_efforts: vec!["low".into(), "medium".into(), "high".into()],
                default_fast: false,
            },
        ]
    }

    #[test]
    fn an_answer_is_held_to_what_each_worker_offers() {
        let answer = json!({ "workers": [
            { "agent": "claude", "on": true, "tags": ["Writes  Code", "writes code", "plans the work", "a", "b", "c"], "model": "claude-sonnet-5-5", "effort": "max", "fast": true, "why": "Keeps the code" },
            { "agent": "codex", "on": true, "tags": ["makes sound", "Designs ui", "makes svgs", "Spots Sabotage"], "model": "gpt-6.3-astra", "effort": "ultra", "fast": true, "why": "Music" },
            { "agent": "codex", "on": false, "tags": [], "model": null, "effort": null, "fast": false, "why": "again" },
            { "agent": "dsh", "on": true, "tags": ["writes tests"], "model": null, "effort": null, "fast": false, "why": "not here" }
        ]});
        let (picks, problems) = check(&answer, &offers());
        assert_eq!(picks.len(), 2);
        // An unlisted model keeps the worker's own, at the level it had; tags are tidied and cut to four.
        assert_eq!(picks[0].model.as_deref(), Some("sonnet"));
        assert_eq!(picks[0].effort.as_deref(), Some("high"));
        assert_eq!(picks[0].tags, vec!["writes code", "plans the work", "a", "b"]);
        assert!(!picks[0].fast, "sonnet has no fast output");
        // A listed tag is kept as it is spelled.
        assert_eq!(picks[1].tags, vec!["makes sound", "designs UI", "makes SVGs", "spots sabotage"]);
        // A level the model lacks is dropped.
        assert_eq!(picks[1].model.as_deref(), Some("gpt-6.3-astra"));
        assert_eq!(picks[1].effort, None);
        assert!(problems.iter().any(|p| p.starts_with("codex: answered twice")));
        assert!(problems.iter().any(|p| p.starts_with("dsh: not a worker")));
    }

    #[test]
    fn a_worker_asked_for_nothing_keeps_its_tags() {
        let answer = json!({ "workers": [{ "agent": "claude", "on": true, "tags": [], "model": "opus", "effort": "max", "fast": true, "why": "" }] });
        let (picks, _) = check(&answer, &offers());
        assert_eq!(picks[0].tags, vec!["writes code"]);
        assert_eq!(picks[0].effort.as_deref(), Some("max"));
        assert!(picks[0].fast);
    }

    #[test]
    fn json_is_found_in_words_around_it() {
        assert_eq!(json_in("```json\n{\"workers\": []}\n```").unwrap()["workers"], json!([]));
        assert_eq!(json_in("Here: {\"workers\": [1]} done").unwrap()["workers"], json!([1]));
        assert!(json_in("no json").is_none());
    }

    #[test]
    fn the_prompt_names_the_kind_the_task_and_each_workers_models() {
        let ask = Ask {
            lead_agent: None,
            lead_model: None,
            project_id: "p".into(),
            thread_id: None,
            kind: Some("game maker".into()),
            message: "Add music.".into(),
            system: None,
            workers: offers(),
        };
        let text = prompt(&ask, Some("Duck Dash"), "Project: duck-dash");
        assert!(text.starts_with("Kind of work the user wants a swarm for: game maker\nThis thread is about: Duck Dash\nTask: Add music."));
        assert!(text.contains("- claude (Claude Code). Now: asked for writes code, on sonnet high."));
        assert!(text.contains("- codex (Codex). Now: not asked."));
        assert!(text.contains("    - opus (OPUS) levels low/medium/high/xhigh/max, fast"));
    }

    #[test]
    fn the_rules_are_the_kind_s_then_the_usual_team_s_then_ruddy_s() {
        let usual = team::Team { assemble_system: Some("Pick two. Tags: {LISTED}.".into()), ..Default::default() };
        assert!(system(None, &team::Team::default()).starts_with("You are Ruddy, a manager.") && system(None, &team::Team::default()).contains("one fits: writes code, fixes bugs"));
        assert!(system(None, &usual).starts_with("Pick two. Tags: writes code, fixes bugs"));
        assert!(system(Some("  "), &usual).starts_with("Pick two."));
        assert_eq!(system(Some(" Pick one. "), &usual), "Pick one.");
    }

    #[test]
    fn a_project_look_lists_its_top_folder_and_readme() {
        let dir = std::env::temp_dir().join(format!("ruddy-assemble-look-{}", new_id()));
        fs::create_dir_all(dir.join("src")).unwrap();
        fs::create_dir_all(dir.join("node_modules")).unwrap();
        fs::write(dir.join("README.md"), "# Duck\nA game.").unwrap();
        fs::write(dir.join(".env"), "x").unwrap();
        let look = project_look(&dir, &["claude: First playable".into()]);
        assert!(look.contains("Top folder: README.md, src/"));
        assert!(look.contains("Readme:\n# Duck\nA game."));
        assert!(look.contains("Recent threads here:\n- claude: First playable"));
        assert!(!look.contains("node_modules") && !look.contains(".env"));
        let _ = fs::remove_dir_all(dir);
    }

    /// The real thing: Claude Code on Haiku picks for a small game. Costs a fraction of a cent.
    /// `cargo test -- --ignored claude_picks_workers`
    #[test]
    #[ignore]
    fn claude_picks_workers() {
        let dir = std::env::temp_dir().join(format!("ruddy-assemble-real-{}", new_id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("README.md"), "# Duck Dash\nA small browser game about a duck.").unwrap();
        // RUDDY_AGENT=codex or pi tries another manager; RUDDY_MODEL its model (else its default).
        let agent = std::env::var("RUDDY_AGENT").unwrap_or_else(|_| "claude".into());
        let model = std::env::var("RUDDY_MODEL").ok().or_else(|| (agent == "claude").then(|| "haiku".into()));
        let ask = Ask {
            lead_agent: Some(agent.clone()),
            lead_model: model,
            project_id: "p".into(),
            thread_id: None,
            kind: Some("game maker".into()),
            message: "Add music and sound effects.".into(),
            system: None,
            workers: offers(),
        };
        let text = prompt(&ask, None, &project_look(&dir, &[]));
        let ids: Vec<String> = ask.workers.iter().map(|w| w.id.clone()).collect();
        let answer = ask_manager(&agent, ask.lead_model.as_deref(), &dir, &ids, &system(None, &team::Team::default()), &text).unwrap();
        let (picks, problems) = check(&answer, &ask.workers);
        eprintln!("{picks:#?}\n{problems:?}");
        assert!(!picks.is_empty());
        let _ = fs::remove_dir_all(dir);
    }
}
