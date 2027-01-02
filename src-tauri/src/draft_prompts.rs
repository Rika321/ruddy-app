//! Draft with Agent, in Settings › Ruddy System Prompt: one call to the agent and model picked
//! there, which writes some of Ruddy's prompts again. The window sends what to write and what the
//! prompts say now; the answer is held here to the prompts that were asked for, and the window
//! shows each as a change to accept.
//!
//! Every agent answers by itself, on the model, reasoning and speed picked. None stands in for another:
//! - Claude Code (`claude -p`), Codex (`codex exec`), Pi (`pi -p`) and Antigravity (`agy -p`) have a
//!   mode for one question.
//! - DeepSeek Harness has none. It is asked over the protocol its threads use, on a session of its
//!   own that is taken away afterwards (`dsh::once`).

use crate::assemble::{json_in, project_look, run_for};
use crate::{agents, model::new_id, runner::is_model_name, team, AppState};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager, Runtime};

/// How long the agent may take: every prompt at a high level is a long answer.
const PATIENCE: Duration = Duration::from_secs(300);
/// The longest reason kept.
const WHY_MOST: usize = 80;

/// What the window asks.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Ask {
    pub agent: String,
    /// None leaves the agent on its own.
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub effort: Option<String>,
    #[serde(default)]
    pub fast: bool,
    /// The project the prompts are for, where they are for one: the agent is given a short look at it.
    #[serde(default)]
    pub project_id: Option<String>,
    /// The prompts it may write, by key.
    pub keys: Vec<String>,
    /// The goal, the rules and what the prompts say now, as the window wrote them.
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Draft {
    pub key: String,
    pub text: String,
    /// A few words for the user.
    pub why: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Drafted {
    pub drafts: Vec<Draft>,
    pub ms: u64,
}

/// Whether a key is a prompt of Ruddy's: one of the manager's four, or an agent's two.
fn is_key(key: &str) -> bool {
    matches!(key, "instructions" | "answering" | "assembleSystem" | "forkNote")
        || key.strip_suffix("-brief").or_else(|| key.strip_suffix("-reads")).is_some_and(|id| team::AGENTS.iter().any(|(known, _)| *known == id))
}

const RULES: &str = "You write system prompts for Ruddy, an app where a manager agent hands parts of a task to worker agents. \
Everything you need is in the message: read no file, run no command and use no tool. Answer with the JSON only.";

fn schema(keys: &[String]) -> Value {
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["prompts"],
        "properties": {
            "prompts": {
                "type": "array",
                "items": {
                    "type": "object",
                    "additionalProperties": false,
                    "required": ["key", "text", "why"],
                    "properties": {
                        "key": { "type": "string", "enum": keys },
                        "text": { "type": "string", "description": "The whole new prompt" },
                        "why": { "type": "string", "description": "At most 8 words" }
                    }
                }
            }
        }
    })
}

/// The rules with the answer's shape in them, for an agent that cannot be held to one.
fn rules_with_shape(shape: &Value) -> String {
    format!("{RULES}\nIt is one JSON object of this JSON Schema, and nothing else:\n{shape}")
}

/// The answer, held to the prompts asked for: one draft each, the last where a key came twice.
fn check(answer: &Value, keys: &[String]) -> Result<Vec<Draft>, String> {
    let rows = answer["prompts"].as_array().ok_or("The agent’s answer has no prompts in it.")?;
    let mut drafts: Vec<Draft> = Vec::new();
    for said in rows {
        let (Some(key), Some(text)) = (said["key"].as_str(), said["text"].as_str()) else { continue };
        if !keys.iter().any(|asked| asked == key) {
            eprintln!("ruddy: draft: {key}: not a prompt that was asked for");
            continue;
        }
        let text = text.replace("\r\n", "\n").trim().to_string();
        // An emptied prompt is not a draft of one: Reset is the way to Ruddy's own words.
        if text.is_empty() {
            continue;
        }
        // What the manager reads of a worker is a line in a list.
        let text = if key.ends_with("-reads") { text.split_whitespace().collect::<Vec<_>>().join(" ") } else { text };
        let why = said["why"].as_str().unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ").chars().take(WHY_MOST).collect();
        drafts.retain(|draft| draft.key != key);
        drafts.push(Draft { key: key.to_string(), text, why });
    }
    if drafts.is_empty() && !rows.is_empty() {
        return Err("The agent’s answer has none of these prompts.".into());
    }
    Ok(drafts)
}

