//! A browser for agents. Every run gets a browser of its own, so an agent can
//! open a page, act on it and take screenshots, and the thread shows those on
//! the step's row (`pictures.rs`).
//!
//! The browser is Playwright's MCP server (`@playwright/mcp`), a Node program
//! that drives the Chrome already on this Mac: hidden, and with a fresh profile
//! for each run, so it never touches the user's own Chrome or its sign-ins.
//! Ruddy fetches the server once into Ruddy’s folder (`~/.ruddy`) and hands it to the
//! agent as an MCP server, which any agent that takes MCP servers can use:
//! Claude Code as flags (`flags`), Codex as settings for the run's thread
//! (`for_codex`), DeepSeek Harness as a server of the run's session (`for_acp`).
//!
//! The server is started inside the run's own folder and takes that folder as
//! its workspace. So whatever it saves stays out of the project and goes with
//! the run, a screenshot the agent gave a file name included.
//!
//! A small script of Ruddy's starts the server (`browser/keeper.cjs`). With it Ruddy knows which
//! browsers are open, closes those nobody uses, and lets the user close one (`browser/open.rs`).
//! It also has the server's own tools say what an agent has to know of files, so no agent's
//! prompt says anything of the browser. Settings can turn the browser off (`browser_switch`).
//! Checked against @playwright/mcp 0.0.86, Claude Code 2.1.326 and Codex 0.171.0.

use crate::sys::RealPath;
use crate::{agents, chrome};
use serde::Serialize;
use serde_json::{json, Value};
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, Runtime};

pub mod open;

/// The name agents know the browser under: its tools are `mcp__ruddy-browser__browser_navigate` and so on.
pub const SERVER: &str = "ruddy-browser";
const PACKAGE: &str = "@playwright/mcp";
/// Pinned, so a new release cannot change what agents get without a change here.
const VERSION: &str = "0.0.86";
/// The server needs Node 20 or later.
const NODE_MAJOR: u32 = 20;
/// Fetching the server is a download of about 4 MB. Past this, something is wrong.
const FETCH_LIMIT: Duration = Duration::from_secs(180);
/// What Node runs to start the server: it moves into the folder named first, runs the server's
/// own `cli.js`, named second, with the arguments that follow, and looks after its Chrome.
const KEEPER: &str = include_str!("browser/keeper.cjs");
/// The file, in the browser's folder, Node runs that from.
const KEEPER_FILE: &str = "keeper.cjs";
/// The file, in the browser's folder, that keeps each "always allow" Ruddy has to remember
/// itself: the projects, listed under the agent they were allowed for. Claude Code keeps its
/// own, in the project's settings.
const ALLOWED: &str = "allowed.json";
/// The file, in the browser's folder, that keeps what Settings › Browser has: the two switches
/// here, and the time an unused browser stays open (`open.rs`).
const SETTINGS: &str = "settings.json";
/// The switches in it, both on unless turned off: whether agents get this browser, and whether
/// Claude Code uses the user's own Chrome (`chrome.rs`).
const HIDDEN: &str = "hidden";
const CHROME: &str = "chrome";

/// Steps that only look at the page the agent has open. They never ask first.
/// Opening a page, or acting on one, still asks in the modes that ask.
const LOOKS: [&str; 10] = [
    "take_screenshot",
    "snapshot",
    "console_messages",
    "network_requests",
    "network_request",
    "find",
    "wait_for",
    "resize",
    "emulate_media",
    "close",
];

/// What the projects column says about the browser.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    /// Agents get the browser on their next run.
    pub ready: bool,
    /// A few words when there is something to say, e.g. "needs Node.js".
    pub hint: Option<String>,
    /// The longer reason, for a tooltip.
    pub detail: Option<String>,
}

impl Status {
    fn waiting(hint: &str, detail: impl Into<String>) -> Self {
        Status { ready: false, hint: Some(hint.into()), detail: Some(detail.into()) }
    }

    fn ready() -> Self {
        Status {
            ready: true,
            hint: None,
            detail: Some("Agents can open pages and take screenshots. Each run gets a hidden browser of its own.".into()),
        }
    }

    fn off() -> Self {
        Status::waiting("off", "Turned off in Settings.")
    }
}

/// Which browser the server drives.
#[derive(Clone, Debug, PartialEq, Eq)]
// Off the Mac the server finds the browser by itself, so only the first of these is made there.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
enum Chromium {
    /// Chrome where the server looks by itself.
    Found,
    /// One of the server's other names for an installed browser, e.g. `msedge`.
    Named(&'static str),
    /// A browser somewhere the server does not look.
    At(PathBuf),
}

/// What it takes to start the browser's server for a run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Launch {
    node: PathBuf,
    /// The script that starts it (`KEEPER`).
    keeper: PathBuf,
    cli: PathBuf,
    chromium: Chromium,
}

/// The browser as this app has it: whether agents can use it, and how to start it.
#[derive(Default)]
pub struct Browser {
    inner: Mutex<Inner>,
    open: open::Open,
}

#[derive(Default)]
struct Inner {
    status: Status,
    launch: Option<Launch>,
    /// The browser's folder in the app data. Empty until `settle` has said where it is.
    dir: PathBuf,
    /// Where each run's browser writes its files, one folder per thread.
    out: PathBuf,
}

/// What gives a Codex run its browser.
#[derive(Clone, Debug, PartialEq)]
pub struct ForCodex {
    /// The server, as Codex's settings describe one: the value of `mcp_servers.<SERVER>`.
    pub server: Value,
    /// Nothing the browser does asks first.
    pub allowed: bool,
}

/// What gives a Pi run its browser.
#[derive(Clone, Debug, PartialEq)]
pub struct ForPi {
    /// The server, as Pi's own settings describe one: an entry of `mcpServers`.
    pub server: Value,
    /// The tools that never ask first, by the start of the names Pi gives them.
    pub free: Vec<String>,
    /// Nothing the browser does asks first.
    pub allowed: bool,
}

/// What gives a run its browser when the agent takes servers the standard way, one list to a session.
#[derive(Clone, Debug, PartialEq)]
pub struct ForAcp {
    /// The server, as the Agent Client Protocol describes one started over stdio.
    pub server: Value,
}

impl Browser {
    pub fn status(&self) -> Status {
        self.inner.lock().unwrap().status.clone()
    }

    /// Where the browser's folder is, and with it what the user set in Settings.
    fn know(&self, dir: &Path) {
        let mut inner = self.inner.lock().unwrap();
        inner.dir = dir.to_path_buf();
        inner.out = dir.join("out");
    }

    /// Records how getting the browser ready went. `dir` is the browser's folder in the app data.
    /// One that was turned off meanwhile stays off.
    pub fn settle(&self, dir: &Path, found: Result<Launch, Status>) {
        self.know(dir);
        let mut inner = self.inner.lock().unwrap();
        match found.and_then(|launch| if switched_on(dir, HIDDEN) { Ok(launch) } else { Err(Status::off()) }) {
            Ok(launch) => {
                inner.launch = Some(launch);
                inner.status = Status::ready();
            }
            Err(status) => {
                inner.launch = None;
                inner.status = status;
            }
        }
    }

    /// Whether the user has Claude Code use their own Chrome. `chrome::given` has the rest.
    pub fn chrome_on(&self) -> bool {
        switched_on(&self.inner.lock().unwrap().dir, CHROME)
    }

