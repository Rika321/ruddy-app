//! Threads carried on from a phone, through the agents' own remotes.
//!
//! Codex keeps a background server of its own (its daemon), shared by whatever connects to it,
//! and its remote control lets the ChatGPT app on a phone signed in to the same account reach
//! that server. With the phone on in Settings, Ruddy's Codex runs talk to the server, over its
//! socket, in place of a process each (`codex.rs`): what Ruddy and the phone do in a thread then
//! happens in one place, and each sees the other's turns as they go. A connection held here
//! watches the server. It turns its remote control on, pairs phones and lists them, and when one
//! of Ruddy's threads starts working without Ruddy, it attaches a run to it, which also brings in
//! the turns the thread had while Ruddy was not there.
//!
//! Claude Code carries a session to claude.ai when asked (`remote_control`), and the Claude app
//! on a phone reaches it there for as long as its process is open. With the phone on, each run
//! asks for that, under the thread's remote session from before, and the process stays after
//! its turn (`runner.rs`).
//!
//! One Codex on a Mac holds the phone link at a time: the server is refused (409) while another,
//! such as the ChatGPT app's own, has it. Ruddy then stands down rather than take the link from
//! that one each time it reconnects, says who has it, and runs its threads as before.
//!
//! The server's socket speaks WebSocket. Ruddy needs little of it: a text message per JSON
//! object each way, and an answer to the server's pings (`ws`).
//!
//! Checked against Codex 0.171.0, its server 0.163.0-alpha.10.2, and Claude Code 2.1.326.

use crate::{codex, runner, AppState};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Condvar, LazyLock, Mutex};
use std::thread;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, Runtime};

/// What the user turned on, kept in Ruddy’s folder (`~/.ruddy`) (`phone.json`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Prefs {
    /// Codex threads run on Codex's server, with its remote control on.
    #[serde(default)]
    pub codex: bool,
    /// Claude Code threads are carried to claude.ai, and their processes stay.
    #[serde(default)]
    pub claude: bool,
    /// When Ruddy quits, Codex's turns go on in its server and the phone can still reach it.
    #[serde(default)]
    pub keep_going: bool,
}

#[derive(Default)]
struct Saved {
    file: Option<PathBuf>,
    prefs: Prefs,
    /// Counts each change, so the watcher wakes on one.
    changes: u64,
}

static PREFS: LazyLock<Mutex<Saved>> = LazyLock::new(Default::default);
static CHANGED: Condvar = Condvar::new();

pub fn prefs() -> Prefs {
    PREFS.lock().unwrap().prefs.clone()
}

pub fn codex_on() -> bool {
    PREFS.lock().unwrap().prefs.codex
}

/// Ruddy's Codex runs go to Codex's server: the phone is on for Codex and the link is not another
/// Codex's.
pub fn serving() -> bool {
    codex_on() && (cfg!(test) && HOLD_FOR_TESTS.load(Ordering::Relaxed) || !LIVE.lock().unwrap().stood_down)
}

/// For tests on a Mac whose phone link another Codex holds: Ruddy's side is tested all the same.
pub static HOLD_FOR_TESTS: AtomicBool = AtomicBool::new(false);

pub fn claude_on() -> bool {
    PREFS.lock().unwrap().prefs.claude
}

fn change_prefs(change: impl FnOnce(&mut Prefs)) {
    let mut saved = PREFS.lock().unwrap();
    change(&mut saved.prefs);
    saved.changes += 1;
    if let Some(file) = &saved.file {
        if let Some(folder) = file.parent() {
            let _ = std::fs::create_dir_all(folder);
        }
        if let Ok(text) = serde_json::to_string_pretty(&saved.prefs) {
            let _ = std::fs::write(file, text);
        }
    }
    CHANGED.notify_all();
}

/// Waits until the prefs change, or `most` is over.
fn wait_for_change(most: Duration) {
    let saved = PREFS.lock().unwrap();
    let was = saved.changes;
    let _ = CHANGED.wait_timeout_while(saved, most, |saved| saved.changes == was);
}

/// What a thread keeps for its phone.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Kept {
    /// Claude Code's remote session for the thread (`cse_…`). A later process takes it back, so
    /// the phone keeps one conversation for the thread.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// Codex: turns that began before this (ms) are in the thread as Ruddy has them.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub seen: u64,
    /// Codex turns in the thread that Ruddy did not start, so none comes in twice.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub turns: Vec<String>,
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

impl Kept {
    /// Notes a turn Ruddy did not start. Only the latest few are kept: older ones are before `seen`.
    pub fn took(&mut self, turn: &str) {
        if !self.turns.iter().any(|known| known == turn) {
            self.turns.push(turn.to_string());
        }
        let extra = self.turns.len().saturating_sub(40);
        self.turns.drain(..extra);
    }
}

/// How the window names the device a message came from, by the platform the agent reports.
pub fn device_named(platform: &str) -> String {
    match platform {
        "ios" => "iPhone",
        "android" => "Android",
        "web" => "the web",
        _ => "your phone",
    }
    .to_string()
}

