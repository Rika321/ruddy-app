//! Signs an agent in or out by running the agent's own command, so Ruddy never
//! sees a password or a key. What the command prints goes to the window as it
//! comes, and the window can type one line back: the code a sign-in page shows
//! when it cannot come back by itself.
//!
//! The page an agent opens comes back to it by itself, as T3 Code and the agents'
//! own apps rely on. Ruddy catches that page (`Catcher`) or is given it (Codex's
//! app-server), opens it, and can open it again or copy it. Claude Code prints only
//! a second address, whose page shows a code to paste: that is kept for when the
//! first cannot come back.

use crate::agents;
use crate::model::Status;
use crate::AppState;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use crate::sys::Start;
use std::process::{Child, ChildStdin, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, LazyLock, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, Runtime};

/// An agent's own commands: its executable, what signs in, what signs out.
fn commands(agent: &str) -> Option<(&'static str, &'static [&'static str], &'static [&'static str])> {
    match agent {
        "claude" => Some(("claude", &["auth", "login"], &["auth", "logout"])),
        "codex" => Some(("codex", &["login"], &["logout"])),
        crate::agy::ID => Some((crate::agy::ID, &["login"], &["logout"])),
        crate::grok::ID => Some((crate::grok::ID, &["login"], &["logout"])),
        _ => None,
    }
}

/// What the window hears about a sign-in, as `ruddy:sign-in`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    pub agent: String,
    /// Tells one attempt from the next.
    pub session: u64,
    #[serde(flatten)]
    pub what: What,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum What {
    /// The command is running. `command` is what was run, as the window shows it.
    Started { command: String },
    /// A whole line the agent printed.
    Line { text: String },
    /// What the agent printed after its last whole line: a question it waits on. Empty once there is none.
    Prompt { text: String },
    /// A web address the agent printed, to open again if its own attempt did not work.
    Link { url: String },
    /// The page the agent opened to sign in on. It comes back to the agent by itself.
    Page { url: String },
    /// The command ended. `ok` is its own word for success; the sign-in is checked again either way.
    Ended {
        ok: bool,
        cancelled: bool,
        /// The last thing it said on the way out, when it failed.
        message: Option<String>,
    },
}

/// Where a sign-in's events go.
pub type Sink = Arc<dyn Fn(Event) + Send + Sync>;

struct Running {
    session: u64,
    child: Arc<Mutex<Child>>,
    stdin: Option<ChildStdin>,
    cancelled: Arc<AtomicBool>,
}

/// One sign-in at a time for each agent.
static RUNNING: LazyLock<Mutex<HashMap<String, Running>>> = LazyLock::new(Default::default);
static NEXT_SESSION: AtomicU64 = AtomicU64::new(1);

/// How long the output is waited for after the command itself has gone.
const DRAIN: Duration = Duration::from_millis(1500);
/// How long a sign-out may take.
const SIGN_OUT: Duration = Duration::from_secs(30);
/// The longest line the window may type back.
const MAX_REPLY: usize = 4096;
/// The longest page address taken from an agent.
const MAX_PAGE: usize = 8192;
/// How long Codex's app-server has to answer before its sign-in starts.
const HELLO: Duration = Duration::from_secs(15);
/// How long a Codex sign-in waits for the browser before it gives up.
const BROWSER_WAIT: Duration = Duration::from_secs(30 * 60);

const BUSY: &str = "That sign-in is already running. Finish it in your browser, or cancel it.";

/// A sign-in page, as Ruddy takes one from an agent: a single web address.
fn page(url: &str) -> Option<String> {
    let url = url.trim();
    (url.starts_with("https://") && url.len() > "https://".len() && url.len() <= MAX_PAGE && !url.contains(char::is_whitespace))
        .then(|| url.to_string())
}

/// Opens a sign-in page in the user's browser. Only a page on the web is opened.
pub fn open_page(url: &str) {
    if let Some(url) = page(url) {
        let _ = crate::sys::open_url(&url);
    }
}

/// Catches the page an agent opens: its `BROWSER` is a small script that writes the address
/// down instead, in a folder only this user can read. Claude Code and Codex both open their
/// page through `BROWSER` when it is set (Claude Code 2.1, as T3 Code relies on).
struct Catcher {
    dir: PathBuf,
    /// How many pages have been passed on.
    seen: usize,
}

impl Catcher {
    /// None on Windows: `BROWSER` is not a script there, and the agent opens the page itself.
    #[cfg(not(unix))]
    fn new(_session: u64) -> Option<Catcher> {
        None
    }

    #[cfg(unix)]
    fn new(session: u64) -> Option<Catcher> {
        let dir = std::env::temp_dir().join(format!("ruddy-sign-in-{}-{session}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::DirBuilder::new().mode(0o700).create(&dir).ok()?;
        let catcher = Catcher { dir, seen: 0 };
        let pages = catcher.dir.join("pages").to_string_lossy().replace('\'', r"'\''");
        let script = format!("#!/bin/sh\nprintf '%s\\n' \"$1\" >> '{pages}'\n");
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o700)
            .open(catcher.browser())
            .and_then(|mut file| file.write_all(script.as_bytes()))
            .ok()?;
        Some(catcher)
    }

    /// What `BROWSER` names.
    fn browser(&self) -> PathBuf {
        self.dir.join("browser")
    }

    /// The pages asked for since the last look. A line still being written waits for the next.
    fn pages(&mut self) -> Vec<String> {
        let Ok(text) = fs::read_to_string(self.dir.join("pages")) else {
            return Vec::new();
        };
        let whole: Vec<&str> = text.split_inclusive('\n').filter(|line| line.ends_with('\n')).collect();
        let new = whole.get(self.seen..).unwrap_or_default().iter().filter_map(|line| page(line)).collect();
        self.seen = self.seen.max(whole.len());
        new
    }
}

impl Drop for Catcher {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

/// Stops a sign-in and whatever it started. Each runs in a process group of its own: npm's
/// `codex` is a launcher whose real program would otherwise go on holding its port and pipes.
fn stop(child: &mut Child) {
    crate::sys::end_group(child);
}

/// Starts `bin args…` as the sign-in of `agent`. Returns the session its events carry.
pub fn start(agent: &str, bin: &Path, args: &[&str], sink: Sink) -> Result<u64, String> {
    let mut running = RUNNING.lock().unwrap();
    if running.contains_key(agent) {
        return Err(BUSY.into());
    }
    let session = NEXT_SESSION.fetch_add(1, Ordering::Relaxed);
    let mut catcher = Catcher::new(session);
    let mut command = crate::sys::command(bin);
    command
        .args(args)
        .env("PATH", agents::child_path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .own_group();
    if let Some(catcher) = &catcher {
        command.env("BROWSER", catcher.browser());
    }
    let mut child = command.spawn().map_err(|err| format!("Could not start the sign-in: {err}"))?;
    let stdin = child.stdin.take();
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let child = Arc::new(Mutex::new(child));
    let cancelled = Arc::new(AtomicBool::new(false));
    running.insert(
        agent.to_string(),
        Running {
            session,
            child: child.clone(),
            stdin,
            cancelled: cancelled.clone(),
        },
    );
    drop(running);

    let tell = {
        let agent = agent.to_string();
        move |what: What| {
            sink(Event {
                agent: agent.clone(),
                session,
                what,
            })
        }
    };
    let name = bin.file_name().map_or_else(|| agent.to_string(), |n| n.to_string_lossy().into_owned());
    tell(What::Started {
        command: std::iter::once(name.as_str()).chain(args.iter().copied()).collect::<Vec<_>>().join(" "),
    });

    let last_complaint = Arc::new(Mutex::new(None::<String>));
    let (done, drained) = mpsc::channel();
    let mut readers = 0;
    if let Some(out) = stdout {
        pump(out, tell.clone(), None, done.clone());
        readers += 1;
    }
    if let Some(err) = stderr {
        pump(err, tell.clone(), Some(last_complaint.clone()), done.clone());
        readers += 1;
    }
    drop(done);

    let agent = agent.to_string();
    thread::spawn(move || {
        let mut pass_pages = || {
            for url in catcher.as_mut().map(Catcher::pages).unwrap_or_default() {
                tell(What::Page { url });
            }
        };
        let status = loop {
            pass_pages();
            match child.lock().unwrap().try_wait() {
                Ok(Some(status)) => break Some(status),
                Ok(None) => {}
                Err(_) => break None,
            }
            thread::sleep(Duration::from_millis(80));
        };
        pass_pages();
        drop(catcher);
        // Its last words may still be on their way. Something it started (a browser
        // opener, say) can hold the pipe open, so this does not wait for ever.
        let until = Instant::now() + DRAIN;
        for _ in 0..readers {
            let left = until.saturating_duration_since(Instant::now());
            if drained.recv_timeout(left).is_err() {
                break;
            }
        }
        {
            let mut running = RUNNING.lock().unwrap();
            if running.get(&agent).is_some_and(|run| run.session == session) {
                running.remove(&agent);
            }
        }
        let ok = status.is_some_and(|status| status.success());
        let cancelled = cancelled.load(Ordering::Relaxed);
        let message = if ok || cancelled { None } else { last_complaint.lock().unwrap().take() };
        tell(What::Ended { ok, cancelled, message });
    });
    Ok(session)
}

/// Reads what the command prints: whole lines as they end, and the unfinished one as a prompt.
fn pump(
    mut from: impl Read + Send + 'static,
    tell: impl Fn(What) + Send + 'static,
    complaint: Option<Arc<Mutex<Option<String>>>>,
    done: mpsc::Sender<()>,
) {
    thread::spawn(move || {
        let say = |raw: &[u8]| {
            let raw = String::from_utf8_lossy(raw);
            for url in links(&raw) {
                tell(What::Link { url });
            }
            let text = clean(&raw);
            if text.is_empty() {
                return;
            }
            if let Some(slot) = &complaint {
                *slot.lock().unwrap() = Some(text.clone());
            }
            tell(What::Line { text });
        };
        let mut pending: Vec<u8> = Vec::new();
        let mut shown = String::new();
        let mut chunk = [0u8; 4096];
        loop {
            let read = match from.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(read) => read,
            };
            pending.extend_from_slice(&chunk[..read]);
            while let Some(end) = pending.iter().position(|byte| *byte == b'\n') {
                let line: Vec<u8> = pending.drain(..=end).collect();
                say(&line);
            }
            // A character may have arrived in halves; show only what is whole.
            let whole = match std::str::from_utf8(&pending) {
                Ok(text) => text,
                Err(err) => std::str::from_utf8(&pending[..err.valid_up_to()]).unwrap_or_default(),
            };
            let prompt = clean(whole);
            if prompt != shown {
                shown.clone_from(&prompt);
                tell(What::Prompt { text: prompt });
            }
        }
        if !pending.is_empty() {
            say(&pending);
        }
        if !shown.is_empty() {
            tell(What::Prompt { text: String::new() });
        }
        let _ = done.send(());
    });
}

/// A printed line as plain words: without the codes a terminal reads as colour or as a link,
/// and, where a line was redrawn in place, only its last drawing.
pub(crate) fn clean(raw: &str) -> String {
    let mut text = String::new();
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\u{1b}' => match chars.next() {
                // A colour or cursor code ends at its first letter.
                Some('[') => {
                    for c in chars.by_ref() {
                        if ('@'..='~').contains(&c) {
                            break;
                        }
                    }
                }
                // A link's address, or a title, ends at a bell or at `ESC \`.
                Some(']') => {
                    while let Some(c) = chars.next() {
                        if c == '\u{7}' {
                            break;
                        }
                        if c == '\u{1b}' {
                            chars.next_if_eq(&'\\');
                            break;
                        }
                    }
                }
                _ => {}
            },
            '\r' => {
                if chars.peek().is_some_and(|next| *next != '\n') {
                    text.clear();
                }
            }
            '\t' => text.push(' '),
            c if c.is_control() => {}
            c => text.push(c),
        }
    }
    text.trim_end().to_string()
}

/// The web addresses in a printed line, each once.
fn links(raw: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let mut rest = raw;
    while let Some(at) = rest.find("https://").or_else(|| rest.find("http://")) {
        let from = &rest[at..];
        let end = from
            .find(|c: char| c.is_whitespace() || c.is_control() || matches!(c, '"' | '\'' | '<' | '>' | '`'))
            .unwrap_or(from.len());
        let url = from[..end].trim_end_matches(['.', ',', ')', ']', ';', ':']);
        if url.len() > "https://".len() && !found.iter().any(|seen| seen == url) {
            found.push(url.to_string());
        }
        rest = &from[end..];
    }
    found
}

/// Types one line to the running sign-in: the code its page showed.
pub fn reply(agent: &str, text: &str) -> Result<(), String> {
    let line = text.trim();
    if line.is_empty() {
        return Err("There is nothing to send.".into());
    }
    if line.len() > MAX_REPLY || line.contains(['\n', '\r']) {
        return Err("That is too long to be a sign-in code.".into());
    }
    let mut running = RUNNING.lock().unwrap();
    let stdin = running
        .get_mut(agent)
        .ok_or("That sign-in has already ended.")?
        .stdin
        .as_mut()
        .ok_or("This sign-in takes no code.")?;
    writeln!(stdin, "{line}")
        .and_then(|()| stdin.flush())
        .map_err(|_| "That sign-in has already ended.".to_string())
}

/// Signs Codex in through its app-server, as its own apps and T3 Code do: Codex gives the page
/// to open (`account/login/start`), and says when the browser has come back
/// (`account/login/completed`). Nothing printed is read and no code is typed. An error means
/// this Codex could not start it that way; `codex login` still can.
pub fn start_codex(agent: &str, bin: &Path, sink: Sink) -> Result<u64, String> {
    if RUNNING.lock().unwrap().contains_key(agent) {
        return Err(BUSY.into());
    }
    let mut child = crate::sys::command(bin)
        .arg("app-server")
        .current_dir(std::env::temp_dir())
        .env("PATH", agents::child_path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .own_group()
        .spawn()
        .map_err(|err| format!("Could not start Codex: {err}"))?;
    let (Some(mut input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
        stop(&mut child);
        let _ = child.wait();
        return Err("Could not connect to Codex.".into());
    };
    let (heard, said) = mpsc::channel::<Value>();
    thread::spawn(move || {
        for line in BufReader::new(output).lines() {
            let Ok(line) = line else { break };
            if let Ok(message) = serde_json::from_str::<Value>(&line)
                && heard.send(message).is_err()
            {
                break;
            }
        }
    });

    let begun = (|| -> Result<(String, String), String> {
        let until = Instant::now() + HELLO;
        let answer = |id: u64| -> Result<Value, String> {
            loop {
                let message = said.recv_timeout(until.saturating_duration_since(Instant::now())).map_err(|_| "Codex did not answer.".to_string())?;
                if message["method"].is_null() && message["id"].as_u64() == Some(id) {
                    return match message["error"]["message"].as_str() {
                        Some(error) => Err(error.to_string()),
                        None => Ok(message["result"].clone()),
                    };
                }
            }
        };
        let unreachable = |err: std::io::Error| format!("Could not reach Codex: {err}");
        let hello = json!({ "id": 1, "method": "initialize", "params": {
            "clientInfo": { "name": "ruddy", "title": "Ruddy", "version": env!("CARGO_PKG_VERSION") },
            "capabilities": { "experimentalApi": true },
        } });
        writeln!(input, "{hello}").map_err(unreachable)?;
        answer(1)?;
        writeln!(input, "{}", json!({ "method": "initialized" })).map_err(unreachable)?;
        writeln!(input, "{}", json!({ "id": 2, "method": "account/login/start", "params": { "type": "chatgpt" } })).map_err(unreachable)?;
        let started = answer(2)?;
        let url = started["authUrl"].as_str().and_then(page).ok_or("Codex gave no page to sign in on.")?;
        let login = started["loginId"].as_str().ok_or("Codex gave no page to sign in on.")?.to_string();
        Ok((url, login))
    })();
    let (url, login) = match begun {
        Ok(begun) => begun,
        Err(why) => {
            stop(&mut child);
            let _ = child.wait();
            return Err(why);
        }
    };

    let child = Arc::new(Mutex::new(child));
    let cancelled = Arc::new(AtomicBool::new(false));
    let session = NEXT_SESSION.fetch_add(1, Ordering::Relaxed);
    {
        let mut running = RUNNING.lock().unwrap();
        if running.contains_key(agent) {
            let mut child = child.lock().unwrap();
            stop(&mut child);
            let _ = child.wait();
            return Err(BUSY.into());
        }
        running.insert(agent.to_string(), Running { session, child: child.clone(), stdin: None, cancelled: cancelled.clone() });
    }
    let agent = agent.to_string();
    let tell = {
        let agent = agent.clone();
        move |what: What| sink(Event { agent: agent.clone(), session, what })
    };
    tell(What::Started { command: format!("{} app-server", bin.file_name().map_or("codex".into(), |n| n.to_string_lossy())) });
    tell(What::Page { url });

    thread::spawn(move || {
        // The app-server stops when its input closes, so it is held until the end.
        let input = input;
        let until = Instant::now() + BROWSER_WAIT;
        let (ok, message) = loop {
            match said.recv_timeout(until.saturating_duration_since(Instant::now())) {
                Ok(message) if message["method"] == "account/login/completed" => {
                    let params = &message["params"];
                    if params["loginId"].as_str().is_some_and(|id| id != login) {
                        continue;
                    }
                    let error = params["error"].as_str().map(str::trim).filter(|error| !error.is_empty()).map(str::to_string);
                    break if params["success"] == true { (true, None) } else { (false, Some(error.unwrap_or_else(|| "Codex says the sign-in did not finish.".into()))) };
                }
                Ok(_) => {}
                Err(mpsc::RecvTimeoutError::Timeout) => break (false, Some("The browser did not come back in time. Try again.".into())),
                Err(mpsc::RecvTimeoutError::Disconnected) => break (false, Some("Codex stopped before the sign-in finished.".into())),
            }
        };
        // Its input closes, and a sign-in that finished is given a moment to end by itself:
        // Codex may still be showing its page in the browser, or saving.
        drop(input);
        {
            let mut child = child.lock().unwrap();
            let until = Instant::now() + Duration::from_secs(2);
            while ok && matches!(child.try_wait(), Ok(None)) && Instant::now() < until {
                thread::sleep(Duration::from_millis(50));
            }
            stop(&mut child);
            let _ = child.wait();
        }
        {
            let mut running = RUNNING.lock().unwrap();
            if running.get(&agent).is_some_and(|run| run.session == session) {
                running.remove(&agent);
            }
        }
        let cancelled = cancelled.load(Ordering::Relaxed);
        let message = if ok || cancelled { None } else { message };
        tell(What::Ended { ok, cancelled, message });
    });
    Ok(session)
}

/// Stops a running sign-in. Its `Ended` event says it was cancelled.
pub fn cancel(agent: &str) {
    if let Some(run) = RUNNING.lock().unwrap().get(agent) {
        run.cancelled.store(true, Ordering::Relaxed);
        stop(&mut run.child.lock().unwrap());
    }
}

/// Sign-ins must not outlive the window that shows them.
pub fn stop_all() {
    for run in RUNNING.lock().unwrap().values() {
        run.cancelled.store(true, Ordering::Relaxed);
        stop(&mut run.child.lock().unwrap());
    }
}

/// Runs `bin args…` to sign the agent out, and waits for it.
pub fn sign_out(agent: &str, bin: &Path, args: &[&str]) -> Result<(), String> {
    if RUNNING.lock().unwrap().contains_key(agent) {
        return Err("A sign-in is still running. Cancel it first.".into());
    }
    let mut child = crate::sys::command(bin)
        .args(args)
        .env("PATH", agents::child_path())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| format!("Could not start the sign-out: {err}"))?;
    let until = Instant::now() + SIGN_OUT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < until => thread::sleep(Duration::from_millis(60)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("The sign-out did not finish. Nothing was changed by Ruddy.".into());
            }
        }
    };
    if status.success() {
        return Ok(());
    }
    let mut said = String::new();
    for pipe in [child.stderr.take().map(|p| Box::new(p) as Box<dyn Read>), child.stdout.take().map(|p| Box::new(p) as Box<dyn Read>)]
        .into_iter()
        .flatten()
    {
        let mut pipe = pipe;
        let _ = pipe.read_to_string(&mut said);
        said.push('\n');
    }
    let why = said.lines().map(clean).find(|line| !line.is_empty());
    Err(why.unwrap_or_else(|| "The sign-out did not finish.".into()))
}

