//! `/btw`: a question on the side. The agent answers from what the thread already
//! knows, while its work goes on, and neither the question nor the answer joins the
//! thread: not Ruddy's, and not the agent's own record of it.
//!
//! Claude Code has a request for it (`side_question`), which a running process
//! answers between its steps and an idle thread answers from a process started
//! just for the question. Codex answers in a copy of the thread that it does not
//! keep (`thread/fork` with `ephemeral`). The other agents have no way of their own
//! that Ruddy can reach, so Ruddy makes the copy: in a process apart from the
//! thread's run, which may be at work, it copies the conversation, asks there with
//! every step refused or taken away, and deletes the copy (`agy/side.rs`,
//! `grok/side.rs`, `dsh/side.rs`, `pi/side.rs`).
//!
//! Each thread keeps its side chat (candidate A of the side chat mocks): the questions
//! and answers stay when you go to another thread, and are still there after Ruddy
//! quits, in `side.json` beside the attachments. An answer that lands while you are
//! elsewhere is kept and the window is told (`ruddy:side`). A follow-up carries the
//! chat's earlier exchanges, so the agent knows what "it" was.

use crate::model::{new_id, now_ms};
use crate::{codex, runner, AppState};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{mpsc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, Runtime, State};

/// How long an answer is waited for.
pub const PATIENCE: Duration = Duration::from_secs(120);
/// How many exchanges a thread's side chat keeps; older ones go.
const KEPT: usize = 50;
/// How many earlier exchanges go with a follow-up. Claude Code replays as many of its own.
const RECALLED: usize = 20;
/// What a question left unanswered when Ruddy went says.
const CUT_OFF: &str = "Not answered: Ruddy was closed.";

/// One question on the side and what came of it. Neither an answer nor an error: still being answered.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Exchange {
    pub id: String,
    pub question: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub asked_at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answered_at: Option<u64>,
}

impl Exchange {
    fn pending(&self) -> bool {
        self.answer.is_none() && self.error.is_none()
    }
}

/// A thread's side chat, as the window is given it.
#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SideChat {
    pub thread_id: String,
    pub exchanges: Vec<Exchange>,
}

/// Every thread's side chat, and the file they are kept in.
pub struct Chats {
    file: PathBuf,
    chats: Mutex<BTreeMap<String, Vec<Exchange>>>,
}

impl Chats {
    /// Reads the side chats. A question that was still being answered when Ruddy went never will be.
    pub fn load(file: PathBuf) -> Self {
        let mut chats: BTreeMap<String, Vec<Exchange>> =
            fs::read(&file).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default();
        for exchange in chats.values_mut().flatten().filter(|exchange| exchange.pending()) {
            exchange.error = Some(CUT_OFF.into());
        }
        Chats { file, chats: Mutex::new(chats) }
    }

    fn save(&self, chats: &BTreeMap<String, Vec<Exchange>>) {
        if let Ok(bytes) = serde_json::to_vec(chats) {
            let _ = write(&self.file, &bytes);
        }
    }

    /// Adds a question to a thread's chat. Returns its id, the earlier exchanges that were answered
    /// (the newest few, oldest first) and the chat as it is now.
    pub fn ask(&self, thread_id: &str, question: &str) -> (String, Vec<(String, String)>, SideChat) {
        let mut chats = self.chats.lock().unwrap();
        let chat = chats.entry(thread_id.to_string()).or_default();
        let earlier: Vec<(String, String)> = chat
            .iter()
            .filter_map(|exchange| exchange.answer.clone().map(|answer| (exchange.question.clone(), answer)))
            .collect();
        let earlier = earlier[earlier.len().saturating_sub(RECALLED)..].to_vec();
        let id = new_id();
        chat.push(Exchange {
            id: id.clone(),
            question: question.to_string(),
            answer: None,
            error: None,
            asked_at: now_ms(),
            answered_at: None,
        });
        let over = chat.len().saturating_sub(KEPT);
        chat.drain(..over);
        let now = SideChat { thread_id: thread_id.to_string(), exchanges: chat.clone() };
        self.save(&chats);
        (id, earlier, now)
    }

