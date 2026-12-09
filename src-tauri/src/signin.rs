//! Signs an agent in or out by running the agent's own command, so Ruddy never
//! sees a password or a key. What the command prints goes to the window as it
//! comes, and the window can type one line back: the code a sign-in page shows
//! when it cannot come back by itself.

use crate::agents;
use crate::model::Status;
use crate::AppState;
use serde::Serialize;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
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

/// Starts `bin args…` as the sign-in of `agent`. Returns the session its events carry.
pub fn start(agent: &str, bin: &Path, args: &[&str], sink: Sink) -> Result<u64, String> {
    let mut running = RUNNING.lock().unwrap();
    if running.contains_key(agent) {
        return Err("That sign-in is already running. Finish it in your browser, or cancel it.".into());
    }
    let mut child = Command::new(bin)
        .args(args)
        .env("PATH", agents::child_path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| format!("Could not start the sign-in: {err}"))?;
    let session = NEXT_SESSION.fetch_add(1, Ordering::Relaxed);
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
        let status = loop {
            match child.lock().unwrap().try_wait() {
                Ok(Some(status)) => break Some(status),
                Ok(None) => {}
                Err(_) => break None,
            }
            thread::sleep(Duration::from_millis(80));
        };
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
fn clean(raw: &str) -> String {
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
        .and_then(|run| run.stdin.as_mut())
        .ok_or("That sign-in has already ended.")?;
    writeln!(stdin, "{line}")
        .and_then(|()| stdin.flush())
        .map_err(|_| "That sign-in has already ended.".to_string())
}

/// Stops a running sign-in. Its `Ended` event says it was cancelled.
pub fn cancel(agent: &str) {
    if let Some(run) = RUNNING.lock().unwrap().get(agent) {
        run.cancelled.store(true, Ordering::Relaxed);
        let _ = run.child.lock().unwrap().kill();
    }
}

/// Sign-ins must not outlive the window that shows them.
pub fn stop_all() {
    for run in RUNNING.lock().unwrap().values() {
        run.cancelled.store(true, Ordering::Relaxed);
        let _ = run.child.lock().unwrap().kill();
    }
}

/// Runs `bin args…` to sign the agent out, and waits for it.
pub fn sign_out(agent: &str, bin: &Path, args: &[&str]) -> Result<(), String> {
    if RUNNING.lock().unwrap().contains_key(agent) {
        return Err("A sign-in is still running. Cancel it first.".into());
    }
    let mut child = Command::new(bin)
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

/// Starts the agent's own sign-in. Its progress arrives as `ruddy:sign-in` events.
#[tauri::command]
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
        let _ = app.emit_to("main", "ruddy:sign-in", event);
    });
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
    sign_out(&agent, &bin, args)
}

#[cfg(test)]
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
    fn every_agent_ruddy_knows_has_both_commands() {
        for agent in ["claude", "codex"] {
            let (bin, sign_in, sign_out) = commands(agent).unwrap();
            assert!(!bin.is_empty() && !sign_in.is_empty() && !sign_out.is_empty());
        }
        assert!(commands("someone-else").is_none());
    }
}
