//! Finds the agent CLIs the user already has and asks whether they are signed in.
//! Ruddy has no accounts or API keys of its own.

use crate::find;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::env;
use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{mpsc, LazyLock, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentStatus {
    pub id: String,
    pub name: String,
    pub installed: bool,
    /// `None` when Ruddy cannot tell.
    pub signed_in: Option<bool>,
    /// Whether Ruddy can run this agent yet.
    pub supported: bool,
    /// What to do next, when there is something to do.
    pub hint: Option<String>,
    /// The agent's own version, e.g. `2.1.292`.
    pub version: Option<String>,
    /// Where its executable is, with the home folder written as `~`.
    pub path: Option<String>,
    /// Who is signed in, when the agent says. Settings shows it; nothing keeps it.
    pub email: Option<String>,
    /// What the sign-in is, in a word or two: `Claude Max`, `ChatGPT`, `API key`.
    pub plan: Option<String>,
    /// The environment variable an API key comes from, when one is set.
    pub key_source: Option<String>,
    /// The app the agent is signed in and out from, when it has no command for either. Settings opens it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub app: Option<String>,
    /// The agent signs in to model providers, several at once. Settings has a page for them.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub providers: bool,
    /// Where its command was found: chosen in Settings, Ruddy's PATH, the shell's, a usual folder, its app.
    pub source: Option<find::Source>,
    /// The command chosen for it in Settings, with the home folder written as `~`. None: Ruddy finds it.
    pub chosen: Option<String>,
    /// What is wrong with the chosen command, when it is no longer there.
    pub problem: Option<String>,
}

/// An agent's command, or a tool's such as `node`: the one chosen in Settings, or the first found
/// where a terminal would find it (`find.rs`).
pub fn find_bin(name: &str) -> Option<PathBuf> {
    find::command(name).ok().map(|found| found.path)
}

/// PATH for what Ruddy starts, so agents and their own tools find node, git and the rest.
pub fn child_path() -> OsString {
    find::search_path()
}

/// Every agent, and where its command is. `fresh` asks the login shell for its PATH again first.
/// `heard` has each agent as soon as it has answered, so that none waits for a slower one.
pub fn status(fresh: bool, heard: impl Fn(&AgentStatus) + Sync) -> Vec<AgentStatus> {
    if fresh {
        find::ask_shell_again();
    }
    as_they_come([claude_status, codex_status, crate::agy::status, crate::grok::status, crate::dsh::status, crate::pi::status], |agent| {
        where_from(agent);
        heard(agent);
    })
}

/// `all_at_once`, with each answer handed to `then` as it comes, on the thread that asked.
fn as_they_come<const N: usize>(asks: [fn() -> AgentStatus; N], then: impl Fn(&mut AgentStatus) + Sync) -> Vec<AgentStatus> {
    let then = &then;
    all_at_once(asks.map(|ask| {
        move || {
            let mut agent = ask();
            then(&mut agent);
            agent
        }
    }))
}

/// Asks each agent on a thread of its own, so that all of them take as long as the slowest does.
/// Their answers are in the order given.
fn all_at_once<A: FnOnce() -> AgentStatus + Send, const N: usize>(asks: [A; N]) -> Vec<AgentStatus> {
    thread::scope(|scope| {
        let asked = asks.map(|ask| scope.spawn(ask));
        asked.into_iter().filter_map(|asked| asked.join().ok()).collect()
    })
}

/// Says in the status where the agent's command came from, or why the chosen one cannot run.
fn where_from(agent: &mut AgentStatus) {
    agent.chosen = find::chosen(&agent.id).map(|path| short_path(&path));
    match find::command(&agent.id) {
        Ok(found) => agent.source = Some(found.source),
        Err(find::Missing::ChosenGone(_)) => {
            agent.problem = Some("Nothing is at this path now. Ruddy won’t run another copy in its place.".into());
        }
        Err(find::Missing::NotFound) => {}
    }
}

/// Runs the agent's command with `--version`, the way Settings' Test does: the version it says,
/// or why there is none. Nothing else of the agent's runs, and nothing is sent anywhere.
pub fn test_command(id: &str) -> Result<String, String> {
    let bin = match find::command(id) {
        Ok(found) => found.path,
        Err(find::Missing::ChosenGone(_)) => return Err("Nothing is at this path now.".into()),
        Err(find::Missing::NotFound) => return Err("Ruddy found no command to test.".into()),
    };
    tested(&bin, Duration::from_secs(10))
}

/// What `bin --version` says, for Test.
fn tested(bin: &Path, timeout: Duration) -> Result<String, String> {
    let mut command = crate::sys::command(bin);
    command.arg("--version").env("PATH", child_path());
    let (ended, said) = find::run(&mut command, timeout, 16 * 1024).map_err(|why| format!("Ruddy could not run it: {why}."))?;
    let said = String::from_utf8_lossy(&said);
    match version_in(&said) {
        Some(version) if ended.success() => Ok(version),
        _ if !ended.success() => Err("It stopped with an error.".into()),
        _ => Err("It ran, but said no version.".into()),
    }
}

/// The versions each copy said, and the time of the file they were read from.
type Known = HashMap<PathBuf, (Option<SystemTime>, Option<String>)>;
static VERSIONS: LazyLock<Mutex<Known>> = LazyLock::new(Default::default);

/// Forgets every version that was read, so each command is asked again. An update can leave the
/// path and even its time as they were while the command behind it (a link's target) has changed.
pub(crate) fn forget_versions() {
    VERSIONS.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clear();
}

/// The executable's own version, e.g. `2.1.292`. Each copy is asked once: the
/// answer is kept until the file changes, since this is read every time the
/// window comes to the front.
pub(crate) fn version(bin: &Path) -> Option<String> {
    let changed = bin.metadata().and_then(|meta| meta.modified()).ok();
    if let Some((at, version)) = VERSIONS.lock().unwrap().get(bin) {
        if *at == changed {
            return version.clone();
        }
    }
    let version = crate::sys::command(bin)
        .arg("--version")
        .env("PATH", child_path())
        .stdin(Stdio::null())
        .output()
        .ok()
        .and_then(|out| version_in(&String::from_utf8_lossy(&out.stdout)));
    VERSIONS.lock().unwrap().insert(bin.to_path_buf(), (changed, version.clone()));
    version
}

/// The version number in what `--version` printed: `2.1.292 (Claude Code)`, `codex-cli 0.171.0`.
fn version_in(said: &str) -> Option<String> {
    let number = |part: Option<&str>| part.is_some_and(|p| p.starts_with(|c: char| c.is_ascii_digit()));
    said.split_whitespace()
        .map(|word| word.trim_start_matches('v'))
        .find(|word| {
            let mut parts = word.split('.');
            number(parts.next()) && number(parts.next())
        })
        .map(str::to_string)
}

/// A path as the window shows it: the home folder written as `~`.
pub(crate) fn short_path(path: &Path) -> String {
    let home = crate::sys::home_var().map(PathBuf::from);
    match home.as_ref().and_then(|home| path.strip_prefix(home).ok()) {
        Some(rest) => format!("~{}{}", std::path::MAIN_SEPARATOR, rest.display()),
        None => path.display().to_string(),
    }
}

/// `team_premium` as `Team Premium`.
fn title_case(words: &str) -> String {
    words
        .split(['_', '-', ' '])
        .filter(|word| !word.is_empty())
        .map(|word| {
            let mut letters = word.chars();
            letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Who Claude Code says is signed in, and how.
#[derive(Debug, Default, PartialEq, Eq)]
struct Account {
    signed_in: Option<bool>,
    email: Option<String>,
    plan: Option<String>,
    key_source: Option<String>,
}

/// Reads the answer of `claude auth status --json`.
fn claude_account(answer: &Value) -> Account {
    let text = |key: &str| {
        answer[key]
            .as_str()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
    };
    let key_source = text("apiKeySource").filter(|source| source != "none");
    let elsewhere = text("apiProvider").filter(|provider| provider != "firstParty");
    let plan = match (elsewhere, text("subscriptionType")) {
        // Models served by a cloud provider, not by Anthropic.
        (Some(provider), _) => Some(match provider.as_str() {
            "bedrock" => "Amazon Bedrock".to_string(),
            "vertex" => "Google Vertex AI".to_string(),
            "foundry" => "Microsoft Foundry".to_string(),
            other => title_case(other),
        }),
        (None, Some(kind)) => Some(match kind.to_lowercase().as_str() {
            "max" | "maxplan" | "max5" | "max20" => "Claude Max".to_string(),
            other => format!("Claude {}", title_case(other)),
        }),
        (None, None) if key_source.is_some() => Some("API key".to_string()),
        (None, None) => text("authMethod").filter(|method| method == "claude.ai").map(|_| "Claude plan".to_string()),
    };
    Account {
        signed_in: answer["loggedIn"].as_bool(),
        email: text("email"),
        plan,
        key_source,
    }
}

fn claude_status() -> AgentStatus {
    let mut status = AgentStatus {
        id: "claude".into(),
        name: "Claude Code".into(),
        supported: true,
        hint: Some("not installed".into()),
        ..Default::default()
    };
    let Some(bin) = find_bin("claude") else {
        return status;
    };
    status.installed = true;
    status.version = version(&bin);
    status.path = Some(short_path(&bin));
    let account = crate::sys::command(bin)
        .args(["auth", "status", "--json"])
        .env("PATH", child_path())
        .stdin(Stdio::null())
        .output()
        .ok()
        .and_then(|out| serde_json::from_slice::<Value>(&out.stdout).ok())
        .map(|answer| claude_account(&answer))
        .unwrap_or_default();
    status.hint = match account.signed_in {
        Some(true) => None,
        Some(false) => Some("sign in".into()),
        None => Some("sign-in unknown".into()),
    };
    status.signed_in = account.signed_in;
    status.email = account.email;
    status.plan = account.plan;
    status.key_source = account.key_source;
    status
}

/// Whether Codex is there and signed in. Its threads are run by `codex.rs`.
fn codex_status() -> AgentStatus {
    let mut status = AgentStatus {
        id: "codex".into(),
        name: "Codex".into(),
        supported: true,
        hint: Some("not installed".into()),
        ..Default::default()
    };
    let Some(bin) = find_bin("codex") else {
        return status;
    };
    status.installed = true;
    status.version = version(&bin);
    status.path = Some(short_path(&bin));
    let answer = crate::sys::command(bin)
        .args(["login", "status"])
        .env("PATH", child_path())
        .stdin(Stdio::null())
        .output()
        .ok()
        .map(|out| {
            let said = [out.stdout, out.stderr].concat();
            (out.status.success(), String::from_utf8_lossy(&said).into_owned())
        });
    status.signed_in = answer.as_ref().and_then(|(succeeded, said)| codex_signed_in(*succeeded, said));
    if status.signed_in == Some(true) {
        status.plan = answer.as_ref().and_then(|(_, said)| codex_plan(said));
    }
    status.hint = match status.signed_in {
        Some(true) => None,
        Some(false) => Some("sign in".into()),
        None => Some("sign-in unknown".into()),
    };
    status
}

/// How Codex is signed in, from the line `codex login status` prints, e.g. `Logged in using ChatGPT`.
fn codex_plan(said: &str) -> Option<String> {
    let said = said.to_lowercase();
    if said.contains("chatgpt") {
        Some("ChatGPT".into())
    } else if said.contains("api key") {
        Some("API key".into())
    } else {
        None
    }
}

/// Reads `codex login status`. It has no JSON form and writes its one line to
/// stderr, so the exit code is the answer: 0 when signed in (with ChatGPT or an
/// API key). A failure only means signed out when Codex says so; anything else,
/// such as a config file it cannot read, leaves the answer unknown.
fn codex_signed_in(succeeded: bool, said: &str) -> Option<bool> {
    if succeeded {
        Some(true)
    } else if said.to_lowercase().contains("not logged in") {
        Some(false)
    } else {
        None
    }
}

/// A model the agent can run on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelOption {
    /// What to pass to the agent. `None` leaves the agent on its own setting.
    pub value: Option<String>,
    pub name: String,
    pub description: String,
    /// The full model id this option stands for, as the agent reports it after a run.
    pub resolved: Option<String>,
    /// Thinking levels this model takes, lowest first. Empty if it has none.
    pub efforts: Vec<String>,
    /// Whether the `auto` mode works with this model.
    pub auto_mode: bool,
    /// Whether the model can run in the agent's fast mode.
    pub fast: bool,
    /// The heading the picker lists this model under, for an agent whose models come in
    /// groups: Pi's come from several providers.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
}

/// What the agent may do without asking.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModeOption {
    pub value: String,
    pub name: String,
    pub description: String,
    /// Nothing is asked first, so the picker marks it.
    pub risky: bool,
}

/// Something the agent can be asked for by name: one of its own commands, a skill, a saved prompt.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandOption {
    /// The name alone, as the agent lists it: `code-review`.
    pub name: String,
    /// What starts a message that asks for it, as the agent itself spells it: `/code-review`, `$imagegen`.
    pub typed: String,
    pub description: String,
    /// What the agent says goes after it, e.g. `[issue description]`. Empty if it says nothing.
    pub hint: String,
}

impl CommandOption {
    /// One command, tidied: the description on one line and not too long for a row.
    pub fn new(name: &str, typed: String, description: &str, hint: &str) -> Self {
        let one_line = description.split_whitespace().collect::<Vec<_>>().join(" ");
        let description = match one_line.char_indices().nth(200) {
            Some((cut, _)) => format!("{}…", one_line[..cut].trim_end()),
            None => one_line,
        };
        Self { name: name.to_string(), typed, description, hint: hint.trim().to_string() }
    }
}

/// Whether a name can follow a slash in the composer: no spaces, nothing a shell or a path would mind.
pub fn is_command_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 80
        && name.chars().all(|c| c.is_ascii_alphanumeric() || "-_:.".contains(c))
        && name.chars().next().is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// What the pickers under the composer offer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Options {
    pub models: Vec<ModelOption>,
    pub modes: Vec<ModeOption>,
    /// The mode the agent uses when none is picked, from the user's own settings.
    pub default_mode: Option<String>,
    /// What the agent lists that a message can ask for by name. Empty for an agent that lists nothing.
    pub commands: Vec<CommandOption>,
    /// The model Default runs on, as far as Ruddy can tell: the `value` of a listed model when one
    /// matches, else the id the agent gave. `None` when the agent does not say.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_model: Option<String>,
    /// The thinking level Default runs at. `None` when the agent's settings name none: it picks itself.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_effort: Option<String>,
    /// Where those came from, in a few words or a path: `~/.claude/settings.json`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_source: Option<String>,
}