    /// Puts what came of a question in its chat. `None` once the chat was cleared meanwhile.
    pub fn settle(&self, thread_id: &str, id: &str, said: Result<String, String>) -> Option<SideChat> {
        let mut chats = self.chats.lock().unwrap();
        let chat = chats.get_mut(thread_id)?;
        let exchange = chat.iter_mut().find(|exchange| exchange.id == id)?;
        match said {
            Ok(answer) => exchange.answer = Some(answer),
            Err(error) => exchange.error = Some(error),
        }
        exchange.answered_at = Some(now_ms());
        let now = SideChat { thread_id: thread_id.to_string(), exchanges: chat.clone() };
        self.save(&chats);
        Some(now)
    }

    /// Every side chat of a thread that is still there. Those of threads that went are let go.
    pub fn all(&self, alive: impl Fn(&str) -> bool) -> Vec<SideChat> {
        let mut chats = self.chats.lock().unwrap();
        let before = chats.len();
        chats.retain(|thread_id, chat| !chat.is_empty() && alive(thread_id));
        if chats.len() != before {
            self.save(&chats);
        }
        chats.iter().map(|(thread_id, chat)| SideChat { thread_id: thread_id.clone(), exchanges: chat.clone() }).collect()
    }

    /// Lets a thread's side chat go. An answer still on its way is not kept.
    pub fn clear(&self, thread_id: &str) {
        let mut chats = self.chats.lock().unwrap();
        if chats.remove(thread_id).is_some() {
            self.save(&chats);
        }
    }
}

/// Writes a file whole or not at all.
fn write(file: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = file.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = file.with_extension("tmp");
    fs::write(&tmp, bytes)?;
    fs::rename(tmp, file)
}

/// The side chats, read from disk the first time they are wanted.
fn chats<R: Runtime>(app: &AppHandle<R>) -> State<'_, Chats> {
    if app.try_state::<Chats>().is_none() {
        let file = app.state::<AppState>().attachments.with_file_name("side.json");
        app.manage(Chats::load(file));
    }
    app.state::<Chats>()
}

/// What the agent is told with the question, where the agent has no request of its own for one.
pub fn prompt(question: &str) -> String {
    format!(
        "A side question, apart from the work. Answer it briefly from what you already know of this conversation. \
         Run no command, change no file, use no tool, and do not carry on with the work.\n\n{question}"
    )
}

/// A follow-up, with the side chat's earlier questions and answers before it, for an agent that
/// has no place of its own for them.
fn with_earlier(question: &str, earlier: &[(String, String)]) -> String {
    if earlier.is_empty() {
        return question.to_string();
    }
    let said: Vec<String> = earlier.iter().map(|(asked, answer)| format!("Q: {asked}\nA: {answer}")).collect();
    format!("Earlier side questions and your answers:\n\n{}\n\nThe question now:\n\n{question}", said.join("\n\n"))
}

/// A process started for one question on the side, with pipes to talk through. Its words
/// come a message at a time; anything it prints that is not JSON is passed over.
pub struct Process {
    child: Child,
    stdin: Option<ChildStdin>,
    said: mpsc::Receiver<Value>,
}

/// How long a process started for a question may take to go once Ruddy has closed its end.
const GOES_WITHIN: Duration = Duration::from_secs(4);