/// A phone that can reach Codex.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Device {
    pub id: String,
    pub name: String,
    pub model: String,
    pub platform: String,
    pub last_seen: Option<u64>,
}

/// What the Phone section shows.
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    pub codex: bool,
    pub claude: bool,
    pub keep_going: bool,
    /// Codex's remote control: `off`, `starting`, `connecting`, `connected`, `errored`, `noServer`,
    /// `noCodex`, or `elsewhere` (another Codex of this Mac's has the link).
    pub codex_state: String,
    pub codex_error: Option<String>,
    /// The name the phone shows this Mac by.
    pub server_name: Option<String>,
    /// The version Codex's server runs, and the version of the Codex Ruddy runs.
    pub server_version: Option<String>,
    pub cli_version: Option<String>,
    pub devices: Vec<Device>,
    /// The server is being updated.
    pub updating: bool,
    /// Claude Code threads the Claude app reaches now.
    pub claude_threads: usize,
    /// What Claude Code said when it would not carry a session to claude.ai.
    pub claude_error: Option<String>,
}

/// What the watcher knows of Codex's server.
#[derive(Default)]
struct Live {
    state: String,
    error: Option<String>,
    server_name: Option<String>,
    server_version: Option<String>,
    cli_version: Option<String>,
    environment: Option<String>,
    devices: Vec<Device>,
    updating: bool,
    claude_error: Option<String>,
    /// Ruddy turned the server's remote control off for another Codex that has the link.
    stood_down: bool,
}

static LIVE: LazyLock<Mutex<Live>> = LazyLock::new(|| Mutex::new(Live { state: "off".into(), ..Default::default() }));

pub fn view<R: Runtime>(app: &AppHandle<R>) -> View {
    let prefs = prefs();
    let live = LIVE.lock().unwrap();
    View {
        codex: prefs.codex,
        claude: prefs.claude,
        keep_going: prefs.keep_going,
        codex_state: if prefs.codex { live.state.clone() } else { "off".into() },
        codex_error: live.error.clone().filter(|_| prefs.codex),
        server_name: live.server_name.clone(),
        server_version: live.server_version.clone(),
        cli_version: live.cli_version.clone(),
        devices: live.devices.clone(),
        updating: live.updating,
        claude_threads: if prefs.claude { runner::phone_reached(app) } else { 0 },
        claude_error: live.claude_error.clone().filter(|_| prefs.claude),
    }
}

/// Tells the window what changed.
pub fn tell<R: Runtime>(app: &AppHandle<R>) {
    let _ = app.emit("ruddy:phone", view(app));
}

fn set_state(state: &str, error: Option<String>) {
    let mut live = LIVE.lock().unwrap();
    live.state = state.to_string();
    live.error = error;
}

/// Claude Code would not carry a session to claude.ai, and said why; `None` once it has.
pub fn claude_said<R: Runtime>(app: &AppHandle<R>, error: Option<String>) {
    let changed = {
        let mut live = LIVE.lock().unwrap();
        let changed = live.claude_error != error;
        live.claude_error = error;
        changed
    };
    if changed {
        tell(app);
    }
}

/// The name a Codex message from outside Ruddy goes by: the one phone that can reach Codex, by
/// its model, or "your phone".
pub fn codex_device() -> String {
    let live = LIVE.lock().unwrap();
    match live.devices.as_slice() {
        [only] if !only.model.is_empty() => only.model.clone(),
        [only] => device_named(&only.platform),
        _ => "your phone".into(),
    }
}

/// Codex's own folder.
fn codex_home() -> Option<PathBuf> {
    std::env::var_os("CODEX_HOME")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .or_else(|| crate::sys::home_var().filter(|home| !home.is_empty()).map(|home| PathBuf::from(home).join(".codex")))
}

/// The socket Codex's server listens on.
pub fn socket() -> Option<PathBuf> {
    Some(codex_home()?.join("app-server-control").join("app-server-control.sock"))
}

/// A WebSocket over a Unix socket, as far as Codex's server needs one.
pub mod ws {
    use std::io::{self, Read, Write};
    use std::net::Shutdown;
    #[cfg(unix)]
    use std::os::unix::net::UnixStream;
    #[cfg(windows)]
    use uds_windows::UnixStream;
    use std::path::Path;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    const TEXT: u8 = 0x1;
    const CLOSE: u8 = 0x8;
    const PING: u8 = 0x9;
    const PONG: u8 = 0xA;

    /// The writing side, shared by whoever writes: frames go out whole.
    #[derive(Clone)]
    pub struct Sender(Arc<Mutex<UnixStream>>);