pub const EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

/// Claude Code's permission modes: value, name, description, risky.
pub const MODES: [(&str, &str, &str, bool); 5] = [
    ("default", "Ask first", "asks before changing files or running commands", false),
    ("acceptEdits", "Accept edits", "changes files without asking, still asks before commands", false),
    ("plan", "Plan", "reads and proposes a plan, changes nothing until you approve it", false),
    ("auto", "Auto", "works without asking, a safety check stops risky actions", false),
    ("bypassPermissions", "Full access", "changes files and runs commands without asking", true),
];

/// How long Claude Code may take to list what it offers. With a smartcard's token (PIV) on a Mac it
/// waits for the keychain before it starts: on one, that took from 35 to 93 s.
const PATIENCE: Duration = Duration::from_secs(180);
/// The same, to learn whether a model has Auto: a change to a swarm at work asks that with the
/// threads locked, and the window waits for it.
const AUTO_PATIENCE: Duration = Duration::from_secs(20);

/// What Claude Code listed last: the command that listed it, when it was asked, and its answer.
struct Listed(Mutex<Option<(PathBuf, Instant, Options)>>);

/// For the pickers, and for whether a model has Auto.
static LISTED: Listed = Listed::new();

impl Listed {
    /// How long a list is believed. Check again asks before that.
    const KEPT_FOR: Duration = Duration::from_secs(600);