impl Process {
    pub fn start(mut command: Command, name: &str) -> Result<Self, String> {
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        let mut child = command.spawn().map_err(|err| format!("Could not start {name}: {err}"))?;
        crate::strays::started(&child, command.get_program());
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            let _ = child.kill();
            let _ = child.wait();
            crate::strays::ended(child.id());
            return Err(format!("Could not connect to {name}."));
        };
        let (found, said) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                if let Ok(message) = serde_json::from_str::<Value>(&line) {
                    if found.send(message).is_err() {
                        break;
                    }
                }
            }
        });
        Ok(Process { child, stdin: Some(stdin), said })
    }

    /// Where Ruddy's lines go, and where the process's come from.
    pub fn talk(&mut self) -> (&mut dyn Write, &mpsc::Receiver<Value>) {
        // Only `end`, which takes the process, closes the input.
        (self.stdin.as_mut().expect("the input is open until the process ends"), &self.said)
    }

    /// Closes Ruddy's end, which ends the process, and waits for it a moment.
    pub fn end(mut self) {
        self.stdin = None;
        let patience = Instant::now() + GOES_WITHIN;
        while Instant::now() < patience && matches!(self.child.try_wait(), Ok(None)) {
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
        crate::strays::ended(self.child.id());
    }
}

/// Ruddy's end of a talk over ACP with a copy of a conversation, a request at a time. What the
/// agent says meanwhile is heard: the copy's words are kept, and a step it asks to take is
/// refused. Anything else it asks of Ruddy, Ruddy does not do.
pub struct Acp<'a> {
    out: &'a mut dyn Write,
    said: &'a mpsc::Receiver<Value>,
    deadline: Instant,
    next: u64,
    name: &'static str,
    /// The session whose words are kept.
    copy: Option<String>,
    words: String,
}

impl<'a> Acp<'a> {
    pub fn new(out: &'a mut dyn Write, said: &'a mpsc::Receiver<Value>, deadline: Instant, name: &'static str) -> Self {
        Acp { out, said, deadline, next: 1, name, copy: None, words: String::new() }
    }

    fn send(&mut self, message: &Value) -> Result<(), String> {
        let name = self.name;
        writeln!(self.out, "{message}").and_then(|()| self.out.flush()).map_err(|err| format!("Could not reach {name}: {err}"))
    }

    /// Asks, and waits for the answer.
    pub fn ask(&mut self, method: &str, params: Value) -> Result<Value, String> {
        let id = self.next;
        self.next += 1;
        self.send(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))?;
        loop {
            let left = self.deadline.saturating_duration_since(Instant::now());
            let name = self.name;
            let message = self.said.recv_timeout(left).map_err(|_| format!("{name} did not answer."))?;
            match message["method"].as_str() {
                None if message["id"].as_u64() == Some(id) => {
                    return match message.get("error").filter(|error| !error.is_null()) {
                        Some(error) => Err(error["message"].as_str().map_or_else(|| format!("{name} refused."), str::to_string)),
                        None => Ok(message["result"].clone()),
                    };
                }
                Some("session/update") => self.heard(&message["params"]),
                Some("session/request_permission") => {
                    let options = message["params"]["options"].as_array().cloned().unwrap_or_default();
                    let refusal = ["reject_once", "reject_always"]
                        .iter()
                        .find_map(|kind| options.iter().find(|option| option["kind"] == *kind))
                        .and_then(|option| option["optionId"].as_str());
                    let outcome = match refusal {
                        Some(option) => json!({ "outcome": "selected", "optionId": option }),
                        None => json!({ "outcome": "cancelled" }),
                    };
                    self.send(&json!({ "jsonrpc": "2.0", "id": message["id"], "result": { "outcome": outcome } }))?;
                }
                Some(_) if !message["id"].is_null() => {
                    self.send(&json!({ "jsonrpc": "2.0", "id": message["id"], "error": { "code": -32601, "message": "Ruddy does not do that here." } }))?;
                }
                _ => {}
            }
        }
    }

    /// From here on, what `session` says is the answer.
    pub fn hear(&mut self, session: &str) {
        self.copy = Some(session.to_string());
    }

    fn heard(&mut self, params: &Value) {
        if self.copy.as_deref().is_none_or(|copy| params["sessionId"] != copy) {
            return;
        }
        let update = &params["update"];
        if update["sessionUpdate"] == "agent_message_chunk" && update["content"]["type"] == "text" {
            self.words.push_str(update["content"]["text"].as_str().unwrap_or_default());
        }
    }

    /// Asks the copy the question, told as `prompt` tells it, and closes the copy. Its words are the answer.
    pub fn answer(&mut self, question: &str) -> Result<String, String> {
        let session = self.copy.clone().unwrap_or_default();
        let asked = json!({ "sessionId": session, "prompt": [{ "type": "text", "text": prompt(question) }] });
        let ended = self.ask("session/prompt", asked)?;
        let _ = self.ask("session/close", json!({ "sessionId": session }));
        let words = self.words.trim().to_string();
        let name = self.name;
        match ended["stopReason"].as_str() {
            _ if !words.is_empty() => Ok(words),
            Some("refusal") => Err(format!("{name} would not answer that.")),
            _ => Err(format!("{name} had no answer.")),
        }
    }
}

