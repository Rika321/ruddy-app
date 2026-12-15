//! A question on the side, asked in a copy of the conversation.
//!
//! Pi has no side question of its own. So a process of its own, apart from the thread's run
//! (which may be at work), opens the thread's session, has Pi copy it whole with its own
//! `clone`, and asks there. That process is given Pi's reading tools alone, so the copy can
//! look but not change anything. Pi's file of the copy is deleted afterwards: the one Pi said
//! the copy is kept in, and only if it is not the thread's own.

use super::{launch_in, Route, READS};
use crate::side::Process;
use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Instant;

const NAME: &str = "Pi";

/// Asks `question` in a copy of `session`, on the thread's model, and returns the answer. The
/// copy is deleted afterwards, answered or not.
pub fn ask(cwd: &str, session: &str, model: Option<&str>, question: &str) -> Result<String, String> {
    let deadline = Instant::now() + crate::side::PATIENCE;
    let launch = launch_in(cwd)?;
    let mut command = launch.command(Path::new(cwd));
    command.arg("--session").arg(session).arg("--tools").arg(READS);
    let mut process = Process::start(command, NAME)?;
    let mut copy = None;
    let (out, said) = process.talk();
    let answer = converse(out, said, deadline, session, model, question, &mut copy);
    process.end();
    if let Some(file) = copy {
        let _ = std::fs::remove_file(file);
    }
    answer
}

/// The talk with Pi. `copy` is set to Pi's file of the copy as soon as there is one, so it is
/// deleted whatever happens after.
pub(super) fn converse(
    out: &mut dyn Write,
    said: &mpsc::Receiver<Value>,
    deadline: Instant,
    session: &str,
    model: Option<&str>,
    question: &str,
    copy: &mut Option<PathBuf>,
) -> Result<String, String> {
    let mut talk = Talk { out, said, deadline, next: 1, words: None };
    let before = talk.ask(json!({ "type": "get_state" }))?;
    let parents = before["sessionFile"].as_str().unwrap_or_default().to_string();
    let cloned = talk.ask(json!({ "type": "clone" }))?;
    if cloned["cancelled"] == true {
        return Err("Pi did not copy the conversation: one of its extensions held it back.".into());
    }
    let now = talk.ask(json!({ "type": "get_state" }))?;
    let side = now["sessionId"].as_str().unwrap_or_default();
    let file = now["sessionFile"].as_str().unwrap_or_default();
    // Only a file that is Pi's copy, and not the thread's own, is ever deleted.
    if side.is_empty() || side == session || file.is_empty() || file == parents || !file.contains(side) {
        return Err("Pi could not copy the conversation.".into());
    }
    *copy = Some(PathBuf::from(file));
    if let Some(route) = model.and_then(Route::picked) {
        talk.ask(json!({ "type": "set_model", "provider": route.provider, "modelId": route.model }))?;
    }
    talk.ask(json!({ "type": "prompt", "message": crate::side::prompt(question) }))?;
    talk.settled()
}

/// Ruddy's end of the talk with Pi: a command at a time.
struct Talk<'a> {
    out: &'a mut dyn Write,
    said: &'a mpsc::Receiver<Value>,
    deadline: Instant,
    next: u64,
    /// The last thing the agent said in full.
    words: Option<String>,
}

impl Talk<'_> {
    fn next_message(&mut self) -> Result<Value, String> {
        let left = self.deadline.saturating_duration_since(Instant::now());
        let message = self.said.recv_timeout(left).map_err(|_| "Pi did not answer.".to_string())?;
        if message["type"] == "message_end" && message["message"]["role"] == "assistant" {
            let text: String = message["message"]["content"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|part| part["type"] == "text")
                .filter_map(|part| part["text"].as_str())
                .collect();
            if !text.trim().is_empty() {
                self.words = Some(text.trim().to_string());
            }
        }
        Ok(message)
    }

    fn ask(&mut self, mut command: Value) -> Result<Value, String> {
        let id = format!("s{}", self.next);
        self.next += 1;
        command["id"] = json!(id);
        writeln!(self.out, "{command}").and_then(|()| self.out.flush()).map_err(|err| format!("Could not reach Pi: {err}"))?;
        loop {
            let message = self.next_message()?;
            if message["type"] == "response" && message["id"] == id.as_str() {
                return if message["success"] == true {
                    Ok(message["data"].clone())
                } else {
                    Err(message["error"].as_str().unwrap_or("Pi reported an error.").to_string())
                };
            }
        }
    }

    /// Waits for the turn to be over, and says what the agent said last.
    fn settled(&mut self) -> Result<String, String> {
        loop {
            let message = self.next_message()?;
            if message["type"] == "agent_settled" {
                return self.words.take().ok_or_else(|| "Pi had no answer.".to_string());
            }
        }
    }
}
