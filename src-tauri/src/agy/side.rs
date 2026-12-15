//! A question on the side, asked in a copy of the conversation.
//!
//! Over ACP, Antigravity has no side question of its own: `/btw` there is taken as words that
//! stay in the conversation. So the question goes to a copy. A process of its own, apart from
//! any run of the thread, makes one with `session/fork` (which works while a turn runs in the
//! other), puts it on the thread's model, thinking at Low, and in the mode that asks before every change and
//! command, asks, and closes it. Every step the copy asks to take is refused. The copy is then
//! deleted with `agy conversations clean --yes <id>`: only a copy Ruddy made, by the whole id
//! Antigravity gave it. Without an id that command matches every conversation, and a part of
//! one matches any that starts so.

use super::{ask_agy, bin_in, hello, plain};
use crate::agents;
use crate::side::{Acp, Process};
use serde_json::{json, Value};
use std::io::Write;
use std::path::Path;
use std::process::Command;
use std::sync::mpsc;
use std::time::Instant;

/// The mode the copy works in: it asks before every change and command, and each is refused.
const MODE: &str = "default";
/// How hard the copy thinks: a question on the side wants a quick answer. A model that takes
/// no level answers at its own.
const LEVEL: &str = "low";
const NAME: &str = "Antigravity";

/// The copies made in tests, so a test can see that each went.
#[cfg(test)]
pub(super) static MADE: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// Asks `question` in a copy of `session`, on the thread's model, and returns the answer. The
/// copy is deleted afterwards, answered or not.
pub fn ask(cwd: &str, session: &str, model: Option<&str>, question: &str) -> Result<String, String> {
    let bin = bin_in(cwd)?;
    let mut command = Command::new(&bin);
    command.arg("acp").current_dir(cwd).env("PATH", agents::child_path());
    let mut process = Process::start(command, NAME)?;
    let mut copy = None;
    let deadline = Instant::now() + crate::side::PATIENCE;
    let (out, said) = process.talk();
    let answer = converse(out, said, deadline, &Asking { cwd, session, model, question }, &mut copy);
    process.end();
    if let Some(copy) = copy {
        forget(&bin, &copy);
    }
    answer
}

/// What is asked, and of which conversation.
pub(super) struct Asking<'a> {
    pub cwd: &'a str,
    pub session: &'a str,
    pub model: Option<&'a str>,
    pub question: &'a str,
}

/// The talk with Antigravity. `copy` is set as soon as the copy exists, so it is deleted
/// whatever happens after.
pub(super) fn converse(
    out: &mut dyn Write,
    said: &mpsc::Receiver<Value>,
    deadline: Instant,
    asking: &Asking,
    copy: &mut Option<String>,
) -> Result<String, String> {
    let mut talk = Acp::new(out, said, deadline, NAME);
    talk.ask("initialize", hello())?;
    let forked = talk.ask("session/fork", json!({ "sessionId": asking.session, "cwd": asking.cwd, "mcpServers": [] }))?;
    let side = forked["sessionId"].as_str().filter(|id| whole_id(id)).ok_or("Antigravity could not copy the conversation.")?.to_string();
    *copy = Some(side.clone());
    talk.hear(&side);
    // A copy comes back on the account's usual model and mode, not the thread's.
    let set = |option: &str, value: &str| json!({ "sessionId": side, "configId": option, "value": value });
    if let Some(model) = asking.model.filter(|model| plain(model)) {
        talk.ask("session/set_config_option", set("model", model))?;
    }
    let _ = talk.ask("session/set_config_option", set("thought_level", LEVEL));
    talk.ask("session/set_config_option", set("mode", MODE))?;
    talk.answer(asking.question)
}

/// Whether `id` is a whole conversation id as Antigravity gives them: 36 characters of hex
/// digits and dashes, in the usual places.
pub(super) fn whole_id(id: &str) -> bool {
    let parts: Vec<&str> = id.split('-').collect();
    parts.len() == 5 && parts.iter().zip([8, 4, 4, 4, 12]).all(|(part, len)| part.len() == len && part.chars().all(|c| c.is_ascii_hexdigit()))
}

/// Deletes a copy Ruddy made. A copy that could not be deleted stays among the user's
/// conversations, as any fork would.
fn forget(bin: &Path, copy: &str) {
    if !whole_id(copy) {
        return;
    }
    #[cfg(test)]
    MADE.lock().unwrap().push(copy.to_string());
    let _ = ask_agy(bin, &["conversations", "clean", "--yes", copy]);
}