/// Starts the agent's own sign-in. Its progress arrives as `ruddy:sign-in` events, and the page
/// it opens is opened in the browser. Not on the main thread: Codex takes a moment to answer.
#[tauri::command(async)]
pub fn agent_sign_in<R: Runtime>(app: AppHandle<R>, agent: String) -> Result<u64, String> {
    // DeepSeek Harness has no sign-in command: signing in happens in its own app, which is
    // opened. Nothing is run that could be followed, so no session starts and no event is sent.
    if agent == crate::dsh::ID {
        crate::dsh::open_app()?;
        return Ok(0);
    }
    let (name, args, _) = commands(&agent).ok_or("Ruddy does not know that agent.")?;
    let bin = agents::find_bin(name).ok_or("That agent is not installed.")?;
    // Only Ruddy's own interface hears these: they carry the sign-in address.
    let sink: Sink = Arc::new(move |event| {
        if let What::Page { url } = &event.what {
            open_page(url);
        }
        let _ = app.emit_to("main", "ruddy:sign-in", event);
    });
    if agent == "codex" {
        match start_codex(&agent, &bin, sink.clone()) {
            Ok(session) => return Ok(session),
            Err(why) if why == BUSY => return Err(why),
            // A Codex without this way of signing in still has `codex login`.
            Err(_) => {}
        }
    }
    start(&agent, &bin, args, sink)
}

