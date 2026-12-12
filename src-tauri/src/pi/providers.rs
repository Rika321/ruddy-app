//! Pi's model providers, for the page Settings has for them.
//!
//! Pi keeps its providers itself, in its own folder: who is signed in, which keys it has,
//! which endpoints the user added. Ruddy keeps none of it. It asks Pi's own code, through
//! a small script it runs with Node (`bridge.mjs`), because Pi's command for signing in
//! wants a terminal. The script lists the providers, signs in to one, and signs out.
//!
//! A sign-in is one process of that script. What it reports goes to the window as
//! `ruddy:pi-sign-in` events: a question to answer (a key, a code, a choice), an address
//! to open, a code to type on the provider's page, and how it ended. A key the user types
//! passes through here on its way to Pi, and is neither kept nor written down.

use super::{forget_listing, own_file, pi_home, running_on, work_dir, Launch};
use crate::agents;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Runtime};

const BRIDGE: &str = include_str!("bridge.mjs");
/// How long the script may take over a question that needs no one's answer.
const PATIENCE: Duration = Duration::from_secs(25);

/// Pi's own code, found from its command: the package the command belongs to.
fn package(bin: &Path) -> Option<PathBuf> {
    let real = bin.canonicalize().ok()?;
    // Installed with npm, the command is a file inside the package.
    if let Some(folder) = real.ancestors().find(|folder| folder.ends_with("@earendil-works/pi-coding-agent")) {
        return Some(folder.to_path_buf());
    }
    // Pi's own installer leaves a launcher beside a folder of releases, and a note of the one in use.
    let install = real.parent()?.parent()?.join("install");
    let version = std::fs::read_to_string(install.join("current-version")).ok()?;
    let version = version.trim();
    let plain = !version.is_empty() && !version.starts_with('.') && version.chars().all(|c| c.is_ascii_alphanumeric() || "._+-".contains(c));
    let folder = install.join("releases").join(version).join("node_modules").join("@earendil-works").join("pi-coding-agent");
    (plain && folder.join("dist").join("index.js").is_file()).then_some(folder)
}

/// The Node that runs the script: the one Pi's installer brought, which is not on the PATH, or the user's.
fn node() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let data = std::env::var_os("XDG_DATA_HOME").filter(|data| !data.is_empty()).map(PathBuf::from).or_else(|| home.map(|home| home.join(".local").join("share")));
    let own = data.map(|data| data.join("pi-node").join("current").join("bin").join("node")).filter(|node| node.is_file());
    own.or_else(|| agents::find_bin("node"))
}

/// The script, set to do one thing.
fn bridge(launch: &Launch, verb: &[&str]) -> Result<Command, String> {
    let package = package(launch.bin())
        .ok_or("Ruddy could not find Pi’s own code from its command, so it cannot show or change its providers here. Use `pi auth login` in a terminal.")?;
    let node = node().ok_or("Pi’s providers are read with Node, which Ruddy could not find.")?;
    let script = own_file("bridge.mjs", BRIDGE)?;
    let folder = work_dir();
    std::fs::create_dir_all(&folder).map_err(|err| format!("Could not make {}: {err}", folder.display()))?;
    let mut command = crate::sys::command(node);
    command.arg(script).arg(package).args(verb).current_dir(folder).env("PATH", agents::child_path());
    for (name, value) in launch.env() {
        command.env(name, value);
    }
    Ok(command)
}

/// Runs the script to its end and returns what it printed. A script that never ends is ended.
fn to_the_end(mut command: Command) -> Result<String, String> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|err| format!("Could not start Node for Pi’s providers: {err}"))?;
    let mut stdout = child.stdout.take().ok_or("Could not read from Pi’s providers.")?;
    let printed = thread::spawn(move || {
        let mut text = String::new();
        let _ = stdout.read_to_string(&mut text);
        text
    });
    let deadline = Instant::now() + PATIENCE;
    while matches!(child.try_wait(), Ok(None)) {
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Pi did not answer about its providers.".into());
        }
        thread::sleep(Duration::from_millis(15));
    }
    let _ = child.wait();
    Ok(printed.join().unwrap_or_default())
}

