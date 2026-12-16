//! Dictation. A small Swift helper (`dictate/main.swift`) listens to the
//! microphone and turns speech into text on this Mac; Ruddy starts it, tells it
//! when to stop, and passes what it hears to the window as `ruddy:dictation`
//! events. Each event carries the session it belongs to, so the window can
//! ignore a session it has already let go of.

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Stdio};
use std::sync::Mutex;
use std::thread;
use tauri::{AppHandle, Emitter, Manager, Runtime};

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
    child: Child,
    stdin: Option<ChildStdin>,
}

#[derive(Default)]
pub struct Dictation {
    current: Mutex<Option<Session>>,
    next_id: Mutex<u64>,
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

/// Starts listening and returns the session id. A session still running is cancelled first.
pub fn start<R: Runtime>(app: &AppHandle<R>, locale: Option<Locale>) -> Result<u64, String> {
    let bin = helper().ok_or("Dictation is not part of this build of Ruddy.")?;
    let state = app.state::<AppState>();
    let id = {
        let mut next = state.dictation.next_id.lock().unwrap();
        *next += 1;
        *next
    };
    let old = state.dictation.current.lock().unwrap().take();
    if let Some(mut old) = old {
        if let Some(mut stdin) = old.stdin.take() {
            let _ = writeln!(stdin, "cancel");
        }
        thread::spawn(move || {
            let _ = old.child.wait();
        });
    }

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
    *state.dictation.current.lock().unwrap() = Some(Session { id, child, stdin: Some(stdin) });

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
        let state = app.state::<AppState>();
        let mut current = state.dictation.current.lock().unwrap();
        if current.as_ref().is_some_and(|s| s.id == id) {
            if let Some(mut session) = current.take() {
                let _ = session.child.wait();
            }
        }
        drop(current);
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

fn tell<R: Runtime>(app: &AppHandle<R>, command: &str) -> bool {
    let state = app.state::<AppState>();
    let mut current = state.dictation.current.lock().unwrap();
    let Some(session) = current.as_mut() else { return false };
    let sent = session
        .stdin
        .as_mut()
        .is_some_and(|stdin| writeln!(stdin, "{command}").and_then(|()| stdin.flush()).is_ok());
    if !sent {
        let _ = session.child.kill();
    }
    sent
}

/// Stops listening and keeps the words. The helper answers with a `done` event.
pub fn stop<R: Runtime>(app: &AppHandle<R>) {
    tell(app, "stop");
}

/// Stops listening and throws the words away.
pub fn cancel<R: Runtime>(app: &AppHandle<R>) {
    if tell(app, "cancel") {
        // Closing its input as well makes sure the helper goes even if it missed the line.
        let state = app.state::<AppState>();
        if let Some(session) = state.dictation.current.lock().unwrap().as_mut() {
            session.stdin = None;
        }
    }
}

/// The microphone must not stay on after the window has gone.
pub fn stop_all<R: Runtime>(app: &AppHandle<R>) {
    let state = app.state::<AppState>();
    if let Some(mut session) = state.dictation.current.lock().unwrap().take() {
        let _ = session.child.kill();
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