    impl Sender {
        fn frame(&self, op: u8, data: &[u8]) -> io::Result<()> {
            let mut out = Vec::with_capacity(data.len() + 14);
            out.push(0x80 | op);
            match data.len() {
                n if n < 126 => out.push(0x80 | n as u8),
                n if n < 65536 => {
                    out.push(0x80 | 126);
                    out.extend_from_slice(&(n as u16).to_be_bytes());
                }
                n => {
                    out.push(0x80 | 127);
                    out.extend_from_slice(&(n as u64).to_be_bytes());
                }
            }
            // A client masks what it sends.
            let mask: [u8; 4] = uuid::Uuid::new_v4().as_bytes()[..4].try_into().unwrap_or([7, 3, 5, 1]);
            out.extend_from_slice(&mask);
            out.extend(data.iter().enumerate().map(|(i, byte)| byte ^ mask[i % 4]));
            let mut stream = self.0.lock().unwrap();
            stream.write_all(&out)?;
            stream.flush()
        }

        /// A sender that goes nowhere, for tests of what a run on the server does.
        #[cfg(test)]
        pub fn nowhere() -> Self {
            Sender(Arc::new(Mutex::new(UnixStream::pair().expect("a socket pair").0)))
        }

        pub fn text(&self, text: &str) -> io::Result<()> {
            self.frame(TEXT, text.as_bytes())
        }

        /// Says goodbye and closes both ways: the reading side ends at once.
        pub fn close(&self) {
            let _ = self.frame(CLOSE, &1000u16.to_be_bytes());
            let _ = self.0.lock().unwrap().shutdown(Shutdown::Both);
        }
    }

    /// Each line written to it goes out as a message of its own. Dropped, it closes the connection.
    pub struct Lines {
        to: Sender,
        line: Vec<u8>,
    }

    impl Lines {
        pub fn new(to: Sender) -> Self {
            Self { to, line: Vec::new() }
        }
    }

    impl Write for Lines {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            for &byte in buf {
                if byte == b'\n' {
                    let line = std::mem::take(&mut self.line);
                    self.to.frame(TEXT, &line)?;
                } else {
                    self.line.push(byte);
                }
            }
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl Drop for Lines {
        fn drop(&mut self) {
            self.to.close();
        }
    }

    /// The reading side: each message comes out as a line. Codex's messages are JSON, which
    /// holds no bare newline.
    pub struct Receiver {
        stream: UnixStream,
        to: Sender,
        raw: Vec<u8>,
        message: Vec<u8>,
        out: Vec<u8>,
        at: usize,
        closed: bool,
    }

    impl Receiver {
        /// The next whole frame in what has been read: whether it ends its message, its kind, what it carries.
        fn frame(&mut self) -> Option<(bool, u8, Vec<u8>)> {
            let raw = &self.raw;
            if raw.len() < 2 {
                return None;
            }
            let fin = raw[0] & 0x80 != 0;
            let op = raw[0] & 0x0F;
            let masked = raw[1] & 0x80 != 0;
            let mut len = (raw[1] & 0x7F) as usize;
            let mut at = 2;
            if len == 126 {
                if raw.len() < 4 {
                    return None;
                }
                len = u16::from_be_bytes([raw[2], raw[3]]) as usize;
                at = 4;
            } else if len == 127 {
                if raw.len() < 10 {
                    return None;
                }
                len = u64::from_be_bytes(raw[2..10].try_into().ok()?) as usize;
                at = 10;
            }
            let mask = if masked {
                if raw.len() < at + 4 {
                    return None;
                }
                let mask = [raw[at], raw[at + 1], raw[at + 2], raw[at + 3]];
                at += 4;
                Some(mask)
            } else {
                None
            };
            if raw.len() < at + len {
                return None;
            }
            let mut data = raw[at..at + len].to_vec();
            if let Some(mask) = mask {
                for (i, byte) in data.iter_mut().enumerate() {
                    *byte ^= mask[i % 4];
                }
            }
            self.raw.drain(..at + len);
            Some((fin, op, data))
        }
    }

    impl Read for Receiver {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            while self.at >= self.out.len() {
                self.out.clear();
                self.at = 0;
                if self.closed {
                    return Ok(0);
                }
                match self.frame() {
                    None => {
                        let mut chunk = [0u8; 65536];
                        match self.stream.read(&mut chunk) {
                            Ok(0) | Err(_) => {
                                self.closed = true;
                                return Ok(0);
                            }
                            Ok(n) => self.raw.extend_from_slice(&chunk[..n]),
                        }
                    }
                    Some((fin, op, data)) => match op {
                        0x0 | 0x1 | 0x2 => {
                            self.message.extend_from_slice(&data);
                            if fin {
                                self.out = std::mem::take(&mut self.message);
                                self.out.push(b'\n');
                            }
                        }
                        CLOSE => {
                            self.closed = true;
                            return Ok(0);
                        }
                        PING => {
                            let _ = self.to.frame(PONG, &data);
                        }
                        _ => {}
                    },
                }
            }
            let n = buf.len().min(self.out.len() - self.at);
            buf[..n].copy_from_slice(&self.out[self.at..self.at + n]);
            self.at += n;
            Ok(n)
        }
    }