/// What Claude Code is told, the message aside.
fn claude_args(ask: &Ask, shape: &Value) -> Vec<String> {
    let mut args: Vec<String> = ["-p", "--output-format", "json", "--json-schema", &shape.to_string()].map(str::to_string).to_vec();
    for (flag, value) in [("--model", &ask.model), ("--effort", &ask.effort)] {
        args.extend(value.iter().flat_map(|value| [flag.to_string(), value.clone()]));
    }
    if ask.fast {
        args.extend(["--settings".into(), json!({ "fastMode": true }).to_string()]);
    }
    args.extend(["--tools", "", "--strict-mcp-config", "--no-session-persistence", "--disable-slash-commands", "--system-prompt", RULES].map(str::to_string));
    args
}

fn codex_args(ask: &Ask, shape: &Path, last: &Path) -> Vec<String> {
    let mut args: Vec<String> = ["exec", "--ephemeral", "--skip-git-repo-check", "-s", "read-only"].map(str::to_string).to_vec();
    args.extend(ask.model.iter().flat_map(|model| ["-m".to_string(), model.clone()]));
    args.extend(ask.effort.iter().flat_map(|effort| ["-c".to_string(), format!("model_reasoning_effort=\"{effort}\"")]));
    if ask.fast {
        // As a thread's own fast output is asked for (codex.rs `FAST_TIER`).
        args.extend(["-c".to_string(), "service_tier=\"priority\"".to_string()]);
    }
    args.extend(["--output-schema".to_string(), shape.to_string_lossy().into_owned(), "-o".into(), last.to_string_lossy().into_owned(), "-".into()]);
    args
}

fn pi_args(ask: &Ask, shape: &Value) -> Vec<String> {
    let mut args: Vec<String> = ["-p", "--no-tools", "--no-session"].map(str::to_string).to_vec();
    for (flag, value) in [("--model", &ask.model), ("--thinking", &ask.effort)] {
        args.extend(value.iter().flat_map(|value| [flag.to_string(), value.clone()]));
    }
    args.extend(["--system-prompt".to_string(), rules_with_shape(shape), ask.text.clone()]);
    args
}

/// Asks the agent picked, in the empty folder `dir`, and gives back its answer as JSON.
fn ask_agent(ask: &Ask, dir: &Path) -> Result<Value, String> {
    let shape = schema(&ask.keys);
    let text = &ask.text;
    match ask.agent.as_str() {
        "claude" => {
            let bin = agents::find_bin("claude").ok_or("Claude Code is not installed.")?;
            let mut command = crate::sys::command(bin);
            command.current_dir(dir).args(claude_args(ask, &shape));
            let said = run_for(command, text, "Claude Code", PATIENCE)?;
            let out: Value = serde_json::from_str(said.trim()).map_err(|_| "Claude Code’s answer could not be read.".to_string())?;
            if out["is_error"].as_bool() == Some(true) {
                return Err(format!("Claude Code: {}", out["result"].as_str().unwrap_or("it failed")));
            }
            if out["structured_output"].is_object() {
                return Ok(out["structured_output"].clone());
            }
            out["result"].as_str().and_then(json_in).ok_or_else(|| "Claude Code’s answer could not be read.".into())
        }
        "codex" => {
            let bin = agents::find_bin("codex").ok_or("Codex is not installed.")?;
            let (shape_file, last) = (dir.join("schema.json"), dir.join("last.txt"));
            fs::write(&shape_file, shape.to_string()).map_err(|err| err.to_string())?;
            let mut command = crate::sys::command(bin);
            command.current_dir(dir).args(codex_args(ask, &shape_file, &last));
            let ran = run_for(command, &format!("{RULES}\n\n{text}"), "Codex", PATIENCE);
            let said = fs::read_to_string(&last).unwrap_or_default();
            if said.trim().is_empty() {
                ran?;
                return Err("Codex did not answer.".into());
            }
            json_in(&said).ok_or_else(|| "Codex’s answer could not be read.".into())
        }
        crate::pi::ID => {
            let bin = crate::pi::find().ok_or("Pi is not installed.")?;
            let mut command = crate::sys::command(bin);
            command.current_dir(dir).args(pi_args(ask, &shape));
            json_in(&run_for(command, "", "Pi", PATIENCE)?).ok_or_else(|| "Pi’s answer could not be read.".into())
        }
        crate::agy::ID => {
            crate::agy::once(dir, ask.model.as_deref(), ask.effort.as_deref(), &shape.to_string(), &format!("{RULES}\n\n{text}"), PATIENCE)
        }
        // Told the shape in words: this Grok goes on without end when it is given `--json-schema`.
        crate::grok::ID => crate::grok::once(dir, ask.model.as_deref(), ask.effort.as_deref(), &format!("{}\n\n{text}", rules_with_shape(&shape)), PATIENCE),
        crate::dsh::ID => {
            let said = crate::dsh::once(ask.model.as_deref(), ask.effort.as_deref(), &format!("{}\n\n{text}", rules_with_shape(&shape)), PATIENCE)?;
            json_in(&said).ok_or_else(|| "DeepSeek Harness’s answer could not be read.".into())
        }
        other => Err(format!("“{other}” is not an agent Ruddy can ask for a draft.")),
    }
}

