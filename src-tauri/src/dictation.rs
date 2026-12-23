//! Dictation. A small Swift helper (`dictate/main.swift`) listens to the
//! microphone and turns speech into text on this Mac; Ruddy starts it, tells it
//! when to stop, and passes what it hears to the window as `ruddy:dictation`
//! events. Each event carries the session it belongs to, so the window can
//! ignore a session it has already let go of.
//!
//! With a cloud provider in use (Settings › Voice, `voice.rs`), Ruddy listens itself,
//! on macOS and Windows alike, and sends the recording once it stops. The events are the
//! helper's: only there are no words until the end.

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, Runtime};

use crate::voice::{self, Problem};
use crate::AppState;

/// With no override the helper uses the Mac's current locale.
#[derive(Clone, Copy, serde::Deserialize)]
pub enum Locale {
    #[serde(rename = "zh-CN+en-US")]
    Bilingual,
    #[serde(rename = "zh-CN")]
    Mandarin,
    #[serde(rename = "en-US")]
    English,
}

fn helper_command(bin: PathBuf, locale: Option<Locale>) -> std::process::Command {
    let mut command = crate::sys::command(bin);
    if let Some(locale) = locale {
        let id = match locale {
            Locale::Bilingual => "zh-CN+en-US",
            Locale::Mandarin => "zh-CN",
            Locale::English => "en-US",
        };
        command.args(["--locale", id]);
    }
    command
}

pub struct Session {
    id: u64,
    work: Work,
}

/// Who does the listening.
enum Work {
    Helper { child: Child, stdin: Option<ChildStdin> },
    /// A thread of Ruddy's own (`listen`), told what to do through this.
    Recorder(Sender<Heard>),
}

impl Session {
    /// Passes "stop" or "cancel" on. False when nobody is there to take it.
    fn tell(&mut self, command: &str) -> bool {
        match &mut self.work {
            Work::Helper { stdin, .. } => {
                stdin.as_mut().is_some_and(|stdin| writeln!(stdin, "{command}").and_then(|()| stdin.flush()).is_ok())
            }
            Work::Recorder(to) => to.send(if command == "stop" { Heard::Stop } else { Heard::Cancel }).is_ok(),
        }
    }
}

#[derive(Default)]
pub struct Dictation {
    current: Mutex<Option<Session>>,
    /// Told to stop, with their words still on the way: a new session leaves them be. Oldest first.
    finishing: Mutex<Vec<Session>>,
    next_id: Mutex<u64>,
}

impl Dictation {
    /// Told to stop, the session listening makes way for the next one, and still gives its words.
    fn stop(&self) {
        let mut current = self.current.lock().unwrap();
        let Some(mut session) = current.take() else { return };
        if let (false, Work::Helper { child, .. }) = (session.tell("stop"), &mut session.work) {
            let _ = child.kill();
        }
        self.finishing.lock().unwrap().push(session);
    }

    /// Cancels the session listening, or else the last one told to stop.
    fn cancel(&self) {
        let mut current = self.current.lock().unwrap();
        let mut finishing = self.finishing.lock().unwrap();
        let Some(session) = current.as_mut().or_else(|| finishing.last_mut()) else { return };
        let sent = session.tell("cancel");
        if let Work::Helper { child, stdin } = &mut session.work {
            if sent {
                // Closing its input as well makes sure the helper goes even if it missed the line.
                *stdin = None;
            } else {
                let _ = child.kill();
            }
        }
    }

    /// Lets go of a session that has ended, wherever it stands.
    fn ended(&self, id: u64) -> Option<Session> {
        let mut current = self.current.lock().unwrap();
        if current.as_ref().is_some_and(|session| session.id == id) {
            return current.take();
        }
        let mut finishing = self.finishing.lock().unwrap();
        let at = finishing.iter().position(|session| session.id == id)?;
        Some(finishing.remove(at))
    }
}

/// The helper sits next to Ruddy's own executable. A debug build also finds it
/// where the build put it, which is what the tests use; a release build only
/// looks beside itself, so the app does not depend on the folder it was built in.
pub fn helper() -> Option<PathBuf> {
    let beside = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join("ruddy-dictate")));
    #[cfg(debug_assertions)]
    let built = option_env!("RUDDY_DICTATE_BUILT").map(PathBuf::from);
    #[cfg(not(debug_assertions))]
    let built: Option<PathBuf> = None;
    [beside, built].into_iter().flatten().find(|path| path.is_file())
}