#[tauri::command]
pub fn agent_sign_in_reply(agent: String, text: String) -> Result<(), String> {
    reply(&agent, &text)
}

#[tauri::command]
pub fn agent_sign_in_cancel(agent: String) {
    cancel(&agent);
}

/// Signs the agent out with its own command. Its running threads stop first:
/// they share the sign-in.
#[tauri::command(async)]
pub fn agent_sign_out<R: Runtime>(app: AppHandle<R>, agent: String) -> Result<(), String> {
    if agent == crate::dsh::ID {
        return Err("DeepSeek Harness is signed out in its own app.".into());
    }
    let (name, _, args) = commands(&agent).ok_or("Ruddy does not know that agent.")?;
    let bin = agents::find_bin(name).ok_or("That agent is not installed.")?;
    let busy: Vec<String> = {
        let state = app.state::<AppState>();
        let store = state.store.lock().unwrap();
        store
            .data
            .threads
            .iter()
            .filter(|thread| thread.agent == agent && matches!(thread.status, Status::Working | Status::Waiting))
            .map(|thread| thread.id.clone())
            .collect()
    };
    for id in &busy {
        crate::runner::stop(&app, id);
    }
    let out = sign_out(&agent, &bin, args);
    // Whoever signs in next may have another plan, or other models.
    if out.is_ok() && agent == crate::agy::ID {
        crate::agy::forget_plan();
    }
    if out.is_ok() && agent == crate::grok::ID {
        crate::grok::forget_account();
    }
    out
}