    /// Keeps one thing Settings has, beside the others. One at a time, so none is lost.
    fn keep(&self, key: &str, value: Value) -> Result<(), String> {
        let inner = self.inner.lock().unwrap();
        if inner.dir.as_os_str().is_empty() {
            return Err("The browser’s folder is not known yet.".into());
        }
        let file = inner.dir.join(SETTINGS);
        let write = || -> std::io::Result<()> {
            fs::create_dir_all(&inner.dir)?;
            let mut all = match fs::read_to_string(&file) {
                Ok(text) => serde_json::from_str(&text).unwrap_or_default(),
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => serde_json::Map::new(),
                Err(err) => return Err(err),
            };
            all.insert(key.to_string(), value);
            // Written beside the file and moved into place, so it is never left half written.
            let part = inner.dir.join(format!("{SETTINGS}.part"));
            fs::write(&part, Value::Object(all).to_string())?;
            fs::rename(&part, &file)
        };
        write().map_err(|err| format!("Could not keep that: {err}"))
    }

    /// The flags that give the agent a browser for one run, if the browser is ready.
    pub fn flags(&self, thread_id: &str) -> Vec<String> {
        let inner = self.inner.lock().unwrap();
        match (&inner.launch, run_folder(&inner.out, thread_id)) {
            (Some(launch), Some(out)) => {
                // The agent is told it may read this folder, so the folder is there before the agent starts.
                let _ = fs::create_dir_all(&out);
                flags(launch, &out)
            }
            _ => Vec::new(),
        }
    }

    /// What gives a Codex run its browser, if the browser is ready. `asks` is false in a
    /// mode that never asks. Where the user said "always" for this project, nothing asks either.
    pub fn for_codex(&self, thread_id: &str, project: &str, asks: bool) -> Option<ForCodex> {
        let inner = self.inner.lock().unwrap();
        let (launch, out) = (inner.launch.as_ref()?, run_folder(&inner.out, thread_id)?);
        // The server starts inside this folder, so the folder is there before Codex starts it.
        let _ = fs::create_dir_all(&out);
        let allowed = !asks || allowed_in(&inner.dir, "codex").iter().any(|kept| kept == project);
        Some(ForCodex { server: codex_server(launch, &out, allowed), allowed })
    }

    /// What gives a run its browser on an agent that takes servers with each session, if the
    /// browser is ready: DeepSeek Harness and Antigravity. DeepSeek Harness has no say in when
    /// a server's tool asks, so there nothing the browser does asks first. Antigravity asks
    /// before each, even in Auto, and Ruddy answers yes for the user (`agy::Run::on_request`).
    pub fn for_acp(&self, thread_id: &str) -> Option<ForAcp> {
        let inner = self.inner.lock().unwrap();
        let (launch, out) = (inner.launch.as_ref()?, run_folder(&inner.out, thread_id)?);
        // The server starts inside this folder, so the folder is there before the agent starts it.
        let _ = fs::create_dir_all(&out);
        let (command, args) = server(launch, &out);
        Some(ForAcp { server: json!({ "name": SERVER, "command": command, "args": args, "env": [] }) })
    }

    /// What gives a Pi run its browser, if the browser is ready. Pi does not ask before any
    /// tool: Ruddy's own extension does (`pi/gate.ts`), and is told here which of the browser's
    /// steps go without. `asks` is false in a mode that never asks. Where the user said
    /// "always" for this project, nothing the browser does asks either.
    pub fn for_pi(&self, thread_id: &str, project: &str, asks: bool) -> Option<ForPi> {
        let inner = self.inner.lock().unwrap();
        let (launch, out) = (inner.launch.as_ref()?, run_folder(&inner.out, thread_id)?);
        // The server starts inside this folder, so the folder is there before Pi starts it.
        let _ = fs::create_dir_all(&out);
        let allowed = !asks || allowed_in(&inner.dir, "pi").iter().any(|kept| kept == project);
        let (command, args) = server(launch, &out);
        // Pi writes a server's name into its tools' names with `_` for every `-`.
        let prefix = format!("mcp__{}__", SERVER.replace('-', "_"));
        let free = if allowed { vec![prefix] } else { LOOKS.iter().map(|step| format!("{prefix}browser_{step}")).collect() };
        let server = json!({
            "command": command,
            "args": args,
            // Each tool is offered to the model as itself, not through a script or a search.
            "exposure": "direct",
            "description": "A browser of this run’s own: it opens pages, clicks, types and takes screenshots.",
        });
        Some(ForPi { server, free, allowed })
    }

    /// Keeps the user's "always" for an agent that has nowhere of its own to keep it for one
    /// project: from then on the browser's steps do not ask in that project, in any mode.
    pub fn allow_always(&self, agent: &str, project: &str) -> Result<(), String> {
        let inner = self.inner.lock().unwrap();
        if inner.dir.as_os_str().is_empty() {
            return Err("The browser’s folder is not known yet.".into());
        }
        let file = inner.dir.join(ALLOWED);
        let mut all: serde_json::Map<String, Value> =
            fs::read_to_string(&file).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default();
        let mut projects = allowed_in(&inner.dir, agent);
        if projects.iter().any(|kept| kept == project) {
            return Ok(());
        }
        projects.push(project.to_string());
        all.insert(agent.to_string(), json!(projects));
        let text = serde_json::to_string_pretty(&all).map_err(|err| err.to_string())?;
        // Written beside the file and moved into place, so the list is never left half written.
        let part = inner.dir.join(format!("{ALLOWED}.part"));
        fs::create_dir_all(&inner.dir)
            .and_then(|_| fs::write(&part, text))
            .and_then(|_| fs::rename(&part, &file))
            .map_err(|err| format!("Could not write {}: {err}", file.display()))
    }

    /// The picture files a screenshot step's result links to. A browser saves a
    /// screenshot the agent gave a file name, and answers with a link in place of
    /// the picture. Only a file in the run's own folder or in the project is
    /// taken, whatever the link says.
    pub fn saved_pictures(&self, thread_id: &str, project: &str, result: &[&str]) -> Vec<PathBuf> {
        let out = self.inner.lock().unwrap().out.clone();
        let roots: Vec<PathBuf> = [run_folder(&out, thread_id), Some(PathBuf::from(project))]
            .into_iter()
            .flatten()
            .filter_map(|folder| folder.real_path().ok())
            .collect();
        let mut found: Vec<PathBuf> = Vec::new();
        for link in result.iter().flat_map(|text| saved(text)) {
            // A link given relative to the server's workspace is read from the project:
            // that is the workspace of a browser the user set up themself.
            let Ok(file) = Path::new(project).join(link).real_path() else { continue };
            if file.is_file() && roots.iter().any(|root| file.starts_with(root)) && !found.contains(&file) {
                found.push(file);
            }
        }
        found
    }

    /// Removes what a run's browser wrote, once the run is over.
    pub fn forget(&self, thread_id: &str) {
        let out = self.inner.lock().unwrap().out.clone();
        if let Some(folder) = run_folder(&out, thread_id) {
            let _ = fs::remove_dir_all(folder);
        }
    }
}

/// A run's folder under `out`. `None` for a thread id that is not safe as a folder name.
fn run_folder(out: &Path, thread_id: &str) -> Option<PathBuf> {
    let safe = !thread_id.is_empty()
        && thread_id.len() <= 120
        && thread_id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'));
    (safe && !out.as_os_str().is_empty()).then(|| out.join(thread_id))
}