    fn base64(bytes: &[u8]) -> String {
        const SET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::new();
        for chunk in bytes.chunks(3) {
            let n = (chunk[0] as u32) << 16 | (*chunk.get(1).unwrap_or(&0) as u32) << 8 | *chunk.get(2).unwrap_or(&0) as u32;
            for i in 0..4 {
                if i <= chunk.len() {
                    out.push(SET[(n >> (18 - 6 * i) & 63) as usize] as char);
                } else {
                    out.push('=');
                }
            }
        }
        out
    }

    /// Opens a connection to the server at `path`.
    pub fn connect(path: &Path) -> io::Result<(Sender, Receiver)> {
        let mut stream = UnixStream::connect(path)?;
        stream.set_read_timeout(Some(Duration::from_secs(10)))?;
        let key = base64(uuid::Uuid::new_v4().as_bytes());
        write!(
            stream,
            "GET / HTTP/1.1\r\nHost: localhost\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
             Sec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n"
        )?;
        let mut raw = Vec::new();
        let end = loop {
            if let Some(end) = raw.windows(4).position(|four| four == b"\r\n\r\n") {
                break end;
            }
            let mut chunk = [0u8; 4096];
            let n = stream.read(&mut chunk)?;
            if n == 0 {
                return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "the server closed the connection"));
            }
            raw.extend_from_slice(&chunk[..n]);
        };
        let head = String::from_utf8_lossy(&raw[..end]).to_string();
        let first = head.lines().next().unwrap_or_default();
        if !first.contains(" 101") {
            return Err(io::Error::other(format!("the server answered {first}")));
        }
        raw.drain(..end + 4);
        stream.set_read_timeout(None)?;
        let to = Sender(Arc::new(Mutex::new(stream.try_clone()?)));
        let from = Receiver { stream, to: to.clone(), raw, message: Vec::new(), out: Vec::new(), at: 0, closed: false };
        Ok((to, from))
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn keys_are_base64() {
            assert_eq!(base64(b"Man"), "TWFu");
            assert_eq!(base64(b"Ma"), "TWE=");
            assert_eq!(base64(b"M"), "TQ==");
            assert_eq!(base64(&[0u8; 16]).len(), 24);
        }

        /// A message goes out as a masked text frame, and frames come back as lines, pings answered.
        #[test]
        fn messages_go_out_as_frames_and_come_back_as_lines() {
            let (mut ours, theirs) = UnixStream::pair().unwrap();
            let to = Sender(Arc::new(Mutex::new(theirs.try_clone().unwrap())));
            let mut lines = Lines::new(to.clone());
            writeln!(lines, "{{\"id\":1}}").unwrap();
            let mut head = [0u8; 6];
            ours.read_exact(&mut head).unwrap();
            assert_eq!(head[0], 0x81);
            assert_eq!(head[1], 0x80 | 8);
            let mut body = [0u8; 8];
            ours.read_exact(&mut body).unwrap();
            let said: Vec<u8> = body.iter().enumerate().map(|(i, b)| b ^ head[2 + i % 4]).collect();
            assert_eq!(said, b"{\"id\":1}");

            // The server sends a ping, a message in two pieces, and a short one.
            let mut from = Receiver { stream: theirs, to, raw: Vec::new(), message: Vec::new(), out: Vec::new(), at: 0, closed: false };
            ours.write_all(&[0x89, 0x01, b'p']).unwrap();
            ours.write_all(&[0x01, 0x03]).unwrap();
            ours.write_all(b"{\"a").unwrap();
            ours.write_all(&[0x80, 0x03]).unwrap();
            ours.write_all(b"\":1").unwrap();
            let long = format!("{{\"b\":\"{}\"}}", "x".repeat(300));
            ours.write_all(&[0x81, 126]).unwrap();
            ours.write_all(&(long.len() as u16).to_be_bytes()).unwrap();
            ours.write_all(long.as_bytes()).unwrap();
            ours.write_all(&[0x88, 0x02, 0x03, 0xE8]).unwrap();
            let mut text = String::new();
            from.read_to_string(&mut text).unwrap();
            assert_eq!(text, format!("{{\"a\":1\n{long}\n"));
            // The ping was answered with a pong carrying the same.
            let mut pong = [0u8; 7];
            ours.read_exact(&mut pong).unwrap();
            assert_eq!(pong[0], 0x8A);
            assert_eq!(pong[6] ^ pong[2], b'p');
        }
    }
}

/// The watcher's connection to Codex's server, and the questions it waits on.
struct Conn {
    to: ws::Sender,
    next: u64,
    waiting: HashMap<u64, mpsc::Sender<Result<Value, String>>>,
}

static CONN: LazyLock<Mutex<Option<Conn>>> = LazyLock::new(Default::default);

