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
//! Antigravity has a daemon too, `agy remote-control`, which lets its app on a phone, or
//! antigravity.google.com, work in the conversations on this computer. Ruddy's runs do not go
//! through it, so a thread is not followed live: whole turns hand over, one side at a time
//! (`agy/phone.rs`). With the phone on, a second watcher here keeps the daemon up.
//!
//! Grok Build's remote control belongs to a `grok` process, and lasts as long as that does. With the
//! phone on, a third watcher here keeps one (`GrokLink`), which works in no project. It tells at once
//! when a phone asks to pair, and goes with Ruddy. One process at a time holds the link, for one
//! account: another's is not taken unless the user says so. Turns hand over as Antigravity's do
//! (`grok/phone.rs`).
//!
//! One Codex on a Mac holds the phone link at a time: the server is refused (409) while another,
//! such as the ChatGPT app's own, has it. Ruddy then stands down rather than take the link from
//! that one each time it reconnects, says who has it, and runs its threads as before.
//!
//! The server's socket speaks WebSocket. Ruddy needs little of it: a text message per JSON
//! object each way, and an answer to the server's pings (`ws`).
//!
//! Checked against Codex 0.171.0, its server 0.163.0-alpha.10.2, Claude Code 2.1.326, and agy 1.6.4.
//! What Grok Build's remote control says is from grok 2.0.31, on a computer that was not enrolled.

use crate::{agy, codex, grok, runner, AppState};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Condvar, LazyLock, Mutex};
use std::thread;
use std::time::{Duration, Instant};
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
    /// Antigravity's remote control runs, and turns made through it come into Ruddy's threads.
    #[serde(default)]
    pub agy: bool,
    /// Grok Build's remote control runs, and turns made through it come into Ruddy's threads.
    #[serde(default)]
    pub grok: bool,
    /// When Ruddy quits, Codex's turns go on in its server and the phone can still reach it.
    #[serde(default)]
    pub keep_going: bool,
    /// When Ruddy quits, Antigravity's remote control stays on.
    #[serde(default)]
    pub agy_keep_going: bool,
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

pub fn agy_on() -> bool {
    PREFS.lock().unwrap().prefs.agy
}

pub fn grok_on() -> bool {
    PREFS.lock().unwrap().prefs.grok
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
    wait_since(changes(), most);
}

/// How many times the prefs have changed.
fn changes() -> u64 {
    PREFS.lock().unwrap().changes
}

/// Waits until the prefs have changed since there were `was` changes, or `most` is over: one made
/// while the watcher was busy is not missed.
fn wait_since(was: u64, most: Duration) {
    let _ = CHANGED.wait_timeout_while(PREFS.lock().unwrap(), most, |saved| saved.changes == was);
}

/// What a thread keeps for its phone.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Kept {
    /// Claude Code's remote session for the thread (`cse_…`). A later process takes it back, so
    /// the phone keeps one conversation for the thread.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// Codex: turns that began before this (ms) are in the thread as Ruddy has them. Antigravity and
    /// Grok Build: the thread has its conversation as it was last written at this time.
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

/// A phone paired with Grok Build's remote control, known by its key.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GrokDevice {
    pub thumbprint: String,
    pub label: String,
    pub last_seen: Option<u64>,
}

/// A phone that asks to be paired with Grok Build's remote control, and the code it shows.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GrokApproval {
    pub challenge_id: String,
    pub label: String,
    pub code: String,
}

/// What the Phone section shows.
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    pub codex: bool,
    pub claude: bool,
    pub agy: bool,
    pub keep_going: bool,
    pub agy_keep_going: bool,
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
    /// Antigravity's remote control: `off`, `starting`, `connected`, `errored`, or `noAgy`.
    pub agy_state: String,
    pub agy_error: Option<String>,
    /// The name the phone shows this computer by.
    pub agy_instance: Option<String>,
    /// The link that opens this computer on a phone. Never one with a pairing code in it.
    pub agy_url: Option<String>,
    /// The account the phone has to be signed in to.
    pub agy_account: Option<String>,
    pub agy_version: Option<String>,
    /// Turns it knows to be under way, those of other Antigravity processes (Ruddy's) among them.
    pub agy_active_turns: usize,
    pub grok: bool,
    /// Grok Build's remote control: `off`, `starting`, `connected`, `errored`, `noGrok`, `elsewhere`
    /// (another Grok Build on this computer has it), or `otherAccount` (this computer is enrolled
    /// under another account).
    pub grok_state: String,
    pub grok_error: Option<String>,
    /// The name the phone shows this computer by.
    pub grok_name: Option<String>,
    pub grok_devices: Vec<GrokDevice>,
    /// Phones that wait for the user to let them in.
    pub grok_approvals: Vec<GrokApproval>,
    /// The account this computer would be enrolled under, should the user take it over.
    pub grok_take_over_as: Option<String>,
}

/// What the watchers know of Codex's server and of Antigravity's and Grok Build's remote controls.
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
    agy: AgyLive,
    grok: GrokLive,
}

/// Antigravity's remote control, as last looked at.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct AgyLive {
    /// Empty before the first look.
    state: String,
    error: Option<String>,
    instance: Option<String>,
    account: Option<String>,
    version: Option<String>,
    active_turns: usize,
    url: Option<String>,
    /// The link was asked for, for this name and account.
    linked: bool,
}

/// Grok Build's remote control, as Grok last said.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct GrokLive {
    /// Empty before it has said anything.
    state: String,
    error: Option<String>,
    name: Option<String>,
    devices: Vec<GrokDevice>,
    approvals: Vec<GrokApproval>,
    take_over_as: Option<String>,
}

static LIVE: LazyLock<Mutex<Live>> = LazyLock::new(|| Mutex::new(Live { state: "off".into(), ..Default::default() }));

pub fn view<R: Runtime>(app: &AppHandle<R>) -> View {
    let prefs = prefs();
    let claude_threads = if prefs.claude { runner::phone_reached(app) } else { 0 };
    seen(&prefs, &LIVE.lock().unwrap(), claude_threads)
}

/// What the window shows with these settings, by what the watchers know.
fn seen(prefs: &Prefs, live: &Live, claude_threads: usize) -> View {
    let agy = if prefs.agy { live.agy.clone() } else { AgyLive::default() };
    let grok = if prefs.grok { live.grok.clone() } else { GrokLive::default() };
    View {
        codex: prefs.codex,
        claude: prefs.claude,
        agy: prefs.agy,
        keep_going: prefs.keep_going,
        agy_keep_going: prefs.agy_keep_going,
        codex_state: if prefs.codex { live.state.clone() } else { "off".into() },
        codex_error: live.error.clone().filter(|_| prefs.codex),
        server_name: live.server_name.clone(),
        server_version: live.server_version.clone(),
        cli_version: live.cli_version.clone(),
        devices: live.devices.clone(),
        updating: live.updating,
        claude_threads,
        claude_error: live.claude_error.clone().filter(|_| prefs.claude),
        agy_state: match agy.state.as_str() {
            _ if !prefs.agy => "off".into(),
            "" => "starting".into(),
            state => state.into(),
        },
        agy_error: agy.error,
        agy_instance: agy.instance,
        agy_url: agy.url,
        agy_account: agy.account,
        agy_version: agy.version,
        agy_active_turns: agy.active_turns,
        grok: prefs.grok,
        grok_state: match grok.state.as_str() {
            _ if !prefs.grok => "off".into(),
            "" => "starting".into(),
            state => state.into(),
        },
        grok_error: grok.error,
        grok_name: grok.name,
        grok_devices: grok.devices,
        grok_approvals: grok.approvals,
        grok_take_over_as: grok.take_over_as,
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
    let (agy_app, grok_app) = (app.clone(), app.clone());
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
    thread::spawn(move || watch_agy(&agy_app));
    thread::spawn(move || watch_grok(&grok_app));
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
        "agy" => set_agy(on)?,
        "grok" => set_grok(on),
        other => return Err(format!("“{other}” has no phone.")),
    }
    tell(app);
    Ok(())
}

pub fn set_keep_going<R: Runtime>(app: &AppHandle<R>, keep: bool) {
    change_prefs(|prefs| prefs.keep_going = keep);
    tell(app);
}

pub fn set_agy_keep_going<R: Runtime>(app: &AppHandle<R>, keep: bool) {
    change_prefs(|prefs| prefs.agy_keep_going = keep);
    tell(app);
}

/// How often the watcher asks how Antigravity's remote control is doing, which starts `agy` twice.
const AGY_LOOKS_EVERY: Duration = Duration::from_secs(60);
/// How often it looks for turns made on the phone: at the dates of a few files.
const AGY_CATCHES_UP_EVERY: Duration = Duration::from_secs(15);
/// How long until it looks again after something went wrong, the first time. Then twice as long
/// each time, up to 32 times this.
const AGY_TRIES_AGAIN: Duration = Duration::from_secs(10);
/// How long the daemon has to get ready once it is up, a few seconds at a time.
const AGY_READY_IN: (u32, Duration) = (4, Duration::from_secs(3));
/// How long one of `agy`'s own commands may take. It answers most in 0.2 s.
const AGY_ANSWERS_WITHIN: Duration = Duration::from_secs(15);
const AGY_STARTS_WITHIN: Duration = Duration::from_secs(40);
/// How long Ruddy waits for the daemon to go as it quits. The command goes on after that.
const AGY_GOES_WITHIN: Duration = Duration::from_secs(3);

/// What the window says when Antigravity's other server is in the way. That one keeps the
/// conversations of the user's terminals, and what they run: it is theirs to stop.
const AGY_OWN_SERVER: &str = "Another Antigravity server is running. Run “agy server stop” in a terminal, then try again.";

/// Held while the daemon is started or stopped, so that one is over before the other begins.
static AGY_DAEMON: Mutex<()> = Mutex::new(());

/// Ruddy is quitting: nothing is started any more.
static QUITTING: AtomicBool = AtomicBool::new(false);

fn agy_bin() -> Result<PathBuf, String> {
    crate::agents::find_bin("agy").ok_or_else(|| "Antigravity is not installed.".into())
}

fn agy_command(bin: &Path, args: &[&str]) -> Command {
    let mut command = crate::sys::command(bin);
    command.args(args).env("PATH", crate::agents::child_path()).stdin(Stdio::null());
    command
}

/// What one of `agy`'s own commands said.
#[derive(Debug)]
struct AgySaid {
    ok: bool,
    out: String,
    err: String,
}

impl AgySaid {
    /// Why it failed, in its own words if it had any.
    fn why(&self, otherwise: &str) -> String {
        let said = [&self.err, &self.out].into_iter().map(|said| said.trim()).find(|said| !said.is_empty());
        runner::first_line(said.unwrap_or(otherwise), 300)
    }
}

/// Runs one of `agy`'s own commands. A daemon it starts may hold its output open for as long as it
/// lives, so once the command itself is over that is heard out for a moment only.
fn run_agy(bin: &Path, args: &[&str], patience: Duration) -> Result<AgySaid, String> {
    let mut child = agy_command(bin, args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| format!("Could not run Antigravity: {err}"))?;
    let (out, err) = (heard(child.stdout.take()), heard(child.stderr.take()));
    let until = Instant::now() + patience;
    let ended = loop {
        match child.try_wait() {
            Ok(Some(ended)) => break ended,
            Ok(None) if Instant::now() < until => thread::sleep(Duration::from_millis(30)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("Antigravity did not answer in time.".into());
            }
        }
    };
    let until = Instant::now() + Duration::from_millis(300);
    Ok(AgySaid { ok: ended.success(), out: said_by(&out, until), err: said_by(&err, until) })
}