// The stand-ins are shell scripts.
#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;

    /// A stand-in for an agent's sign-in command: it prints what Claude Code prints,
    /// waits for a code, and ends well only for the right one.
    const STAND_IN: &str = r#"#!/bin/sh
case "$1" in
  hang) printf 'Opening browser to sign in...\n'; exec sleep 30 ;;
  quiet) exit 0 ;;
  refuse) printf 'Not logged in\n' >&2; exit 1 ;;
esac
[ -n "$BROWSER" ] && "$BROWSER" 'https://example.test/authorize?redirect_uri=http%3A%2F%2Flocalhost%3A5555%2Fcallback&state=abc'
printf 'Opening browser to sign in\xe2\x80\xa6\n'
printf "If the browser didn't open, visit: \033]8;;https://example.test/authorize?code=true&state=abc\007\033[94mhttps://example.test/authorize?code=true&state=abc\033[39m\033]8;;\007\n"
printf 'Paste code here if prompted > '
read code
if [ "$code" = "good#abc" ]; then
  printf '\nLogin successful.\n'
  exit 0
fi
printf '\nLogin failed: that code was not right\n' >&2
exit 1
"#;

    fn stand_in(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ruddy-signin-{}-{name}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("agent");
        fs::write(&path, STAND_IN).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    /// Runs the stand-in and hands back what it told the window, in order.
    fn collect() -> (Sink, mpsc::Receiver<Event>) {
        let (sender, receiver) = mpsc::channel();
        let sender = Mutex::new(sender);
        let sink: Sink = Arc::new(move |event| {
            let _ = sender.lock().unwrap().send(event);
        });
        (sink, receiver)
    }

    fn until_ended(events: &mpsc::Receiver<Event>, mut each: impl FnMut(&What)) -> Vec<What> {
        let mut seen = Vec::new();
        loop {
            let event = events.recv_timeout(Duration::from_secs(10)).expect("the sign-in should end");
            each(&event.what);
            let ended = matches!(event.what, What::Ended { .. });
            seen.push(event.what);
            if ended {
                return seen;
            }
        }
    }

    #[test]
    fn a_sign_in_shows_what_the_agent_says_and_takes_a_code() {
        let bin = stand_in("good");
        let (sink, events) = collect();
        let session = start("test-good", &bin, &["login"], sink).unwrap();
        assert!(session > 0);
        let seen = until_ended(&events, |what| {
            if matches!(what, What::Prompt { text } if text.starts_with("Paste code")) {
                reply("test-good", "  good#abc ").unwrap();
            }
        });

        assert_eq!(seen[0], What::Started { command: "agent login".into() });
        let lines: Vec<&str> = seen
            .iter()
            .filter_map(|what| match what {
                What::Line { text } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        // The link's codes are gone; its address is there once, as words.
        assert_eq!(
            lines,
            [
                "Opening browser to sign in…",
                "If the browser didn't open, visit: https://example.test/authorize?code=true&state=abc",
                "Paste code here if prompted >",
                "Login successful.",
            ]
        );
        let links: Vec<&str> = seen
            .iter()
            .filter_map(|what| match what {
                What::Link { url } => Some(url.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(links, ["https://example.test/authorize?code=true&state=abc"]);
        // The page it opened, which comes back by itself, is caught once.
        let pages: Vec<&str> = seen
            .iter()
            .filter_map(|what| match what {
                What::Page { url } => Some(url.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(pages, ["https://example.test/authorize?redirect_uri=http%3A%2F%2Flocalhost%3A5555%2Fcallback&state=abc"]);
        assert!(seen.contains(&What::Prompt { text: "Paste code here if prompted >".into() }));
        assert_eq!(seen.last(), Some(&What::Ended { ok: true, cancelled: false, message: None }));
        // It is over, so there is nothing left to type to, and another may start.
        assert!(reply("test-good", "again").is_err());
        assert!(!RUNNING.lock().unwrap().contains_key("test-good"));
    }

    #[test]
    fn a_wrong_code_ends_with_what_the_agent_said() {
        let bin = stand_in("bad");
        let (sink, events) = collect();
        start("test-bad", &bin, &["login"], sink).unwrap();
        let seen = until_ended(&events, |what| {
            if matches!(what, What::Prompt { text } if text.starts_with("Paste code")) {
                reply("test-bad", "nope").unwrap();
            }
        });
        assert_eq!(
            seen.last(),
            Some(&What::Ended {
                ok: false,
                cancelled: false,
                message: Some("Login failed: that code was not right".into()),
            })
        );
    }

    #[test]
    fn a_sign_in_can_be_cancelled_and_only_one_runs_at_a_time() {
        let bin = stand_in("hang");
        let (sink, events) = collect();
        start("test-hang", &bin, &["hang"], sink.clone()).unwrap();
        assert!(start("test-hang", &bin, &["hang"], sink).is_err());
        // A sign-out waits for the sign-in to be over.
        assert!(sign_out("test-hang", &bin, &["quiet"]).is_err());
        let mut cancelled = false;
        let seen = until_ended(&events, |what| {
            if !cancelled && matches!(what, What::Line { .. }) {
                cancelled = true;
                cancel("test-hang");
            }
        });
        assert_eq!(seen.last(), Some(&What::Ended { ok: false, cancelled: true, message: None }));
    }

    #[test]
    fn a_sign_out_passes_on_why_it_failed() {
        let bin = stand_in("out");
        assert_eq!(sign_out("test-out", &bin, &["quiet"]), Ok(()));
        assert_eq!(sign_out("test-out", &bin, &["refuse"]), Err("Not logged in".into()));
        let missing = bin.with_file_name("nowhere");
        assert!(sign_out("test-out", &missing, &["quiet"]).unwrap_err().starts_with("Could not start"));
    }

    #[test]
    fn printed_lines_become_plain_words() {
        assert_eq!(clean("\u{1b}[1mBold\u{1b}[0m and plain \r\n"), "Bold and plain");
        assert_eq!(clean("\u{1b}]8;;https://a.test\u{7}here\u{1b}]8;;\u{7}"), "here");
        assert_eq!(clean("\u{1b}]8;;https://a.test\u{1b}\\here\u{1b}]8;;\u{1b}\\"), "here");
        // A line drawn again in place keeps its last drawing.
        assert_eq!(clean("waiting 1\rwaiting 2"), "waiting 2");
        assert_eq!(clean("  kept\tspaces  "), "  kept spaces");
        assert_eq!(clean("\u{7}\u{8}"), "");
    }

    #[test]
    fn web_addresses_are_found_once_each() {
        assert_eq!(links("visit: https://a.test/x?y=1."), ["https://a.test/x?y=1"]);
        assert_eq!(
            links("\u{1b}]8;;https://a.test/x\u{7}https://a.test/x\u{1b}]8;;\u{7} or http://b.test"),
            ["https://a.test/x", "http://b.test"]
        );
        assert!(links("no address here, not even https://").is_empty());
    }

    #[test]
    fn a_caught_page_is_only_a_whole_web_address() {
        let mut catcher = Catcher::new(u64::MAX - 1).unwrap();
        let script = catcher.browser();
        assert!(script.exists());
        let run = |url: &str| assert!(crate::sys::command(&script).arg(url).status().unwrap().success());
        run("https://a.test/one");
        run("file:///etc/passwd");
        run("https://a.test/two words");
        assert_eq!(catcher.pages(), ["https://a.test/one"]);
        assert!(catcher.pages().is_empty());
        // Half a line is left for the next look.
        let mut pages = fs::OpenOptions::new().append(true).open(catcher.dir.join("pages")).unwrap();
        write!(pages, "https://a.test/thr").unwrap();
        assert!(catcher.pages().is_empty());
        writeln!(pages, "ee").unwrap();
        assert_eq!(catcher.pages(), ["https://a.test/three"]);
        let dir = catcher.dir.clone();
        drop(catcher);
        assert!(!dir.exists());
    }

    /// A stand-in for `codex app-server`: it answers Ruddy's hello, gives a page for
    /// `account/login/start`, and then says what `then` says.
    fn codex_stand_in(name: &str, start: &str, then: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ruddy-signin-{}-{name}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("codex");
        let script = format!(
            "#!/bin/sh\n[ \"$1\" = app-server ] || exit 2\nread -r hello\nprintf '%s\\n' '{{\"id\":1,\"result\":{{}}}}'\nread -r ready\nread -r ask\nprintf '%s\\n' '{start}'\n{then}\n"
        );
        fs::write(&path, script).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    const CODEX_PAGE: &str = r#"{"id":2,"result":{"type":"chatgpt","loginId":"L1","authUrl":"https://auth.example.test/oauth/authorize?redirect_uri=http%3A%2F%2Flocalhost%3A1455%2Fauth%2Fcallback"}}"#;

    #[test]
    fn codex_signs_in_through_its_app_server() {
        let then = r#"printf '%s\n' '{"method":"account/updated","params":{}}' '{"method":"account/login/completed","params":{"loginId":"someone-else","success":false,"error":"no"}}' '{"method":"account/login/completed","params":{"loginId":"L1","success":true,"error":null}}'
read -r never
echo ended > "$(dirname "$0")/ended""#;
        let bin = codex_stand_in("codex-good", CODEX_PAGE, then);
        let ended = bin.with_file_name("ended");
        let _ = fs::remove_file(&ended);
        let (sink, events) = collect();
        start_codex("test-codex-good", &bin, sink).unwrap();
        let seen = until_ended(&events, |_| {});
        assert_eq!(
            seen,
            [
                What::Started { command: "codex app-server".into() },
                What::Page { url: "https://auth.example.test/oauth/authorize?redirect_uri=http%3A%2F%2Flocalhost%3A1455%2Fauth%2Fcallback".into() },
                What::Ended { ok: true, cancelled: false, message: None },
            ]
        );
        assert!(!RUNNING.lock().unwrap().contains_key("test-codex-good"));
        // Once its input closed, Codex ended by itself.
        assert!(ended.exists());
    }

    #[test]
    fn codex_says_why_its_sign_in_did_not_finish() {
        let then = r#"printf '%s\n' '{"method":"account/login/completed","params":{"loginId":"L1","success":false,"error":"Login was cancelled in the browser"}}'
read -r never"#;
        let bin = codex_stand_in("codex-bad", CODEX_PAGE, then);
        let (sink, events) = collect();
        start_codex("test-codex-bad", &bin, sink).unwrap();
        let seen = until_ended(&events, |_| {});
        assert_eq!(seen.last(), Some(&What::Ended { ok: false, cancelled: false, message: Some("Login was cancelled in the browser".into()) }));
    }

    #[test]
    fn a_codex_sign_in_can_be_cancelled_and_takes_no_code() {
        let bin = codex_stand_in("codex-wait", CODEX_PAGE, "read -r never");
        let (sink, events) = collect();
        start_codex("test-codex-wait", &bin, sink.clone()).unwrap();
        assert_eq!(start_codex("test-codex-wait", &bin, sink), Err(BUSY.into()));
        assert_eq!(reply("test-codex-wait", "code"), Err("This sign-in takes no code.".into()));
        let seen = until_ended(&events, |what| {
            if matches!(what, What::Page { .. }) {
                cancel("test-codex-wait");
            }
        });
        assert_eq!(seen.last(), Some(&What::Ended { ok: false, cancelled: true, message: None }));
    }

    #[test]
    fn a_cancelled_codex_stops_what_its_launcher_started() {
        // npm's `codex` starts the real program as a child of its own and waits for it.
        let inner = codex_stand_in("codex-inner", CODEX_PAGE, "read -r never");
        let pid_file = inner.with_file_name("pid");
        let _ = fs::remove_file(&pid_file);
        let launcher = inner.with_file_name("launcher");
        fs::write(&launcher, format!("#!/bin/sh\n'{}' \"$@\" <&0 &\necho $! > '{}'\nwait\n", inner.display(), pid_file.display())).unwrap();
        fs::set_permissions(&launcher, fs::Permissions::from_mode(0o755)).unwrap();
        let (sink, events) = collect();
        start_codex("test-codex-launcher", &launcher, sink).unwrap();
        let seen = until_ended(&events, |what| {
            if matches!(what, What::Page { .. }) {
                cancel("test-codex-launcher");
            }
        });
        assert_eq!(seen.last(), Some(&What::Ended { ok: false, cancelled: true, message: None }));
        let pid: i32 = fs::read_to_string(&pid_file).unwrap().trim().parse().unwrap();
        assert_ne!(unsafe { libc::kill(pid, 0) }, 0, "the real program should be gone too");
    }

    #[test]
    fn a_codex_without_this_sign_in_says_so_and_runs_nothing_more() {
        let refused = r#"{"id":2,"error":{"code":-32600,"message":"unknown variant `account/login/start`"}}"#;
        let bin = codex_stand_in("codex-old", refused, "read -r never");
        let (sink, events) = collect();
        assert_eq!(start_codex("test-codex-old", &bin, sink), Err("unknown variant `account/login/start`".into()));
        assert!(events.try_recv().is_err());
        assert!(!RUNNING.lock().unwrap().contains_key("test-codex-old"));
        // Only a page on the web is taken.
        let unsafe_page = r#"{"id":2,"result":{"type":"chatgpt","loginId":"L1","authUrl":"file:///etc/passwd"}}"#;
        let bin = codex_stand_in("codex-file", unsafe_page, "read -r never");
        let (sink, _events) = collect();
        assert_eq!(start_codex("test-codex-file", &bin, sink), Err("Codex gave no page to sign in on.".into()));
    }

    /// The agents on this Mac give Ruddy a page that comes back to them by themselves, and a
    /// cancelled sign-in leaves nothing listening. Each runs on a configuration folder of its
    /// own, so nothing of the user's sign-in is touched, and no browser is opened.
    /// `cargo test --lib real_agents -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn real_agents_give_a_page_that_comes_back_by_itself() {
        let home = std::env::temp_dir().join(format!("ruddy-signin-real-{}", std::process::id()));
        fs::create_dir_all(home.join("claude")).unwrap();
        fs::create_dir_all(home.join("codex")).unwrap();
        unsafe {
            std::env::set_var("CLAUDE_CONFIG_DIR", home.join("claude"));
            std::env::set_var("CODEX_HOME", home.join("codex"));
        }
        let page_then_cancel = |agent: &str, events: mpsc::Receiver<Event>| -> String {
            let mut page = None;
            let seen = until_ended(&events, |what| {
                if let What::Page { url } = what {
                    if page.is_none() {
                        page = Some(url.clone());
                        cancel(agent);
                    }
                }
            });
            assert_eq!(seen.last(), Some(&What::Ended { ok: false, cancelled: true, message: None }));
            page.expect("a page to sign in on")
        };
        let comes_back = |url: &str| {
            let back = url.split(['?', '&']).find(|part| part.starts_with("redirect_uri=")).unwrap_or_default().to_string();
            assert!(back.contains("localhost%3A") || back.contains("127.0.0.1%3A"), "{back}");
            back
        };

        if let Some(claude) = agents::find_bin("claude") {
            let (sink, events) = collect();
            start("real-claude", &claude, &["auth", "login"], sink).unwrap();
            let page = page_then_cancel("real-claude", events);
            println!("Claude Code: {} comes back to {}", page.split('?').next().unwrap(), comes_back(&page));
        }
        if let Some(codex) = agents::find_bin("codex") {
            let (sink, events) = collect();
            start_codex("real-codex", &codex, sink).unwrap();
            let page = page_then_cancel("real-codex", events);
            println!("Codex: {} comes back to {}", page.split('?').next().unwrap(), comes_back(&page));
            thread::sleep(Duration::from_millis(300));
            assert!(std::net::TcpStream::connect("127.0.0.1:1455").is_err(), "nothing should listen once it is cancelled");
        }
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn every_agent_ruddy_knows_has_both_commands() {
        for agent in ["claude", "codex", "agy", "grok"] {
            let (bin, sign_in, sign_out) = commands(agent).unwrap();
            assert!(!bin.is_empty() && !sign_in.is_empty() && !sign_out.is_empty());
        }
        assert!(commands("someone-else").is_none());
    }
}