/// The thread a question is for, its folder and the agent's session, or why it cannot be asked.
fn target<R: Runtime>(app: &AppHandle<R>, thread_id: &str) -> Result<(crate::model::Thread, String, String), String> {
    let state = app.state::<AppState>();
    let store = state.store.lock().unwrap();
    let thread = store.data.threads.iter().find(|t| t.id == thread_id).cloned().ok_or("That thread is no longer there.")?;
    if !matches!(thread.agent.as_str(), "claude" | "codex" | "agy" | "grok" | "dsh" | "pi") {
        return Err("This agent cannot answer on the side yet.".into());
    }
    let cwd = store.data.projects.iter().find(|p| p.id == thread.project_id).map(|p| p.path.clone()).ok_or("That project is no longer in Ruddy.")?;
    let session = thread.session_id.clone().ok_or("This thread has nothing to ask about yet.")?;
    Ok((thread, cwd, session))
}

/// Asks the thread's agent, with the side chat's earlier exchanges, and waits for the answer.
fn answer<R: Runtime>(app: &AppHandle<R>, thread_id: &str, question: &str, earlier: &[(String, String)]) -> Result<String, String> {
    let (thread, cwd, session) = target(app, thread_id)?;
    match thread.agent.as_str() {
        "claude" => runner::side(app, &thread.id, &cwd, &session, thread.model.as_deref(), question, earlier),
        "codex" => codex::side(&thread.id, &cwd, &session, &with_earlier(question, earlier)),
        "agy" => crate::agy::side::ask(&cwd, &session, thread.model.as_deref(), &with_earlier(question, earlier)),
        "grok" => crate::grok::side::ask(&cwd, &session, thread.model.as_deref(), &with_earlier(question, earlier)),
        "dsh" => crate::dsh::side::ask(&cwd, &session, thread.model.as_deref(), &with_earlier(question, earlier)),
        "pi" => crate::pi::side::ask(&cwd, &session, thread.model.as_deref(), &with_earlier(question, earlier)),
        _ => Err("This agent cannot answer on the side yet.".into()),
    }
}

/// Asks one question on the side, apart from any side chat, and waits for the answer.
#[cfg(test)]
pub fn side_question<R: Runtime>(app: AppHandle<R>, thread_id: String, question: String) -> Result<String, String> {
    let question = question.trim();
    if question.is_empty() {
        return Err("There is nothing to ask.".into());
    }
    answer(&app, &thread_id, question, &[])
}

/// Every thread's side chat, for the window as it starts.
#[tauri::command]
pub fn side_chats<R: Runtime>(app: AppHandle<R>) -> Vec<SideChat> {
    let alive: Vec<String> = app.state::<AppState>().store.lock().unwrap().data.threads.iter().map(|t| t.id.clone()).collect();
    chats(&app).all(|thread_id| alive.iter().any(|id| id == thread_id))
}