/// What comes out of a pipe, as it comes. It is read to its end even when no one listens any more:
/// a daemon that still writes to it would be ended by a closed one.
fn heard(pipe: Option<impl std::io::Read + Send + 'static>) -> mpsc::Receiver<Vec<u8>> {
    let (to, from) = mpsc::channel();
    thread::spawn(move || {
        let Some(mut pipe) = pipe else { return };
        let mut part = [0u8; 4096];
        while let Ok(read @ 1..) = pipe.read(&mut part) {
            let _ = to.send(part[..read].to_vec());
        }
    });
    from
}

fn said_by(pipe: &mpsc::Receiver<Vec<u8>>, until: Instant) -> String {
    let mut bytes = Vec::new();
    while let Ok(part) = pipe.recv_timeout(until.saturating_duration_since(Instant::now())) {
        bytes.extend(part);
        if Instant::now() >= until {
            break;
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// What `agy remote-control status` says.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct AgyDaemon {
    running: bool,
    instance: Option<String>,
    account: Option<String>,
}

/// Reads it. The first line on the daemon's state is the one that counts: on macOS more follow
/// from launchd, on parts of its own (`Daemon state = active` under one that is not running).
/// `None` when it says nothing of the daemon.
fn parse_agy_daemon(text: &str) -> Option<AgyDaemon> {
    let after = |name: &str| text.lines().find_map(|line| line.trim().strip_prefix(name)).map(str::trim).filter(|said| !said.is_empty());
    let state = text.lines().find_map(|line| {
        let line = line.trim().to_ascii_lowercase();
        let rest = line.strip_prefix("daemon state").or_else(|| line.strip_prefix("daemon status"))?;
        Some(rest.trim_start_matches([' ', '=', ':']).to_string())
    })?;
    let word: String = state.chars().take_while(char::is_ascii_alphabetic).collect();
    Some(AgyDaemon {
        running: matches!(word.as_str(), "running" | "active"),
        instance: after("Instance name:")
            .and_then(|name| name.split(" (").next())
            .map(str::trim)
            .filter(|name| !name.to_ascii_lowercase().starts_with("not assigned"))
            .map(str::to_string),
        account: after("Signed in as:").map(str::to_string),
    })
}

fn agy_daemon(bin: &Path) -> Result<AgyDaemon, String> {
    let said = run_agy(bin, &["remote-control", "status"], AGY_ANSWERS_WITHIN)?;
    parse_agy_daemon(&said.out).ok_or_else(|| said.why("Antigravity did not say whether its remote control is on."))
}

/// What `agy server status` says. The daemon is one of these servers, and only one runs at a time.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct AgyServer {
    running: bool,
    /// It is not the daemon's: it says that it runs in another mode.
    other: bool,
    version: Option<String>,
    /// Why it cannot use the account.
    no_account: Option<String>,
    active_turns: usize,
}

fn parse_agy_server(text: &str) -> AgyServer {
    let after = |name: &str| text.lines().find_map(|line| line.trim().strip_prefix(name)).map(str::trim).filter(|said| !said.is_empty());
    AgyServer {
        running: after("Status:").is_some_and(|said| said.eq_ignore_ascii_case("running")),
        other: after("Mode:").is_some_and(|said| !said.eq_ignore_ascii_case("remote-control")),
        version: after("Version:").map(str::to_string),
        no_account: after("Auth:").filter(|said| !said.eq_ignore_ascii_case("ok")).map(str::to_string),
        active_turns: after("Active turns:").and_then(|said| said.parse().ok()).unwrap_or(0),
    }
}

fn agy_server(bin: &Path) -> Result<AgyServer, String> {
    Ok(parse_agy_server(&run_agy(bin, &["server", "status"], AGY_ANSWERS_WITHIN)?.out))
}

/// The link that opens this computer on a phone, and the code a Business account needs with it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgyPairing {
    pub url: Option<String>,
    pub code: Option<String>,
    pub pairing_required: bool,
}

/// Reads what `agy remote-control pair` prints: a link, and either that no pairing is needed or
/// a code, on the line that names it (`Pairing code: AB12 (expires at …)`) or on the next.
fn parse_agy_pair(text: &str) -> AgyPairing {
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|line| !line.is_empty()).collect();
    let code = lines.iter().position(|line| line.starts_with("Pairing code")).and_then(|at| {
        let named = lines[at].split_once(':').map_or("", |(_, code)| code.trim());
        let code = if named.is_empty() { lines.get(at + 1).copied()? } else { named };
        code.split_whitespace().next().filter(|code| !code.contains("://"))
    });
    AgyPairing {
        url: lines.iter().find(|line| line.starts_with("https://")).and_then(|line| line.split_whitespace().next()).map(str::to_string),
        code: code.map(str::to_string),
        pairing_required: code.is_some() || !text.to_ascii_lowercase().contains("pairing is not required"),
    }
}

impl AgyPairing {
    /// The link, where it is the computer's own and good for any time. One made with a code is for
    /// one phone, once.
    fn lasting(&self) -> Option<String> {
        self.url.clone().filter(|_| !self.pairing_required)
    }
}

fn pair_agy(bin: &Path) -> Result<AgyPairing, String> {
    let said = run_agy(bin, &["remote-control", "pair", "--no-qr"], AGY_ANSWERS_WITHIN)?;
    let pairing = parse_agy_pair(&said.out);
    if pairing.url.is_none() && pairing.code.is_none() {
        return Err(said.why("Antigravity gave no link."));
    }
    Ok(pairing)
}

/// Asks for the link, for a phone that is to be paired now or a link that no longer works.
pub fn agy_pair<R: Runtime>(app: &AppHandle<R>) -> Result<AgyPairing, String> {
    let pairing = pair_agy(&agy_bin()?)?;
    agy_is(app, |live| (live.linked, live.url) = (true, pairing.lasting()));
    Ok(pairing)
}

/// Makes sure the daemon runs. `None` if that is no longer `wanted`.
fn agy_up(bin: &Path, wanted: &dyn Fn() -> bool, starting: &dyn Fn()) -> Result<Option<AgyDaemon>, String> {
    let daemon = agy_daemon(bin)?;
    if daemon.running {
        return Ok(Some(daemon));
    }
    starting();
    let _alone = AGY_DAEMON.lock().unwrap_or_else(|err| err.into_inner());
    if !wanted() {
        return Ok(None);
    }
    if agy_server(bin).is_ok_and(|server| server.running && server.other) {
        return Err(AGY_OWN_SERVER.into());
    }
    // For as long as the user is logged in, not from the next start of the computer on.
    let said = run_agy(bin, &["remote-control", "start", "--session"], AGY_STARTS_WITHIN)?;
    if !said.ok {
        return Err(said.why("Antigravity’s remote control did not start."));
    }
    let until = Instant::now() + Duration::from_secs(3);
    loop {
        let daemon = agy_daemon(bin)?;
        if daemon.running {
            return Ok(Some(daemon));
        }
        if Instant::now() >= until {
            return Err("Antigravity’s remote control stopped right after it started.".into());
        }
        thread::sleep(Duration::from_millis(300));
    }
}

/// Turns the daemon off, and makes sure that it is: until then the computer can be reached.
fn agy_down(bin: &Path) -> Result<(), String> {
    // One that is just being started comes up first. Stopped before that, it would stay.
    let _alone = AGY_DAEMON.lock().unwrap_or_else(|err| err.into_inner());
    let stopped = run_agy(bin, &["remote-control", "stop"], AGY_ANSWERS_WITHIN);
    let until = Instant::now() + Duration::from_secs(3);
    loop {
        match agy_daemon(bin) {
            Ok(daemon) if !daemon.running => return Ok(()),
            Err(_) if stopped.as_ref().is_ok_and(|said| said.ok) => return Ok(()),
            _ if Instant::now() < until => thread::sleep(Duration::from_millis(300)),
            _ => {
                let why = stopped.map_or_else(|why| why, |said| if said.ok { String::new() } else { said.why("") });
                return Err(format!("Antigravity’s remote control is still on. {why}").trim_end().to_string());
            }
        }
    }
}

fn set_agy(on: bool) -> Result<(), String> {
    if on {
        // On again: tries once more.
        LIVE.lock().unwrap().agy.starting();
        change_prefs(|prefs| prefs.agy = true);
        return Ok(());
    }
    if !agy_on() {
        return Ok(());
    }
    // Off first, so that the watcher starts nothing more.
    change_prefs(|prefs| prefs.agy = false);
    // With Antigravity gone from the computer there is nothing to stop.
    if let Err(why) = agy_bin().map_or(Ok(()), |bin| agy_down(&bin)) {
        // The phone still gets in: the switch says so.
        change_prefs(|prefs| prefs.agy = true);
        return Err(why);
    }
    LIVE.lock().unwrap().agy = AgyLive::default();
    Ok(())
}

/// Changes what is known of Antigravity's remote control, and tells the window if it is news.
fn agy_is<R: Runtime>(app: &AppHandle<R>, change: impl FnOnce(&mut AgyLive)) {
    let news = {
        let live = &mut LIVE.lock().unwrap().agy;
        let before = live.clone();
        change(live);
        *live != before
    };
    if news {
        tell(app);
    }
}

impl AgyLive {
    fn starting(&mut self) {
        self.state = "starting".into();
        self.error = None;
    }

    /// Takes what a look found that began when this was `before`. A link the user asked for
    /// meanwhile is the newer one.
    fn found(&mut self, before: &Self, mut now: Self) {
        if (self.linked, &self.url) != (before.linked, &before.url) {
            (now.linked, now.url) = (self.linked, self.url.take());
        }
        *self = now;
    }
}

/// What the watcher of Antigravity's remote control remembers between looks.
#[derive(Default)]
struct AgyWatch {
    /// How many looks in a row found something wrong.
    failed: u32,
    /// How many in a row found the daemon up but not ready.
    unready: u32,
}

impl AgyWatch {
    /// Looks how the daemon is doing, and starts it if it is not up. Returns what the window is to
    /// show, where it shows `before` now, and how long until the next look.
    fn look(&mut self, bin: &Path, before: AgyLive, wanted: &dyn Fn() -> bool, starting: &dyn Fn()) -> (AgyLive, Duration) {
        let started = std::cell::Cell::new(false);
        let begins = || {
            started.set(true);
            // Trying again by itself, it says nothing until that has gone well.
            if self.failed == 0 {
                starting();
            }
        };
        let daemon = match agy_up(bin, wanted, &begins) {
            Ok(Some(daemon)) => daemon,
            Ok(None) => return (before, Duration::ZERO),
            Err(why) => return self.wrong(before, why),
        };
        let server = agy_server(bin).ok();
        let not_ready = server.as_ref().and_then(|server| match &server.no_account {
            _ if !server.running => Some("Antigravity’s server does not answer.".to_string()),
            _ if server.other => Some(AGY_OWN_SERVER.to_string()),
            Some(why) => Some(format!("Antigravity cannot use its account: {why}")),
            None => None,
        });
        if let Some(why) = not_ready {
            let (looks, apart) = AGY_READY_IN;
            if self.unready >= looks {
                return self.wrong(before, why);
            }
            self.unready += 1;
            return (AgyLive { state: "starting".into(), error: None, ..before }, apart);
        }
        *self = Self::default();
        // The link is the computer's own, so it is asked for once for each start. Asked again on a
        // Business account, Antigravity would make another code each time.
        let same = !started.get() && before.instance == daemon.instance && before.account == daemon.account;
        let (mut linked, mut url) = (before.linked && same, before.url.filter(|_| same));
        if !linked {
            if let Ok(pairing) = pair_agy(bin) {
                (linked, url) = (true, pairing.lasting());
            }
        }
        let server = server.unwrap_or_default();
        let now = AgyLive {
            state: "connected".into(),
            error: None,
            instance: daemon.instance,
            account: daemon.account,
            version: server.version,
            active_turns: server.active_turns,
            url,
            linked,
        };
        (now, AGY_LOOKS_EVERY)
    }