/// What the script said last: its answer, or why there is none.
fn last_word(printed: &str, wanted: &str) -> Result<Value, String> {
    let lines = printed.lines().filter_map(|line| serde_json::from_str::<Value>(line).ok());
    let mut failed = None;
    for line in lines {
        if line["type"] == wanted {
            return Ok(line);
        }
        if line["type"] == "failed" {
            failed = line["message"].as_str().map(str::to_string);
        }
    }
    Err(failed.unwrap_or_else(|| "Pi’s providers could not be read.".into()))
}

/// What the window is given: Pi's providers, and where Pi keeps what belongs to them.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Listed {
    /// Each provider as the script describes it (`bridge.mjs`).
    pub(crate) providers: Value,
    /// Pi's own folder, with the home folder written as `~`.
    home: String,
    /// The file the user's own endpoints are written in, and whether it is there.
    models_file: String,
    models_file_there: bool,
}

/// The names Pi gave its providers when they were last listed, by id.
static NAMES: LazyLock<Mutex<HashMap<String, String>>> = LazyLock::new(Default::default);

/// A provider's name as Pi itself gives it, if the providers have been listed.
pub(crate) fn name_of(id: &str) -> Option<String> {
    NAMES.lock().unwrap().get(id).cloned()
}

pub(crate) fn list(launch: &Launch) -> Result<Listed, String> {
    let answer = last_word(&to_the_end(bridge(launch, &["list"])?)?, "providers")?;
    let providers = answer["providers"].clone();
    if let Some(all) = providers.as_array() {
        let mut names = NAMES.lock().unwrap();
        for provider in all {
            if let (Some(id), Some(name)) = (provider["id"].as_str(), provider["name"].as_str()) {
                names.insert(id.to_string(), name.to_string());
            }
        }
    }
    let home = pi_home(launch.env()).unwrap_or_default();
    let models_file = home.join("models.json");
    Ok(Listed {
        providers,
        home: agents::short_path(&home),
        models_file_there: models_file.is_file(),
        models_file: models_file.to_string_lossy().into_owned(),
    })
}

/// A provider's id goes onto a command line, so it must look like one.
fn plain(provider: &str) -> Result<(), String> {
    let fine = !provider.is_empty()
        && provider.len() <= 80
        && !provider.starts_with('-')
        && provider.chars().all(|c| c.is_ascii_alphanumeric() || "-._".contains(c));
    if fine { Ok(()) } else { Err("Ruddy does not know that provider.".into()) }
}

/// A sign-in under way.
struct SignIn {
    /// Tells one attempt from the next.
    session: u64,
    child: Arc<Mutex<Child>>,
    stdin: Option<ChildStdin>,
}

/// One sign-in at a time for each provider.
static SIGN_INS: LazyLock<Mutex<HashMap<String, SignIn>>> = LazyLock::new(Default::default);
static SESSION: AtomicU64 = AtomicU64::new(1);

/// What hears about a sign-in: each event, ready to send.
type Sink = Arc<dyn Fn(Value) + Send + Sync>;

/// Opens a sign-in page in the user's browser. Only a web address is opened.
fn open_page(url: &str) {
    if url.starts_with("https://") || url.starts_with("http://") {
        let _ = crate::sys::command("/usr/bin/open").arg(url).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
    }
}

/// Starts signing Pi in to a provider, with an account (`oauth`) or a key (`api_key`).
/// `opens` is what opens a sign-in page. Returns the attempt's number.
pub(crate) fn sign_in(launch: &Launch, provider: &str, how: &str, sink: Sink, opens: fn(&str)) -> Result<u64, String> {
    plain(provider)?;
    if how != "oauth" && how != "api_key" {
        return Err("Ruddy does not know that way of signing in.".into());
    }
    cancel(provider);
    let mut child = bridge(launch, &["login", provider, how])?
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|err| format!("Could not start Node for Pi’s providers: {err}"))?;
    let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
        let _ = child.kill();
        return Err("Could not connect to Pi’s providers.".into());
    };
    let session = SESSION.fetch_add(1, Ordering::Relaxed);
    let child = Arc::new(Mutex::new(child));
    SIGN_INS.lock().unwrap().insert(provider.to_string(), SignIn { session, child: child.clone(), stdin: Some(stdin) });

    let provider = provider.to_string();
    thread::spawn(move || {
        let tell = |mut event: Value| {
            event["provider"] = json!(provider);
            event["session"] = json!(session);
            sink(event);
        };
        let mut done = false;
        let mut why = None;
        for line in BufReader::new(stdout).lines() {
            let Ok(line) = line else { break };
            let Ok(event) = serde_json::from_str::<Value>(&line) else { continue };
            match event["type"].as_str() {
                Some("done") => done = true,
                Some("failed") => why = event["message"].as_str().map(str::to_string),
                Some("auth_url") => {
                    if let Some(url) = event["url"].as_str() {
                        opens(url);
                    }
                    tell(event);
                }
                Some(_) => tell(event),
                None => {}
            }
        }
        let _ = child.lock().unwrap().wait();
        let mine = {
            let mut all = SIGN_INS.lock().unwrap();
            let mine = all.get(&provider).is_some_and(|running| running.session == session);
            if mine {
                all.remove(&provider);
            }
            mine
        };
        if done {
            // Pi has a provider more: its models are asked for again.
            forget_listing();
        }
        // An attempt that was replaced by a later one says nothing more.
        if mine || done {
            let cancelled = why.as_deref() == Some("cancelled");
            tell(json!({ "type": "ended", "ok": done, "cancelled": cancelled, "message": why.filter(|_| !done && !cancelled) }));
        }
    });
    Ok(session)
}