/// Windows' own voice typing (Win+H), which types into the box that has the focus.
/// The helper above is the Mac's; Windows has its own.
#[cfg(windows)]
pub fn voice_typing() -> Result<(), String> {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VIRTUAL_KEY, VK_H, VK_LWIN,
    };
    let key = |vk: VIRTUAL_KEY, up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, wScan: 0, dwFlags: if up { KEYEVENTF_KEYUP } else { 0 }, time: 0, dwExtraInfo: 0 } },
    };
    let keys = [key(VK_LWIN, false), key(VK_H, false), key(VK_H, true), key(VK_LWIN, true)];
    // SAFETY: the keys are a whole array of INPUT, and its size is given.
    let sent = unsafe { SendInput(keys.len() as u32, keys.as_ptr(), std::mem::size_of::<INPUT>() as i32) };
    if sent as usize == keys.len() {
        Ok(())
    } else {
        Err("Windows did not open voice typing. Press Win+H.".into())
    }
}

#[cfg(not(windows))]
pub fn voice_typing() -> Result<(), String> {
    Err("Voice typing is Windows’ own.".into())
}

/// A new session's id. A session still running is cancelled first.
fn next_session(state: &AppState) -> u64 {
    let id = {
        let mut next = state.dictation.next_id.lock().unwrap();
        *next += 1;
        *next
    };
    let old = state.dictation.current.lock().unwrap().take();
    if let Some(mut old) = old {
        old.tell("cancel");
        if let Work::Helper { mut child, stdin } = old.work {
            drop(stdin);
            thread::spawn(move || {
                let _ = child.wait();
            });
        }
    }
    id
}

/// Starts listening and returns the session id. A session still running is cancelled first.
pub fn start<R: Runtime>(app: &AppHandle<R>, locale: Option<Locale>) -> Result<u64, String> {
    if voice::in_cloud() {
        return Ok(start_recorder(app));
    }
    let bin = helper().ok_or("Dictation is not part of this build of Ruddy.")?;
    let state = app.state::<AppState>();
    let id = next_session(&state);

    let mut child = helper_command(bin, locale)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| format!("Could not start dictation: {err}"))?;
    let (Some(stdin), Some(stdout), Some(mut stderr)) = (child.stdin.take(), child.stdout.take(), child.stderr.take())
    else {
        let _ = child.kill();
        return Err("Could not connect to dictation.".into());
    };
    *state.dictation.current.lock().unwrap() = Some(Session { id, work: Work::Helper { child, stdin: Some(stdin) } });

    let errors = thread::spawn(move || {
        let mut text = String::new();
        let _ = stderr.read_to_string(&mut text);
        text
    });
    let app = app.clone();
    thread::spawn(move || {
        let mut ended = false;
        for line in BufReader::new(stdout).lines() {
            let Ok(line) = line else { break };
            let Ok(mut event) = serde_json::from_str::<Value>(&line) else { continue };
            if !event.is_object() {
                continue;
            }
            ended |= matches!(event["type"].as_str(), Some("done" | "cancelled" | "error"));
            event["session"] = json!(id);
            let _ = app.emit("ruddy:dictation", event);
        }
        if let Some(Session { work: Work::Helper { mut child, .. }, .. }) = app.state::<AppState>().dictation.ended(id) {
            let _ = child.wait();
        }
        if !ended {
            let errors = errors.join().unwrap_or_default();
            let detail = errors.trim().lines().last().unwrap_or_default().to_string();
            let message = if detail.is_empty() { "Dictation stopped unexpectedly.".to_string() } else { detail };
            let _ = app.emit(
                "ruddy:dictation",
                json!({ "session": id, "type": "error", "code": "crashed", "message": message }),
            );
        }
    });
    Ok(id)
}

/// Stops listening and keeps the words. A `done` event answers.
pub fn stop<R: Runtime>(app: &AppHandle<R>) {
    app.state::<AppState>().dictation.stop();
}

/// Stops listening and throws the words away.
pub fn cancel<R: Runtime>(app: &AppHandle<R>) {
    app.state::<AppState>().dictation.cancel();
}