    fn wrong(&mut self, before: AgyLive, why: String) -> (AgyLive, Duration) {
        let next = AGY_TRIES_AGAIN * 2u32.pow(self.failed.min(5));
        self.failed += 1;
        (AgyLive { state: "errored".into(), error: Some(why), active_turns: 0, ..before }, next)
    }
}

/// Keeps Antigravity's remote control up for as long as the phone is on for it, and brings the
/// turns made through it into Ruddy's threads.
fn watch_agy<R: Runtime>(app: &AppHandle<R>) {
    let wanted = || agy_on() && !QUITTING.load(Ordering::Relaxed);
    let mut watch = AgyWatch::default();
    loop {
        let was = changes();
        if !wanted() {
            watch = AgyWatch::default();
            agy_is(app, |live| *live = AgyLive::default());
            wait_since(was, Duration::from_secs(3600));
            continue;
        }
        let before = LIVE.lock().unwrap().agy.clone();
        let (now, wait) = match agy_bin() {
            Ok(bin) => watch.look(&bin, before.clone(), &wanted, &|| agy_is(app, AgyLive::starting)),
            Err(_) => (AgyLive { state: "noAgy".into(), ..Default::default() }, AGY_CATCHES_UP_EVERY),
        };
        if !wanted() {
            continue;
        }
        agy_is(app, |live| live.found(&before, now));
        let next = Instant::now() + wait;
        while wanted() && changes() == was {
            let _ = agy::catch_up_all(app, false);
            let left = next.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            wait_since(was, left.min(AGY_CATCHES_UP_EVERY));
        }
    }
}

/// Turns the daemon off as Ruddy quits. The command has a moment, and then goes on without Ruddy:
/// ended half way, it would leave the daemon up.
fn leave_agy() {
    QUITTING.store(true, Ordering::Relaxed);
    let until = Instant::now() + AGY_GOES_WITHIN;
    // One that is just being started comes up first, if it does in time.
    let mut alone = AGY_DAEMON.try_lock();
    while alone.is_err() && Instant::now() < until {
        thread::sleep(Duration::from_millis(30));
        alone = AGY_DAEMON.try_lock();
    }
    let Ok(bin) = agy_bin() else { return };
    let Ok(mut stop) = agy_command(&bin, &["remote-control", "stop"]).stdout(Stdio::null()).stderr(Stdio::null()).spawn() else { return };
    let until = Instant::now() + AGY_GOES_WITHIN;
    while Instant::now() < until && matches!(stop.try_wait(), Ok(None)) {
        thread::sleep(Duration::from_millis(30));
    }
}

/// How the watcher of Grok Build's remote control spaces what it does.
#[derive(Clone, Copy)]
struct GrokPace {
    /// How often it asks Grok how things are. Grok tells of most changes itself.
    looks: Duration,
    /// How often it looks for turns made on the phone: at the dates of a few files.
    catches_up: Duration,
    /// How long until it tries again after something went wrong, the first time, and at most. In
    /// between it is twice as long each time.
    tries_again: (Duration, Duration),
    /// How long the link has to come up, a few seconds at a time. News is not answered sooner either.
    ready_in: (u32, Duration),
}

const GROK_PACE: GrokPace = GrokPace {
    looks: Duration::from_secs(60),
    catches_up: Duration::from_secs(15),
    tries_again: (Duration::from_secs(10), Duration::from_secs(300)),
    ready_in: (10, Duration::from_secs(3)),
};

/// How long Grok may take to answer. It answers what it need not ask its server at once.
const GROK_ANSWERS_WITHIN: Duration = Duration::from_secs(30);
/// How long it may take to let its phones go, when it is turned off and as Ruddy quits. As long
/// again for its process to end.
const GROK_PAUSES_WITHIN: Duration = Duration::from_secs(5);
const GROK_QUITS_WITHIN: Duration = Duration::from_secs(2);

/// What is asked of Grok about its remote control, and what it says of it unasked.
const GROK_REMOTE: &str = "_x.ai/remote";
const GROK_SAYS: [&str; 2] = ["x.ai/remote/status", "_x.ai/remote/status"];

const GROK_NO_ACCOUNT: &str = "Sign in to Grok Build under Settings › Grok Build to use your phone.";
const GROK_NOT_ON: &str = "Grok Build’s remote control is not on.";
const GROK_CLOSED: &str = "Grok Build’s remote control closed.";
const GROK_SILENT: &str = "Grok Build did not answer.";
const GROK_NOT_UP: &str = "Grok Build’s remote control did not connect.";

/// What Grok says of its remote control. It leaves out what it has nothing to say about.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct GrokSaid {
    name: Option<String>,
    /// This computer is enrolled: phones know it.
    enrolled: bool,
    connection: Option<String>,
    /// Why Grok does not go on by itself.
    stopped: Option<String>,
    /// `None` while the phones have not been listed.
    devices: Option<Vec<GrokDevice>>,
    /// Why they could not be.
    unread: Option<String>,
    paused: bool,
    other_account: bool,
    take_over_as: Option<String>,
    taking_over: bool,
    /// Another process of Grok's on this computer has the link, or took it from this one.
    elsewhere: bool,
    handed_over: bool,
    reconnectable: bool,
    approvals: Vec<GrokApproval>,
}

/// Reads what Grok says of its remote control. `None` for an answer that says nothing of it.
fn parse_grok_remote(said: &Value) -> Option<GrokSaid> {
    let said = grok::unwrapped(said);
    let text = |of: &Value, key: &str| of[key].as_str().map(str::trim).filter(|text| !text.is_empty()).map(str::to_string);
    let computer = text(said, "computerName");
    if computer.is_none() && !said["connection"].is_string() && !said["pairedDevices"].is_array() {
        return None;
    }
    let yes = |key: &str| said[key] == true;
    let each = |key: &str| said[key].as_array().into_iter().flatten();
    let devices: Vec<GrokDevice> = each("pairedDevices")
        .filter_map(|device| {
            let thumbprint = text(device, "thumbprint")?;
            let last_seen = device["lastUsedAtUnix"].as_f64().filter(|secs| *secs > 0.0).map(|secs| (secs * 1000.0) as u64);
            Some(GrokDevice { label: text(device, "label").unwrap_or_default(), thumbprint, last_seen })
        })
        .collect();
    let approvals = each("pendingApprovals")
        .filter_map(|approval| {
            Some(GrokApproval {
                challenge_id: text(approval, "challengeId")?,
                label: text(approval, "label").unwrap_or_default(),
                code: text(approval, "code").unwrap_or_default(),
            })
        })
        .collect();
    let take_over_as = text(said, "takeOverAs");
    Some(GrokSaid {
        name: text(said, "displayName").or(computer),
        enrolled: text(said, "targetId").is_some(),
        connection: text(said, "connection"),
        stopped: text(said, "stoppedBecause"),
        devices: (yes("pairedDevicesListed") || !devices.is_empty()).then_some(devices),
        unread: text(said, "devicesUnread"),
        paused: yes("paused"),
        other_account: yes("ownerOnly") || text(said, "ownerOnly").is_some() || take_over_as.is_some(),
        take_over_as,
        taking_over: yes("takingOver"),
        elsewhere: yes("runningElsewhere"),
        handed_over: yes("handedOver"),
        reconnectable: yes("reconnectable"),
        approvals,
    })
}

impl GrokSaid {
    /// How the window names the state it is in, and what is wrong.
    fn state(&self) -> (&'static str, Option<String>) {
        match self.connection.as_deref() {
            // Being taken over, it is on its way to this process.
            _ if self.taking_over => ("starting", None),
            _ if self.other_account => ("otherAccount", None),
            _ if self.elsewhere || self.handed_over => ("elsewhere", None),
            Some("connected") => ("connected", self.unread.clone()),
            // Paused, it only waits to go on.
            _ if self.paused => ("starting", None),
            _ => self.stopped.clone().map_or(("starting", None), |why| ("errored", Some(why))),
        }
    }

    /// Nothing is to be done about it, for now or unless the user says so.
    fn settled(&self) -> bool {
        matches!(self.state().0, "connected" | "elsewhere" | "otherAccount")
    }

    /// What Grok is to be asked for, so that the phone gets here. Never to take the link from
    /// another process or account: that is the user's to say. One who tries `again` has it tried
    /// where Grok had stopped, too.
    fn next(&self, again: bool) -> Option<&'static str> {
        let up = matches!(self.connection.as_deref(), Some("connected" | "connecting"));
        if self.taking_over || self.other_account || self.elsewhere || (self.handed_over && !again) {
            None
        } else if !self.enrolled {
            (self.stopped.is_none() || again).then_some("enroll")
        } else if self.paused {
            Some("resume")
        } else {
            ((self.reconnectable || again) && !up).then_some("reconnect")
        }
    }

    /// This process has the link, so far as that is known.
    fn here(&self) -> bool {
        self.enrolled && !self.paused && !self.other_account && !self.elsewhere && !self.handed_over
    }
}

impl GrokLive {
    fn starting(&mut self) {
        self.state = "starting".into();
        self.error = None;
    }

    /// Takes in what Grok says. Trying again by itself, the watcher goes on saying what is wrong
    /// until that has gone well.
    fn hears(&mut self, said: &GrokSaid) {
        let (state, error) = said.state();
        if state != "starting" || self.state != "errored" {
            (self.state, self.error) = (state.into(), error);
        }
        self.name = said.name.clone().or(self.name.take());
        self.devices = said.devices.clone().unwrap_or(std::mem::take(&mut self.devices));
        self.approvals = said.approvals.clone();
        self.take_over_as = said.take_over_as.clone();
    }

    fn wrong(&mut self, why: String) {
        (self.state, self.error) = ("errored".into(), Some(why));
        // There is no one to give the answer to.
        self.approvals.clear();
    }
}

/// Changes what the window shows of Grok's remote control.
type GrokShows = Arc<dyn Fn(&dyn Fn(&mut GrokLive)) + Send + Sync>;

/// A `grok` process that holds this computer's remote control, or waits for it. What it says is
/// heard as it comes, whether or not anything was asked.
struct GrokLink {
    /// Empty once it has ended.
    child: Mutex<Option<Child>>,
    /// Ruddy's end. Once it is closed, the process goes.
    input: Mutex<Option<ChildStdin>>,
    asked: Mutex<GrokAsked>,
    said: Mutex<GrokSaid>,
    /// It was asked for the link, whether or not it has said so yet.
    took: AtomicBool,
    /// Ruddy lets it go: what it still says is no news.
    leaving: AtomicBool,
}

/// What a link was asked and has not answered yet.
#[derive(Default)]
struct GrokAsked {
    last: u64,
    waiting: HashMap<u64, mpsc::Sender<Result<Value, String>>>,
    /// Nothing more comes from the process.
    over: bool,
}