/// Answers a question of the sign-in under way, or skips it.
pub(crate) fn reply(provider: &str, id: u64, value: Option<&str>) -> Result<(), String> {
    let mut all = SIGN_INS.lock().unwrap();
    let stdin = all.get_mut(provider).and_then(|running| running.stdin.as_mut()).ok_or("That sign-in is over.")?;
    let answer = match value {
        Some(value) => json!({ "id": id, "value": value }),
        None => json!({ "id": id, "cancel": true }),
    };
    writeln!(stdin, "{answer}").and_then(|()| stdin.flush()).map_err(|_| "That sign-in is over.".to_string())
}

/// Gives a sign-in up. The script is told, and ended if it does not go by itself.
pub(crate) fn cancel(provider: &str) {
    let Some(mut running) = SIGN_INS.lock().unwrap().remove(provider) else { return };
    if let Some(mut stdin) = running.stdin.take() {
        let _ = writeln!(stdin, "{}", json!({ "cancel": true })).and_then(|()| stdin.flush());
    }
    let child = running.child.clone();
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(600));
        let _ = child.lock().unwrap().kill();
    });
}

/// Ends every sign-in, as Ruddy closes.
pub fn stop_all() {
    for (_, mut running) in SIGN_INS.lock().unwrap().drain() {
        running.stdin = None;
        let _ = running.child.lock().unwrap().kill();
    }
}

/// Takes a provider's sign-in or key out of Pi's own file. What an environment variable or
/// the user's models.json brings stays.
pub(crate) fn sign_out(launch: &Launch, provider: &str) -> Result<(), String> {
    plain(provider)?;
    cancel(provider);
    last_word(&to_the_end(bridge(launch, &["logout", provider])?)?, "done")?;
    forget_listing();
    Ok(())
}

/// Pi's providers: which it has, which are ready, and how each is signed in.
#[tauri::command(async)]
pub fn pi_providers() -> Result<Listed, String> {
    list(&Launch::found()?)
}

/// Starts signing Pi in to a provider. Its progress arrives as `ruddy:pi-sign-in` events.
#[tauri::command]
pub fn pi_provider_sign_in<R: Runtime>(app: AppHandle<R>, provider: String, how: String) -> Result<u64, String> {
    // Only Ruddy's own interface hears these: they carry the sign-in address.
    let sink: Sink = Arc::new(move |event| {
        let _ = app.emit_to("main", "ruddy:pi-sign-in", event);
    });
    sign_in(&Launch::found()?, &provider, &how, sink, open_page)
}

/// Answers a question of a sign-in. No `value` skips the question.
#[tauri::command]
pub fn pi_provider_reply(provider: String, id: u64, value: Option<String>) -> Result<(), String> {
    reply(&provider, id, value.as_deref())
}

#[tauri::command]
pub fn pi_provider_cancel(provider: String) {
    cancel(&provider);
}

/// Signs Pi out of a provider. Its running threads on that provider stop first: they share the sign-in.
#[tauri::command(async)]
pub fn pi_provider_sign_out<R: Runtime>(app: AppHandle<R>, provider: String) -> Result<(), String> {
    plain(&provider)?;
    for thread in running_on(&provider) {
        crate::runner::stop(&app, &thread);
    }
    sign_out(&Launch::found()?, &provider)
}