/// Asks Codex's server something over the watcher's connection.
fn call(method: &str, params: Value, patience: Duration) -> Result<Value, String> {
    let (tell, answer) = mpsc::channel();
    {
        let mut conn = CONN.lock().unwrap();
        let conn = conn.as_mut().ok_or("Codex’s background server is not connected.")?;
        let id = conn.next;
        conn.next += 1;
        conn.to
            .text(&json!({ "id": id, "method": method, "params": params }).to_string())
            .map_err(|err| format!("Could not reach Codex’s server: {err}"))?;
        conn.waiting.insert(id, tell);
    }
    answer.recv_timeout(patience).map_err(|_| "Codex’s server did not answer.".to_string())?
}

fn notify(method: &str) {
    if let Some(conn) = CONN.lock().unwrap().as_ref() {
        let _ = conn.to.text(&json!({ "method": method }).to_string());
    }
}

/// Starts the watcher, with the prefs saved in `data`.
pub fn start<R: Runtime>(app: AppHandle<R>, data: &Path) {
    let file = data.join("phone.json");
    let prefs = std::fs::read_to_string(&file).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default();
    {
        let mut saved = PREFS.lock().unwrap();
        saved.file = Some(file);
        saved.prefs = prefs;
    }
    thread::spawn(move || loop {
        if !codex_on() {
            set_state("off", None);
            wait_for_change(Duration::from_secs(3600));
            continue;
        }
        set_state("starting", None);
        tell(&app);
        let why = watch(&app);
        if !codex_on() {
            continue;
        }
        let (state, error) = why;
        set_state(&state, error);
        tell(&app);
        wait_for_change(Duration::from_secs(5));
    });
}

/// Watches Codex's server until the connection ends: the state that leaves, and why.
fn watch<R: Runtime>(app: &AppHandle<R>) -> (String, Option<String>) {
    if crate::agents::find_bin("codex").is_none() {
        return ("noCodex".into(), None);
    }
    let Some(socket) = socket() else { return ("noServer".into(), None) };
    let connected = ws::connect(&socket).or_else(|_| {
        // No server runs: Codex starts one, as its terminal does.
        start_server();
        ws::connect(&socket)
    });
    let (to, from) = match connected {
        Ok(both) => both,
        Err(err) => return ("noServer".into(), Some(format!("Codex’s background server could not be reached: {err}"))),
    };
    *CONN.lock().unwrap() = Some(Conn { to, next: 1, waiting: HashMap::new() });
    {
        let app = app.clone();
        thread::spawn(move || hello(&app));
    }
    for line in BufReader::new(from).lines() {
        let Ok(line) = line else { break };
        let Ok(message) = serde_json::from_str::<Value>(&line) else { continue };
        on_message(app, &message);
    }
    if let Some(conn) = CONN.lock().unwrap().take() {
        for (_, waiting) in conn.waiting {
            let _ = waiting.send(Err("The connection to Codex’s server closed.".into()));
        }
    }
    ("noServer".into(), Some("The connection to Codex’s background server closed.".into()))
}