/// The microphone must not stay on after the window has gone.
pub fn stop_all<R: Runtime>(app: &AppHandle<R>) {
    let state = app.state::<AppState>();
    let current = state.dictation.current.lock().unwrap().take();
    let finishing = std::mem::take(&mut *state.dictation.finishing.lock().unwrap());
    for mut session in current.into_iter().chain(finishing) {
        match &mut session.work {
            Work::Helper { child, .. } => {
                let _ = child.kill();
            }
            Work::Recorder(_) => {
                session.tell("cancel");
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Ruddy's own recorder, for a cloud provider
// ---------------------------------------------------------------------------

/// Longest a recording may run before it is finished on its own, as in the helper.
const LIMIT: Duration = Duration::from_secs(300);
/// What speech models listen at.
const RATE: u32 = 16_000;

/// Everything the recorder waits for comes one way, in order.
enum Heard {
    /// What the microphone heard, its channels mixed into one.
    Sound(Vec<f32>),
    /// The microphone went away.
    Lost,
    /// Whether macOS lets Ruddy listen.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    Allowed(bool),
    Stop,
    Cancel,
    Words(Result<String, Problem>),
}

enum End {
    Done { text: String, reason: &'static str },
    Cancelled,
}

fn start_recorder<R: Runtime>(app: &AppHandle<R>) -> u64 {
    let state = app.state::<AppState>();
    let id = next_session(&state);
    let (to, from) = mpsc::channel();
    *state.dictation.current.lock().unwrap() = Some(Session { id, work: Work::Recorder(to.clone()) });
    let app = app.clone();
    thread::spawn(move || {
        let emit = |mut event: Value| {
            event["session"] = json!(id);
            let _ = app.emit("ruddy:dictation", event);
        };
        let last = match listen(&emit, to, from) {
            Ok(End::Done { text, reason }) => json!({ "type": "done", "text": text, "reason": reason }),
            Ok(End::Cancelled) => json!({ "type": "cancelled" }),
            Err(problem) => json!({
                "type": "error", "code": problem.code, "message": problem.message(),
                "title": problem.title, "detail": problem.detail,
            }),
        };
        app.state::<AppState>().dictation.ended(id);
        emit(last);
    });
    id
}

/// One recording, from asking for the microphone to the provider's words. The sound is only ever
/// in memory, and is gone with this call.
fn listen(emit: &dyn Fn(Value), to: Sender<Heard>, from: Receiver<Heard>) -> Result<End, Problem> {
    // The key first: nobody should speak for five minutes to learn that there is none.
    let engine = voice::engine()?;
    if !allowed(&to, &from)? {
        return Ok(End::Cancelled);
    }
    let (microphone, rate) = open_microphone(&to)?;
    emit(json!({ "type": "listening", "locale": "" }));

    let mut take = Take::new(rate);
    let until = Instant::now() + LIMIT;
    let mut reason = "stop";
    loop {
        match from.recv_timeout(until.saturating_duration_since(Instant::now())) {
            Ok(Heard::Sound(sound)) => {
                if let Some(level) = take.hear(&sound) {
                    emit(json!({ "type": "level", "value": level }));
                }
                // Sound that keeps coming would keep the wait from ever running out.
                if Instant::now() >= until {
                    reason = "limit";
                    break;
                }
            }
            Ok(Heard::Stop) => break,
            Ok(Heard::Cancel) => return Ok(End::Cancelled),
            // Unplugged: what was said so far is still worth having.
            Ok(Heard::Lost) if !take.is_silent() => break,
            Ok(Heard::Lost) => return Err(Problem::new("no-mic", "The microphone went away", "Connect one, then try again.")),
            Ok(Heard::Allowed(_) | Heard::Words(_)) => {}
            Err(RecvTimeoutError::Timeout) => {
                reason = "limit";
                break;
            }
            Err(RecvTimeoutError::Disconnected) => return Ok(End::Cancelled),
        }
    }
    drop(microphone);
    // The microphone's last words, sent before it was off.
    for heard in from.try_iter() {
        match heard {
            Heard::Sound(sound) => {
                take.hear(&sound);
            }
            Heard::Cancel => return Ok(End::Cancelled),
            _ => {}
        }
    }
    // Sent silence, a speech model makes words up.
    if take.is_silent() {
        return Ok(End::Done { text: String::new(), reason });
    }
    let wav = take.finish();
    let asking = tauri::async_runtime::spawn(async move {
        let _ = to.send(Heard::Words(voice::transcribe(&engine, wav).await));
    });
    loop {
        match from.recv() {
            Ok(Heard::Words(words)) => return words.map(|text| End::Done { text, reason }),
            Ok(Heard::Cancel) | Err(_) => {
                asking.abort();
                return Ok(End::Cancelled);
            }
            Ok(_) => {}
        }
    }
}

fn denied() -> Problem {
    Problem::new(
        "mic-denied",
        "Ruddy can’t use the microphone",
        format!("Allow it in {}, then try again.", if cfg!(windows) { "Settings" } else { "System Settings" }),
    )
}

/// Asks macOS for the microphone, which asks the user the first time. False: cancelled meanwhile.
#[cfg(target_os = "macos")]
fn allowed(to: &Sender<Heard>, from: &Receiver<Heard>) -> Result<bool, Problem> {
    match permission::now() {
        permission::ALLOWED => return Ok(true),
        permission::NOT_ASKED => permission::ask(to.clone()),
        _ => return Err(denied()),
    }
    loop {
        match from.recv() {
            Ok(Heard::Allowed(true)) => return Ok(true),
            Ok(Heard::Allowed(false)) => return Err(denied()),
            Ok(Heard::Stop | Heard::Cancel) | Err(_) => return Ok(false),
            Ok(_) => {}
        }
    }
}

/// Windows says no as the microphone is opened, if it does.
#[cfg(not(target_os = "macos"))]
fn allowed(_: &Sender<Heard>, _: &Receiver<Heard>) -> Result<bool, Problem> {
    Ok(true)
}

#[cfg(target_os = "macos")]
mod permission {
    use super::Heard;
    use block2::RcBlock;
    use objc2::runtime::Bool;
    use objc2::{class, msg_send};
    use objc2_foundation::NSString;
    use std::sync::mpsc::Sender;

    #[link(name = "AVFoundation", kind = "framework")]
    unsafe extern "C" {
        static AVMediaTypeAudio: &'static NSString;
    }

    /// AVAuthorizationStatus. The other two are restricted and denied.
    pub const NOT_ASKED: isize = 0;
    pub const ALLOWED: isize = 3;

    pub fn now() -> isize {
        // SAFETY: a class method that takes a media type and returns an NSInteger.
        unsafe { msg_send![class!(AVCaptureDevice), authorizationStatusForMediaType: AVMediaTypeAudio] }
    }

    pub fn ask(to: Sender<Heard>) {
        let answered = RcBlock::new(move |yes: Bool| {
            let _ = to.send(Heard::Allowed(yes.as_bool()));
        });
        // SAFETY: the block takes the one BOOL the method calls it with; AVFoundation keeps its own copy.
        unsafe { msg_send![class!(AVCaptureDevice), requestAccessForMediaType: AVMediaTypeAudio, completionHandler: &*answered] }
    }
}

/// Turns the microphone in use on. It is off again once the stream is dropped.
fn open_microphone(to: &Sender<Heard>) -> Result<(cpal::Stream, u32), Problem> {
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    use cpal::{ErrorKind, SampleFormat};

    let failed = |err: cpal::Error| {
        let said = err.to_string();
        // Windows' E_ACCESSDENIED, which cpal passes on only as its number.
        if err.kind() == ErrorKind::PermissionDenied || said.contains("-2147024891") || said.contains("0x80070005") {
            return denied();
        }
        match err.kind() {
            ErrorKind::DeviceNotAvailable => Problem::new("no-mic", "No microphone was found", "Connect one, then try again."),
            ErrorKind::DeviceBusy => Problem::new("mic", "Another app is using the microphone", "Close it, then try again."),
            _ => Problem::new("mic", "The microphone did not start", said),
        }
    };
    let device = cpal::default_host()
        .default_input_device()
        .ok_or_else(|| Problem::new("no-mic", "No microphone was found", "Connect one, then try again."))?;
    let offered = device.default_input_config().map_err(failed)?;
    let format = offered.sample_format();
    let config: cpal::StreamConfig = offered.into();
    let channels = usize::from(config.channels).max(1);

    macro_rules! open {
        ($sample:ty) => {{
            let sound = to.clone();
            let lost = to.clone();
            device.build_input_stream(
                config,
                move |data: &[$sample], _: &_| {
                    let _ = sound.send(Heard::Sound(mixed(data, channels)));
                },
                move |err: cpal::Error| {
                    // It goes on by itself after these.
                    if !matches!(err.kind(), ErrorKind::DeviceChanged | ErrorKind::Xrun | ErrorKind::RealtimeDenied) {
                        let _ = lost.send(Heard::Lost);
                    }
                },
                None,
            )
        }};
    }
    let stream = match format {
        SampleFormat::F32 => open!(f32),
        SampleFormat::F64 => open!(f64),
        SampleFormat::I8 => open!(i8),
        SampleFormat::I16 => open!(i16),
        SampleFormat::I24 => open!(cpal::I24),
        SampleFormat::I32 => open!(i32),
        SampleFormat::U8 => open!(u8),
        SampleFormat::U16 => open!(u16),
        SampleFormat::U32 => open!(u32),
        other => return Err(Problem::new("mic", "The microphone did not start", format!("Ruddy cannot read its sound ({other})."))),
    }
    .map_err(failed)?;
    stream.play().map_err(failed)?;
    Ok((stream, config.sample_rate))
}

/// The channels of each moment, as one.
fn mixed<T>(data: &[T], channels: usize) -> Vec<f32>
where
    T: cpal::Sample,
    f32: cpal::FromSample<T>,
{
    let one = |sample: &T| <f32 as cpal::FromSample<T>>::from_sample_(*sample);
    data.chunks_exact(channels).map(|frame| frame.iter().map(one).sum::<f32>() / channels as f32).collect()
}

/// What has been recorded so far, already at the rate the models listen at.
struct Take {
    resampler: Resampler,
    pcm: Vec<i16>,
    meter: Meter,
}

impl Take {
    fn new(rate: u32) -> Self {
        Self { resampler: Resampler::new(rate), pcm: Vec::new(), meter: Meter::new(rate) }
    }

    /// Adds what was just heard. How loud it was, when that is due.
    fn hear(&mut self, sound: &[f32]) -> Option<f64> {
        self.resampler.feed(sound, &mut self.pcm);
        self.meter.measure(sound)
    }

    /// Nothing in it but the quiet of a room, or less than anyone can say.
    fn is_silent(&self) -> bool {
        self.meter.loudest < Meter::SILENCE
    }

    fn finish(mut self) -> Vec<u8> {
        self.resampler.end(&mut self.pcm);
        wav(&self.pcm)
    }
}

/// How loud the microphone is, about 15 times a second, on the helper's scale.
struct Meter {
    every: usize,
    count: usize,
    sum: f64,
    /// The loudest stretch so far, in decibels.
    loudest: f64,
}

impl Meter {
    const SILENCE: f64 = -65.0;

    fn new(rate: u32) -> Self {
        Self { every: (rate as usize / 15).max(1), count: 0, sum: 0.0, loudest: f64::NEG_INFINITY }
    }

    fn measure(&mut self, sound: &[f32]) -> Option<f64> {
        let mut level = None;
        for sample in sound {
            self.sum += f64::from(*sample) * f64::from(*sample);
            self.count += 1;
            if self.count == self.every {
                let decibels = 20.0 * (self.sum / self.count as f64).sqrt().max(1e-7).log10();
                self.loudest = self.loudest.max(decibels);
                (self.sum, self.count) = (0.0, 0);
                level = Some((((decibels + 55.0) / 45.0).clamp(0.0, 1.0) * 100.0).round() / 100.0);
            }
        }
        level
    }
}

/// From the microphone's rate to `RATE`, as the sound comes in: a windowed sinc, which keeps what
/// is too high for the new rate from folding back into the voice.
struct Resampler {
    /// Each step out moves `step` / `parts` samples in.
    parts: usize,
    step: usize,
    /// One filter for each place between two samples a step can land on.
    filters: Vec<Vec<f32>>,
    /// The samples still in reach, and where in them the next step lands, in 1 / `parts`.
    window: Vec<f32>,
    at: usize,
}

impl Resampler {
    /// How many zero crossings of the sinc each side has.
    const REACH: f64 = 16.0;

    fn new(rate: u32) -> Self {
        let rate = rate.max(1);
        let shared = {
            let (mut a, mut b) = (rate, RATE);
            while b != 0 {
                (a, b) = (b, a % b);
            }
            a
        };
        let (step, parts) = ((rate / shared) as usize, (RATE / shared) as usize);
        // A little under half of the slower rate, so the filter has room to fall off.
        let cutoff = if rate == RATE { 1.0 } else { (f64::from(RATE) / f64::from(rate)).min(1.0) * 0.94 };
        let half = (Self::REACH / cutoff).ceil() as usize;
        let filters = (0..parts)
            .map(|part| {
                let offset = part as f64 / parts as f64;
                let taps: Vec<f64> = (0..2 * half)
                    .map(|tap| {
                        let x = tap as f64 - (half as f64 - 1.0) - offset;
                        let angle = std::f64::consts::PI * x * cutoff;
                        let sinc = if x == 0.0 { 1.0 } else { angle.sin() / angle };
                        sinc * (0.5 + 0.5 * (std::f64::consts::PI * x / half as f64).cos())
                    })
                    .collect();
                // Each filter lets a steady sound through as loud as it came.
                let sum: f64 = taps.iter().sum();
                taps.into_iter().map(|tap| (tap / sum) as f32).collect()
            })
            .collect();
        // Quiet before the first sample, so that the first step lands on it.
        Self { parts, step, filters, window: vec![0.0; half - 1], at: 0 }
    }

    fn feed(&mut self, sound: &[f32], out: &mut Vec<i16>) {
        self.window.extend_from_slice(sound);
        let taps = self.filters[0].len();
        while self.at / self.parts + taps <= self.window.len() {
            let from = self.at / self.parts;
            let filter = &self.filters[self.at % self.parts];
            let sample: f32 = self.window[from..from + taps].iter().zip(filter).map(|(sample, tap)| sample * tap).sum();
            out.push((sample.clamp(-1.0, 1.0) * f32::from(i16::MAX)).round() as i16);
            self.at += self.step;
        }
        let done = (self.at / self.parts).min(self.window.len());
        self.window.drain(..done);
        self.at -= done * self.parts;
    }

    /// The last samples, which wait for what comes after them.
    fn end(&mut self, out: &mut Vec<i16>) {
        let quiet = vec![0.0; self.filters[0].len() / 2];
        self.feed(&quiet, out);
    }
}

/// 16-bit mono sound at `RATE`, as a WAV file.
fn wav(pcm: &[i16]) -> Vec<u8> {
    let size = (pcm.len() * 2) as u32;
    let mut file = Vec::with_capacity(44 + pcm.len() * 2);
    file.extend_from_slice(b"RIFF");
    file.extend_from_slice(&(36 + size).to_le_bytes());
    file.extend_from_slice(b"WAVEfmt ");
    file.extend_from_slice(&16u32.to_le_bytes());
    file.extend_from_slice(&1u16.to_le_bytes()); // PCM
    file.extend_from_slice(&1u16.to_le_bytes()); // one channel
    file.extend_from_slice(&RATE.to_le_bytes());
    file.extend_from_slice(&(RATE * 2).to_le_bytes());
    file.extend_from_slice(&2u16.to_le_bytes());
    file.extend_from_slice(&16u16.to_le_bytes());
    file.extend_from_slice(b"data");
    file.extend_from_slice(&size.to_le_bytes());
    for sample in pcm {
        file.extend_from_slice(&sample.to_le_bytes());
    }
    file
}

#[cfg(test)]
mod recorder_tests {
    use super::*;

    #[test]
    fn a_session_told_to_stop_is_left_to_finish_by_the_next() {
        let dictation = Dictation::default();
        let listen = |id| {
            let (to, from) = mpsc::channel();
            *dictation.current.lock().unwrap() = Some(Session { id, work: Work::Recorder(to) });
            from
        };
        let first = listen(1);
        dictation.stop();
        assert!(matches!(first.try_recv(), Ok(Heard::Stop)));
        // Nothing is left for a new session to cancel.
        assert!(dictation.current.lock().unwrap().is_none());
        let second = listen(2);
        dictation.cancel();
        assert!(matches!(second.try_recv(), Ok(Heard::Cancel)));
        assert!(first.try_recv().is_err());
        assert_eq!(dictation.ended(2).map(|session| session.id), Some(2));
        // Esc while the words are on their way still drops them.
        dictation.cancel();
        assert!(matches!(first.try_recv(), Ok(Heard::Cancel)));
        assert_eq!(dictation.ended(1).map(|session| session.id), Some(1));
        assert!(dictation.ended(1).is_none());
    }

    fn tone(rate: u32, hertz: f64, seconds: f64, loud: f64) -> Vec<f32> {
        let count = (f64::from(rate) * seconds) as usize;
        (0..count).map(|i| ((i as f64 / f64::from(rate) * hertz * std::f64::consts::TAU).sin() * loud) as f32).collect()
    }

    fn resampled(rate: u32, sound: &[f32], chunk: usize) -> Vec<i16> {
        let mut resampler = Resampler::new(rate);
        let mut out = Vec::new();
        for part in sound.chunks(chunk) {
            resampler.feed(part, &mut out);
        }
        resampler.end(&mut out);
        out
    }

    /// Its loudness between 0 and 1, away from the ends.
    fn loudness(pcm: &[i16]) -> f64 {
        let middle = &pcm[pcm.len() / 10..pcm.len() * 9 / 10];
        (middle.iter().map(|s| (f64::from(*s) / 32767.0).powi(2)).sum::<f64>() / middle.len() as f64).sqrt()
    }

    #[test]
    fn every_microphones_rate_comes_out_as_long_and_as_loud() {
        for rate in [8_000, 11_025, 16_000, 22_050, 24_000, 44_100, 48_000, 96_000, 192_000] {
            let pcm = resampled(rate, &tone(rate, 440.0, 1.0, 0.5), 480);
            assert!((pcm.len() as i64 - 16_000).abs() <= 2, "{rate}: {}", pcm.len());
            assert!((loudness(&pcm) - 0.5 / 2f64.sqrt()).abs() < 0.005, "{rate}: {}", loudness(&pcm));
            // The same tone: it crosses zero twice for each of its 440 waves.
            let crossings = pcm.windows(2).filter(|pair| (pair[0] < 0) != (pair[1] < 0)).count();
            assert!((878..=882).contains(&crossings), "{rate}: {crossings}");
        }
    }

    #[test]
    fn sound_too_high_for_the_new_rate_does_not_fold_back() {
        for rate in [44_100, 48_000] {
            let pcm = resampled(rate, &tone(rate, 12_000.0, 0.5, 0.8), 512);
            assert!(loudness(&pcm) < 0.002, "{rate}: {}", loudness(&pcm));
        }
    }

    #[test]
    fn how_the_sound_is_cut_up_makes_no_difference() {
        let sound = tone(44_100, 700.0, 0.4, 0.7);
        let whole = resampled(44_100, &sound, sound.len());
        for chunk in [1, 7, 441, 4096] {
            assert_eq!(resampled(44_100, &sound, chunk), whole, "{chunk}");
        }
    }

    #[test]
    fn sound_already_at_the_rate_is_left_as_it_is() {
        let sound = tone(RATE, 1_000.0, 0.1, 0.9);
        let same: Vec<i16> = sound.iter().map(|s| (s * 32767.0).round() as i16).collect();
        assert_eq!(resampled(RATE, &sound, 160), same);
    }

    #[test]
    fn channels_are_mixed_and_every_kind_of_sample_is_read() {
        assert_eq!(mixed(&[1.0f32, 0.0, -0.5, -0.5], 2), [0.5, -0.5]);
        assert_eq!(mixed(&[i16::MIN, 0], 1), [-1.0, 0.0]);
        assert_eq!(mixed(&[128u8, 0], 1), [0.0, -1.0]);
        // Half a moment at the end is dropped, not read as another.
        assert_eq!(mixed(&[0.5f32, 0.5, 0.5], 2), [0.5]);
    }

    #[test]
    fn the_meter_speaks_about_fifteen_times_a_second() {
        let mut meter = Meter::new(48_000);
        let levels: Vec<f64> = tone(48_000, 300.0, 1.0, 0.1).chunks(480).filter_map(|part| meter.measure(part)).collect();
        assert_eq!(levels.len(), 15);
        // -23 dB on the helper's scale, where -55 is nothing and -10 is full.
        assert!(levels.iter().all(|level| (level - 0.71).abs() < 0.02), "{levels:?}");
    }

    #[test]
    fn silence_and_a_slip_of_the_finger_are_not_speech() {
        let mut take = Take::new(48_000);
        take.hear(&vec![0.0; 48_000]);
        assert!(take.is_silent());
        let mut short = Take::new(48_000);
        short.hear(&tone(48_000, 300.0, 0.02, 0.5));
        assert!(short.is_silent());
        take.hear(&tone(48_000, 300.0, 0.2, 0.01));
        assert!(!take.is_silent());
    }

    #[test]
    fn a_take_ends_as_a_wav_file() {
        let mut take = Take::new(48_000);
        take.hear(&tone(48_000, 440.0, 0.5, 0.5));
        let file = take.finish();
        let number = |at: usize| u32::from_le_bytes(file[at..at + 4].try_into().unwrap());
        let short = |at: usize| u16::from_le_bytes(file[at..at + 2].try_into().unwrap());
        assert_eq!((&file[0..4], &file[8..16], &file[36..40]), (&b"RIFF"[..], &b"WAVEfmt "[..], &b"data"[..]));
        assert_eq!(number(4) as usize, file.len() - 8);
        assert_eq!(number(40) as usize, file.len() - 44);
        // PCM, one channel, 16 kHz, 16 bits.
        assert_eq!((number(16), short(20), short(22), number(24), number(28), short(32), short(34)), (16, 1, 1, 16_000, 32_000, 2, 16));
        assert!((8_000 * 2 - 4..=8_000 * 2 + 4).contains(&(file.len() - 44)));
    }

    /// Only asks how things stand: nothing is recorded, and the user is not asked.
    #[cfg(target_os = "macos")]
    #[test]
    fn macos_says_whether_ruddy_may_listen() {
        assert!((0..=3).contains(&permission::now()));
    }

    /// Five minutes is under what the smallest provider takes in one request.
    #[test]
    fn the_longest_recording_fits_in_a_request() {
        let bytes = 44 + LIMIT.as_secs() * u64::from(RATE) * 2;
        assert!(bytes < 25_000_000 && bytes.div_ceil(3) * 4 < 20_000_000, "{bytes}");
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::{helper, helper_command, Locale};

    #[test]
    fn system_language_leaves_the_helper_locale_unset() {
        assert_eq!(helper_command("ruddy-dictate".into(), None).get_args().count(), 0);
    }

    #[test]
    fn english_dictation() {
        transcribe("en-US", "Samantha", "Ruddy listens to the microphone.", "microphone");
    }

    #[test]
    fn mandarin_dictation() {
        transcribe("zh-CN", "Tingting", "你好，请帮我检查一下这个项目的语音输入功能。", "语音输入");
    }

    #[test]
    fn bilingual_dictation_keeps_english_inside_mandarin() {
        transcribe("zh-CN+en-US", "Tingting", "请帮我检查一下API有没有问题", "检查一下 api 有没有问题");
    }

    /// Run the same command as the composer with synthetic audio instead of a live microphone.
    fn transcribe(id: &str, voice: &str, phrase: &str, expected: &str) {
        let locale: Locale = serde_json::from_value(serde_json::json!(id)).unwrap();
        let Some(bin) = helper() else {
            eprintln!("skipped: the dictation helper was not built");
            return;
        };
        let dir = std::env::temp_dir().join(format!("ruddy-dictate-{}", crate::model::new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let speech = dir.join("speech.aiff");
        let made = crate::sys::command("say").args(["-v", voice, "-o"]).arg(&speech).arg(phrase).status();
        if !made.is_ok_and(|s| s.success()) {
            let _ = std::fs::remove_dir_all(&dir);
            eprintln!("skipped: `say` voice {voice} is not available");
            return;
        }
        let out = helper_command(bin, Some(locale)).arg("--file").arg(&speech).output().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        let lines = String::from_utf8_lossy(&out.stdout);
        if lines.contains("\"code\":\"macos\"") || lines.contains("\"code\":\"locale\"") {
            eprintln!("skipped: {lines}");
            return;
        }
        let done: serde_json::Value = lines
            .lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .find(|event: &serde_json::Value| event["type"] == "done")
            .unwrap_or_else(|| panic!("no done line in {lines}"));
        let text = done["text"].as_str().unwrap().to_lowercase();
        assert!(text.contains(expected), "{text}");
    }
}