/// Gets the browser ready in the background and tells the window how it went.
/// `dir` is the browser's folder in the app data.
pub fn start<R: Runtime>(app: &AppHandle<R>, dir: PathBuf) {
    // Known at once: a run may start before the browser is ready, and goes by the switches too.
    app.state::<crate::AppState>().browser.know(&dir);
    let app = app.clone();
    thread::spawn(move || {
        if held_off() {
            report(&app, &dir, Err(Status::waiting("off", "Turned off with RUDDY_BROWSER=off.")));
            return;
        }
        // No run is alive yet, so anything an earlier run's browser left behind can go.
        let _ = fs::remove_dir_all(dir.join("out"));
        let _ = fs::remove_dir_all(dir.join(open::CTL));
        open::watch(app.clone());
        get_ready(&app, &dir);
    });
}

/// Whether `RUDDY_BROWSER=off` keeps the browser off, whatever Settings says.
fn held_off() -> bool {
    std::env::var("RUDDY_BROWSER").is_ok_and(|value| value.eq_ignore_ascii_case("off"))
}

fn report<R: Runtime>(app: &AppHandle<R>, dir: &Path, found: Result<Launch, Status>) {
    let state = app.state::<crate::AppState>();
    state.browser.settle(dir, found);
    let _ = app.emit("ruddy:browser", state.browser.status());
}

/// Gets the browser ready where Settings has it on: turned off, nothing is looked for or fetched.
fn get_ready<R: Runtime>(app: &AppHandle<R>, dir: &Path) {
    // Turned off and on again while it is fetched, it is still fetched once.
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|gone| gone.into_inner());
    if !switched_on(dir, HIDDEN) {
        return report(app, dir, Err(Status::off()));
    }
    if app.state::<crate::AppState>().browser.status().ready {
        return;
    }
    report(app, dir, Err(Status::waiting("getting ready", "Fetching the browser’s tools. This happens once.")));
    report(app, dir, prepare(dir));
}

/// What `SETTINGS` in `dir` has under `key`. Null where nothing was set.
fn setting(dir: &Path, key: &str) -> Value {
    if dir.as_os_str().is_empty() {
        return Value::Null;
    }
    let all: Value = fs::read_to_string(dir.join(SETTINGS)).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default();
    all[key].clone()
}

/// Whether a switch is on: it is, unless the user turned it off.
fn switched_on(dir: &Path, switch: &str) -> bool {
    setting(dir, switch) != Value::Bool(false)
}

/// The two switches of Settings › Browser, as the window shows them.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Switches {
    /// Agents get the hidden browser.
    pub hidden: bool,
    /// `RUDDY_BROWSER=off` keeps it off.
    pub hidden_held: bool,
    /// Claude Code uses the user's own Chrome.
    pub chrome: bool,
    /// `RUDDY_CHROME=off` keeps it off.
    pub chrome_held: bool,
    /// Whether Claude's extension, which that takes, is in a browser of the user's.
    pub extension: chrome::Extension,
}

impl Browser {
    fn switches(&self) -> Switches {
        let dir = self.inner.lock().unwrap().dir.clone();
        let (hidden_held, chrome_held) = (held_off(), !chrome::on());
        Switches {
            hidden: !hidden_held && switched_on(&dir, HIDDEN),
            hidden_held,
            chrome: !chrome_held && switched_on(&dir, CHROME),
            chrome_held,
            extension: chrome::extension(),
        }
    }
}

/// How the two switches are set, and whether Claude's extension is there.
#[tauri::command(async)]
pub fn browser_switches(state: tauri::State<crate::AppState>) -> Switches {
    state.browser.switches()
}

/// Turns one of them on or off, for the runs that start from now on.
#[tauri::command(async)]
pub fn browser_switch<R: Runtime>(app: AppHandle<R>, which: String, on: bool) -> Result<Switches, String> {
    let state = app.state::<crate::AppState>();
    if which != HIDDEN && which != CHROME {
        return Err("Ruddy has no such switch.".into());
    }
    state.browser.keep(&which, json!(on))?;
    if which == HIDDEN && !held_off() {
        let dir = state.browser.inner.lock().unwrap().dir.clone();
        if on {
            let app = app.clone();
            thread::spawn(move || get_ready(&app, &dir));
        } else {
            report(&app, &dir, Err(Status::off()));
        }
    }
    Ok(state.browser.switches())
}

/// Finds what the browser needs, and fetches its server the first time.
/// The first time takes a download, so this is never called in the middle of a turn:
/// an agent that waits too long for its tools starts without them.
pub fn prepare(dir: &Path) -> Result<Launch, Status> {
    let no_node = || {
        Status::waiting(
            "needs Node.js",
            format!("Node.js {NODE_MAJOR} or later was not found. Install it from nodejs.org, then open Ruddy again."),
        )
    };
    let node = agents::find_bin("node").ok_or_else(no_node)?;
    let version = crate::sys::command(&node).arg("--version").output().ok();
    let major = version.and_then(|out| node_major(&String::from_utf8_lossy(&out.stdout)));
    if major.is_none_or(|major| major < NODE_MAJOR) {
        return Err(no_node());
    }
    let chromium = find_chromium()
        .ok_or_else(|| Status::waiting("needs Chrome", "Google Chrome was not found in Applications."))?;

    let home = dir.join(VERSION);
    let cli = home.join("node_modules").join(PACKAGE).join("cli.js");
    if !cli.is_file() {
        let npm = agents::find_bin("npm").ok_or_else(no_node)?;
        fetch(&npm, dir).map_err(|reason| Status::waiting("could not be set up", reason))?;
        if !cli.is_file() {
            return Err(Status::waiting("could not be set up", "The browser’s tools were fetched, but not found afterwards."));
        }
    }
    let keeper = put_keeper(dir).map_err(|err| Status::waiting("could not be set up", format!("Could not write the browser’s start script: {err}")))?;
    Ok(Launch { node, keeper, cli, chromium })
}

/// Writes the script that starts the server, where it is not there as this Ruddy has it.
fn put_keeper(dir: &Path) -> std::io::Result<PathBuf> {
    let file = dir.join(KEEPER_FILE);
    if fs::read_to_string(&file).is_ok_and(|there| there == KEEPER) {
        return Ok(file);
    }
    let part = dir.join(format!("{KEEPER_FILE}.part"));
    fs::write(&part, KEEPER)?;
    fs::rename(&part, &file)?;
    Ok(file)
}

/// The major version in what `node --version` prints, e.g. 24 for `v24.22.0`.
fn node_major(printed: &str) -> Option<u32> {
    printed.trim().trim_start_matches('v').split('.').next()?.parse().ok()
}

/// A Chromium browser on this Mac that the server can drive. Only Chrome has been tried.
#[cfg(target_os = "macos")]
fn find_chromium() -> Option<Chromium> {
    let chrome = "Google Chrome.app/Contents/MacOS/Google Chrome";
    if Path::new("/Applications").join(chrome).is_file() {
        return Some(Chromium::Found);
    }
    let own = crate::sys::home_var().map(|home| PathBuf::from(home).join("Applications").join(chrome));
    if let Some(path) = own.filter(|path| path.is_file()) {
        return Some(Chromium::At(path));
    }
    if Path::new("/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge").is_file() {
        return Some(Chromium::Named("msedge"));
    }
    let chromium = Path::new("/Applications/Chromium.app/Contents/MacOS/Chromium");
    chromium.is_file().then(|| Chromium::At(chromium.to_path_buf()))
}