/// `codex app-server daemon start`: starts Codex's server if none runs.
fn start_server() {
    let Some(bin) = crate::agents::find_bin("codex") else { return };
    let child = crate::sys::command(bin)
        .args(["app-server", "daemon", "start"])
        .env("PATH", crate::agents::child_path())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    if let Ok(mut child) = child {
        for _ in 0..150 {
            if !matches!(child.try_wait(), Ok(None)) {
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
        let _ = child.kill();
        let _ = child.wait();
    }
}

fn on_message<R: Runtime>(app: &AppHandle<R>, message: &Value) {
    let method = message["method"].as_str();
    if method.is_none() {
        if let Some(id) = message["id"].as_u64() {
            let waiting = CONN.lock().unwrap().as_mut().and_then(|conn| conn.waiting.remove(&id));
            if let Some(waiting) = waiting {
                let said = match message.get("error").filter(|error| !error.is_null()) {
                    Some(error) => Err(error["message"].as_str().unwrap_or("Codex’s server reported an error.").to_string()),
                    None => Ok(message["result"].clone()),
                };
                let _ = waiting.send(said);
            }
        }
        return;
    }
    // The watcher opens no thread, so nothing should ask it for an approval. Answered all the same.
    if !message["id"].is_null() {
        if let Some(conn) = CONN.lock().unwrap().as_ref() {
            let reply = json!({ "id": message["id"], "error": { "code": -32601, "message": "Ruddy's watcher takes no requests." } });
            let _ = conn.to.text(&reply.to_string());
        }
        return;
    }
    let params = &message["params"];
    match method.unwrap_or_default() {
        "remoteControl/status/changed" => {
            let status = params["status"].as_str().unwrap_or("errored").to_string();
            {
                let mut live = LIVE.lock().unwrap();
                // Turned off for another Codex: the state stays that one has the link.
                if !(live.stood_down && status == "disabled") {
                    live.state = status.clone();
                    live.error = None;
                }
                if let Some(environment) = params["environmentId"].as_str() {
                    live.environment = Some(environment.to_string());
                }
                if let Some(name) = params["serverName"].as_str() {
                    live.server_name = Some(name.to_string());
                }
            }
            tell(app);
            if status == "connected" {
                let app = app.clone();
                thread::spawn(move || {
                    devices();
                    tell(&app);
                });
            }
            if status == "errored" {
                let app = app.clone();
                thread::spawn(move || stand_down_if_taken(&app));
            }
        }
        // Sent for every thread the server holds, whoever opened it. A thread of Ruddy's that starts
        // working without Ruddy gets a run attached, which shows the turn as it goes.
        "thread/status/changed" if params["status"]["type"] == "active" => {
            if let Some(thread) = params["threadId"].as_str().map(str::to_string) {
                let app = app.clone();
                thread::spawn(move || codex::attach(&app, &thread));
            }
        }
        _ => {}
    }
}

/// Says hello, turns remote control on, lists the phones, and brings in what Ruddy's threads did
/// while it was not there.
fn hello<R: Runtime>(app: &AppHandle<R>) {
    let params = json!({
        "clientInfo": { "name": "ruddy", "title": "Ruddy", "version": env!("CARGO_PKG_VERSION") },
        "capabilities": { "experimentalApi": true },
    });
    let said = match call("initialize", params, Duration::from_secs(10)) {
        Ok(said) => said,
        Err(err) => {
            set_state("errored", Some(err));
            tell(app);
            return;
        }
    };
    notify("initialized");
    LIVE.lock().unwrap().server_version = said["userAgent"].as_str().and_then(version_in);
    versions();
    enable(app);
    devices();
    tell(app);
    catch_up(app);
}

/// Turns the server's remote control on, which links it to the phone.
fn enable<R: Runtime>(app: &AppHandle<R>) {
    // Tests of Ruddy's side leave the link to whichever Codex has it.
    if cfg!(test) && HOLD_FOR_TESTS.load(Ordering::Relaxed) {
        set_state("unlinked", None);
        tell(app);
        return;
    }
    LIVE.lock().unwrap().stood_down = false;
    match call("remoteControl/enable", json!({}), Duration::from_secs(20)) {
        Ok(status) => {
            let state = status["status"].as_str().unwrap_or("connecting").to_string();
            {
                let mut live = LIVE.lock().unwrap();
                live.state = state.clone();
                live.error = None;
                live.environment = status["environmentId"].as_str().map(str::to_string);
                live.server_name = status["serverName"].as_str().map(str::to_string);
            }
            if state == "errored" {
                let app = app.clone();
                thread::spawn(move || stand_down_if_taken(&app));
            }
        }
        Err(err) => set_state("errored", Some(err)),
    }
    tell(app);
}

/// The server could not link to the phone. When that is because another Codex of this Mac's has
/// the link (OpenAI answers 409), Ruddy turns its own remote control off rather than take the link
/// each time that one reconnects, says who has it, and its runs leave the server.
fn stand_down_if_taken<R: Runtime>(app: &AppHandle<R>) {
    if cfg!(test) && HOLD_FOR_TESTS.load(Ordering::Relaxed) {
        return;
    }
    // Codex logs the reason a moment after it says so.
    let mut holder = None;
    for wait in [300, 1000, 2000] {
        thread::sleep(Duration::from_millis(wait));
        holder = link_taken();
        if holder.is_some() {
            break;
        }
    }
    let Some(holder) = holder else { return };
    {
        let mut live = LIVE.lock().unwrap();
        if live.state != "errored" || live.stood_down {
            return;
        }
        live.stood_down = true;
        live.state = "elsewhere".into();
        live.error = Some(holder);
    }
    let _ = call("remoteControl/disable", json!({}), Duration::from_secs(5));
    codex::leave_server();
    tell(app);
}

/// Who has the phone link, if Codex's own log says the server was refused it a moment ago because
/// another Codex has it. The log is Codex's, in its home (`logs_N.sqlite`); none read says nothing.
fn link_taken() -> Option<String> {
    let home = codex_home()?;
    let newest = std::fs::read_dir(&home)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let n: u32 = name.strip_prefix("logs_")?.strip_suffix(".sqlite")?.parse().ok()?;
            Some((n, entry.path()))
        })
        .max_by_key(|(n, _)| *n)?
        .1;
    let query = "select 1 from logs where ts > strftime('%s','now') - 30 and target like '%remote_control%' \
                 and feedback_log_body like '%409 Conflict%' limit 1;";
    let sqlite = if cfg!(windows) { "sqlite3" } else { "/usr/bin/sqlite3" };
    let out = crate::sys::command(sqlite).arg("-readonly").arg(&newest).arg(query).stderr(Stdio::null()).output().ok()?;
    if String::from_utf8_lossy(&out.stdout).trim() != "1" {
        return None;
    }
    let chatgpt = cfg!(target_os = "macos")
        && crate::sys::command("/bin/ps")
        .args(["-Ao", "command"])
        .output()
        .map(|out| {
            String::from_utf8_lossy(&out.stdout)
                .lines()
                .any(|line| line.contains("/ChatGPT.app/") && line.contains("/codex ") && line.contains(" app-server"))
        })
        .unwrap_or(false);
    let here = if cfg!(windows) { "this PC" } else { "this Mac" };
    Some(if chatgpt { "The ChatGPT app has the phone link".into() } else { format!("Another Codex on {here} has the phone link") })
}