    const fn new() -> Self {
        Self(Mutex::new(None))
    }

    /// What `bin` listed, if it was asked no longer than `age` ago.
    fn within(&self, bin: &Path, age: Duration) -> Option<Options> {
        let kept = self.0.lock().unwrap_or_else(|err| err.into_inner());
        kept.as_ref().filter(|(by, at, _)| by == bin && at.elapsed() < age).map(|(.., options)| options.clone())
    }

    /// What `bin` listed lately, or what `ask` says now: always that when `fresh`. An answer that
    /// never came is not kept, and takes nothing away. The list can be read while `ask` waits.
    fn get(&self, bin: &Path, fresh: bool, ask: impl FnOnce() -> Result<Options, String>) -> Result<Options, String> {
        if !fresh && let Some(options) = self.within(bin, Self::KEPT_FOR) {
            return Ok(options);
        }
        let at = Instant::now();
        let options = ask()?;
        let mut kept = self.0.lock().unwrap_or_else(|err| err.into_inner());
        // One that was asked for later has the newer answer.
        if kept.as_ref().is_none_or(|(_, newest, _)| *newest <= at) {
            *kept = Some((bin.to_path_buf(), at, options.clone()));
        }
        Ok(options)
    }
}

/// Whether Claude Code offers Auto with a model, by the name a run is given (`opus`; None for its
/// default). A model not on the list, or no answer, is taken to have none. Tests take every model
/// to have it, and ask nothing.
pub fn auto_mode(model: Option<&str>) -> bool {
    if cfg!(test) {
        return true;
    }
    let Some(bin) = find_bin("claude") else { return false };
    // Where Claude Code starts too slowly to say it again here, what it listed before still holds.
    let listed = LISTED.get(&bin, false, || ask_claude(&bin, AUTO_PATIENCE)).ok().or_else(|| LISTED.within(&bin, Duration::MAX));
    listed.is_some_and(|listed| {
        listed
            .models
            .iter()
            .find(|m| m.value.as_deref() == model || (model.is_some() && m.resolved.as_deref() == model))
            .is_some_and(|m| m.auto_mode)
    })
}

/// The models, commands and modes to offer, as Claude Code lists them. Check again asks it even if
/// the list is recent.
pub fn options(fresh: bool) -> Result<Options, String> {
    let bin = find_bin("claude").ok_or("Claude Code is not installed.")?;
    LISTED.get(&bin, fresh, || ask_claude(&bin, PATIENCE))
}

