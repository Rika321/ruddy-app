//! A question on the side, asked in a copy of the conversation.
//!
//! Over ACP, Grok has no side question of its own, so the question goes to a copy. A process of
//! its own, apart from any run of the thread, makes one with `_x.ai/session/fork` (which works
//! while a turn runs in the other), opens it with no servers, puts it on the thread's model,
//! thinking at Low, and in the mode that only answers, asks, and closes it. In that mode Grok
//! itself turns down every change and every command, and every step the copy asks to take is
//! refused. It is started without its tools too, though Grok 2.0.31 goes by that only in print
//! mode: over ACP it offers the model the same ones all the same. The copy is then deleted with `grok sessions delete <id>`:
//! only a copy Ruddy made, by the whole id Grok gave it. A copy belongs to the process that made
//! it until that is gone, and Grok does not delete one in use, so the process ends first.

use super::{ask_grok, bin_in, hello, plain, State, NAME, USUAL_MODE};
use crate::agents;
use crate::side::{Acp, Process};
use serde_json::{json, Value};
use std::io::Write;
use std::path::Path;
use std::sync::mpsc;
use std::time::Instant;

/// How hard the copy thinks: a question on the side wants a quick answer. A model that takes
/// no level answers at its own.
const LEVEL: &str = "low";

/// The mode a session only answers in. It reads, and changes nothing.
const ASK_MODE: &str = "ask";

/// How the copy's process is started: no memory of other sessions, and none of Grok's tools for
/// reading, changing, running, searching, the web, helpers, pictures or work left for later. Grok
/// has two names for many, by the model it is on.
pub(super) const STARTS: [&str; 7] = ["--no-memory", "--disable-web-search", "--disallowed-tools", NO_TOOLS, "agent", "--no-leader", "stdio"];
const NO_TOOLS: &str = "read_file,write,search_replace,delete,run_terminal_cmd,grep,list_dir,web_search,web_fetch,task,Agent,image_gen,monitor,workflow,lsp,\
Read,Write,StrReplace,EditNotebook,Delete,Shell,Await,Execute,Grep,Glob,WebSearch,Fetch,XSearch,Task,GenerateImage,GenerateVideo,CreateGoal,SwitchMode,SendFeedback";

/// Asks `question` in a copy of `session`, on the thread's model, and returns the answer. The
/// copy is deleted afterwards, answered or not.
pub fn ask(cwd: &str, session: &str, model: Option<&str>, question: &str) -> Result<String, String> {
    let bin = bin_in(cwd)?;
    let mut command = crate::sys::command(&bin);
    command.args(STARTS).current_dir(cwd).env("PATH", agents::child_path());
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

/// What is asked, and of which session.
pub(super) struct Asking<'a> {
    pub cwd: &'a str,
    pub session: &'a str,
    pub model: Option<&'a str>,
    pub question: &'a str,
}

/// The talk with Grok. `copy` is set as soon as the copy exists, so it is deleted whatever
/// happens after.
pub(super) fn converse(out: &mut dyn Write, said: &mpsc::Receiver<Value>, deadline: Instant, asking: &Asking, copy: &mut Option<String>) -> Result<String, String> {
    let mut talk = Acp::new(out, said, deadline, NAME);
    let greeting = talk.ask("initialize", hello())?;
    if super::wants_key(&greeting) {
        talk.ask("authenticate", json!({ "methodId": super::KEY_METHOD }))?;
    }
    let forked = talk.ask("_x.ai/session/fork", json!({ "sourceSessionId": asking.session, "sourceCwd": asking.cwd, "newCwd": asking.cwd }))?;
    let side = forked["newSessionId"].as_str().filter(|id| whole_id(id)).ok_or("Grok Build could not copy the conversation.")?.to_string();
    *copy = Some(side.clone());
    let opened = talk.ask("session/resume", json!({ "sessionId": side, "cwd": asking.cwd, "mcpServers": [] }))?;
    // Words of the conversation that come as it is opened are not the answer.
    talk.hear(&side);
    let set = |option: &str, value: &str| json!({ "sessionId": side, "configId": option, "value": value });
    let mut state = State::default();
    state.read(&opened["configOptions"]);
    if let Some(model) = asking.model.filter(|model| plain(model) && state.model.as_deref() != Some(*model)) {
        let now = talk.ask("session/set_config_option", set("model", model))?;
        state.read(&now["configOptions"]);
    }
    if state.levels.iter().any(|level| level == LEVEL) {
        let _ = talk.ask("session/set_config_option", set("reasoning_effort", LEVEL));
    }
    let mode = |mode: &str| json!({ "sessionId": side, "modeId": mode });
    let offered = opened["modes"]["availableModes"].as_array();
    let only_answers = offered.is_none_or(|modes| modes.iter().any(|mode| mode["id"] == ASK_MODE)) && talk.ask("session/set_mode", mode(ASK_MODE)).is_ok();
    // A Grok without that mode asks before every step, and is refused each.
    if !only_answers && opened["modes"]["currentModeId"].as_str().is_some_and(|mode| mode != USUAL_MODE) {
        talk.ask("session/set_mode", mode(USUAL_MODE))?;
    }
    talk.answer(asking.question)
}

/// Whether `id` is a whole session id as Grok gives them: 36 characters of hex digits and
/// dashes, in the usual places.
pub(super) fn whole_id(id: &str) -> bool {
    let parts: Vec<&str> = id.split('-').collect();
    parts.len() == 5 && parts.iter().zip([8, 4, 4, 4, 12]).all(|(part, len)| part.len() == len && part.chars().all(|c| c.is_ascii_hexdigit()))
}

/// Deletes a copy Ruddy made. A copy that could not be deleted stays among the user's sessions,
/// as any fork would.
pub(super) fn forget(bin: &Path, copy: &str) {
    if whole_id(copy) {
        let _ = ask_grok(bin, &["sessions", "delete", copy], None);
    }
}