/// On Windows: Chrome where its installer puts it, for everyone or for this user; else Edge,
/// which Windows comes with.
#[cfg(windows)]
fn find_chromium() -> Option<Chromium> {
    let var = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from);
    let chrome = r"Google\Chrome\Application\chrome.exe";
    let everyone = ["ProgramFiles", "ProgramFiles(x86)"].into_iter().filter_map(|name| var(name)).map(|dir| dir.join(chrome));
    if everyone.into_iter().any(|path| path.is_file()) {
        return Some(Chromium::Found);
    }
    if let Some(own) = var("LOCALAPPDATA").map(|dir| dir.join(chrome)).filter(|path| path.is_file()) {
        return Some(Chromium::At(own));
    }
    let edge = r"Microsoft\Edge\Application\msedge.exe";
    let has_edge = ["ProgramFiles(x86)", "ProgramFiles"].into_iter().filter_map(|name| var(name)).any(|dir| dir.join(edge).is_file());
    has_edge.then_some(Chromium::Named("msedge"))
}

/// Elsewhere the server looks for Chrome by itself, and says so if there is none.
#[cfg(not(any(target_os = "macos", windows)))]
fn find_chromium() -> Option<Chromium> {
    Some(Chromium::Found)
}

/// Fetches the server into `dir/<version>`. It is put together beside that folder
/// and moved into place whole, so a fetch that was cut short never looks ready.
fn fetch(npm: &Path, dir: &Path) -> Result<(), String> {
    let part = dir.join(format!("{VERSION}.part"));
    let _ = fs::remove_dir_all(&part);
    fs::create_dir_all(&part).map_err(|err| format!("Could not make a folder for the browser’s tools: {err}"))?;
    // What npm says goes to a file, so there is no pipe to keep empty while it works.
    let log_path = dir.join("fetch.log");
    let log = File::create(&log_path).map_err(|err| format!("Could not write {}: {err}", log_path.display()))?;
    let errors = log.try_clone().map_err(|err| err.to_string())?;
    let mut child = crate::sys::command(npm)
        .arg("install")
        .arg("--prefix")
        .arg(&part)
        // Nothing the packages bring is run while they are fetched.
        .args(["--ignore-scripts", "--no-audit", "--no-fund", "--loglevel", "error"])
        .arg(format!("{PACKAGE}@{VERSION}"))
        .env("PATH", agents::child_path())
        .stdin(Stdio::null())
        .stdout(log)
        .stderr(errors)
        .spawn()
        .map_err(|err| format!("Could not start npm: {err}"))?;

    let started = Instant::now();
    let fetched = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.success(),
            Ok(None) if started.elapsed() > FETCH_LIMIT => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("Fetching the browser’s tools from npm took too long.".into());
            }
            Ok(None) => thread::sleep(Duration::from_millis(100)),
            Err(err) => return Err(format!("Could not wait for npm: {err}")),
        }
    };
    if !fetched {
        let said = fs::read_to_string(&log_path).unwrap_or_default();
        let last = said.lines().rev().find(|line| !line.trim().is_empty()).unwrap_or("npm gave no reason");
        let _ = fs::remove_dir_all(&part);
        return Err(format!("npm could not fetch the browser’s tools: {}", last.chars().take(300).collect::<String>()));
    }

    let home = dir.join(VERSION);
    let _ = fs::remove_dir_all(&home);
    fs::rename(&part, &home).map_err(|err| format!("Could not put the browser’s tools in place: {err}"))?;
    // An earlier version's copy is no longer used.
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let old = name.to_string_lossy();
        let numbered = old.split('.').count() >= 3 && old.chars().all(|c| c.is_ascii_digit() || c == '.');
        if numbered && old != VERSION {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
    Ok(())
}

/// The projects where the user said "always" to the browser for this agent, as `ALLOWED` in `dir` lists them.
fn allowed_in(dir: &Path, agent: &str) -> Vec<String> {
    if dir.as_os_str().is_empty() {
        return Vec::new();
    }
    let all: Value = fs::read_to_string(dir.join(ALLOWED)).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default();
    all[agent].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect()
}

/// What starts the server for one run: Node, and what Node is given.
fn server(launch: &Launch, out: &Path) -> (String, Vec<String>) {
    let text = |path: &Path| path.to_string_lossy().into_owned();
    // Beside `out`, under the same thread: what the server says of its browser (`open.rs`).
    let ctl = out.ancestors().nth(2).unwrap_or(out).join(open::CTL).join(out.file_name().unwrap_or_default());
    // Node moves into the run's folder first, so the server starts inside it.
    let mut args = vec![text(&launch.keeper), text(out), text(&launch.cli), text(&ctl)];
    // Hidden, and with a profile kept in memory: two runs never share a browser.
    args.extend(["--headless".into(), "--isolated".into()]);
    // Without this the server writes its files into the project's own folder.
    args.extend(["--output-dir".into(), text(out)]);
    // A file the agent gives a name goes into the server's workspace instead, and that is
    // the project unless the server is told to take the folder it started in. This way a
    // step that only looks, such as a screenshot, can never write into the project.
    args.push("--ignore-roots".into());
    // The server answers some steps with a link to a file it wrote. Given in full, the agent finds it at once.
    args.extend(["--file-paths".into(), "absolute".into()]);
    // Ruddy closes a browser that is not used (`open.rs`). The server's own timer would close it
    // in the middle of a long step, and forget its page and sign-ins.
    args.extend(["--idle-timeout".into(), "0".into()]);
    match &launch.chromium {
        Chromium::Found => {}
        Chromium::Named(name) => args.extend(["--browser".into(), name.to_string()]),
        Chromium::At(path) => args.extend(["--executable-path".into(), text(path)]),
    }
    (text(&launch.node), args)
}

/// Claude Code's flags for one run: the server to start, the steps that never ask,
/// and leave to read what the browser writes into `out`.
fn flags(launch: &Launch, out: &Path) -> Vec<String> {
    let text = |path: &Path| path.to_string_lossy().into_owned();
    let (command, args) = server(launch, out);
    let config = json!({ "mcpServers": { SERVER: { "command": command, "args": args } } });
    let looks: Vec<String> = LOOKS.iter().map(|step| format!("mcp__{SERVER}__browser_{step}")).collect();
    vec![
        "--mcp-config".into(),
        config.to_string(),
        "--allowedTools".into(),
        looks.join(","),
        // The server answers some steps with a file, such as the page's outline. The agent may read those.
        "--add-dir".into(),
        text(out),
    ]
}

/// The server as Codex's settings describe one, for one run's thread. Codex has a setting for
/// when each tool asks. Left alone it goes by what the server says about its tools, and this
/// server calls resizing the page and closing the browser destructive. So Ruddy says it in
/// full: every step asks but the ones that only look, as for Claude Code. `allowed` is for a
/// run where nothing asks, and says that in full too.
fn codex_server(launch: &Launch, out: &Path, allowed: bool) -> Value {
    let (command, args) = server(launch, out);
    if allowed {
        return json!({ "command": command, "args": args, "default_tools_approval_mode": "approve" });
    }
    let looks: serde_json::Map<String, Value> =
        LOOKS.iter().map(|step| (format!("browser_{step}"), json!({ "approval_mode": "approve" }))).collect();
    json!({ "command": command, "args": args, "default_tools_approval_mode": "prompt", "tools": looks })
}