impl GrokLink {
    /// Starts the process, in a folder that is no project: nothing of the user's is opened there.
    /// `heard` is called with each thing it says of its remote control, and with `None` once it
    /// says no more.
    fn open(bin: &Path, heard: impl Fn(Option<&GrokSaid>) + Send + 'static) -> Result<Arc<Self>, String> {
        let mut command = crate::sys::command(bin);
        command.args(["agent", "--no-leader", "stdio"]).current_dir(std::env::temp_dir()).env("PATH", crate::agents::child_path());
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        let mut child = command.spawn().map_err(|err| format!("Could not start Grok Build: {err}"))?;
        crate::strays::started(&child, command.get_program());
        let (input, output) = (child.stdin.take(), child.stdout.take());
        let link = Arc::new(Self {
            child: Mutex::new(Some(child)),
            input: Mutex::new(input),
            asked: Mutex::default(),
            said: Mutex::default(),
            took: AtomicBool::new(false),
            leaving: AtomicBool::new(false),
        });
        let Some(output) = output else {
            link.end(Duration::ZERO);
            return Err("Could not connect to Grok Build.".into());
        };
        let listens = link.clone();
        thread::spawn(move || {
            for line in BufReader::new(output).lines() {
                let Ok(line) = line else { break };
                if let Ok(message) = serde_json::from_str::<Value>(&line) {
                    listens.on_message(&message, &heard);
                }
            }
            let mut asked = listens.asked.lock().unwrap();
            asked.over = true;
            // Whoever waits for an answer is told by that.
            asked.waiting.clear();
            drop(asked);
            heard(None);
        });
        Ok(link)
    }

    fn on_message(&self, message: &Value, heard: &dyn Fn(Option<&GrokSaid>)) {
        let hears = |about: &Value| {
            let Some(said) = parse_grok_remote(about) else { return };
            *self.said.lock().unwrap() = said.clone();
            if !self.leaving.load(Ordering::Relaxed) {
                heard(Some(&said));
            }
        };
        match message["method"].as_str() {
            // No run of Ruddy's is here to ask the user. Unanswered, Grok would wait.
            Some(_) if !message["id"].is_null() => {
                let error = json!({ "code": -32601, "message": "Not supported by Ruddy." });
                let _ = self.send(&json!({ "jsonrpc": "2.0", "id": message["id"], "error": error }));
            }
            Some(method) if GROK_SAYS.contains(&method) => hears(&message["params"]),
            Some(_) => {}
            None => {
                // Here, and not where it was asked: what is said after the answer is then newer.
                hears(&message["result"]);
                let waits = message["id"].as_u64().and_then(|id| self.asked.lock().unwrap().waiting.remove(&id));
                let Some(waits) = waits else { return };
                // Grok wraps what its own methods answer, and may say there that it could not.
                let wrong = [&message["error"], &message["result"]["error"]].into_iter().find(|error| !error.is_null());
                let _ = waits.send(match wrong {
                    Some(Value::String(why)) => Err(grok::why(why)),
                    Some(error) => Err(grok::why(&grok::error_text(error))),
                    None => Ok(message["result"].clone()),
                });
            }
        }
    }

    fn send(&self, message: &Value) -> Result<(), String> {
        let mut input = self.input.lock().unwrap();
        let input = input.as_mut().ok_or(GROK_CLOSED)?;
        writeln!(input, "{message}").and_then(|()| input.flush()).map_err(|_| GROK_CLOSED.to_string())
    }

    fn ask(&self, method: &str, params: Value, patience: Duration) -> Result<Value, String> {
        let (answers, answer) = mpsc::channel();
        let id = {
            let mut asked = self.asked.lock().unwrap();
            if asked.over {
                return Err(GROK_CLOSED.into());
            }
            asked.last += 1;
            let id = asked.last;
            asked.waiting.insert(id, answers);
            id
        };
        let sent = self.send(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        let said = sent.and_then(|()| match answer.recv_timeout(patience) {
            Ok(said) => said,
            Err(mpsc::RecvTimeoutError::Timeout) => Err(GROK_SILENT.into()),
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(GROK_CLOSED.into()),
        });
        self.asked.lock().unwrap().waiting.remove(&id);
        said
    }

    /// Says hello. The remote control is the user's account's, so someone has to be signed in.
    fn greet(&self) -> Result<(), String> {
        let greeting = self.ask("initialize", grok::hello(), GROK_ANSWERS_WITHIN)?;
        if grok::no_account(&greeting) { Err(GROK_NO_ACCOUNT.into()) } else { Ok(()) }
    }

    /// Has Grok do something about its remote control, and returns how that is now.
    fn remote(&self, action: Value, patience: Duration) -> Result<GrokSaid, String> {
        let asks = action != "status";
        if ["enroll", "resume", "reconnect", "take_over", "take_over_account"].iter().any(|takes| action == *takes) {
            self.took.store(true, Ordering::Relaxed);
        }
        let answer = self.ask(GROK_REMOTE, json!({ "action": action }), patience)?;
        match parse_grok_remote(&answer) {
            Some(said) => Ok(said),
            None if asks => self.remote(json!("status"), patience),
            None => Err("Grok Build did not say how its remote control is.".into()),
        }
    }

    /// It has gone, or is going. What it leaves behind can hold its output open, so that alone does
    /// not tell.
    fn over(&self) -> bool {
        if self.leaving.load(Ordering::Relaxed) || self.asked.lock().unwrap().over {
            return true;
        }
        self.child.lock().unwrap().as_mut().is_none_or(|child| matches!(child.try_wait(), Ok(Some(_))))
    }

    /// Lets the phones go, and ends the process. They stay paired, and are back once it goes on:
    /// it is paused, not taken out of the account.
    fn leave(&self, patience: Duration) {
        self.leaving.store(true, Ordering::Relaxed);
        let here = {
            let said = self.said.lock().unwrap();
            said.here() || (self.took.load(Ordering::Relaxed) && !said.enrolled)
        };
        if here {
            let _ = self.ask(GROK_REMOTE, json!({ "action": "pause" }), patience);
        }
        self.end(patience);
    }

    /// Closes Ruddy's end, which ends the process, and makes sure of it after `patience`.
    fn end(&self, patience: Duration) {
        self.leaving.store(true, Ordering::Relaxed);
        *self.input.lock().unwrap() = None;
        // Held until it is over: whoever else ends it waits for that.
        let mut child = self.child.lock().unwrap();
        let Some(mut child) = child.take() else { return };
        let until = Instant::now() + patience;
        while Instant::now() < until && matches!(child.try_wait(), Ok(None)) {
            thread::sleep(Duration::from_millis(20));
        }
        if matches!(child.try_wait(), Ok(None)) {
            let below = crate::strays::Below::of(&[child.id()]);
            let _ = child.kill();
            below.end();
        }
        let _ = child.wait();
        crate::strays::ended(child.id());
    }
}

/// What the watcher of Grok's remote control and the window share.
#[derive(Default)]
struct GrokRemote {
    /// The process, while there is one. Held by whoever ends it until it has ended.
    link: Mutex<Option<Arc<GrokLink>>>,
    calls: Mutex<GrokCalls>,
    called: Condvar,
}

/// What the watcher is called for.
#[derive(Clone, Copy, Default)]
struct GrokCalls {
    /// Counts each call, so that none is missed.
    times: u64,
    /// The user wants it tried again, now.
    again: bool,
}

/// What the watcher works with.
struct GrokHands<'a> {
    bin: &'a dyn Fn() -> Option<PathBuf>,
    wanted: &'a dyn Fn() -> bool,
    shows: GrokShows,
    /// Brings in what was done on the phone.
    catch_up: &'a dyn Fn(),
    pace: GrokPace,
}

/// What a look at Grok's remote control found.
#[derive(Debug, PartialEq, Eq)]
enum GrokLooked {
    Settled,
    Starting,
    NoGrok,
    /// It is not wanted any more.
    Off,
}

static GROK: LazyLock<Arc<GrokRemote>> = LazyLock::new(Default::default);

impl GrokRemote {
    fn call(&self, again: bool) {
        let mut calls = self.calls.lock().unwrap();
        calls.times += 1;
        calls.again |= again;
        self.called.notify_all();
    }

    fn calls(&self) -> GrokCalls {
        *self.calls.lock().unwrap()
    }

    /// Waits until it has been called since there were `times` calls, or `most` is over.
    fn wait_since(&self, times: u64, most: Duration) {
        let _ = self.called.wait_timeout_while(self.calls.lock().unwrap(), most, |calls| calls.times == times);
    }

    fn link(&self) -> Option<Arc<GrokLink>> {
        self.link.lock().unwrap().clone()
    }

    /// Ends the process, if there is one, as `ends` does. Returns once it has ended, whoever ends it.
    fn let_go(&self, ends: impl FnOnce(&GrokLink)) {
        let mut link = self.link.lock().unwrap();
        if let Some(link) = link.take() {
            ends(&link);
        }
    }

    /// Has Grok do what the user said in the window.
    fn act(&self, action: Value) -> Result<(), String> {
        let done = self.link().ok_or(GROK_NOT_ON)?.remote(action, GROK_ANSWERS_WITHIN);
        self.call(false);
        done.map(drop)
    }

    /// Starts Grok where it is not running, and greets it.
    fn linked(self: &Arc<Self>, hands: &GrokHands) -> Result<Result<Arc<GrokLink>, GrokLooked>, String> {
        if let Some(link) = self.link() {
            if !link.over() {
                return Ok(Ok(link));
            }
            self.let_go(|link| link.end(GROK_QUITS_WITHIN));
            return Err(GROK_CLOSED.into());
        }
        let Some(bin) = (hands.bin)() else { return Ok(Err(GrokLooked::NoGrok)) };
        let (remote, shows) = (Arc::downgrade(self), hands.shows.clone());
        let link = {
            let mut link = self.link.lock().unwrap();
            // Whoever turns it off says so first, and then ends what is here.
            if !(hands.wanted)() {
                return Ok(Err(GrokLooked::Off));
            }
            let new = GrokLink::open(&bin, move |said| {
                if let Some(said) = said {
                    shows(&|live| live.hears(said));
                }
                // The watcher sees to what does not go on by itself.
                if let Some(remote) = remote.upgrade().filter(|_| said.is_none_or(|said| !said.settled())) {
                    remote.call(false);
                }
            })?;
            *link = Some(new.clone());
            new
        };
        link.greet().inspect_err(|_| self.let_go(|link| link.end(GROK_QUITS_WITHIN)))?;
        Ok(Ok(link))
    }

    /// Looks how the remote control is doing, and has Grok do what is missing, each thing once.
    fn look(self: &Arc<Self>, hands: &GrokHands, again: bool) -> Result<GrokLooked, String> {
        let link = match self.linked(hands)? {
            Ok(link) => link,
            Err(looked) => return Ok(looked),
        };
        let status = || link.remote(json!("status"), GROK_ANSWERS_WITHIN);
        // One that no longer answers this is no use: the next look starts another.
        let mut said = status().inspect_err(|_| self.let_go(|link| link.end(GROK_QUITS_WITHIN)))?;
        let mut did = Vec::new();
        while let Some(action) = said.next(again).filter(|action| !did.contains(action)) {
            if !(hands.wanted)() {
                return Ok(GrokLooked::Off);
            }
            did.push(action);
            said = match link.remote(json!(action), GROK_ANSWERS_WITHIN) {
                Ok(said) => said,
                // It may have refused because the link went elsewhere meanwhile, or is up already.
                Err(why) => status().ok().filter(GrokSaid::settled).ok_or(why)?,
            };
        }
        // What came since is newer.
        let said = link.said.lock().unwrap().clone();
        match said.state() {
            ("starting", _) => Ok(GrokLooked::Starting),
            ("errored", why) => Err(why.unwrap_or_else(|| GROK_NOT_UP.into())),
            _ => Ok(GrokLooked::Settled),
        }
    }