/// What the window asked, checked before it goes on a command line.
fn clean(mut ask: Ask) -> Result<Ask, String> {
    ask.keys.retain(|key| is_key(key));
    if ask.keys.is_empty() {
        return Err("There is no prompt to draft.".into());
    }
    if let Some(model) = ask.model.as_deref().filter(|model| !is_model_name(model)) {
        return Err(format!("“{model}” is not a model name Ruddy can pass on."));
    }
    if let Some(effort) = ask.effort.as_deref().filter(|effort| effort.is_empty() || effort.len() > 20 || !effort.chars().all(|c| c.is_ascii_alphanumeric())) {
        return Err(format!("“{effort}” is not a thinking level Ruddy can pass on."));
    }
    Ok(ask)
}

fn draft<R: Runtime>(app: &AppHandle<R>, ask: Ask) -> Result<Drafted, String> {
    let mut ask = clean(ask)?;
    let project = ask.project_id.as_deref().and_then(|id| {
        let state = app.state::<AppState>();
        let store = state.store.lock().unwrap();
        store.data.projects.iter().find(|p| p.id == id).map(|p| PathBuf::from(&p.path))
    });
    if let Some(project) = project {
        ask.text = format!("{}\n\nThe project these prompts are for:\n{}", ask.text, project_look(&project, &[]));
    }
    let dir = std::env::temp_dir().join(format!("ruddy-draft-{}", new_id()));
    fs::create_dir_all(&dir).map_err(|err| err.to_string())?;
    let started = Instant::now();
    let answer = ask_agent(&ask, &dir);
    let _ = fs::remove_dir_all(&dir);
    Ok(Drafted { drafts: check(&answer?, &ask.keys)?, ms: started.elapsed().as_millis() as u64 })
}