/// The version in a user agent such as `codex-tui/0.163.0-alpha.10.2 (Mac OS 27.2.1; arm64) …`.
fn version_in(agent: &str) -> Option<String> {
    let version = agent.split_whitespace().next()?.split('/').nth(1)?;
    (!version.is_empty()).then(|| version.to_string())
}

/// What Codex says of its own version and its server's (`codex app-server daemon version`).
fn versions() {
    let Some(bin) = crate::agents::find_bin("codex") else { return };
    let Ok(out) = crate::sys::command(bin).args(["app-server", "daemon", "version"]).env("PATH", crate::agents::child_path()).output() else {
        return;
    };
    let said: Value = serde_json::from_slice(&out.stdout).unwrap_or_default();
    let mut live = LIVE.lock().unwrap();
    if let Some(cli) = said["cliVersion"].as_str() {
        live.cli_version = Some(cli.to_string());
    }
    if let Some(server) = said["appServerVersion"].as_str() {
        live.server_version = Some(server.to_string());
    }
}

/// Lists the phones that can reach Codex.
fn devices() {
    let Some(environment) = LIVE.lock().unwrap().environment.clone() else { return };
    let Ok(listed) = call("remoteControl/client/list", json!({ "environmentId": environment }), Duration::from_secs(10)) else {
        return;
    };
    let devices = listed["data"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|client| Device {
            id: client["clientId"].as_str().unwrap_or_default().to_string(),
            name: client["displayName"].as_str().unwrap_or_default().to_string(),
            model: client["deviceModel"].as_str().unwrap_or_default().to_string(),
            platform: client["platform"].as_str().unwrap_or_default().to_string(),
            last_seen: client["lastSeenAt"].as_u64().map(|secs| secs * 1000),
        })
        .filter(|device| !device.id.is_empty())
        .collect();
    LIVE.lock().unwrap().devices = devices;
}

/// Ruddy's threads that Codex has worked in since Ruddy last did: a run is attached to each,
/// which brings in what was done there.
fn catch_up<R: Runtime>(app: &AppHandle<R>) {
    let params = json!({ "sortKey": "updated_at", "sortDirection": "desc", "limit": 40 });
    let Ok(listed) = call("thread/list", params, Duration::from_secs(15)) else { return };
    let changed: Vec<String> = {
        let state = app.state::<AppState>();
        let store = state.store.lock().unwrap();
        listed["data"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|listed| {
                let id = listed["id"].as_str()?;
                let updated = listed["updatedAt"].as_u64()? * 1000;
                let ours = store.data.threads.iter().find(|thread| {
                    thread.agent == "codex" && !thread.marks.archived && thread.session_id.as_deref() == Some(id)
                })?;
                let seen = ours.phone.as_ref().map_or(0, |kept| kept.seen).max(ours.last_active_at);
                (updated > seen + 3000).then(|| id.to_string())
            })
            .collect()
    };
    for thread in changed {
        codex::attach(app, &thread);
    }
}

/// Turns a phone on or off for an agent.
pub fn set<R: Runtime>(app: &AppHandle<R>, agent: &str, on: bool) -> Result<(), String> {
    match agent {
        "codex" if on && codex_on() => {
            // On again: tries the link once more, as after the other Codex let it go.
            if CONN.lock().unwrap().is_some() {
                set_state("connecting", None);
                let app = app.clone();
                thread::spawn(move || enable(&app));
            }
        }
        "codex" => {
            if !on && codex_on() {
                // The phone can no longer reach this Mac's Codex, and Ruddy's threads leave its server.
                let _ = call("remoteControl/disable", json!({}), Duration::from_secs(5));
                if let Some(conn) = CONN.lock().unwrap().as_ref() {
                    conn.to.close();
                }
                codex::leave_server();
            }
            change_prefs(|prefs| prefs.codex = on);
        }
        "claude" => {
            change_prefs(|prefs| prefs.claude = on);
            if !on {
                runner::phone_off(app);
            }
        }
        other => return Err(format!("“{other}” has no phone.")),
    }
    tell(app);
    Ok(())
}

pub fn set_keep_going<R: Runtime>(app: &AppHandle<R>, keep: bool) {
    change_prefs(|prefs| prefs.keep_going = keep);
    tell(app);
}

/// A code to pair a phone with, and when it runs out.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Pairing {
    pub code: String,
    pub expires_at: Option<u64>,
}