    /// Keeps the remote control up for as long as it is wanted. Whoever turns it off ends the
    /// process (`let_go`).
    fn keep(self: &Arc<Self>, hands: &GrokHands) {
        // How many looks in a row found something wrong, and how many that it was not up yet.
        let (mut failed, mut starting) = (0u32, 0u32);
        while (hands.wanted)() {
            let GrokCalls { mut times, again } = {
                let mut calls = self.calls.lock().unwrap();
                GrokCalls { again: std::mem::take(&mut calls.again), ..*calls }
            };
            if again {
                (failed, starting) = (0, 0);
            }
            if failed == 0 && self.link().is_none() && (hands.bin)().is_some() {
                (hands.shows)(&GrokLive::starting);
            }
            let (ready_looks, soon) = hands.pace.ready_in;
            let looked = self.look(hands, again).and_then(|looked| {
                starting = if looked == GrokLooked::Starting { starting + 1 } else { 0 };
                if starting > ready_looks { Err(GROK_NOT_UP.to_string()) } else { Ok(looked) }
            });
            let at = Instant::now();
            let settled = looked == Ok(GrokLooked::Settled);
            let mut wait = match looked {
                Ok(GrokLooked::Off) => continue,
                Ok(GrokLooked::Settled) => {
                    failed = 0;
                    hands.pace.looks
                }
                Ok(GrokLooked::Starting) => soon,
                Ok(GrokLooked::NoGrok) => {
                    (hands.shows)(&|live| *live = GrokLive { state: "noGrok".into(), ..Default::default() });
                    hands.pace.catches_up
                }
                Err(why) => {
                    if (hands.wanted)() {
                        (hands.shows)(&|live| live.wrong(why.clone()));
                    }
                    starting = 0;
                    failed += 1;
                    hands.pace.after(failed)
                }
            };
            while (hands.wanted)() {
                let calls = self.calls();
                // News only hurries it where it was well: otherwise it is on it already.
                if calls.times != times && settled {
                    wait = wait.min(soon);
                }
                times = calls.times;
                if calls.again || (settled && self.link().is_some_and(|link| link.over())) {
                    break;
                }
                (hands.catch_up)();
                let left = wait.saturating_sub(at.elapsed());
                if left.is_zero() {
                    break;
                }
                self.wait_since(times, left.min(hands.pace.catches_up));
            }
        }
    }
}

impl GrokPace {
    /// How long the watcher waits after so many looks in a row that found something wrong.
    fn after(&self, failed: u32) -> Duration {
        let (first, most) = self.tries_again;
        (first * 2u32.pow(failed.saturating_sub(1).min(8))).min(most)
    }
}

/// Changes what is known of Grok's remote control, and tells the window if it is news.
fn grok_is<R: Runtime>(app: &AppHandle<R>, change: &dyn Fn(&mut GrokLive)) {
    let news = {
        let live = &mut LIVE.lock().unwrap().grok;
        let before = live.clone();
        change(live);
        *live != before
    };
    if news {
        tell(app);
    }
}

/// Keeps Grok's remote control up for as long as the phone is on for it, and brings the turns made
/// through it into Ruddy's threads.
fn watch_grok<R: Runtime>(app: &AppHandle<R>) {
    let wanted = || grok_on() && !QUITTING.load(Ordering::Relaxed);
    let shows: GrokShows = {
        let app = app.clone();
        Arc::new(move |change| grok_is(&app, change))
    };
    let catch_up = || drop(grok::catch_up_all(app, false));
    let hands = GrokHands { bin: &grok::find, wanted: &wanted, shows, catch_up: &catch_up, pace: GROK_PACE };
    loop {
        let GrokCalls { times, .. } = GROK.calls();
        GROK.keep(&hands);
        if !wanted() {
            GROK.wait_since(times, Duration::from_secs(3600));
        }
    }
}

fn set_grok(on: bool) {
    if on {
        // On again: tries once more.
        {
            let live = &mut LIVE.lock().unwrap().grok;
            if live.state != "connected" {
                live.starting();
            }
        }
        change_prefs(|prefs| prefs.grok = true);
        GROK.call(true);
        return;
    }
    if !grok_on() {
        return;
    }
    // Off first, so that the watcher starts nothing more.
    change_prefs(|prefs| prefs.grok = false);
    GROK.let_go(|link| link.leave(GROK_PAUSES_WITHIN));
    LIVE.lock().unwrap().grok = GrokLive::default();
    GROK.call(false);
}

/// Someone is signed in to Grok. If that is what its remote control waits for, it is tried now.
pub fn grok_signed_in() {
    if grok_on() && LIVE.lock().unwrap().grok.error.as_deref() == Some(GROK_NO_ACCOUNT) {
        GROK.call(true);
    }
}

/// Has Grok do what the user said in the window, and returns how things are then.
async fn grok_does<R: Runtime>(app: AppHandle<R>, action: Value) -> Result<View, String> {
    tauri::async_runtime::spawn_blocking(move || GROK.act(action)).await.map_err(|err| err.to_string())??;
    Ok(view(&app))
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

/// As Ruddy quits: unless an agent is to keep going, its remote control goes off with Ruddy. Grok
/// Build's always does, as it belongs to a process of Ruddy's.
pub fn quit() {
    let prefs = prefs();
    // Beside the others: each may take a moment.
    let grok = prefs.grok.then(|| {
        QUITTING.store(true, Ordering::Relaxed);
        thread::spawn(|| GROK.let_go(|link| link.leave(GROK_QUITS_WITHIN)))
    });
    if prefs.codex && !prefs.keep_going {
        let _ = call("remoteControl/disable", json!({}), Duration::from_secs(2));
    }
    if prefs.agy && !prefs.agy_keep_going {
        leave_agy();
    }
    if let Some(grok) = grok {
        let _ = grok.join();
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
pub fn phone_agy_keep_going<R: Runtime>(app: AppHandle<R>, keep: bool) -> View {
    set_agy_keep_going(&app, keep);
    view(&app)
}

#[tauri::command]
pub async fn phone_agy_pair<R: Runtime>(app: AppHandle<R>) -> Result<AgyPairing, String> {
    tauri::async_runtime::spawn_blocking(move || agy_pair(&app)).await.map_err(|err| err.to_string())?
}

/// Brings in what was done on the phone now, in one thread or in all. Returns how many threads had any.
#[tauri::command]
pub async fn phone_agy_sync<R: Runtime>(app: AppHandle<R>, thread_id: Option<String>) -> Result<usize, String> {
    let sync = move || match thread_id {
        Some(id) => agy::catch_up_thread(&app, &id).map(usize::from),
        None => agy::catch_up_all(&app, true),
    };
    tauri::async_runtime::spawn_blocking(sync).await.map_err(|err| err.to_string())?
}

/// Lets a phone that asked to be paired in, or turns it away.
#[tauri::command]
pub async fn phone_grok_answer<R: Runtime>(app: AppHandle<R>, challenge_id: String, code: String, approve: bool) -> Result<View, String> {
    let answer = if approve { "approve" } else { "reject" };
    grok_does(app, json!({ "answer": { "challengeId": challenge_id, "code": code, "answer": answer } })).await
}

#[tauri::command]
pub async fn phone_grok_unpair<R: Runtime>(app: AppHandle<R>, thumbprint: String) -> Result<View, String> {
    grok_does(app, json!({ "unpair": { "thumbprint": thumbprint } })).await
}

/// Takes the link from the other Grok Build on this computer that has it, or enrols the computer
/// under the `account` that is signed in now.
#[tauri::command]
pub async fn phone_grok_take_over<R: Runtime>(app: AppHandle<R>, account: bool) -> Result<View, String> {
    grok_does(app, json!(if account { "take_over_account" } else { "take_over" })).await
}

/// Brings in what was done on the phone now, in one thread or in all. Returns how many threads had any.
#[tauri::command]
pub async fn phone_grok_sync<R: Runtime>(app: AppHandle<R>, thread_id: Option<String>) -> Result<usize, String> {
    let sync = move || match thread_id {
        Some(id) => grok::catch_up_thread(&app, &id).map(usize::from),
        None => grok::catch_up_all(&app, true),
    };
    tauri::async_runtime::spawn_blocking(sync).await.map_err(|err| err.to_string())?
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

    #[test]
    fn antigravity_s_daemon_is_on_by_the_first_line_that_says_so() {
        let on = "\
Daemon state = running
Daemon pid = 4242
Daemon state = active
Logs: /Users/me/Library/Logs/antigravity-cli-daemon.log
Instance name: my-mac (find it at https://antigravity.google.com)
Signed in as: me@example.com
";
        let daemon = parse_agy_daemon(on).unwrap();
        assert_eq!(daemon, AgyDaemon { running: true, instance: Some("my-mac".into()), account: Some("me@example.com".into()) });

        let off = "Daemon status: not running\nInstance name: not assigned yet; the daemon generates one on its first start.\n";
        assert_eq!(parse_agy_daemon(off), Some(AgyDaemon::default()));
        // launchd goes on about parts of its own.
        let running = |text: &str| parse_agy_daemon(text).map(|daemon| daemon.running);
        assert_eq!(running("Daemon state = not running\nDaemon state = active\n"), Some(false));
        assert_eq!(running("Daemon status: inactive\n"), Some(false));
        assert_eq!(running("Daemon status: active (running)\n"), Some(true));
        assert_eq!(running("agy: no such command\n"), None);
    }

    #[test]
    fn antigravity_s_server_says_whose_it_is_and_whether_it_has_the_account() {
        let text = "\
Status: running
PID: 4242
Address: http://127.0.0.1:61339
Mode: remote-control
Version: 1.6.4
Auth: ok
Active turns: 3
  - Debug issue
";
        let server = parse_agy_server(text);
        assert_eq!(server, AgyServer { running: true, other: false, version: Some("1.6.4".into()), no_account: None, active_turns: 3 });
        let server = parse_agy_server("Status: running\nMode: local\nAuth: unavailable (token expired)\n");
        assert_eq!((server.running, server.other, server.no_account.as_deref()), (true, true, Some("unavailable (token expired)")));
        assert!(!parse_agy_server("Status: running\n").other, "one that does not say is not taken for another");
        assert!(!parse_agy_server("Status: inactive\n").running && !parse_agy_server("Status: unreachable (pid 4)\n").running);
    }

    #[test]
    fn a_link_made_with_a_code_is_not_kept() {
        const LINK: &str = "https://antigravity.google.com/r/00000000-0000-4000-8000-000000000000-v2";
        let own = parse_agy_pair(&format!("Pairing is not required on this host.\nOpen on another device:\n{LINK}\n"));
        assert_eq!(own, AgyPairing { url: Some(LINK.into()), code: None, pairing_required: false });
        assert_eq!(own.lasting().as_deref(), Some(LINK));
        for said in ["Pairing code: ABCD-1234 (expires at 23:59)\n", "Pairing code (enter on your other device):\n  ABCD-1234\n"] {
            let paired = parse_agy_pair(&format!("{said}\n{LINK}?code=ABCD-1234\n"));
            assert_eq!(paired, AgyPairing { url: Some(format!("{LINK}?code=ABCD-1234")), code: Some("ABCD-1234".into()), pairing_required: true }, "{said}");
            assert_eq!(paired.lasting(), None);
        }
        let none = parse_agy_pair("Something went wrong. See http://example.com\n");
        assert_eq!((none.url, none.code), (None, None));
    }

    /// Plays `agy`: the files beside it are its state, and it writes down what it was told to do.
    #[cfg(unix)]
    const AGY: &str = r#"#!/bin/sh
echo "$1 $2" >> "$0.log"
case "$1 $2" in
  "remote-control status")
    if [ -f "$0.up" ]; then
      echo "Daemon state = running"
      echo "Instance name: my-mac (find it at https://antigravity.google.com)"
      echo "Signed in as: me@example.com"
    else
      echo "Daemon state = not running"
      echo "Daemon state = active"
    fi ;;
  "remote-control start")
    [ -f "$0.slow" ] && sleep 0.6
    if [ -f "$0.refuses" ]; then echo "launchd said no" >&2; exit 1; fi
    touch "$0.up"
    # The daemon keeps what it was started with.
    sleep 6 & ;;
  "remote-control stop") [ -f "$0.stays" ] || rm -f "$0.up" ;;
  "remote-control pair") cat "$0.pair" ;;
  "server status")
    if [ -f "$0.other" ]; then echo "Status: running"; echo "Mode: local"
    elif [ -f "$0.up" ]; then echo "Status: running"; echo "Mode: remote-control"; echo "Version: 1.6.4"; cat "$0.auth"; echo "Active turns: 1"
    else echo "Status: inactive"; fi ;;
  "hang on") exec sleep 20 ;;