/// Asks Claude Code what it can run on. No prompt is sent, so this uses none
/// of the user's allowance. Takes a second or two, or as long as `PATIENCE` tells of.
fn ask_claude(bin: &Path, patience: Duration) -> Result<Options, String> {
    let mut child = crate::sys::command(bin)
        .current_dir(env::temp_dir())
        .args(["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose"])
        .env("PATH", child_path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|err| format!("Could not start Claude Code: {err}"))?;
    let (Some(mut stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
        let _ = child.kill();
        return Err("Could not connect to Claude Code.".into());
    };

    let hello = json!({
        "type": "control_request",
        "request_id": "ruddy-options",
        "request": { "subtype": "initialize" },
    });
    let asked = writeln!(stdin, "{hello}");

    let (found, answer) = mpsc::channel();
    thread::spawn(move || {
        for line in BufReader::new(stdout).lines() {
            let Ok(line) = line else { break };
            let Ok(event) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            if event["type"] == "control_response" {
                let _ = found.send(event);
                break;
            }
        }
    });
    let answer = match asked {
        Ok(()) => answer.recv_timeout(patience).ok(),
        Err(_) => None,
    };
    drop(stdin);
    let _ = child.kill();
    let _ = child.wait();

    let event = answer.ok_or("Claude Code did not list its models.")?;
    let body = &event["response"];
    let (settings, from) = claude_settings();
    Ok(parse_options(if body["response"].is_object() { &body["response"] } else { body }, &settings, &from))
}

/// The user's own Claude Code settings, and where they are written as the window shows it:
/// `~/.claude/settings.json`, or the same file under `CLAUDE_CONFIG_DIR`. Null when unread.
fn claude_settings() -> (Value, String) {
    let dir = env::var_os("CLAUDE_CONFIG_DIR")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .or_else(|| crate::sys::home_var().map(|home| PathBuf::from(home).join(".claude")));
    let Some(path) = dir.map(|dir| dir.join("settings.json")) else {
        return (Value::Null, String::new());
    };
    let read = std::fs::read_to_string(&path).ok().and_then(|text| serde_json::from_str(&text).ok());
    (read.unwrap_or(Value::Null), short_path(&path))
}

/// Claude Code's own name for its default, when Default follows no setting of the user's.
pub const CLAUDE_OWN_DEFAULT: &str = "Claude Code\u{2019}s own default";

/// Reads the models and default mode out of the agent's answer. The answer
/// also names the signed-in account; nothing here reads or keeps that. `settings` is the user's
/// own settings file (null when unread), `from` where it is, for saying where Default came from.
fn parse_options(body: &Value, settings: &Value, from: &str) -> Options {
    let listed: Vec<&Value> = body["models"].as_array().into_iter().flatten().collect();
    let text = |model: &Value, key: &str| model[key].as_str().unwrap_or_default().to_string();
    let efforts = |model: &Value| -> Vec<String> {
        EFFORTS
            .iter()
            .filter(|level| {
                model["supportedEffortLevels"]
                    .as_array()
                    .is_some_and(|levels| levels.iter().any(|l| l == **level))
            })
            .map(|level| level.to_string())
            .collect()
    };

    // The agent's own "default" entry describes the model it would pick; ours
    // stands for passing nothing, which also respects the user's settings. A model the
    // settings name is the one a run with nothing passed is on.
    let own_default = listed.iter().find(|m| m["value"] == "default").copied();
    let named = settings["model"].as_str().map(str::trim).filter(|model| !model.is_empty());
    let plain = |id: &str| id.split('[').next().unwrap_or(id).to_string();
    let listed_as = |id: &str| {
        listed.iter().copied().find(|m| {
            m["value"] != "default" && (m["value"] == id || m["resolvedModel"].as_str().is_some_and(|r| r == id || r == plain(id)))
        })
    };
    let (default_model, runs_on) = match (named, own_default) {
        (Some(id), _) => (Some(listed_as(id).map_or_else(|| id.to_string(), |m| text(m, "value"))), listed_as(id).or(own_default)),
        (None, Some(own)) => {
            let resolved = own["resolvedModel"].as_str().filter(|r| !r.is_empty());
            (resolved.map(|r| listed_as(r).map_or_else(|| r.to_string(), |m| text(m, "value"))), Some(own))
        }
        (None, None) => (None, None),
    };
    let level = |said: &Value| said.as_str().filter(|l| EFFORTS.contains(l)).map(str::to_string);
    let own_level = own_default.and_then(|m| level(&m["effortLevel"]).or_else(|| level(&m["defaultEffortLevel"])));
    let set_level = level(&settings["effortLevel"]);
    let default_source = if named.is_some() || set_level.is_some() {
        Some(from).filter(|from| !from.is_empty()).map(str::to_string)
    } else if own_default.is_some() {
        Some(CLAUDE_OWN_DEFAULT.to_string())
    } else {
        None
    };
    let mut models = vec![ModelOption {
        value: None,
        name: "Default".into(),
        description: "your Claude Code setting".into(),
        resolved: match named {
            Some(id) if listed_as(id).is_none() => Some(plain(id)),
            _ => runs_on.and_then(|m| m["resolvedModel"].as_str()).filter(|r| !r.is_empty()).map(str::to_string),
        },
        efforts: runs_on.map_or_else(|| EFFORTS.map(String::from).to_vec(), |m| efforts(m)),
        auto_mode: runs_on.is_none_or(|m| m["supportsAutoMode"] == true),
        fast: runs_on.is_some_and(|m| m["supportsFastMode"] == true),
        group: None,
    }];
    for model in listed {
        let value = text(model, "value");
        if value.is_empty() || value == "default" {
            continue;
        }
        let name = text(model, "displayName");
        models.push(ModelOption {
            name: if name.is_empty() { value.clone() } else { name },
            description: text(model, "description"),
            resolved: model["resolvedModel"].as_str().map(str::to_string),
            efforts: efforts(model),
            auto_mode: model["supportsAutoMode"] == true,
            fast: model["supportsFastMode"] == true,
            group: None,
            value: Some(value),
        });
    }

    Options {
        models,
        modes: MODES
            .iter()
            .map(|(value, name, description, risky)| ModeOption {
                value: value.to_string(),
                name: name.to_string(),
                description: description.to_string(),
                risky: *risky,
            })
            .collect(),
        default_mode: body["current_permission_mode"]
            .as_str()
            .filter(|mode| MODES.iter().any(|(value, ..)| value == mode))
            .map(str::to_string),
        commands: parse_commands(body),
        default_model,
        default_effort: set_level.or(own_level),
        default_source,
    }
}

/// The commands and skills Claude Code lists for a run with no terminal, each asked for with a slash.
fn parse_commands(body: &Value) -> Vec<CommandOption> {
    let mut seen = std::collections::HashSet::new();
    body["commands"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|command| {
            let name = command["name"].as_str().filter(|name| is_command_name(name))?;
            seen.insert(name.to_string()).then(|| {
                CommandOption::new(
                    name,
                    format!("/{name}"),
                    command["description"].as_str().unwrap_or_default(),
                    command["argumentHint"].as_str().unwrap_or_default(),
                )
            })
        })
        .collect()
}

/// The folders a project's own commands may be in, the nearest first: `cwd`, and each one above it
/// up to the top of its repository. The home folder is none of them: what is there is the user's,
/// which the agents list by themselves.
pub(crate) fn project_folders(cwd: &Path, home: Option<&Path>) -> Vec<PathBuf> {
    let mut folders = Vec::new();
    for folder in cwd.ancestors() {
        if home.is_some_and(|home| folder == home) {
            break;
        }
        folders.push(folder.to_path_buf());
        if folder.join(".git").exists() {
            break;
        }
    }
    folders
}

/// The user's home folder, with any link on the way to it followed, as a project's path is kept.
pub(crate) fn real_home() -> Option<PathBuf> {
    use crate::sys::RealPath;
    let home = PathBuf::from(crate::sys::home_var()?);
    Some(home.real_path().unwrap_or(home))
}

/// How much of a command's or a skill's file is read for its row: what is said of it comes first.
const HEAD: u64 = 64 * 1024;
/// How deep folders of commands may go, and how many commands a project may list. No project of
/// a person's comes near either; a folder linked into itself would.
const COMMANDS_DEEP: usize = 8;
const COMMANDS_MOST: usize = 500;

/// What a command's or a skill's file says of itself.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Written {
    /// The plain values between the `---` lines at its top.
    fields: HashMap<String, String>,
    /// Its first line with words on it after those, without the marks of a heading.
    first: String,
}

impl Written {
    pub(crate) fn read(file: &Path) -> Option<Self> {
        let mut bytes = Vec::new();
        std::fs::File::open(file).ok()?.take(HEAD).read_to_end(&mut bytes).ok()?;
        Some(Self::of(&String::from_utf8_lossy(&bytes)))
    }

    /// Reads as much of YAML as these files have: a word, a colon and a value, which may be in
    /// quotes, folded (`>`), kept as it is (`|`), or go on over lines that are set in.
    fn of(text: &str) -> Self {
        let text = text.trim_start_matches('\u{feff}');
        let mut lines = text.lines().peekable();
        let mut fields: HashMap<String, String> = HashMap::new();
        let closed = text.lines().skip(1).any(|line| line.trim_end() == "---");
        if closed && lines.next_if(|line| line.trim_end() == "---").is_some() {
            let mut key: Option<String> = None;
            for line in lines.by_ref() {
                if line.trim_end() == "---" {
                    break;
                }
                if line.starts_with([' ', '\t']) {
                    if let Some(value) = key.as_ref().and_then(|key| fields.get_mut(key)) {
                        value.push(' ');
                        value.push_str(line.trim());
                    }
                    continue;
                }
                key = line.split_once(':').filter(|(name, _)| !name.starts_with(['#', '-'])).map(|(name, value)| {
                    let value = value.trim();
                    let value = if matches!(value, ">" | "|" | ">-" | "|-" | ">+" | "|+") { "" } else { value };
                    fields.insert(name.trim().to_string(), value.to_string());
                    name.trim().to_string()
                });
            }
        }
        for value in fields.values_mut() {
            let bare = value.trim();
            let unquoted = ['"', '\''].iter().find_map(|quote| bare.strip_prefix(*quote)?.strip_suffix(*quote));
            *value = unquoted.map_or_else(|| bare.to_string(), |inside| inside.replace("\\\"", "\"").replace("''", "'"));
        }
        let first = lines.map(|line| line.trim_start_matches('#').trim()).find(|line| !line.is_empty()).unwrap_or_default().to_string();
        Self { fields, first }
    }