pub fn pair() -> Result<Pairing, String> {
    let said = call("remoteControl/pairing/start", json!({ "manualCode": true }), Duration::from_secs(20))?;
    let code = said["manualPairingCode"].as_str().ok_or("Codex gave no code.")?.to_string();
    Ok(Pairing { code, expires_at: said["expiresAt"].as_u64().map(|secs| secs * 1000) })
}

/// Whether the phone took the code. Once it has, the phones are listed again.
pub fn paired<R: Runtime>(app: &AppHandle<R>, code: &str) -> Result<bool, String> {
    let said = call("remoteControl/pairing/status", json!({ "manualPairingCode": code }), Duration::from_secs(10))?;
    let claimed = said["claimed"] == true;
    if claimed {
        devices();
        tell(app);
    }
    Ok(claimed)
}

pub fn revoke<R: Runtime>(app: &AppHandle<R>, device: &str) -> Result<(), String> {
    let environment = LIVE.lock().unwrap().environment.clone().ok_or("Codex’s remote control is not on.")?;
    call("remoteControl/client/revoke", json!({ "clientId": device, "environmentId": environment }), Duration::from_secs(10))?;
    devices();
    tell(app);
    Ok(())
}

/// Puts this Codex on the server (`codex app-server daemon update --from-cli`). What runs there
/// stops, and the watcher connects again.
pub fn update_server<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
    let bin = crate::agents::find_bin("codex").ok_or("Codex is not installed.")?;
    LIVE.lock().unwrap().updating = true;
    tell(app);
    let out = crate::sys::command(bin)
        .args(["app-server", "daemon", "update", "--from-cli", "--yes"])
        .env("PATH", crate::agents::child_path())
        .stdin(Stdio::null())
        .output();
    LIVE.lock().unwrap().updating = false;
    versions();
    tell(app);
    match out {
        Ok(out) if out.status.success() => Ok(()),
        Ok(out) => {
            let said = String::from_utf8_lossy(&out.stderr).trim().to_string();
            Err(if said.is_empty() { "Codex could not update its server.".into() } else { crate::runner::first_line(&said, 300) })
        }
        Err(err) => Err(format!("Could not run Codex: {err}")),
    }
}

/// As Ruddy quits: unless Codex is to keep going, its remote control goes off with Ruddy.
pub fn quit() {
    let prefs = prefs();
    if prefs.codex && !prefs.keep_going {
        let _ = call("remoteControl/disable", json!({}), Duration::from_secs(2));
    }
}

#[tauri::command]
pub fn phone_status<R: Runtime>(app: AppHandle<R>) -> View {
    view(&app)
}

#[tauri::command]
pub async fn phone_set<R: Runtime>(app: AppHandle<R>, agent: String, on: bool) -> Result<View, String> {
    let done = app.clone();
    tauri::async_runtime::spawn_blocking(move || set(&done, &agent, on)).await.map_err(|err| err.to_string())??;
    Ok(view(&app))
}

#[tauri::command]
pub fn phone_keep_going<R: Runtime>(app: AppHandle<R>, keep: bool) -> View {
    set_keep_going(&app, keep);
    view(&app)
}

#[tauri::command]
pub async fn phone_pair() -> Result<Pairing, String> {
    tauri::async_runtime::spawn_blocking(pair).await.map_err(|err| err.to_string())?
}

#[tauri::command]
pub async fn phone_paired<R: Runtime>(app: AppHandle<R>, code: String) -> Result<bool, String> {
    tauri::async_runtime::spawn_blocking(move || paired(&app, &code)).await.map_err(|err| err.to_string())?
}

#[tauri::command]
pub async fn phone_revoke<R: Runtime>(app: AppHandle<R>, device: String) -> Result<View, String> {
    let done = app.clone();
    tauri::async_runtime::spawn_blocking(move || revoke(&done, &device)).await.map_err(|err| err.to_string())??;
    Ok(view(&app))
}

#[tauri::command]
pub async fn phone_update_server<R: Runtime>(app: AppHandle<R>) -> Result<View, String> {
    let done = app.clone();
    tauri::async_runtime::spawn_blocking(move || update_server(&done)).await.map_err(|err| err.to_string())??;
    Ok(view(&app))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_servers_version_is_read_from_its_user_agent() {
        let agent = "codex-tui/0.163.0-alpha.10.2 (Mac OS 27.2.1; arm64) Apple_Terminal/488.9 (ruddy; 0.1.0)";
        assert_eq!(version_in(agent).as_deref(), Some("0.163.0-alpha.10.2"));
        assert_eq!(version_in("codex"), None);
    }

    #[test]
    fn a_thread_keeps_the_latest_outside_turns() {
        let mut kept = Kept::default();
        for n in 0..50 {
            kept.took(&format!("t{n}"));
        }
        kept.took("t49");
        assert_eq!(kept.turns.len(), 40);
        assert_eq!(kept.turns.first().map(String::as_str), Some("t10"));
        assert_eq!(kept.turns.last().map(String::as_str), Some("t49"));
    }
}