esac
"#;

    #[cfg(unix)]
    struct Agy {
        root: PathBuf,
        bin: PathBuf,
    }

    #[cfg(unix)]
    impl Agy {
        fn new() -> Self {
            use std::os::unix::fs::PermissionsExt;
            // The first look at the PATH may wait 10 s for the login shell: it is not what is timed.
            let _ = crate::agents::child_path();
            let root = std::env::temp_dir().join(format!("ruddy-agy-daemon-{}", crate::model::new_id()));
            std::fs::create_dir_all(&root).unwrap();
            let bin = root.join("agy.sh");
            std::fs::write(&bin, AGY).unwrap();
            std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
            let agy = Self { root, bin };
            // A new script is slow to start the first time, by seconds with many at once: not timed either.
            run_agy(&agy.bin, &[], Duration::from_secs(60)).unwrap();
            agy.told();
            agy.put("auth", "Auth: ok\n");
            agy.put("pair", "Pairing is not required on this host.\nhttps://antigravity.google.com/r/my-mac\n");
            agy
        }

        fn beside(&self, name: &str) -> PathBuf {
            PathBuf::from(format!("{}.{name}", self.bin.display()))
        }

        fn put(&self, name: &str, text: &str) {
            std::fs::write(self.beside(name), text).unwrap();
        }

        /// What it was told to do since the last time.
        fn told(&self) -> Vec<String> {
            let log = std::fs::read_to_string(self.beside("log")).unwrap_or_default();
            let _ = std::fs::remove_file(self.beside("log"));
            log.lines().map(|line| line.replace("remote-control ", "")).collect()
        }
    }

    #[cfg(unix)]
    impl Drop for Agy {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_command_of_antigravity_s_is_not_waited_for_beyond_its_own_end() {
        let agy = Agy::new();
        let began = Instant::now();
        // What it leaves behind still holds its output.
        assert!(run_agy(&agy.bin, &["remote-control", "start"], Duration::from_secs(5)).unwrap().ok);
        assert!(began.elapsed() < Duration::from_secs(3), "{:?}", began.elapsed());
        let began = Instant::now();
        assert!(run_agy(&agy.bin, &["hang", "on"], Duration::from_millis(300)).is_err());
        assert!(began.elapsed() < Duration::from_secs(3), "{:?}", began.elapsed());
        agy.put("refuses", "");
        let said = run_agy(&agy.bin, &["remote-control", "start"], Duration::from_secs(5)).unwrap();
        assert_eq!((said.ok, said.why("It did not start.").as_str()), (false, "launchd said no"));
    }

    #[cfg(unix)]
    #[test]
    fn antigravity_s_daemon_is_brought_up_once_and_its_link_asked_for_once() {
        let agy = Agy::new();
        let mut watch = AgyWatch::default();
        let started = std::cell::Cell::new(0);
        let mut look = |before: AgyLive| watch.look(&agy.bin, before, &|| true, &|| started.set(started.get() + 1));
        let (live, next) = look(AgyLive::default());
        assert_eq!(agy.told(), ["status", "server status", "start", "status", "server status", "pair"]);
        assert_eq!((live.state.as_str(), live.instance.as_deref(), live.active_turns, next), ("connected", Some("my-mac"), 1, AGY_LOOKS_EVERY));
        assert_eq!(live.url.as_deref(), Some("https://antigravity.google.com/r/my-mac"));
        assert_eq!(started.get(), 1);
        let (again, _) = look(live.clone());
        assert_eq!((agy.told(), again), (vec!["status".into(), "server status".into()], live.clone()));

        // One the user asked for while a look was on is kept.
        let mut newer = AgyLive { url: Some("https://antigravity.google.com/r/newer".into()), ..live.clone() };
        newer.found(&live, AgyLive { active_turns: 2, ..live.clone() });
        assert_eq!((newer.url.as_deref(), newer.active_turns), (Some("https://antigravity.google.com/r/newer"), 2));
        // Stopped by someone else, it is started again, and may have another link then.
        std::fs::remove_file(agy.beside("up")).unwrap();
        look(live.clone());
        assert_eq!(agy.told().last().map(String::as_str), Some("pair"));

        // On a Business account each link is made with a code: one is not asked for at every look.
        agy.put("pair", "Pairing code: ABCD-1234 (expires at 23:59)\nhttps://antigravity.google.com/r/my-mac?code=ABCD-1234\n");
        let (business, _) = look(AgyLive { linked: false, ..live });
        assert_eq!((agy.told().len(), business.url.clone(), business.linked), (3, None, true));
        look(business.clone());
        assert_eq!(agy.told(), ["status", "server status"]);

        // Another server in its place: the phone does not get to this one.
        agy.put("other", "");
        assert_eq!(look(business.clone()).0.state, "starting");
        std::fs::remove_file(agy.beside("other")).unwrap();
        look(business.clone());

        // Without its account the phone cannot reach it. It has a moment first, as it comes up.
        agy.put("auth", "Auth: unavailable (token expired)\n");
        let mut live = business;
        for _ in 0..AGY_READY_IN.0 {
            let (now, next) = look(live);
            assert_eq!((now.state.as_str(), next), ("starting", AGY_READY_IN.1));
            live = now;
        }
        let (live, _) = look(live);
        assert_eq!((live.state.as_str(), live.error.as_deref()), ("errored", Some("Antigravity cannot use its account: unavailable (token expired)")));
    }

    #[cfg(unix)]
    #[test]
    fn a_daemon_that_does_not_start_is_tried_less_and_less() {
        let agy = Agy::new();
        agy.put("refuses", "");
        let mut watch = AgyWatch::default();
        let said = std::cell::Cell::new(0);
        let mut look = || watch.look(&agy.bin, AgyLive::default(), &|| true, &|| said.set(said.get() + 1));
        let (live, next) = look();
        assert_eq!((live.state.as_str(), live.error.as_deref(), next), ("errored", Some("launchd said no"), AGY_TRIES_AGAIN));
        let waits: Vec<u64> = (0..6).map(|_| look().1.as_secs()).collect();
        assert_eq!(waits, [20, 40, 80, 160, 320, 320]);
        assert_eq!(said.get(), 1, "trying again by itself, the window goes on saying what is wrong");
        // The server of the user's terminals is not Ruddy's to stop.
        std::fs::remove_file(agy.beside("refuses")).unwrap();
        agy.put("other", "");
        agy.told();
        assert_eq!(look().0.error.as_deref(), Some(AGY_OWN_SERVER));
        assert_eq!(agy.told(), ["status", "server status"]);
        std::fs::remove_file(agy.beside("other")).unwrap();
        assert_eq!(look().0.state, "connected");
        assert_eq!(look().1, AGY_LOOKS_EVERY);
    }

    /// Turned off while it is only being started, it is off in the end. And one that will not go
    /// is not said to be off.
    #[cfg(unix)]
    #[test]
    fn antigravity_s_daemon_is_off_once_turned_off() {
        let agy = Agy::new();
        agy.put("slow", "");
        thread::scope(|scope| {
            let starting = scope.spawn(|| agy_up(&agy.bin, &|| true, &|| ()));
            let until = Instant::now() + Duration::from_secs(10);
            while !std::fs::read_to_string(agy.beside("log")).is_ok_and(|log| log.contains("start")) {
                assert!(Instant::now() < until);
                thread::sleep(Duration::from_millis(10));
            }
            assert_eq!(agy_down(&agy.bin), Ok(()));
            assert!(starting.join().unwrap().unwrap().is_some_and(|daemon| daemon.running));
        });
        assert!(!agy.beside("up").exists());
        assert_eq!(agy.told(), ["status", "server status", "start", "status", "stop", "status"]);
        // Turned off before it came to starting: it is not.
        assert_eq!(agy_up(&agy.bin, &|| false, &|| ()), Ok(None));
        assert_eq!(agy.told(), ["status"]);

        agy.put("up", "");
        agy.put("stays", "");
        assert!(agy_down(&agy.bin).is_err_and(|why| why.contains("still on")));
    }

    /// What Grok says of a computer whose phone gets through, but for `but`.
    fn grok_says(but: Value) -> Value {
        let mut said = json!({
            "displayName": "My Mac", "targetId": "t1", "computerName": "my-mac.local", "connection": "connected",
            "pairedDevices": [{ "thumbprint": "aa:bb", "label": "iPhone", "lastUsedAtUnix": 1_798_848_000 }, { "thumbprint": "cc:dd", "label": "Tablet" }],
            "pairedDevicesListed": true, "devicesReading": false, "paused": false, "ownerOnly": false, "takingOver": false,
            "handedOver": false, "reconnectable": false, "runningElsewhere": false, "pendingApprovals": [],
        });
        for (key, value) in but.as_object().unwrap() {
            said[key] = value.clone();
        }
        said
    }

    fn grok_said(but: Value) -> GrokSaid {
        parse_grok_remote(&grok_says(but)).unwrap()
    }

    #[test]
    fn what_grok_says_of_its_remote_control_is_read() {
        let said = grok_said(json!({ "pendingApprovals": [{ "challengeId": "c1", "label": "Pixel", "code": "1234" }, { "label": "no id" }] }));
        let phone = |thumbprint: &str, label: &str, last_seen| GrokDevice { thumbprint: thumbprint.into(), label: label.into(), last_seen };
        assert_eq!(said.devices, Some(vec![phone("aa:bb", "iPhone", Some(1_798_848_000_000)), phone("cc:dd", "Tablet", None)]));
        assert_eq!(said.approvals, [GrokApproval { challenge_id: "c1".into(), label: "Pixel".into(), code: "1234".into() }]);
        assert_eq!((said.name.as_deref(), said.enrolled, said.state()), (Some("My Mac"), true, ("connected", None)));
        // Its answers come wrapped, and leave out what there is nothing to say about.
        let new = parse_grok_remote(&json!({ "result": { "displayName": null, "targetId": null, "computerName": "my-mac.local" } })).unwrap();
        assert_eq!(new, GrokSaid { name: Some("my-mac.local".into()), ..Default::default() });
        for other in [json!({}), json!({ "ok": true }), json!(null), json!({ "result": null }), json!({ "protocolVersion": 1 })] {
            assert_eq!(parse_grok_remote(&other), None, "{other}");
        }
    }

    /// Each state by what the window shows for it, and what Grok is asked for: by itself, and when
    /// the user tries again.
    #[test]
    fn grok_s_remote_control_is_never_taken_from_another() {
        let new = json!({ "targetId": null, "connection": null });
        let down = json!({ "connection": "disconnected", "reconnectable": true });
        let and = |one: &Value, more: Value| {
            let mut both = one.clone();
            both.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            both
        };
        let all = [
            (json!({}), "connected", None, None, None),
            (json!({ "connection": "connecting" }), "starting", None, None, None),
            (new.clone(), "starting", None, Some("enroll"), Some("enroll")),
            (json!({ "connection": "disconnected", "paused": true }), "starting", None, Some("resume"), Some("resume")),
            (json!({ "connection": null, "paused": true, "stoppedBecause": "Paused." }), "starting", None, Some("resume"), Some("resume")),
            (down.clone(), "starting", None, Some("reconnect"), Some("reconnect")),
            (and(&down, json!({ "stoppedBecause": "No network." })), "errored", Some("No network."), Some("reconnect"), Some("reconnect")),
            // Stopped for good, it waits for the user.
            (json!({ "connection": "disconnected", "stoppedBecause": "Revoked." }), "errored", Some("Revoked."), None, Some("reconnect")),
            (and(&new, json!({ "stoppedBecause": "Not allowed." })), "errored", Some("Not allowed."), None, Some("enroll")),
            (json!({ "pairedDevices": [], "pairedDevicesListed": false, "devicesUnread": "Could not list." }), "connected", Some("Could not list."), None, None),
            (json!({ "connection": "disconnected", "runningElsewhere": true, "reconnectable": true }), "elsewhere", None, None, None),
            (json!({ "connection": "disconnected", "runningElsewhere": true, "paused": true }), "elsewhere", None, None, None),
            (and(&new, json!({ "runningElsewhere": true })), "elsewhere", None, None, None),
            (json!({ "connection": "disconnected", "handedOver": true, "reconnectable": true }), "elsewhere", None, None, Some("reconnect")),
            (json!({ "connection": "disconnected", "ownerOnly": true, "reconnectable": true, "stoppedBecause": "Other." }), "otherAccount", None, None, None),
            (json!({ "connection": null, "ownerOnly": "me@example.com" }), "otherAccount", None, None, None),
            (and(&new, json!({ "takeOverAs": "me@example.com" })), "otherAccount", None, None, None),
            (json!({ "connection": "disconnected", "takingOver": true, "runningElsewhere": true }), "starting", None, None, None),
        ];
        for (but, state, error, next, again) in all {
            let said = grok_said(but.clone());
            assert_eq!(said.state(), (state, error.map(str::to_string)), "{but}");
            assert_eq!((said.next(false), said.next(true)), (next, again), "{but}");
        }
        assert!(!grok_said(json!({ "ownerOnly": "" })).other_account);
    }

    #[test]
    fn the_window_goes_on_with_what_it_knows_of_grok() {
        let mut live = GrokLive::default();
        live.hears(&grok_said(json!({ "pendingApprovals": [{ "challengeId": "c1", "label": "Pixel", "code": "1234" }] })));
        assert_eq!((live.state.as_str(), live.devices.len(), live.approvals.len()), ("connected", 2, 1));
        // Phones that are not listed now are not gone.
        live.hears(&grok_said(json!({ "pairedDevices": [], "pairedDevicesListed": false, "connection": "connecting" })));
        assert_eq!((live.state.as_str(), live.devices.len(), live.approvals.len()), ("starting", 2, 0));
        live.hears(&grok_said(json!({ "pairedDevices": [] })));
        assert!(live.devices.is_empty());
        // Trying again by itself, it says what is wrong until it is not.
        live.wrong("No network.".into());
        live.hears(&grok_said(json!({ "connection": "connecting" })));
        assert_eq!((live.state.as_str(), live.error.as_deref()), ("errored", Some("No network.")));
        live.hears(&grok_said(json!({})));
        assert_eq!((live.state.as_str(), live.error), ("connected", None));
    }

    #[test]
    fn the_window_is_told_of_grok_s_phone() {
        // What was saved before there was one leaves it off.
        let mut prefs: Prefs = serde_json::from_str(r#"{ "codex": false, "agy": true, "keepGoing": true }"#).unwrap();
        assert!(!prefs.grok && prefs.agy && prefs.keep_going);
        let mut live = Live::default();
        live.grok.hears(&grok_said(json!({ "takeOverAs": "me@example.com", "pendingApprovals": [{ "challengeId": "c1", "label": "Pixel", "code": "1234" }] })));
        let off = serde_json::to_value(seen(&prefs, &live, 0)).unwrap();
        assert_eq!((&off["grok"], &off["grokState"], &off["grokDevices"], &off["grokName"]), (&json!(false), &json!("off"), &json!([]), &Value::Null));
        prefs.grok = true;
        let on = serde_json::to_value(seen(&prefs, &live, 0)).unwrap();
        let grok: serde_json::Map<String, Value> = on.as_object().unwrap().clone().into_iter().filter(|(key, _)| key.starts_with("grok")).collect();
        let shown = json!({
            "grok": true, "grokState": "otherAccount", "grokError": null, "grokName": "My Mac", "grokTakeOverAs": "me@example.com",
            "grokDevices": [{ "thumbprint": "aa:bb", "label": "iPhone", "lastSeen": 1_798_848_000_000u64 }, { "thumbprint": "cc:dd", "label": "Tablet", "lastSeen": null }],
            "grokApprovals": [{ "challengeId": "c1", "label": "Pixel", "code": "1234" }],
        });
        assert_eq!(Value::Object(grok), shown);
        assert_eq!(seen(&prefs, &Live::default(), 0).grok_state, "starting");
        assert_eq!(serde_json::to_value(&prefs).unwrap()["grok"], true);
    }

    #[test]
    fn grok_is_tried_less_and_less() {
        let waits: Vec<u64> = (1..=8).map(|failed| GROK_PACE.after(failed).as_secs()).collect();
        assert_eq!(waits, [10, 20, 40, 80, 160, 300, 300, 300]);
        assert_eq!(GROK_PACE.after(u32::MAX).as_secs(), 300);
    }

    /// Plays the `grok` that has the remote control. How that is, is in the file `status` beside it,
    /// and in `after.enroll` how it is once it was asked to enrol. What is put in `push` it says at
    /// once. It writes down what it was asked.
    #[cfg(unix)]
    const GROK_STAND_IN: &str = r##"#!/bin/sh
note() { printf '%s\n' "$1" >> "$0.log"; }
[ "$1" = ready ] && exit
note "begun in $(pwd -P)"
echo $$ > "$0.pid"
( while kill -0 $$ 2>/dev/null; do
    if [ -f "$0.push" ]; then mv "$0.push" "$0.pushed"; cat "$0.pushed"; fi
    if [ -f "$0.die" ]; then
      how=$(cat "$0.die"); rm "$0.die"; kill -9 $$
      # Or else this goes on, and holds the output.
      [ "$how" = alone ] && exit
    fi
    sleep 0.03
  done ) &
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$line" in
    *'"initialize"'*) echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":$(cat "$0.greeting")}" ;;
    *'"_x.ai/remote"'*)
      asked=$(printf '%s' "$line" | sed -n 's/.*"action":\(.*\)}}$/\1/p')
      name=$(printf '%s' "$asked" | sed 's/^{*"\([a-z_]*\)".*/\1/')
      note "$asked"
      [ -f "$0.silent.$name" ] && continue
      if [ -f "$0.refuses.$name" ]; then echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"error\":{\"code\":-32603,\"message\":\"$(cat "$0.refuses.$name")\"}}"; continue; fi
      if [ -f "$0.curt.$name" ]; then echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{\"result\":{\"ok\":true}}}"; continue; fi
      [ -f "$0.after.$name" ] && cp "$0.after.$name" "$0.status"
      echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{\"result\":$(cat "$0.status")}}" ;;
    *) note "$line" ;;
  esac
done
note closed
"##;

    /// The stand-in, and the watcher's side of it.
    #[cfg(unix)]
    struct Linked {
        root: PathBuf,
        bin: PathBuf,
        remote: Arc<GrokRemote>,
        live: Arc<Mutex<GrokLive>>,
        /// Each state the window was shown, as it changed.
        states: Arc<Mutex<Vec<String>>>,
        on: AtomicBool,
    }

    #[cfg(unix)]
    impl Linked {
        fn new(status: Value) -> Self {
            use std::os::unix::fs::PermissionsExt;
            let _ = crate::agents::child_path();
            let root = std::env::temp_dir().join(format!("ruddy-grok-remote-{}", crate::model::new_id()));
            std::fs::create_dir_all(&root).unwrap();
            let bin = root.join("grok.sh");
            std::fs::write(&bin, GROK_STAND_IN).unwrap();
            std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
            // A new script is slow to start the first time: that is not what is timed.
            Command::new(&bin).arg("ready").status().unwrap();
            let it = Self { root, bin, remote: Arc::default(), live: Arc::default(), states: Arc::default(), on: AtomicBool::new(true) };
            it.put("greeting", json!({ "protocolVersion": 1, "authMethods": [{ "id": "cached_token" }, { "id": "grok.com" }] }));
            it.put("status", grok_says(status));
            it
        }

        fn beside(&self, name: &str) -> PathBuf {
            PathBuf::from(format!("{}.{name}", self.bin.display()))
        }

        /// Written whole at once: the stand-in may be reading.
        fn put(&self, name: &str, text: impl std::fmt::Display) {
            std::fs::write(self.beside("new"), format!("{text}\n")).unwrap();
            std::fs::rename(self.beside("new"), self.beside(name)).unwrap();
        }

        fn says(&self, but: Value) {
            self.put("push", json!({ "jsonrpc": "2.0", "method": "x.ai/remote/status", "params": grok_says(but) }));
        }

        /// What it was asked since the last time.
        fn asked(&self) -> Vec<String> {
            let log = std::fs::read_to_string(self.beside("log")).unwrap_or_default();
            let _ = std::fs::remove_file(self.beside("log"));
            log.lines().filter(|line| !line.starts_with("begun")).map(|line| line.replace('"', "")).collect()
        }

        fn hands<R>(&self, pace: GrokPace, catch_up: &dyn Fn(), does: impl FnOnce(&GrokHands) -> R) -> R {
            let (live, states) = (self.live.clone(), self.states.clone());
            let shows: GrokShows = Arc::new(move |change| {
                let mut live = live.lock().unwrap();
                change(&mut live);
                let mut states = states.lock().unwrap();
                if states.last() != Some(&live.state) {
                    states.push(live.state.clone());
                }
            });
            let (bin, wanted) = (|| self.bin.exists().then(|| self.bin.clone()), || self.on.load(Ordering::Relaxed));
            does(&GrokHands { bin: &bin, wanted: &wanted, shows, catch_up, pace })
        }

        fn look(&self, again: bool) -> Result<GrokLooked, String> {
            self.hands(GROK_PACE, &|| (), |hands| self.remote.look(hands, again))
        }

        fn live(&self) -> GrokLive {
            self.live.lock().unwrap().clone()
        }

        fn pid(&self) -> u32 {
            std::fs::read_to_string(self.beside("pid")).unwrap().trim().parse().unwrap()
        }

        fn until(&self, what: &str, test: impl Fn() -> bool) {
            let until = Instant::now() + Duration::from_secs(15);
            while !test() {
                assert!(Instant::now() < until, "never: {what}: {:?} {:?}", self.live(), self.states.lock().unwrap());
                thread::sleep(Duration::from_millis(10));
            }
        }
    }

    #[cfg(unix)]
    impl Drop for Linked {
        fn drop(&mut self) {
            self.on.store(false, Ordering::Relaxed);
            self.remote.let_go(|link| link.end(Duration::from_secs(1)));
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    #[cfg(unix)]
    #[test]
    fn grok_is_asked_for_what_the_phone_needs_and_no_more() {
        // A computer that no phone knows yet.
        let it = Linked::new(json!({ "targetId": null, "connection": null, "pairedDevices": [] }));
        it.put("after.enroll", grok_says(json!({ "connection": "connecting", "pairedDevices": [] })));
        assert_eq!(it.look(false), Ok(GrokLooked::Starting));
        let begun = std::fs::read_to_string(it.beside("log")).unwrap();
        let temp = std::env::temp_dir().canonicalize().unwrap();
        assert!(begun.starts_with(&format!("begun in {}\n", temp.display())), "in no project: {begun}");
        assert_eq!(it.asked(), ["status", "enroll"]);
        // It has all it needs: it is only asked how it is.
        it.put("status", grok_says(json!({})));
        assert_eq!((it.look(false), it.look(true)), (Ok(GrokLooked::Settled), Ok(GrokLooked::Settled)));
        assert_eq!(it.asked(), ["status", "status"], "in the same process");
        assert_eq!((it.live().state.as_str(), it.live().name.as_deref(), it.live().devices.len()), ("connected", Some("My Mac"), 2));

        // Paused when Ruddy quit, its phones are let in again. What does not help is not asked twice.
        it.put("status", grok_says(json!({ "connection": "disconnected", "paused": true, "reconnectable": true })));
        it.put("after.resume", grok_says(json!({ "connection": "disconnected", "reconnectable": true })));
        assert_eq!(it.look(false), Ok(GrokLooked::Starting));
        assert_eq!(it.asked(), ["status", "resume", "reconnect"]);
        it.put("after.reconnect", grok_says(json!({})));
        assert_eq!(it.look(false), Ok(GrokLooked::Settled));
        assert_eq!(it.asked(), ["status", "reconnect"]);

        // Stopped for good, it is left at that until the user tries again.
        it.put("status", grok_says(json!({ "connection": "disconnected", "stoppedBecause": "Revoked." })));
        assert_eq!(it.look(false), Err("Revoked.".into()));
        assert_eq!(it.asked(), ["status"]);
        assert_eq!(it.look(true), Ok(GrokLooked::Settled));
        assert_eq!(it.asked(), ["status", "reconnect"]);
    }

    #[cfg(unix)]
    #[test]
    fn grok_s_link_is_taken_over_only_when_the_user_says_so() {
        let it = Linked::new(json!({ "connection": "disconnected", "runningElsewhere": true, "reconnectable": true }));
        assert_eq!(it.remote.act(json!("take_over")), Err(GROK_NOT_ON.into()));
        assert_eq!((it.look(false), it.look(true)), (Ok(GrokLooked::Settled), Ok(GrokLooked::Settled)));
        it.put("status", grok_says(json!({ "connection": "disconnected", "ownerOnly": true, "takeOverAs": "me@example.com" })));
        assert_eq!(it.look(true), Ok(GrokLooked::Settled));
        assert_eq!(it.asked(), ["status", "status", "status"]);
        let live = it.live();
        assert_eq!((live.state.as_str(), live.error, live.take_over_as.as_deref()), ("otherAccount", None, Some("me@example.com")));
        assert_eq!(*it.states.lock().unwrap(), ["elsewhere", "otherAccount"]);

        // What is not this process's to pause is not paused.
        it.remote.let_go(|link| link.leave(Duration::from_secs(5)));
        assert_eq!(it.asked(), ["closed"]);
        it.look(false).unwrap();
        it.put("after.take_over_account", grok_says(json!({})));
        let calls = it.remote.calls().times;
        assert_eq!(it.remote.act(json!("take_over_account")), Ok(()));
        assert_eq!((it.asked(), it.live().state.as_str()), (vec!["status".to_string(), "take_over_account".into()], "connected"));
        assert!(it.remote.calls().times > calls, "the watcher looks how that went");
    }

    #[cfg(unix)]
    #[test]
    fn a_phone_is_let_in_or_taken_out_through_the_same_process() {
        let it = Linked::new(json!({ "pendingApprovals": [{ "challengeId": "c1", "label": "Pixel", "code": "1234" }] }));
        it.look(false).unwrap();
        assert_eq!(it.live().approvals.len(), 1);
        it.put("after.answer", grok_says(json!({})));
        it.remote.act(json!({ "answer": { "challengeId": "c1", "code": "1234", "answer": "approve" } })).unwrap();
        assert!(it.live().approvals.is_empty());
        // One that only says it is done is asked how things are.
        it.put("curt.unpair", "");
        it.put("status", grok_says(json!({ "pairedDevices": [] })));
        it.remote.act(json!({ "unpair": { "thumbprint": "aa:bb" } })).unwrap();
        assert!(it.live().devices.is_empty());
        let asked = it.asked();
        assert_eq!((asked.len(), asked[2].as_str(), asked[3].as_str()), (4, "{unpair:{thumbprint:aa:bb}}", "status"));
        for part in ["{answer:{", "challengeId:c1", "code:1234", "answer:approve"] {
            assert!(asked[1].contains(part), "{}", asked[1]);
        }
        it.put("refuses.answer", "That code has run out.");
        assert_eq!(it.remote.act(json!({ "answer": {} })), Err("That code has run out.".into()));
        assert_eq!(it.live().state, "connected", "the remote control is none the worse");
    }

    #[cfg(unix)]
    #[test]
    fn what_grok_says_unasked_shows_at_once() {
        let it = Linked::new(json!({}));
        it.look(false).unwrap();
        let (calls, began) = (it.remote.calls().times, Instant::now());
        it.says(json!({ "pendingApprovals": [{ "challengeId": "c1", "label": "Pixel", "code": "1234" }] }));
        it.until("the phone that asks", || it.live().approvals.iter().any(|approval| approval.code == "1234"));
        assert!(began.elapsed() < Duration::from_secs(3), "{:?}", began.elapsed());
        assert_eq!(it.remote.calls().times, calls, "there is nothing for the watcher in it");
        it.says(json!({ "connection": "disconnected", "reconnectable": true }));
        it.until("the watcher is called", || it.remote.calls().times > calls);
        assert_eq!(it.live().state, "starting");
        // What the phone's turns ask of this side has an answer, so that none waits for it.
        it.asked();
        it.put("push", json!({ "jsonrpc": "2.0", "id": 900, "method": "session/request_permission", "params": {} }));
        it.until("it is answered", || std::fs::read_to_string(it.beside("log")).is_ok_and(|log| log.contains("-32601") && log.contains("900")));
        it.look(false).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn turned_off_grok_lets_the_phone_go_and_ends() {
        let it = Linked::new(json!({}));
        it.look(false).unwrap();
        let pid = it.pid();
        it.put("after.pause", grok_says(json!({ "connection": "disconnected", "paused": true })));
        it.remote.let_go(|link| link.leave(Duration::from_secs(5)));
        assert_eq!(it.asked(), ["status", "pause", "closed"], "its phones stay paired");
        assert!(!crate::strays::alive(pid));
        assert_eq!(it.live().state, "connected", "what it says as it goes is no news");
        assert!(it.remote.link().is_none());

        // Paused already, or turned off before it had answered.
        it.look(false).unwrap();
        it.remote.let_go(|link| link.leave(Duration::from_secs(5)));
        assert_eq!(it.asked(), ["status", "resume", "closed"].map(String::from).to_vec().as_slice());
        it.put("status", grok_says(json!({ "targetId": null, "connection": null })));
        it.put("silent.enroll", "");
        thread::scope(|scope| {
            let look = scope.spawn(|| it.look(false));
            it.until("it is asked", || std::fs::read_to_string(it.beside("log")).is_ok_and(|log| log.contains("enroll")));
            it.on.store(false, Ordering::Relaxed);
            it.remote.let_go(|link| link.leave(Duration::from_secs(5)));
            assert!(look.join().unwrap().is_err());
        });
        assert_eq!(it.asked(), ["status", "enroll", "pause", "closed"]);
        // Not wanted any more, none is started.
        assert_eq!((it.look(false), it.asked().len()), (Ok(GrokLooked::Off), 0));

        // One that does not answer holds nothing up for longer than it is given.
        it.on.store(true, Ordering::Relaxed);
        it.put("status", grok_says(json!({})));
        it.put("silent.pause", "");
        it.look(false).unwrap();
        let began = Instant::now();
        it.remote.let_go(|link| link.leave(Duration::from_millis(300)));
        assert!(began.elapsed() < Duration::from_secs(2), "{:?}", began.elapsed());
        assert!(!crate::strays::alive(it.pid()));
    }

    #[cfg(unix)]
    #[test]
    fn grok_s_remote_control_needs_someone_signed_in() {
        let it = Linked::new(json!({}));
        for ways in [json!([{ "id": "xai.api_key" }, { "id": "grok.com" }]), json!([{ "id": "grok.com" }])] {
            it.put("greeting", json!({ "protocolVersion": 1, "authMethods": ways }));
            assert_eq!(it.look(false), Err(GROK_NO_ACCOUNT.into()));
            assert_eq!(it.asked(), ["closed"], "it is not asked for anything, and not kept");
            assert!(it.remote.link().is_none());
        }
        it.put("greeting", json!({ "protocolVersion": 1, "authMethods": [{ "id": "xai.api_key" }, { "id": "cached_token" }] }));
        assert_eq!(it.look(false), Ok(GrokLooked::Settled));
        // Refused, it says why, unless the link has gone elsewhere by then.
        it.put("status", grok_says(json!({ "targetId": null, "connection": null })));
        it.put("refuses.enroll", "Your plan has no remote control.");
        assert_eq!(it.look(false), Err("Your plan has no remote control.".into()));
        assert!(it.remote.link().is_some());
    }

    /// The watcher from start to end: what goes wrong is said, tried again less and less, and at
    /// once when the user says so.
    #[cfg(unix)]
    #[test]
    fn the_watcher_keeps_grok_s_remote_control_up() {
        let it = Linked::new(json!({}));
        let ms = Duration::from_millis;
        let pace = GrokPace { looks: Duration::from_secs(60), catches_up: ms(50), tries_again: (ms(400), ms(1600)), ready_in: (3, ms(40)) };
        let caught_up = AtomicBool::new(false);
        thread::scope(|scope| {
            // A test that fails does not wait for the watcher.
            struct Ends<'a>(&'a Linked);
            impl Drop for Ends<'_> {
                fn drop(&mut self) {
                    self.0.on.store(false, Ordering::Relaxed);
                    self.0.remote.call(false);
                }
            }
            let ends = Ends(&it);
            let watcher = scope.spawn(|| it.hands(pace, &|| caught_up.store(true, Ordering::Relaxed), |hands| it.remote.keep(hands)));
            it.until("it is up", || it.live().state == "connected");
            it.until("it looks for what was done", || caught_up.load(Ordering::Relaxed));

            // It goes by itself: that is said, and another is started after a while.
            let first = it.pid();
            let began = Instant::now();
            it.put("die", "");
            it.until("it is missed", || it.live().error.as_deref() == Some(GROK_CLOSED));
            it.until("it is up again", || it.live().state == "connected");
            assert!(it.pid() != first && began.elapsed() >= ms(400), "{:?}", began.elapsed());
            assert_eq!(*it.states.lock().unwrap(), ["starting", "connected", "errored", "connected"]);

            // The link drops: it is asked for again, soon.
            it.asked();
            it.put("status", grok_says(json!({ "connection": "disconnected", "reconnectable": true })));
            it.put("after.reconnect", grok_says(json!({})));
            it.says(json!({ "connection": "disconnected", "reconnectable": true }));
            it.until("the link is back", || it.live().state == "connected" && std::fs::read_to_string(it.beside("log")).is_ok_and(|log| log.contains("reconnect")));

            // One that never comes up is given up on for a while. The user does not have to wait.
            std::fs::remove_file(it.beside("after.reconnect")).unwrap();
            it.put("status", grok_says(json!({ "connection": "connecting" })));
            it.says(json!({ "connection": "connecting" }));
            it.until("it does not come up", || it.live().error.as_deref() == Some(GROK_NOT_UP));
            it.put("status", grok_says(json!({})));
            it.remote.call(true);
            let began = Instant::now();
            it.until("it is tried at once", || it.live().state == "connected");
            assert!(began.elapsed() < ms(390), "{:?}", began.elapsed());

            // With Grok gone from the computer, there is nothing to start.
            std::fs::rename(&it.bin, it.beside("away")).unwrap();
            it.put("die", "alone");
            it.until("it is not there", || it.live().state == "noGrok");

            drop(ends);
            watcher.join().unwrap();
        });
    }
}