    pub(crate) fn field(&self, name: &str) -> Option<&str> {
        self.fields.get(name).map(String::as_str).filter(|value| !value.is_empty())
    }

    /// What its row says of it: its description, else its first line.
    fn about(&self) -> &str {
        self.field("description").unwrap_or(&self.first)
    }

    /// Whether it is for the user to ask for, and not only for the agent.
    fn for_the_user(&self) -> bool {
        self.field("user-invocable") != Some("false")
    }
}

/// What is in a folder, by name. Nothing for one that is not there.
pub(crate) fn inside(folder: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path()).collect();
    found.sort();
    found
}

/// The commands and skills Claude Code has from the project in `cwd`, read from its files: no
/// process is started for them. Claude Code 2.1.354 does not read `.agents/skills`, so they are not here.
pub fn project_commands(cwd: &Path) -> Vec<CommandOption> {
    claude_project_commands(cwd, real_home().as_deref())
}

fn claude_project_commands(cwd: &Path, home: Option<&Path>) -> Vec<CommandOption> {
    let mut listed: Vec<CommandOption> = Vec::new();
    let mut add = |name: &str, written: &Written| {
        if written.for_the_user() && is_command_name(name) && listed.len() < COMMANDS_MOST && !listed.iter().any(|one| one.name == name) {
            listed.push(CommandOption::new(name, format!("/{name}"), written.about(), written.field("argument-hint").unwrap_or_default()));
        }
    };
    for folder in project_folders(cwd, home) {
        let own = folder.join(".claude");
        // A command goes by where its file is: `commands/front/test.md` is `/front:test`.
        let mut folders = vec![(own.join("commands"), String::new(), 0)];
        while let Some((folder, before, deep)) = folders.pop() {
            for path in inside(&folder) {
                let Some(name) = path.file_name().and_then(|name| name.to_str()) else { continue };
                if path.is_dir() {
                    if deep < COMMANDS_DEEP {
                        folders.push((path.clone(), format!("{before}{name}:"), deep + 1));
                    }
                } else if let (Some(name), Some(written)) = (name.strip_suffix(".md"), Written::read(&path)) {
                    add(&format!("{before}{name}"), &written);
                }
            }
        }
        // A skill goes by the name it gives itself, and by its folder's where that cannot be typed.
        for path in inside(&own.join("skills")) {
            let Some(folder) = path.file_name().and_then(|name| name.to_str()) else { continue };
            if let Some(written) = Written::read(&path.join("SKILL.md")) {
                add(written.field("name").filter(|name| is_command_name(name)).unwrap_or(folder), &written);
            }
        }
    }
    listed
}

/// When each place something was listed from last changed; none for one that is not there.
type Changed = Vec<Option<SystemTime>>;

/// What an agent that has to be asked listed for each project. An answer is kept a while, and
/// asked for again as soon as something is put into or taken out of the places it came from.
pub(crate) struct PerProject(LazyLock<Mutex<HashMap<PathBuf, (Instant, Changed, Vec<CommandOption>)>>>);

impl PerProject {
    /// How long an answer is believed while those places have not changed: a file in them may have.
    const KEPT_FOR: Duration = Duration::from_secs(120);

    pub(crate) const fn new() -> Self {
        Self(LazyLock::new(Default::default))
    }