/// A browser that is ready without Node or Chrome, for tests that never start it.
#[cfg(test)]
pub(crate) fn stand_in() -> Launch {
    Launch { node: "node".into(), keeper: KEEPER_FILE.into(), cli: "cli.js".into(), chromium: Chromium::Found }
}

/// What a browser tool does, from its name: `navigate` for `mcp__ruddy-browser__browser_navigate`.
/// A browser the user set up themself under another name reads the same way.
pub fn action(tool: &str) -> Option<&str> {
    let (server, step) = tool.strip_prefix("mcp__")?.rsplit_once("__browser_")?;
    (!server.is_empty() && !step.is_empty() && step.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')).then_some(step)
}

/// Whether the tool belongs to the browser Ruddy itself gives the agent.
pub fn is_ours(tool: &str) -> bool {
    tool.strip_prefix("mcp__").and_then(|rest| rest.strip_prefix(SERVER)).is_some_and(|rest| rest.starts_with("__"))
}

/// The rule saved for "always allow": the whole browser, in this project.
/// The agent's own offer covers one tool, and never one address.
pub fn allow_always() -> Value {
    json!({
        "type": "addRules",
        "rules": [{ "toolName": format!("mcp__{SERVER}") }],
        "behavior": "allow",
        "destination": "localSettings",
    })
}

/// An address as the thread shows it: `localhost:1420/settings` for `http://localhost:1420/settings`.
pub fn address(url: &str) -> String {
    let url = url.trim();
    let bare = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://")).unwrap_or(url);
    let bare = bare.strip_suffix('/').unwrap_or(bare);
    let shown = if bare.is_empty() { url } else { bare };
    cut(shown, crate::runner::WHOLE)
}

fn cut(text: &str, max: usize) -> String {
    let line = text.lines().next().unwrap_or_default().trim();
    if line.chars().count() > max {
        format!("{}…", line.chars().take(max).collect::<String>())
    } else {
        line.to_string()
    }
}

/// The address a step opens, if it opens one.
pub fn opens(action: &str, input: &Value) -> Option<String> {
    let url = input["url"].as_str().filter(|url| !url.trim().is_empty())?;
    matches!(action, "navigate" | "tabs").then(|| address(url))
}

/// What a browser step did, for its row in the thread. `page` is the address the browser is on.
pub fn summary(action: &str, input: &Value, page: Option<&str>) -> String {
    let text = |key: &str| input[key].as_str().unwrap_or_default().trim();
    // With the thing a step acted on: "Clicked Send". Without: "Clicked on the page".
    let on = |verb: &str, key: &str, bare: &str| match text(key) {
        "" => bare.to_string(),
        thing => format!("{verb} {}", cut(thing, 60)),
    };
    let at = |what: &str| match page {
        Some(page) => format!("{what} {page}"),
        None => what.to_string(),
    };
    match action {
        "navigate" => format!("Opened {}", address(text("url"))),
        "navigate_back" => "Went back".into(),
        "snapshot" => at("Read the page"),
        "take_screenshot" if !text("element").is_empty() => format!("Took a screenshot of {}", cut(text("element"), 60)),
        "take_screenshot" => at("Took a screenshot"),
        "click" if input["doubleClick"] == true => on("Double-clicked", "element", "Double-clicked on the page"),
        "click" => on("Clicked", "element", "Clicked on the page"),
        "type" => on("Typed in", "element", "Typed on the page"),
        "fill_form" => match input["fields"].as_array().map_or(0, Vec::len) {
            1 => "Filled in 1 field".into(),
            n => format!("Filled in {n} fields"),
        },
        "press_key" => on("Pressed", "key", "Pressed a key"),
        "hover" => on("Pointed at", "element", "Pointed at the page"),
        "select_option" => on("Picked from", "element", "Picked an option"),
        "drag" => on("Dragged", "startElement", "Dragged on the page"),
        "drop" => on("Dropped onto", "element", "Dropped onto the page"),
        "file_upload" => match input["paths"].as_array().map_or(0, Vec::len) {
            0 | 1 => "Chose a file".into(),
            n => format!("Chose {n} files"),
        },
        "wait_for" => match (text("text"), text("textGone"), input["time"].as_f64()) {
            ("", "", Some(seconds)) => format!("Waited {seconds}s"),
            ("", "", None) => "Waited for the page".into(),
            ("", gone, _) => format!("Waited for “{}” to go", cut(gone, 40)),
            (shown, ..) => format!("Waited for “{}”", cut(shown, 40)),
        },
        "resize" => match (input["width"].as_u64(), input["height"].as_u64()) {
            (Some(width), Some(height)) => format!("Resized the page to {width} × {height}"),
            _ => "Resized the page".into(),
        },
        "emulate_media" => match text("colorScheme") {
            scheme @ ("dark" | "light") => format!("Switched the page to {scheme}"),
            _ => "Changed how the page is shown".into(),
        },
        "console_messages" => at("Read the console"),
        "network_requests" | "network_request" => at("Read the network requests"),
        "evaluate" | "run_code_unsafe" => at("Ran a script on the page"),
        "handle_dialog" if input["accept"] == false => "Dismissed a dialog".into(),
        "handle_dialog" => "Accepted a dialog".into(),
        "tabs" => match text("action") {
            "new" if !text("url").is_empty() => format!("Opened a tab {}", address(text("url"))),
            "new" => "Opened a tab".into(),
            "close" => "Closed a tab".into(),
            "select" => "Switched tabs".into(),
            _ => "Listed the tabs".into(),
        },
        "find" => match (text("text"), text("regex")) {
            ("", "") => "Searched the page".into(),
            ("", pattern) | (pattern, _) => format!("Searched the page for {}", cut(pattern, 40)),
        },
        "close" => "Closed the browser".into(),
        other => format!("Used the browser to {}", other.replace('_', " ")),
    }
}

/// What a browser step asks leave for, to follow "wants to", and what to show under it.
pub fn approval(action: &str, input: &Value, page: Option<&str>) -> (String, String) {
    let text = |key: &str| input[key].as_str().unwrap_or_default().trim();
    let thing = |key: &str| match text(key) {
        "" => "something".to_string(),
        named => cut(named, 120),
    };
    let lines = |key: &str| -> String {
        let listed: Vec<&str> = input[key].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        listed.join("\n")
    };
    let (wants, what) = match action {
        "navigate" => return ("open a page".into(), text("url").to_string()),
        "tabs" if !text("url").is_empty() => return ("open a page".into(), text("url").to_string()),
        "tabs" => ("use the browser’s tabs", text("action").to_string()),
        "navigate_back" => ("go back a page", String::new()),
        "click" if input["doubleClick"] == true => ("double-click on a page", thing("element")),
        "click" => ("click on a page", thing("element")),
        "type" => ("type on a page", format!("“{}” into {}", cut(text("text"), 200), thing("element"))),
        "fill_form" => {
            let fields = input["fields"].as_array().into_iter().flatten();
            let filled: Vec<String> = fields
                .map(|field| {
                    let read = |key: &str| field[key].as_str().map_or_else(|| field[key].to_string(), str::to_string);
                    format!("{}: {}", read("name"), cut(&read("value"), 120))
                })
                .collect();
            ("fill in a form on a page", filled.join("\n"))
        }
        "press_key" => ("press a key on a page", text("key").to_string()),
        "hover" => ("point at something on a page", thing("element")),
        "select_option" => ("pick an option on a page", format!("{} in {}", lines("values").replace('\n', ", "), thing("element"))),
        "drag" => ("drag on a page", format!("{} to {}", thing("startElement"), thing("endElement"))),
        "drop" => ("drop something on a page", format!("{}\nonto {}", lines("paths"), thing("element"))),
        "file_upload" => ("choose a file on a page", lines("paths")),
        "evaluate" => ("run a script on a page", text("function").to_string()),
        "run_code_unsafe" => ("run a script in the browser", text("code").to_string()),
        "handle_dialog" if input["accept"] == false => ("answer a dialog on a page", "Dismiss".to_string()),
        "handle_dialog" => ("answer a dialog on a page", format!("Accept {}", text("promptText")).trim().to_string()),
        _ => ("use the browser", cut(&input.to_string(), 300)),
    };
    let detail = match page {
        Some(page) if what.is_empty() => page.to_string(),
        Some(page) => format!("{what}\non {page}"),
        None => what,
    };
    (wants.to_string(), detail)
}

/// A file the browser wrote for the agent, named for what it holds. The server answers some
/// steps with a link to such a file, and the agent then reads it.
pub fn wrote(path: &str) -> Option<&'static str> {
    let (folder, file) = path.rsplit_once('/')?;
    if !folder.contains("/browser/out/") {
        return None;
    }
    // The server names its files by what they are and when: `page-2026-11-27T07-00-16-793Z.yml`.
    let is = |start: &str, end: &str| {
        file.strip_prefix(start).is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()) && rest.ends_with(end))
    };
    if is("page-", ".yml") {
        Some("Read the page")
    } else if is("console-", ".log") {
        Some("Read the console")
    } else if is_picture(file) {
        // Under the server's own name for it, or one the agent gave it.
        Some("Looked at its screenshot")
    } else {
        Some("Looked at a file the browser saved")
    }
}