/// Asks a question in a thread's side chat. Returns the chat with the question in it at once; the
/// answer comes later, as `ruddy:side`, wherever the window is by then.
#[tauri::command]
pub fn side_ask<R: Runtime>(app: AppHandle<R>, thread_id: String, question: String) -> Result<SideChat, String> {
    ask_by(app, thread_id, question, answer)
}

/// The same, answered by `answer`. The question is something going on in the thread: an archived
/// one comes back for it.
fn ask_by<R: Runtime>(
    app: AppHandle<R>,
    thread_id: String,
    question: String,
    answer: impl FnOnce(&AppHandle<R>, &str, &str, &[(String, String)]) -> Result<String, String> + Send + 'static,
) -> Result<SideChat, String> {
    let question = question.trim().to_string();
    if question.is_empty() {
        return Err("There is nothing to ask.".into());
    }
    target(&app, &thread_id)?;
    crate::threads::unarchive(&app, &thread_id);
    crate::update_thread(&app, &thread_id, true, |thread| thread.last_active_at = now_ms());
    let (id, earlier, now) = chats(&app).ask(&thread_id, &question);
    let _ = app.emit("ruddy:side", &now);
    std::thread::spawn(move || {
        let said = answer(&app, &thread_id, &question, &earlier);
        if let Some(now) = chats(&app).settle(&thread_id, &id, said) {
            let _ = app.emit("ruddy:side", &now);
        }
    });
    Ok(now)
}

/// Lets a thread's side chat go.
#[tauri::command]
pub fn side_clear<R: Runtime>(app: AppHandle<R>, thread_id: String) {
    chats(&app).clear(&thread_id);
    let _ = app.emit("ruddy:side", &SideChat { thread_id, exchanges: Vec::new() });
}