    /// What was listed for `cwd`, or what `ask` says now. An answer that never came is not kept.
    pub(crate) fn get(
        &self,
        cwd: &Path,
        places: &[PathBuf],
        ask: impl FnOnce() -> Result<Vec<CommandOption>, String>,
    ) -> Result<Vec<CommandOption>, String> {
        let changed: Changed = places.iter().map(|place| place.metadata().and_then(|about| about.modified()).ok()).collect();
        let known = || self.0.lock().unwrap_or_else(|err| err.into_inner());
        if let Some((at, was, listed)) = known().get(cwd) {
            if at.elapsed() < Self::KEPT_FOR && *was == changed {
                return Ok(listed.clone());
            }
        }
        let listed = ask()?;
        known().insert(cwd.to_path_buf(), (Instant::now(), changed, listed.clone()));
        Ok(listed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of the test's own, removed when it is dropped.
    struct Place(PathBuf);

    impl Place {
        fn new() -> Self {
            let dir = env::temp_dir().join(format!("ruddy-project-commands-{}", uuid::Uuid::new_v4().simple()));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir.canonicalize().unwrap())
        }

        fn write(&self, file: &str, text: &str) {
            let path = self.0.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
    }

    impl Drop for Place {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_files_own_words_are_read_from_its_top() {
        let of = |text: &str| Written::of(text);
        let plain = of("---\ndescription: Look: a colon\nargument-hint: [file]\n# a note\n---\n\n# Title\nBody\n");
        assert_eq!((plain.field("description"), plain.field("argument-hint"), plain.first.as_str()), (Some("Look: a colon"), Some("[file]"), "Title"));
        let quoted = of("\u{feff}---\r\ndescription: \"Say \\\"hi\\\"\"\r\nargument-hint: '<a> <b>'\r\n---\r\nx\r\n");
        assert_eq!((quoted.field("description"), quoted.field("argument-hint")), (Some("Say \"hi\""), Some("<a> <b>")));
        // Folded, kept as it is, and a plain value that goes on.
        for text in ["---\ndescription: >\n  one\n  two\n---\n", "---\ndescription: |-\n  one\n  two\n---\n", "---\ndescription: one\n  two\n---\n"] {
            assert_eq!(of(text).field("description"), Some("one two"), "{text}");
        }
        // No such lines at its top, or none that end them: all of it is the body.
        assert_eq!(of("Fix it.\nNow.").first, "Fix it.");
        assert_eq!(of("---\nname: x\n"), Written { fields: HashMap::new(), first: "---".into() });
        assert_eq!(of(""), Written::default());
    }

    #[test]
    fn claude_codes_commands_and_skills_of_a_project_are_read_from_its_files() {
        let place = Place::new();
        // What Claude Code 2.1.354 listed for these files is what is expected here.
        place.write("home/repo/.git/HEAD", "");
        place.write("home/repo/.claude/commands/top.md", "---\ndescription: Top\nargument-hint: [file]\nname: passed-over\n---\nDo $ARGUMENTS\n");
        place.write("home/repo/.claude/commands/plain.md", "First line of body.\n\nMore\n");
        place.write("home/repo/.claude/commands/front/deep/test.md", "---\ndescription: Nested\n---\nx\n");
        place.write("home/repo/.claude/commands/hidden.md", "---\nuser-invocable: false\n---\nx\n");
        place.write("home/repo/.claude/commands/two words.md", "x");
        place.write("home/repo/.claude/commands/notes.txt", "x");
        place.write("home/repo/.claude/skills/folder/SKILL.md", "---\nname: its-own-name\ndescription: >\n  folded\n  words\n---\nx\n");
        place.write("home/repo/.claude/skills/odd/SKILL.md", "---\nname: Two Words\ndescription: d\n---\nx\n");
        place.write("home/repo/.claude/skills/only-agent/SKILL.md", "---\nuser-invocable: false\n---\nx\n");
        place.write("home/repo/.claude/skills/empty/README.md", "x");
        place.write("home/repo/.agents/skills/another/SKILL.md", "---\ndescription: not Claude Code's\n---\nx\n");
        // Deeper in the repository: its own come first, and one of the same name takes the place of the one above.
        place.write("home/repo/sub/.claude/commands/top.md", "Nearer");
        // Above the repository, and in the home folder: not the project's.
        place.write("home/.claude/commands/mine.md", "x");
        let home = place.0.join("home");
        let listed = |folder: &str| -> Vec<(String, String, String)> {
            claude_project_commands(&place.0.join(folder), Some(&home)).into_iter().map(|one| (one.typed, one.description, one.hint)).collect()
        };
        let row = |typed: &str, about: &str, hint: &str| (typed.to_string(), about.to_string(), hint.to_string());
        let rest = [
            row("/plain", "First line of body.", ""),
            row("/top", "Top", "[file]"),
            row("/front:deep:test", "Nested", ""),
            row("/its-own-name", "folded words", ""),
            row("/odd", "d", ""),
        ];
        assert_eq!(listed("home/repo"), rest);
        let deeper = listed("home/repo/sub");
        assert_eq!(deeper[0], row("/top", "Nearer", ""));
        assert_eq!(deeper.len(), rest.len());
        // With no repository, the folders above count too, up to the home folder.
        place.write("home/loose/.claude/commands/up.md", "Up");
        place.write("home/loose/in/a.txt", "");
        assert_eq!(listed("home/loose/in"), [row("/up", "Up", "")]);
        assert!(listed("home").is_empty());
    }

    #[test]
    fn what_was_listed_for_a_project_is_kept_until_its_places_change() {
        let place = Place::new();
        std::fs::create_dir_all(place.0.join("a")).unwrap();
        let known = PerProject::new();
        let one = |name: &str| vec![CommandOption::new(name, format!("/{name}"), "", "")];
        let places = [place.0.join("a/skills")];
        let ask = |cwd: &str, said: Result<Vec<CommandOption>, String>| known.get(&place.0.join(cwd), &places, || said);
        // No answer is not kept as one.
        assert!(ask("a", Err("no".into())).is_err());
        assert_eq!(ask("a", Ok(one("x"))), Ok(one("x")));
        assert_eq!(ask("a", Ok(one("y"))), Ok(one("x")));
        // Another project's are its own.
        assert_eq!(ask("b", Ok(one("z"))), Ok(one("z")));
        // Something was put there: asked again.
        std::fs::create_dir_all(&places[0]).unwrap();
        assert_eq!(ask("a", Ok(one("y"))), Ok(one("y")));
    }

    #[test]
    fn a_slow_agent_holds_up_no_other_and_keeps_its_place() {
        use std::sync::atomic::{AtomicBool, Ordering};
        static LAST_ASKED: AtomicBool = AtomicBool::new(false);
        fn agent(id: &str) -> AgentStatus {
            AgentStatus { id: id.into(), ..Default::default() }
        }
        // It answers once the last is asked, which never happens one after the other.
        fn slow() -> AgentStatus {
            let until = Instant::now() + Duration::from_secs(20);
            while !LAST_ASKED.load(Ordering::SeqCst) {
                if Instant::now() > until {
                    return agent("asked one after the other");
                }
                thread::sleep(Duration::from_millis(5));
            }
            agent("slow")
        }
        fn last() -> AgentStatus {
            LAST_ASKED.store(true, Ordering::SeqCst);
            agent("last")
        }
        let all = all_at_once([slow, || agent("between"), last]);
        assert_eq!(all.iter().map(|agent| agent.id.as_str()).collect::<Vec<_>>(), ["slow", "between", "last"]);
    }

    #[test]
    fn each_agent_is_told_of_while_a_slower_one_is_still_asked() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static TOLD: AtomicUsize = AtomicUsize::new(0);
        fn agent(id: &str) -> AgentStatus {
            AgentStatus { id: id.into(), ..Default::default() }
        }
        // It answers once both others have been told of, which never happens if they wait for it.
        fn slow() -> AgentStatus {
            let until = Instant::now() + Duration::from_secs(20);
            while TOLD.load(Ordering::SeqCst) < 2 {
                if Instant::now() > until {
                    return agent("told of only together");
                }
                thread::sleep(Duration::from_millis(5));
            }
            agent("slow")
        }
        let told = Mutex::new(Vec::new());
        let all = as_they_come([slow, || agent("quick"), || agent("quick too")], |agent| {
            // What is added to an answer is told, and is in what they all come to.
            agent.hint = Some(format!("{} was heard", agent.id));
            told.lock().unwrap().push(agent.id.clone());
            TOLD.fetch_add(1, Ordering::SeqCst);
        });
        let told = told.into_inner().unwrap();
        assert_eq!((told.len(), told.last().map(String::as_str)), (3, Some("slow")));
        assert_eq!(all.iter().map(|agent| agent.id.as_str()).collect::<Vec<_>>(), ["slow", "quick", "quick too"]);
        assert!(all.iter().all(|agent| agent.hint == Some(format!("{} was heard", agent.id))));
    }

    #[test]
    fn what_claude_code_listed_is_kept_a_while() {
        let listed = Listed::new();
        let (bin, other) = (Path::new("/one/claude"), Path::new("/other/claude"));
        let list = |mode: &str| parse_options(&json!({ "current_permission_mode": mode }), &Value::Null, "");
        let get = |bin: &Path, fresh: bool, said: Result<Options, String>| listed.get(bin, fresh, || said);
        let none = || Err("no answer".to_string());
        // No answer is not kept as one.
        assert_eq!(get(bin, false, none()), none());
        assert_eq!(get(bin, false, Ok(list("plan"))), Ok(list("plan")));
        assert_eq!(get(bin, false, Ok(list("auto"))), Ok(list("plan")), "not asked again");
        // Check again asks. Where no answer comes, the list from before still holds.
        assert_eq!(get(bin, true, Ok(list("auto"))), Ok(list("auto")));
        assert_eq!(get(bin, true, none()), none());
        assert_eq!(get(bin, false, none()), Ok(list("auto")));
        // Past its time it is asked for again, and is there for Auto all the same.
        assert_eq!(listed.within(bin, Duration::ZERO), None);
        assert_eq!(listed.within(bin, Duration::MAX), Some(list("auto")));
        // Another command chosen in Settings has a list of its own.
        assert_eq!(listed.within(other, Duration::MAX), None);
        assert_eq!(get(other, false, Ok(list("default"))), Ok(list("default")));
        // While one is asked the list can be read and replaced, and an answer that was asked for
        // before the one kept does not take its place.
        let late = listed.get(other, true, || {
            assert_eq!(listed.within(other, Duration::MAX), Some(list("default")));
            thread::sleep(Duration::from_millis(2));
            assert_eq!(get(other, true, Ok(list("auto"))), Ok(list("auto")));
            Ok(list("plan"))
        });
        assert_eq!((late, get(other, false, none())), (Ok(list("plan")), Ok(list("auto"))));
    }

    // Its stand-in is a shell script.
    #[cfg(unix)]
    #[test]
    fn claude_code_is_waited_for_as_long_as_it_may_take() {
        use std::os::unix::fs::PermissionsExt;
        let place = Place::new();
        // It is asked, takes a second to start, and answers as Claude Code does.
        let answer = r#"{"type":"control_response","response":{"subtype":"success","response":{"models":[{"value":"big","displayName":"Big 1"}]}}}"#;
        place.write("claude", &format!("#!/bin/sh\nread -r asked\nsleep 1\necho '{answer}'\nread -r more\n"));
        let bin = place.0.join("claude");
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(ask_claude(&bin, Duration::from_millis(200)), Err("Claude Code did not list its models.".into()));
        let listed = ask_claude(&bin, Duration::from_secs(20)).expect("it answers in time");
        assert_eq!(listed.models.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), ["Default", "Big 1"]);
    }

    /// Reads what this machine's own agents report. Changes nothing.
    #[test]
    #[ignore]
    fn status_on_this_machine() {
        for agent in status(false, |_| {}) {
            // Who is signed in stays out of the test's output.
            println!(
                "{}: installed {}, signed in {:?}, version {:?}, path {:?}, found in {:?}, plan {:?}, email known {}, key from {:?}",
                agent.name,
                agent.installed,
                agent.signed_in,
                agent.version,
                agent.path,
                agent.source,
                agent.plan,
                agent.email.is_some(),
                agent.key_source
            );
            if agent.installed {
                assert!(agent.version.is_some() && agent.path.is_some());
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn test_runs_the_command_and_reads_its_version() {
        use std::os::unix::fs::PermissionsExt;
        let dir = env::temp_dir().join(format!("ruddy-tested-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let stand_in = |name: &str, body: &str| {
            let path = dir.join(name);
            std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            path
        };
        let second = Duration::from_secs(5);
        assert_eq!(tested(&stand_in("good", "echo \"codex-cli $1 0.162.1\""), second), Ok("0.162.1".into()));
        assert_eq!(tested(&stand_in("broken", "echo 1.0.0; exit 3"), second), Err("It stopped with an error.".into()));
        assert_eq!(tested(&stand_in("quiet", "echo hello"), second), Err("It ran, but said no version.".into()));
        let stuck = tested(&stand_in("stuck", "sleep 30"), Duration::from_millis(300)).unwrap_err();
        assert!(stuck.contains("no answer in"), "{stuck}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_account_comes_from_claudes_own_answer() {
        let plan = claude_account(&json!({
            "loggedIn": true, "authMethod": "claude.ai", "apiProvider": "firstParty",
            "email": "someone@example.com", "orgName": "Someone's Organization", "subscriptionType": "max",
        }));
        assert_eq!(plan.signed_in, Some(true));
        assert_eq!(plan.email.as_deref(), Some("someone@example.com"));
        assert_eq!(plan.plan.as_deref(), Some("Claude Max"));
        assert_eq!(plan.key_source, None);

        // A key in the environment is said as well as the plan it sits beside.
        let both = claude_account(&json!({
            "loggedIn": true, "authMethod": "claude.ai", "apiProvider": "firstParty",
            "apiKeySource": "ANTHROPIC_API_KEY", "subscriptionType": "team_premium",
        }));
        assert_eq!(both.plan.as_deref(), Some("Claude Team Premium"));
        assert_eq!(both.key_source.as_deref(), Some("ANTHROPIC_API_KEY"));

        let key_only = claude_account(&json!({ "loggedIn": true, "apiKeySource": "ANTHROPIC_API_KEY" }));
        assert_eq!(key_only.plan.as_deref(), Some("API key"));
        assert_eq!(key_only.email, None);

        let cloud = claude_account(&json!({ "loggedIn": true, "apiProvider": "bedrock", "apiKeySource": "none" }));
        assert_eq!(cloud.plan.as_deref(), Some("Amazon Bedrock"));
        assert_eq!(cloud.key_source, None);

        let out = claude_account(&json!({ "loggedIn": false, "authMethod": "none", "apiProvider": "firstParty" }));
        assert_eq!(out, Account { signed_in: Some(false), ..Default::default() });
        // An answer Ruddy cannot read leaves the sign-in unknown.
        assert_eq!(claude_account(&json!("nonsense")), Account::default());
    }

    #[test]
    fn versions_are_read_from_what_the_agents_print() {
        assert_eq!(version_in("2.1.292 (Claude Code)\n").as_deref(), Some("2.1.292"));
        assert_eq!(version_in("codex-cli 0.171.0").as_deref(), Some("0.171.0"));
        assert_eq!(version_in("tool v3.4-beta").as_deref(), Some("3.4-beta"));
        assert_eq!(version_in("no number here 7"), None);
        assert_eq!(version_in(""), None);
    }

    #[test]
    fn codex_says_how_it_is_signed_in() {
        assert_eq!(codex_plan("Logged in using ChatGPT\n").as_deref(), Some("ChatGPT"));
        assert_eq!(codex_plan("Logged in using an API key - sk-…abcd").as_deref(), Some("API key"));
        assert_eq!(codex_plan("Logged in"), None);
    }

    // Its stand-in is a shell script, or its paths are Unix paths.
    #[cfg(unix)]
    #[test]
    fn paths_and_plan_names_read_well() {
        let home = crate::sys::home_var().map(PathBuf::from).expect("tests run with a home folder");
        assert_eq!(short_path(&home.join(".local/bin/claude")), "~/.local/bin/claude");
        assert_eq!(short_path(Path::new("/opt/homebrew/bin/codex")), "/opt/homebrew/bin/codex");
        assert_eq!(title_case("team_premium"), "Team Premium");
        assert_eq!(title_case("pro"), "Pro");
    }

    /// Needs Codex installed; says what this machine reports.
    #[test]
    #[ignore]
    fn codex_status_on_this_machine() {
        let status = codex_status();
        println!("{status:?}");
        assert!(status.installed);
        assert!(status.signed_in.is_some());
    }

    #[test]
    fn options_come_from_the_agents_answer() {
        let body = json!({
            "account": { "email": "someone@example.com" },
            "current_permission_mode": "acceptEdits",
            "models": [
                { "value": "default", "displayName": "Default (recommended)", "resolvedModel": "big-1",
                  "supportedEffortLevels": ["low", "high"], "supportsAutoMode": true },
                { "value": "big", "displayName": "Big 1", "description": "For hard tasks", "resolvedModel": "big-1",
                  "supportedEffortLevels": ["high", "low", "odd"], "supportsAutoMode": true, "supportsFastMode": true },
                { "value": "small", "displayName": "Small 1", "description": "For quick answers" },
            ],
        });
        let options = parse_options(&body, &Value::Null, "");

        let names: Vec<&str> = options.models.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(names, ["Default", "Big 1", "Small 1"]);
        assert_eq!(options.models[0].value, None);
        assert_eq!(options.models[0].efforts, ["low", "high"]);
        // Levels are kept in Ruddy's order, and ones it does not know are dropped.
        assert_eq!(options.models[1].efforts, ["low", "high"]);
        assert_eq!(options.models[1].resolved.as_deref(), Some("big-1"));
        assert!(options.models[2].efforts.is_empty());
        assert!(!options.models[2].auto_mode);
        assert!(options.models[1].fast);
        assert!(!options.models[0].fast && !options.models[2].fast);
        assert_eq!(options.default_mode.as_deref(), Some("acceptEdits"));
        assert_eq!(options.modes.len(), MODES.len());
    }

    #[test]
    fn codex_sign_in_is_read_from_the_exit_code() {
        assert_eq!(codex_signed_in(true, "Logged in using ChatGPT\n"), Some(true));
        assert_eq!(codex_signed_in(true, ""), Some(true));
        assert_eq!(codex_signed_in(false, "Not logged in\n"), Some(false));
        // A failure for another reason says nothing about the sign-in.
        assert_eq!(codex_signed_in(false, "Error loading config.toml"), None);
    }

    #[test]
    fn an_empty_answer_still_offers_the_default_and_the_modes() {
        let options = parse_options(&json!({ "current_permission_mode": "something-new" }), &Value::Null, "");
        assert_eq!(options.models.len(), 1);
        assert_eq!(options.models[0].efforts.len(), EFFORTS.len());
        assert_eq!(options.default_mode, None);
        assert!(options.commands.is_empty());
        assert_eq!((options.default_model, options.default_effort, options.default_source), (None, None, None));
    }

    #[test]
    fn default_names_the_model_and_level_it_runs_on() {
        let body = json!({ "models": [
            { "value": "default", "displayName": "Default (recommended)", "resolvedModel": "claude-big-2",
              "supportedEffortLevels": ["low", "high", "max"], "supportsAutoMode": true, "effortLevel": null },
            { "value": "big", "displayName": "Big 2", "resolvedModel": "claude-big-2", "supportedEffortLevels": ["low", "high", "max"] },
            { "value": "small", "displayName": "Small 2", "resolvedModel": "claude-small-2", "supportedEffortLevels": ["low"],
              "supportsFastMode": true },
            { "value": "claude-old-1", "displayName": "Old 1", "resolvedModel": "claude-old-1" },
        ] });

        // No settings of the user's: Claude Code's own default, by the listed name it resolves to, level unknown.
        let own = parse_options(&body, &Value::Null, "");
        assert_eq!(own.models[0].resolved.as_deref(), Some("claude-big-2"));
        assert_eq!(own.models[0].efforts, ["low", "high", "max"]);
        assert_eq!(own.default_model.as_deref(), Some("big"));
        assert_eq!(own.default_effort, None);
        assert_eq!(own.default_source.as_deref(), Some(CLAUDE_OWN_DEFAULT));

        // The settings file names a model and a level: those are what a run with nothing passed is on.
        let file = "~/.claude/settings.json";
        let set = parse_options(&body, &json!({ "model": "claude-small-2[1m]", "effortLevel": "low" }), file);
        assert_eq!(set.default_model.as_deref(), Some("small"));
        assert_eq!(set.default_effort.as_deref(), Some("low"));
        assert_eq!(set.default_source.as_deref(), Some(file));
        assert_eq!((set.models[0].resolved.as_deref(), set.models[0].efforts.as_slice()), (Some("claude-small-2"), ["low".to_string()].as_slice()));
        assert!(set.models[0].fast);

        // A level alone also comes from the file; a level Ruddy does not know is left out.
        let level = parse_options(&body, &json!({ "effortLevel": "max" }), file);
        assert_eq!((level.default_model.as_deref(), level.default_effort.as_deref(), level.default_source.as_deref()), (Some("big"), Some("max"), Some(file)));
        let odd = parse_options(&body, &json!({ "effortLevel": "huge" }), file);
        assert_eq!((odd.default_effort, odd.default_source.as_deref()), (None, Some(CLAUDE_OWN_DEFAULT)));

        // A model Claude Code does not list is still named, by the id the settings give.
        let unlisted = parse_options(&body, &json!({ "model": "claude-new-3" }), file);
        assert_eq!(unlisted.default_model.as_deref(), Some("claude-new-3"));
        assert_eq!(unlisted.models[0].resolved.as_deref(), Some("claude-new-3"));

        // Serialised in camelCase, and left out when unknown.
        let shown = serde_json::to_value(&set).unwrap();
        assert_eq!((shown["defaultModel"].as_str(), shown["defaultEffort"].as_str()), (Some("small"), Some("low")));
        assert!(serde_json::to_value(&parse_options(&json!({}), &Value::Null, "")).unwrap().get("defaultModel").is_none());
    }

    /// Asks each agent that is installed what it lists. No message is sent, so nothing is used.
    #[test]
    #[ignore = "asks the real Claude Code, Codex and Pi what they list"]
    fn the_real_agents_list_their_commands() {
        let claude = options(false).expect("Claude Code answers").commands;
        println!("Claude Code lists {}: {:?}", claude.len(), claude.iter().map(|c| c.typed.as_str()).collect::<Vec<_>>());
        for known in ["/compact", "/context", "/goal"] {
            assert!(claude.iter().any(|c| c.typed == known), "Claude Code lists {known}");
        }
        assert!(claude.iter().all(|c| c.typed == format!("/{}", c.name) && !c.description.contains('\n')));
        if find_bin("codex").is_some() {
            let codex = crate::codex::options().expect("Codex answers").commands;
            println!("Codex lists {}: {:?}", codex.len(), codex.iter().map(|c| c.typed.as_str()).collect::<Vec<_>>());
            assert!(!codex.is_empty() && codex.iter().all(|c| c.typed == format!("${}", c.name)), "{codex:?}");
        }
        if let Ok(pi) = crate::pi::options(false) {
            println!("Pi lists {}: {:?}", pi.commands.len(), pi.commands.iter().map(|c| c.typed.as_str()).collect::<Vec<_>>());
            assert!(pi.commands.iter().all(|c| c.typed.starts_with('/')), "{:?}", pi.commands);
        }
    }

    #[test]
    fn the_agents_commands_are_listed_as_it_spells_them() {
        let long = "word ".repeat(80);
        let body = json!({
            "commands": [
                { "name": "code-review", "description": "Review the current diff\n  for bugs.", "argumentHint": " [low|high] " },
                { "name": "design:ux-copy", "description": long },
                { "name": "context" },
                // Listed twice, a name nobody could type, and no name at all: each is left out.
                { "name": "code-review", "description": "again" },
                { "name": "two words", "description": "odd" },
                { "name": "-flag", "description": "odd" },
                { "description": "nameless" },
            ],
        });
        let commands = parse_options(&body, &Value::Null, "").commands;
        assert_eq!(commands.iter().map(|c| c.typed.as_str()).collect::<Vec<_>>(), ["/code-review", "/design:ux-copy", "/context"]);
        assert_eq!((commands[0].name.as_str(), commands[0].description.as_str(), commands[0].hint.as_str()), ("code-review", "Review the current diff for bugs.", "[low|high]"));
        assert!(commands[1].description.ends_with("word…") && commands[1].description.chars().count() <= 201, "{}", commands[1].description);
        assert_eq!((commands[2].description.as_str(), commands[2].hint.as_str()), ("", ""));
    }
}