/// Has the agent picked write some of Ruddy's prompts again, and waits for it.
#[tauri::command]
pub async fn team_draft_prompts<R: Runtime>(app: AppHandle<R>, ask: Ask) -> Result<Drafted, String> {
    tauri::async_runtime::spawn_blocking(move || draft(&app, ask)).await.map_err(|err| err.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(agent: &str) -> Ask {
        Ask {
            agent: agent.into(),
            model: Some("some-model".into()),
            effort: Some("high".into()),
            fast: true,
            project_id: None,
            keys: vec!["instructions".into(), "codex-reads".into()],
            text: "Goal: shorter.".into(),
        }
    }

    #[test]
    fn an_answer_is_held_to_the_prompts_asked_for() {
        let keys = ask("claude").keys;
        let answer = json!({ "prompts": [
            { "key": "instructions", "text": "First.", "why": "a" },
            { "key": "instructions", "text": " Be brief.\r\nAlways. ", "why": format!("  Shorter\n{}", "x".repeat(200)) },
            { "key": "codex-reads", "text": "draws\nsmall  pictures" },
            { "key": "forkNote", "text": "not asked for", "why": "" },
            { "key": "instructions" },
            { "key": "codex-reads", "text": "   " },
        ]});
        let drafts = check(&answer, &keys).unwrap();
        assert_eq!(drafts.len(), 2);
        assert_eq!((drafts[0].key.as_str(), drafts[0].text.as_str()), ("instructions", "Be brief.\nAlways."));
        assert!(drafts[0].why.starts_with("Shorter x") && drafts[0].why.chars().count() == WHY_MOST);
        assert_eq!(drafts[1], Draft { key: "codex-reads".into(), text: "draws small pictures".into(), why: String::new() });
        // Nothing to change is an answer; one with other prompts alone, or of another shape, is not.
        assert_eq!(check(&json!({ "prompts": [] }), &keys), Ok(vec![]));
        assert!(check(&json!({ "prompts": [{ "key": "other", "text": "x" }] }), &keys).is_err());
        assert!(check(&json!({ "workers": [] }), &keys).is_err());
        // As an agent with no shape to be held to may write it.
        let loose = json_in("Here:\n```json\n{\"prompts\":[{\"key\":\"instructions\",\"text\":\"a\\nb\",\"why\":\"c\"}]}\n```").unwrap();
        assert_eq!(check(&loose, &keys).unwrap()[0].text, "a\nb");
    }

    #[test]
    fn only_ruddys_own_prompts_can_be_asked_for() {
        for (id, _) in team::AGENTS {
            assert!(is_key(&format!("{id}-brief")) && is_key(&format!("{id}-reads")), "{id}");
        }
        assert!(["instructions", "answering", "assembleSystem", "forkNote"].into_iter().all(is_key));
        assert!(!["", "protocol", "gemini-brief", "claude-tags", "-brief"].into_iter().any(is_key));
        assert_eq!(clean(Ask { keys: vec!["nope".into(), "answering".into()], ..ask("pi") }).unwrap().keys, ["answering"]);
        assert!(clean(Ask { keys: vec!["nope".into()], ..ask("pi") }).is_err());
        assert!(clean(Ask { model: Some("--oops".into()), ..ask("pi") }).is_err());
        assert!(clean(Ask { effort: Some("high\"".into()), ..ask("codex") }).is_err());
    }

    #[test]
    fn each_agent_is_told_the_model_the_level_and_the_speed() {
        let has = |args: &[String], pair: [&str; 2]| args.windows(2).any(|two| two[0] == pair[0] && two[1] == pair[1]);
        let shape = schema(&ask("claude").keys);
        assert_eq!(shape["properties"]["prompts"]["items"]["properties"]["key"]["enum"], json!(["instructions", "codex-reads"]));
        let own = |agent: &str| Ask { model: None, effort: None, fast: false, ..ask(agent) };

        let claude = claude_args(&ask("claude"), &shape);
        assert!(has(&claude, ["--model", "some-model"]) && has(&claude, ["--effort", "high"]) && has(&claude, ["--settings", "{\"fastMode\":true}"]) && has(&claude, ["--tools", ""]));
        let claude = claude_args(&own("claude"), &shape);
        assert!(!claude.iter().any(|arg| ["--model", "--effort", "--settings"].contains(&arg.as_str())));

        let (a, b) = (Path::new("/a"), Path::new("/b"));
        let codex = codex_args(&ask("codex"), a, b);
        assert!(has(&codex, ["-m", "some-model"]) && has(&codex, ["-c", "model_reasoning_effort=\"high\""]) && has(&codex, ["-c", "service_tier=\"priority\""]));
        assert_eq!(codex.last().unwrap(), "-");
        assert!(!codex_args(&own("codex"), a, b).iter().any(|arg| arg == "-m" || arg == "-c"));

        let pi = pi_args(&ask("pi"), &shape);
        assert!(has(&pi, ["--model", "some-model"]) && has(&pi, ["--thinking", "high"]) && pi.last().unwrap() == "Goal: shorter.");
    }

    /// No agent stands in for another: one Ruddy does not know is refused, not sent to Claude Code.
    #[test]
    fn an_agent_ruddy_does_not_know_is_refused() {
        assert!(ask_agent(&ask("gemini"), Path::new("/")).unwrap_err().contains("gemini"));
    }

    /// The real thing, on the user's own sign-in. Costs a fraction of a cent.
    /// `RUDDY_AGENT=agy RUDDY_MODEL=gemini-4-neon RUDDY_EFFORT=low cargo test -- --ignored an_agent_drafts`
    #[test]
    #[ignore]
    fn an_agent_drafts_a_prompt() {
        let var = |name: &str| std::env::var(name).ok().filter(|value| !value.is_empty());
        let agent = var("RUDDY_AGENT").unwrap_or_else(|| "claude".into());
        let model = var("RUDDY_MODEL").or_else(|| (agent == "claude").then(|| "haiku".into()));
        let text = "Rewrite the prompt below to end with the word pear.\n### instructions\n<<<\nDo the work yourself.\n>>>";
        let ask = Ask { model, effort: var("RUDDY_EFFORT"), fast: var("RUDDY_FAST").is_some(), text: text.into(), ..ask(&agent) };
        let dir = std::env::temp_dir().join(format!("ruddy-draft-real-{}", new_id()));
        fs::create_dir_all(&dir).unwrap();
        let drafts = check(&ask_agent(&ask, &dir).unwrap(), &ask.keys).unwrap();
        let _ = fs::remove_dir_all(dir);
        eprintln!("{drafts:#?}");
        assert!(drafts.iter().any(|draft| draft.key == "instructions" && draft.text.to_lowercase().contains("pear")));
    }
}