/// Whether a file's name ends like a picture the browser saves.
fn is_picture(file: &str) -> bool {
    let name = file.to_ascii_lowercase();
    [".png", ".jpeg", ".jpg", ".webp"].iter().any(|ending| name.ends_with(ending))
}

/// The pictures a step's result says the browser saved, as the paths it links to.
/// The server lists what it saved one to a line: `- [Screenshot of viewport](/…/shot.png)`.
pub fn saved(result: &str) -> Vec<&str> {
    result
        .lines()
        .filter_map(|line| line.trim().strip_prefix("- [")?.strip_suffix(')')?.rsplit_once("](").map(|(_, path)| path))
        .filter(|path| is_picture(path))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const NAVIGATE: &str = "mcp__ruddy-browser__browser_navigate";

    #[test]
    fn a_browser_tool_is_known_by_the_end_of_its_name() {
        assert_eq!(action(NAVIGATE), Some("navigate"));
        assert_eq!(action("mcp__ruddy-browser__browser_take_screenshot"), Some("take_screenshot"));
        // A browser the user set up themself reads the same way, but is not Ruddy's to allow as a whole.
        assert_eq!(action("mcp__playwright__browser_click"), Some("click"));
        assert!(is_ours(NAVIGATE) && !is_ours("mcp__playwright__browser_click"));
        assert!(!is_ours("mcp__ruddy-browser-two__browser_click"));
        for other in ["Bash", "mcp__files__read", "browser_navigate", "mcp____browser_x", "mcp__a__browser_", "mcp__a__browser_Run It"] {
            assert_eq!(action(other), None, "{other}");
        }
    }

    #[test]
    fn addresses_are_shown_without_what_every_address_has() {
        assert_eq!(address("http://localhost:1420/"), "localhost:1420");
        assert_eq!(address("https://t3.codes/docs/composer"), "t3.codes/docs/composer");
        assert_eq!(address(" http://127.0.0.1:5173/settings?tab=2 "), "127.0.0.1:5173/settings?tab=2");
        assert_eq!(address("about:blank"), "about:blank");
        assert_eq!(address("https://"), "https://");
        assert_eq!(address(&format!("https://example.com/{}", "a".repeat(100))).chars().count(), 112);
        assert_eq!(address(&format!("https://example.com/{}", "a".repeat(2000))).chars().count(), crate::runner::WHOLE + 1);
    }

    #[test]
    fn steps_are_named_for_what_they_did() {
        let page = Some("localhost:1420");
        let said = |step: &str, input: Value| summary(step, &input, page);
        assert_eq!(said("navigate", json!({ "url": "http://localhost:1420/settings" })), "Opened localhost:1420/settings");
        assert_eq!(said("take_screenshot", json!({ "scale": "css" })), "Took a screenshot localhost:1420");
        assert_eq!(said("take_screenshot", json!({ "element": "Send button", "target": "e3" })), "Took a screenshot of Send button");
        assert_eq!(said("snapshot", json!({})), "Read the page localhost:1420");
        assert_eq!(said("click", json!({ "element": "Buy button", "target": "button" })), "Clicked Buy button");
        assert_eq!(said("click", json!({ "target": "e3", "doubleClick": true })), "Double-clicked on the page");
        assert_eq!(said("type", json!({ "element": "Message box", "text": "hello" })), "Typed in Message box");
        assert_eq!(said("press_key", json!({ "key": "Enter" })), "Pressed Enter");
        assert_eq!(said("fill_form", json!({ "fields": [{}, {}, {}] })), "Filled in 3 fields");
        assert_eq!(said("file_upload", json!({ "paths": ["/a.png", "/b.png"] })), "Chose 2 files");
        assert_eq!(said("wait_for", json!({ "text": "Stopped." })), "Waited for “Stopped.”");
        assert_eq!(said("wait_for", json!({ "time": 2 })), "Waited 2s");
        assert_eq!(said("resize", json!({ "width": 390, "height": 844 })), "Resized the page to 390 × 844");
        assert_eq!(said("emulate_media", json!({ "colorScheme": "dark" })), "Switched the page to dark");
        assert_eq!(said("console_messages", json!({})), "Read the console localhost:1420");
        assert_eq!(said("evaluate", json!({ "function": "() => 1" })), "Ran a script on the page localhost:1420");
        assert_eq!(said("tabs", json!({ "action": "new", "url": "https://t3.codes/" })), "Opened a tab t3.codes");
        assert_eq!(said("find", json!({ "text": "Send" })), "Searched the page for Send");
        assert_eq!(said("close", json!({})), "Closed the browser");
        assert_eq!(said("mouse_click_xy", json!({})), "Used the browser to mouse click xy");
        // Before any page is open there is no address to add.
        assert_eq!(summary("take_screenshot", &json!({}), None), "Took a screenshot");
        assert_eq!(opens("navigate", &json!({ "url": "http://localhost:1420/" })).as_deref(), Some("localhost:1420"));
        assert_eq!(opens("click", &json!({ "url": "http://localhost:1420/" })), None);
        assert_eq!(opens("tabs", &json!({ "action": "list" })), None);
    }

    #[test]
    fn approvals_say_what_would_happen_and_where() {
        let page = Some("localhost:1420");
        let open = approval("navigate", &json!({ "url": "https://t3.codes/" }), page);
        assert_eq!(open, ("open a page".to_string(), "https://t3.codes/".to_string()));
        let click = approval("click", &json!({ "element": "Send", "target": "e3" }), page);
        assert_eq!(click, ("click on a page".to_string(), "Send\non localhost:1420".to_string()));
        let typed = approval("type", &json!({ "element": "Message box", "text": "hello" }), None);
        assert_eq!(typed, ("type on a page".to_string(), "“hello” into Message box".to_string()));
        let script = approval("evaluate", &json!({ "function": "() => document.title" }), page);
        assert_eq!(script, ("run a script on a page".to_string(), "() => document.title\non localhost:1420".to_string()));
        let back = approval("navigate_back", &json!({}), page);
        assert_eq!(back, ("go back a page".to_string(), "localhost:1420".to_string()));
        let form = approval("fill_form", &json!({ "fields": [{ "name": "Email", "value": "a@b.c" }, { "name": "Agree", "value": true }] }), None);
        assert_eq!(form.1, "Email: a@b.c\nAgree: true");
        let odd = approval("mouse_click_xy", &json!({ "x": 4, "y": 2 }), None);
        assert_eq!(odd, ("use the browser".to_string(), r#"{"x":4,"y":2}"#.to_string()));
    }

    #[test]
    fn always_allow_covers_the_whole_browser() {
        let rule = allow_always();
        assert_eq!(rule["rules"][0]["toolName"], "mcp__ruddy-browser");
        assert_eq!((rule["type"].as_str(), rule["behavior"].as_str()), (Some("addRules"), Some("allow")));
        assert_eq!(rule["destination"], "localSettings");
    }

    #[test]
    fn a_run_gets_a_hidden_browser_with_a_profile_of_its_own() {
        let launch = Launch {
            node: "/opt/node/bin/node".into(),
            keeper: "/data/browser/keeper.cjs".into(),
            cli: "/data/browser/0.0.86/node_modules/@playwright/mcp/cli.js".into(),
            chromium: Chromium::Named("msedge"),
        };
        let given = flags(&launch, Path::new("/data/browser/out/thread-1"));
        assert_eq!(given[0], "--mcp-config");
        let config: Value = serde_json::from_str(&given[1]).unwrap();
        let server = &config["mcpServers"]["ruddy-browser"];
        assert_eq!(server["command"], "/opt/node/bin/node");
        let args: Vec<&str> = server["args"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
        let ctl = Path::new("/data/browser").join("ctl").join("thread-1");
        // Node moves into the run's folder, and the server takes that folder as its workspace.
        // What it says of its browser goes beside it, so it is not among the agent's own files.
        assert_eq!(
            args,
            [
                "/data/browser/keeper.cjs",
                "/data/browser/out/thread-1",
                "/data/browser/0.0.86/node_modules/@playwright/mcp/cli.js",
                &*ctl.to_string_lossy(),
                "--headless",
                "--isolated",
                "--output-dir",
                "/data/browser/out/thread-1",
                "--ignore-roots",
                "--file-paths",
                "absolute",
                "--idle-timeout",
                "0",
                "--browser",
                "msedge"
            ]
        );
        // Looking never asks; opening a page and acting on one are left to the mode.
        assert_eq!(given[2], "--allowedTools");
        assert!(given[3].split(',').any(|tool| tool == "mcp__ruddy-browser__browser_take_screenshot"));
        assert!(!given[3].contains("navigate") && !given[3].contains("click") && !given[3].contains("evaluate"));
        // Nothing is added to the agent's prompt: the browser's own tools say what it has to know.
        assert_eq!(given[4..], ["--add-dir", "/data/browser/out/thread-1"]);
    }

    #[test]
    fn codex_gets_the_same_browser_as_settings_for_its_thread() {
        let launch = Launch { node: "/opt/node/bin/node".into(), ..stand_in() };
        let out = Path::new("/data/browser/out/thread-1");
        let asking = codex_server(&launch, out, false);
        assert_eq!(asking["command"], "/opt/node/bin/node");
        // The server is started as it is for Claude Code: in the run's folder, hidden, with a profile of its own.
        let claude: Value = serde_json::from_str(&flags(&launch, out)[1]).unwrap();
        assert_eq!(asking["args"], claude["mcpServers"]["ruddy-browser"]["args"]);
        // Every step asks but the ones that only look, whatever the server says about its tools.
        assert_eq!(asking["default_tools_approval_mode"], "prompt");
        let never_ask: Vec<&str> = asking["tools"].as_object().unwrap().keys().map(String::as_str).collect();
        assert_eq!(never_ask.len(), LOOKS.len());
        for step in ["browser_take_screenshot", "browser_snapshot", "browser_resize", "browser_close"] {
            assert_eq!(asking["tools"][step], json!({ "approval_mode": "approve" }), "{step}");
        }
        assert!(!never_ask.iter().any(|step| ["browser_navigate", "browser_click", "browser_evaluate"].contains(step)));

        // Where nothing asks, Codex is told so outright.
        let allowed = codex_server(&launch, out, true);
        assert_eq!(allowed["default_tools_approval_mode"], "approve");
        assert!(allowed["tools"].is_null());
        assert_eq!(allowed["args"], asking["args"]);
    }

    #[test]
    fn the_browser_can_be_turned_off_for_every_agent() {
        let dir = std::env::temp_dir().join(format!("ruddy-browser-{}", crate::model::new_id()));
        let browser = Browser::default();
        // Both are on until turned off, also before the folder is known, where nothing can be kept.
        assert!(browser.chrome_on() && browser.keep(CHROME, json!(false)).is_err());
        browser.settle(&dir, Ok(stand_in()));
        assert!(browser.status().ready && browser.chrome_on());
        let given = |browser: &Browser| {
            [
                !browser.flags("t").is_empty(),
                browser.for_codex("t", "/work", true).is_some(),
                browser.for_acp("t").is_some(),
                browser.for_pi("t", "/work", true).is_some(),
            ]
        };
        assert_eq!(given(&browser), [true; 4]);

        browser.keep(HIDDEN, json!(false)).unwrap();
        // Off, it stays off when a fetch that was under way ends well, and once Ruddy starts again.
        browser.settle(&dir, Ok(stand_in()));
        assert_eq!(browser.status(), Status::off());
        assert_eq!(given(&browser), [false; 4]);
        let again = Browser::default();
        again.settle(&dir, Ok(stand_in()));
        assert_eq!(given(&again), [false; 4]);
        assert!(again.chrome_on(), "the other switch is its own");

        // Each thing Settings keeps leaves the others as they were.
        again.close_after(3600).unwrap();
        again.keep(CHROME, json!(false)).unwrap();
        again.keep(HIDDEN, json!(true)).unwrap();
        let kept: Value = serde_json::from_str(&fs::read_to_string(dir.join(SETTINGS)).unwrap()).unwrap();
        assert_eq!(kept, json!({ "closeAfter": 3600, "hidden": true, "chrome": false }));
        again.settle(&dir, Ok(stand_in()));
        assert_eq!(given(&again), [true; 4]);
        assert!(!again.chrome_on());

        // Only a plain "no" turns one off.
        for text in ["", "not json", "[]", "{}", r#"{"hidden":null,"chrome":"off"}"#] {
            fs::write(dir.join(SETTINGS), text).unwrap();
            assert!(switched_on(&dir, HIDDEN) && switched_on(&dir, CHROME), "{text}");
        }
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn an_always_for_codex_is_kept_for_the_project_it_was_given_in() {
        let dir = std::env::temp_dir().join(format!("ruddy-browser-{}", crate::model::new_id()));
        let browser = Browser::default();
        // Before the browser is ready there is nothing to give, and nowhere to keep an answer.
        assert!(browser.for_codex("thread-1", "/work/app", true).is_none());
        assert!(browser.allow_always("codex", "/work/app").is_err());

        browser.settle(&dir, Ok(stand_in()));
        let given = browser.for_codex("thread-1", "/work/app", true).unwrap();
        assert!(!given.allowed);
        assert_eq!(given.server["default_tools_approval_mode"], "prompt");
        // The server starts inside the run's folder, so the folder is there.
        assert!(dir.join("out").join("thread-1").is_dir());
        // A mode that never asks needs no answer kept.
        assert!(browser.for_codex("thread-1", "/work/app", false).unwrap().allowed);
        assert!(browser.for_codex("../elsewhere", "/work/app", true).is_none());

        browser.allow_always("codex", "/work/app").unwrap();
        browser.allow_always("codex", "/work/app").unwrap();
        browser.allow_always("codex", "/work/other app").unwrap();
        let given = browser.for_codex("thread-2", "/work/app", true).unwrap();
        assert!(given.allowed);
        assert_eq!(given.server["default_tools_approval_mode"], "approve");
        // One project's answer is not another's, and it is kept across a restart.
        assert!(!browser.for_codex("thread-3", "/work/app/sub", true).unwrap().allowed);
        let kept: Value = serde_json::from_str(&fs::read_to_string(dir.join("allowed.json")).unwrap()).unwrap();
        assert_eq!(kept, json!({ "codex": ["/work/app", "/work/other app"] }));
        let again = Browser::default();
        again.settle(&dir, Ok(stand_in()));
        assert!(again.for_codex("thread-4", "/work/other app", true).unwrap().allowed);
        // A browser that stops being ready gives nothing, but the answer stays.
        again.settle(&dir, Err(Status::waiting("needs Chrome", "")));
        assert!(again.for_codex("thread-4", "/work/app", true).is_none());
        assert!(dir.join("allowed.json").is_file());
        let _ = fs::remove_dir_all(dir);
    }

    // Its stand-in is a shell script, or its paths are Unix paths.
    #[cfg(unix)]
    #[test]
    fn a_browser_that_is_not_ready_adds_nothing() {
        let browser = Browser::default();
        assert!(browser.flags("thread-1").is_empty());
        assert!(!browser.status().ready);

        let dir = std::env::temp_dir().join(format!("ruddy-browser-{}", crate::model::new_id()));
        browser.settle(&dir, Ok(stand_in()));
        assert!(browser.status().ready);
        let out = dir.join("out").join("thread-1");
        assert!(browser.flags("thread-1")[1].contains(&*out.to_string_lossy()));
        // The folder is there for the agent to read from, and goes when the run is over.
        assert!(out.is_dir());
        browser.forget("thread-1");
        assert!(!out.exists());
        // A thread id is used as a folder name, so it has to look like one.
        assert!(browser.flags("../elsewhere").is_empty());

        browser.settle(&dir, Err(Status::waiting("needs Chrome", "Google Chrome was not found in Applications.")));
        assert!(browser.flags("thread-1").is_empty());
        assert_eq!(browser.status().hint.as_deref(), Some("needs Chrome"));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn node_versions_are_read_from_what_node_prints() {
        assert_eq!(node_major("v24.22.0\n"), Some(24));
        assert_eq!(node_major("v18.19.1"), Some(18));
        assert_eq!(node_major("20.0.0"), Some(20));
        assert_eq!(node_major("not node"), None);
    }

    #[test]
    fn files_the_browser_wrote_are_named_for_what_they_hold() {
        let out = "/Users/me/Library/Application Support/dev.ruddy.desktop/browser/out/thread-1";
        assert_eq!(wrote(&format!("{out}/page-2026-11-27T07-00-16-793Z.yml")), Some("Read the page"));
        assert_eq!(wrote(&format!("{out}/console-2026-11-27T07-00-16-754Z.log")), Some("Read the console"));
        assert_eq!(wrote(&format!("{out}/page-2026-11-27T07-00-17-304Z.png")), Some("Looked at its screenshot"));
        // A screenshot under a name the agent gave it reads the same.
        assert_eq!(wrote(&format!("{out}/shots/Home.PNG")), Some("Looked at its screenshot"));
        assert_eq!(wrote(&format!("{out}/storage-state-2026-11-27T07-00-17-304Z.json")), Some("Looked at a file the browser saved"));
        // A project's own files are never taken for the browser's.
        assert_eq!(wrote("/work/app/src/page-one.yml"), None);
        assert_eq!(wrote("/work/app/browser/out/page-2.yml"), None);
        assert_eq!(wrote("page-2026.yml"), None);
    }

    #[test]
    fn a_screenshot_the_browser_saved_is_found_from_its_link() {
        // As the server answers a screenshot the agent gave a name: a link, and no picture.
        let result = "### Result\n- [Screenshot of viewport](/data/browser/out/t/home page (1).png)\n### Ran Playwright code\n```js\nawait page.screenshot({ path: '/data/browser/out/t/home page (1).png' });\n```";
        assert_eq!(saved(result), ["/data/browser/out/t/home page (1).png"]);
        assert_eq!(saved("- [Snapshot](/data/browser/out/t/page-1.yml)\n- [Screenshot of Send](shots/send.JPG)"), ["shots/send.JPG"]);
        assert!(saved("Took a screenshot. See [the file](/a.png).").is_empty());

        let dir = std::env::temp_dir().join(format!("ruddy-browser-{}", crate::model::new_id()));
        let (out, project, elsewhere) = (dir.join("out").join("thread-1"), dir.join("project"), dir.join("elsewhere"));
        for folder in [&out, &project, &elsewhere] {
            fs::create_dir_all(folder).unwrap();
        }
        for file in [out.join("shot.png"), project.join("kept.png"), elsewhere.join("other.png")] {
            fs::write(file, b"a picture").unwrap();
        }
        let browser = Browser::default();
        browser.settle(&dir, Err(Status::waiting("off", "")));
        let link = |path: &Path| format!("- [Screenshot of viewport]({})", path.display());
        let result = [
            link(&out.join("shot.png")),
            // Relative to the project, as a browser the user set up answers.
            "- [Screenshot of viewport](./kept.png)".to_string(),
            // Outside both folders, by its own path or by climbing out of the project.
            link(&elsewhere.join("other.png")),
            "- [Screenshot of viewport](../elsewhere/other.png)".to_string(),
            link(&out.join("missing.png")),
            link(&out.join("shot.png")),
        ]
        .join("\n");
        let project_path = project.to_string_lossy();
        let found = browser.saved_pictures("thread-1", &project_path, &[&result]);
        assert_eq!(found, [out.join("shot.png").real_path().unwrap(), project.join("kept.png").real_path().unwrap()]);
        // Another run's folder is not this run's to read from.
        let other = browser.saved_pictures("thread-2", &elsewhere.join("nowhere").to_string_lossy(), &[&link(&out.join("shot.png"))]);
        assert!(other.is_empty(), "{other:?}");
        let _ = fs::remove_dir_all(dir);
    }
}