/// A thread was deleted: its side chat goes with it. Nothing is read or written when no side
/// chat was ever kept, so no empty `side.json` is made for it.
pub fn forget<R: Runtime>(app: &AppHandle<R>, thread_id: &str) {
    let loaded = app.try_state::<Chats>().is_some();
    let on_disk = app.state::<AppState>().attachments.with_file_name("side.json").exists();
    if loaded || on_disk {
        chats(app).clear(thread_id);
    }
    let _ = app.emit("ruddy:side", &SideChat { thread_id: thread_id.to_string(), exchanges: Vec::new() });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn book() -> (Chats, PathBuf) {
        let dir = std::env::temp_dir().join(format!("ruddy-side-{}", new_id()));
        let file = dir.join("side.json");
        (Chats::load(file.clone()), dir)
    }

    #[test]
    fn a_follow_up_carries_the_answered_exchanges_before_it() {
        let (chats, dir) = book();
        let (first, earlier, now) = chats.ask("t1", "Which file?");
        assert!(earlier.is_empty());
        assert_eq!(now.exchanges.len(), 1);
        assert!(now.exchanges[0].pending());
        chats.settle("t1", &first, Ok("main.rs".into())).unwrap();
        let (second, earlier, _) = chats.ask("t1", "Why that one?");
        assert_eq!(earlier, vec![("Which file?".to_string(), "main.rs".to_string())]);
        // A question that failed is not recalled, and another thread's chat is its own.
        chats.settle("t1", &second, Err("Claude Code did not answer.".into())).unwrap();
        let (_, earlier, _) = chats.ask("t1", "Again?");
        assert_eq!(earlier.len(), 1);
        let (_, other, _) = chats.ask("t2", "Elsewhere?");
        assert!(other.is_empty());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn side_chats_outlast_ruddy_and_an_unanswered_question_is_cut_off() {
        let (chats, dir) = book();
        let (asked, _, _) = chats.ask("t1", "Which file?");
        chats.settle("t1", &asked, Ok("main.rs".into())).unwrap();
        chats.ask("t1", "Still waiting?");
        chats.ask("gone", "Of a thread that went?");
        let again = Chats::load(dir.join("side.json"));
        let all = again.all(|thread_id| thread_id == "t1");
        assert_eq!(all.len(), 1, "the chat of a thread that went is let go");
        let kept = &all[0].exchanges;
        assert_eq!(kept[0].answer.as_deref(), Some("main.rs"));
        assert_eq!(kept[1].error.as_deref(), Some(CUT_OFF));
        assert_eq!(Chats::load(dir.join("side.json")).all(|_| true).len(), 1, "and stays gone");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_cleared_chat_drops_a_late_answer_and_old_exchanges_go() {
        let (chats, dir) = book();
        let (asked, _, _) = chats.ask("t1", "Which file?");
        chats.clear("t1");
        assert_eq!(chats.settle("t1", &asked, Ok("main.rs".into())), None);
        for n in 0..KEPT + 5 {
            let (id, _, _) = chats.ask("t1", &format!("Question {n}?"));
            chats.settle("t1", &id, Ok(format!("Answer {n}"))).unwrap();
        }
        let (_, earlier, now) = chats.ask("t1", "Last?");
        assert_eq!(now.exchanges.len(), KEPT);
        assert_eq!(earlier.len(), RECALLED);
        assert_eq!(earlier.last().unwrap().1, format!("Answer {}", KEPT + 4));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_question_brings_an_archived_thread_back_and_counts_as_activity() {
        let (app, root) = crate::e2e::app_with_a_project();
        for id in ["lead", "art", "code"] {
            let mut thread: crate::model::Thread = serde_json::from_value(json!({
                "id": id, "projectId": "p", "title": id, "agent": "claude", "sessionId": "s", "createdAt": 0, "lastActiveAt": 5, "status": "idle", "items": [],
            }))
            .unwrap();
            thread.marks.archived = true;
            thread.marks.archived_at = Some(6);
            thread.asked = (id != "lead").then(|| crate::team::Asked { by: "lead".into(), name: id.into(), ..Default::default() });
            app.state::<AppState>().store.lock().unwrap().data.threads.push(thread);
        }
        let state = |id: &str| {
            let thread = crate::e2e::current(&app, id);
            (thread.marks.archived, thread.last_active_at > 5)
        };
        let ask = |id: &str, question: &str| ask_by(app.clone(), id.into(), question.into(), |_, _, _, _| Ok("main.rs".into()));
        assert!(ask("art", " ").is_err());
        assert_eq!(state("art"), (true, false), "nothing was asked");
        ask("art", "Which file?").unwrap();
        assert_eq!([state("art"), state("lead"), state("code")], [(false, true), (false, false), (true, false)]);
        assert_eq!(settled_side(&app, "art", 1).exchanges[0].answer.as_deref(), Some("main.rs"));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn codex_is_told_the_earlier_exchanges_in_words() {
        assert_eq!(with_earlier("Why?", &[]), "Why?");
        let asked = with_earlier("Why?", &[("Which file?".into(), "main.rs".into())]);
        assert!(asked.contains("Q: Which file?\nA: main.rs") && asked.ends_with("The question now:\n\nWhy?"), "{asked}");
    }
}

/// Waits until a thread's side chat has `count` exchanges and the last one is answered or failed.
#[cfg(test)]
pub(crate) fn settled_side<R: Runtime>(app: &AppHandle<R>, thread_id: &str, count: usize) -> SideChat {
    let deadline = std::time::Instant::now() + PATIENCE + Duration::from_secs(10);
    loop {
        let chat = side_chats(app.clone()).into_iter().find(|chat| chat.thread_id == thread_id);
        if let Some(chat) = chat.filter(|chat| chat.exchanges.len() == count && !chat.exchanges[count - 1].pending()) {
            return chat;
        }
        assert!(std::time::Instant::now() < deadline, "no answer on the side");
        std::thread::sleep(Duration::from_millis(200));
    }
}
