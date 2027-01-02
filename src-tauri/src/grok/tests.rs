//! Tests for the Grok Build runner.
//!
//! None needs Grok Build or an account. The first part replays what grok 2.0.31 sent in real
//! sessions (`recorded-2.0.31.jsonl`, a scene at a time, with the folders and ids renamed), and
//! checks what Ruddy makes of it and what it writes back. In the scenes marked "a stand-in model"
//! the same Grok ran on an API key, its model a script on this machine.
//!
//! The rest say what Grok says in those shapes one message at a time, and some run a small
//! script in place of `grok`.

use super::*;
#[cfg(unix)]
use crate::e2e::settled;
use crate::e2e::{app_with_a_project, current};
#[cfg(unix)]
use crate::{dispatch, Choice};
use std::collections::HashSet;
use std::sync::{mpsc, Arc};

/// Keeps what a run writes to Grok.
#[derive(Clone, Default)]
struct Wire(Arc<Mutex<Vec<u8>>>);

impl Write for Wire {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Wire {
    /// Every whole line: Ruddy may be writing one.
    fn lines(&self) -> Vec<Value> {
        let written = self.0.lock().unwrap();
        let text = String::from_utf8_lossy(&written);
        let whole = text.rfind('\n').map_or("", |end| &text[..end]);
        whole.lines().map(|line| serde_json::from_str(line).unwrap()).collect()
    }

    /// Every request or note made with this method.
    fn all(&self, method: &str) -> Vec<Value> {
        self.lines().into_iter().filter(|line| line["method"] == method).collect()
    }

    /// The last line, but for where a turn ended, which is asked at the end of each.
    fn last(&self) -> Value {
        self.lines().into_iter().rfind(|line| line["method"] != POINTS).expect("something was written")
    }

    /// The methods asked and told so far, in order, without that.
    fn methods(&self) -> Vec<String> {
        self.lines().iter().filter_map(|line| line["method"].as_str()).filter(|method| *method != POINTS).map(str::to_string).collect()
    }

    /// What was answered to a request of Grok's.
    fn answer_to(&self, request: &Value) -> Option<Value> {
        self.lines().into_iter().find(|line| line["method"].is_null() && line["id"] == *request)
    }
}

/// The stand-ins some tests run in place of `grok`, by the project folder they run in. Elsewhere
/// the real one is found on the PATH.
pub(super) static STAND_INS: LazyLock<Mutex<HashMap<String, PathBuf>>> = LazyLock::new(Default::default);

pub(super) fn bin_for(cwd: &str) -> Option<PathBuf> {
    STAND_INS.lock().unwrap().get(cwd).cloned()
}

/// Notes go to a folder of the tests' own, not the user's temporary folder.
fn notes_here() {
    settle(&std::env::temp_dir().join(format!("ruddy-grok-tests-{}", std::process::id())));
}

/// Held by a test while it reads or writes the list every project has (`commands_file`), which all
/// the tests share: a recorded session brings its own list, and is played beside the test of that file.
fn the_shared_list() -> std::sync::MutexGuard<'static, ()> {
    static ALONE: Mutex<()> = Mutex::new(());
    // A test that failed while it held this has said so itself.
    ALONE.lock().unwrap_or_else(|err| err.into_inner())
}

const INFO: &str = "_x.ai/session/info";
const SET: &str = "session/set_config_option";
const POINTS: &str = "_x.ai/rewind/points";

fn message(id: &str, text: &str) -> Message {
    Message { id: id.into(), text: text.into(), attachments: Vec::new() }
}

fn on(model: &str, mode: &str) -> RunOptions {
    RunOptions { agent: Some(ID.into()), model: Some(model.into()), mode: Some(mode.into()), ..Default::default() }
}

fn a_thread() -> Thread {
    Thread {
        id: new_id(),
        project_id: "p".into(),
        title: "t".into(),
        agent: ID.into(),
        session_id: None,
        model: None,
        parent_id: None,
        forked_at: None,
        carried: 0,
        leaf: None,
        created_at: 0,
        last_active_at: 0,
        status: Status::Working,
        items: Vec::new(),
        repeat: None,
        goal: None,
        tokens: None,
        marks: Default::default(),
        phone: None,
        compacting: None,
        team: None,
        asked: None,
    }
}

/// A message of the user's, as the thread keeps it until the agent reads it.
fn users(id: &str, text: &str) -> Item {
    Item::User {
        id: id.into(),
        at: 0,
        text: text.into(),
        attachments: Vec::new(),
        follow_up: Some(crate::model::FollowUp::Queued),
        steered: false,
        after: None,
        turn_id: None,
        lead: None,
        by: None,
        device: None,
        about: Vec::new(),
        team_note: Vec::new(),
        team_shown: Vec::new(),
    }
}

fn hello_back(ways: &[&str]) -> Value {
    let ways: Vec<Value> = ways.iter().map(|way| json!({ "id": way })).collect();
    json!({ "protocolVersion": 1, "agentCapabilities": { "promptCapabilities": { "image": true } }, "authMethods": ways })
}

/// What a session of a made-up model answers as it is opened: with its levels, where it has some.
fn session_on(model: &str, window: u64, levels: &[&str]) -> Value {
    let mut options = vec![json!({ "id": "model", "category": "model", "currentValue": model })];
    if !levels.is_empty() {
        let offered: Vec<Value> = levels.iter().map(|level| json!({ "value": level })).collect();
        options.push(json!({ "id": "reasoning_effort", "category": "thought_level", "currentValue": "medium", "options": offered }));
    }
    json!({
        "sessionId": "s1", "modes": { "currentModeId": "default" }, "configOptions": options,
        "models": { "currentModelId": model, "availableModels": [{ "modelId": model, "name": model, "_meta": { "totalContextTokens": window, "supportsReasoningEffort": !levels.is_empty() } }] },
    })
}

/// A run, the thread it is for, and what came of each message: what the app keeps on disk is kept here.
struct Stage {
    run: Run,
    thread: Thread,
    wire: Wire,
    /// What each approval said as it came: its title, what is under it, and its tool.
    asked: Vec<(String, String, String)>,
    outcomes: Vec<Outcome>,
    details: HashMap<String, details::Detail>,
    printed: Vec<outputs::Printed>,
    pictures: Vec<Vec<String>>,
    /// The files a step says it saved its pictures in.
    files: Vec<PathBuf>,
    /// The prompts Grok's record has, each with its id, which it gives as soon as it is asked.
    /// None where a test answers that itself.
    points: Option<Vec<&'static str>>,
    /// How many messages the user has sent, for their ids.
    sent: usize,
}

impl Stage {
    fn new(opening: Opening, options: RunOptions, first: &str) -> Self {
        notes_here();
        let wire = Wire::default();
        let settings = Settings::from(&options).unwrap();
        let mut run = Run::new("/work/project", settings, opening, vec![message("m1", first)], options);
        run.begin(None, Box::new(wire.clone()));
        let mut thread = a_thread();
        thread.items.push(users("m1", first));
        Self {
            run,
            thread,
            wire,
            asked: Vec::new(),
            outcomes: Vec::new(),
            details: HashMap::new(),
            printed: Vec::new(),
            pictures: Vec::new(),
            files: Vec::new(),
            points: Some(Vec::new()),
            sent: 1,
        }
    }

    /// One whose session "s1" is open, with its first turn under way.
    fn at_work(first: &str) -> Self {
        Self::working(first, on("made-up", "default"))
    }

    fn working(first: &str, options: RunOptions) -> Self {
        let mut stage = Self::new(Opening::Resume("s1".into()), options, first);
        stage.run.asked.clear();
        stage.run.session = Some("s1".into());
        stage.run.images = true;
        stage.run.first = None;
        let effects = stage.run.prompt(&[message("m1", first)]);
        stage.take(effects);
        stage
    }

    /// Does to the thread what the effects say, as `carry_out` and `turn_ended` do in the app.
    fn take(&mut self, effects: Vec<Effect>) {
        for effect in effects {
            match effect {
                Effect::Change { apply, .. } => apply(&mut self.thread),
                Effect::Picture { images, files, .. } => {
                    self.pictures.push(images);
                    self.files.extend(files);
                }
                Effect::Output { step, printed } => {
                    outputs::ended(&mut self.thread.items, &step, &printed, (printed.output.len() as u64, false));
                    self.printed.push(printed);
                }
                Effect::Detail { step, detail, marks } => {
                    self.details.insert(step.clone(), detail);
                    if let Some(marks) = marks {
                        crate::agy::set_marks(&mut self.thread, &step, marks);
                    }
                }
                Effect::CommandsKept | Effect::Quiet => {}
                Effect::TurnEnded(outcome) => {
                    tidy(&mut self.thread);
                    if std::mem::take(&mut self.run.turn) == Turn::Goal {
                        let went_well = outcome == Outcome::Completed && !self.run.stopped;
                        goal_settled(&mut self.thread, self.run.goal_end.take(), went_well, matches!(outcome, Outcome::Failed(_)));
                    }
                    self.thread.status = Status::Idle;
                    self.outcomes.push(outcome);
                }
            }
        }
    }

    fn hear(&mut self, message: &Value) {
        let effects = self.run.on_message(message);
        self.take(effects);
        if message["method"].is_string() && !message["id"].is_null() {
            if let Some(Item::Approval { title, detail, tool, state: ApprovalState::Pending, .. }) = self.thread.items.last() {
                self.asked.push((title.clone(), detail.clone(), tool.clone()));
            }
        }
        let places = self.run.asked.iter().find(|(_, asked)| matches!(asked, Asked::Points)).map(|(id, _)| *id);
        if let (Some(id), Some(points)) = (places, &self.points) {
            let points: Vec<Value> = points.iter().enumerate().map(|(n, message)| json!({ "prompt_index": n, "messageId": message })).collect();
            self.hear(&json!({ "jsonrpc": "2.0", "id": id, "result": { "rewind_points": points } }));
        }
    }

    /// An update of the session's, in the protocol's own shape.
    fn update(&mut self, update: Value) {
        self.hear(&json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "sessionId": "s1", "update": update } }));
    }

    /// One of Grok's own.
    fn own(&mut self, update: Value) {
        self.hear(&json!({ "jsonrpc": "2.0", "method": "_x.ai/session_notification", "params": { "sessionId": "s1", "update": update } }));
    }

    fn says(&mut self, text: &str) {
        self.update(json!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": text } }));
    }

    fn thinks(&mut self, text: &str) {
        self.update(json!({ "sessionUpdate": "agent_thought_chunk", "content": { "type": "text", "text": text } }));
    }

    fn calls(&mut self, id: &str, tool: &str, input: Value) {
        self.update(json!({ "sessionUpdate": "tool_call", "toolCallId": id, "title": tool, "rawInput": input, "_meta": { "x.ai/tool": { "name": tool } } }));
    }

    fn running(&mut self, prompt: Option<&str>) {
        let mut params = json!({ "sessionId": "s1", "entries": [] });
        if let Some(prompt) = prompt {
            params["runningPromptId"] = json!(prompt);
        }
        self.hear(&json!({ "jsonrpc": "2.0", "method": "_x.ai/queue/changed", "params": params }));
    }

    fn goal_is(&mut self, goal: Value, ended: Value) {
        self.hear(&json!({ "jsonrpc": "2.0", "method": "_x.ai/agent_host/goal", "params": { "sessionId": "s1", "goal": goal, "ended": ended } }));
    }

    /// Grok asks for leave for a step.
    fn asks(&mut self, id: u64, tool: &str, input: Value) {
        self.hear(&asks(id, tool, input));
    }

    /// Answers the last thing Ruddy asked with `method`.
    fn answers(&mut self, method: &str, result: Value) {
        let id = self.wire.all(method).pop().unwrap_or_else(|| panic!("{method} was not asked: {:?}", self.wire.methods()))["id"].clone();
        self.hear(&json!({ "jsonrpc": "2.0", "id": id, "result": result }));
    }

    fn refuses(&mut self, method: &str, error: Value) {
        let id = self.wire.all(method).pop().unwrap_or_else(|| panic!("{method} was not asked"))["id"].clone();
        self.hear(&json!({ "jsonrpc": "2.0", "id": id, "error": error }));
    }

    /// The turn's prompt is answered.
    fn ends(&mut self, reason: &str, used: u64) {
        self.answers("session/prompt", json!({ "stopReason": reason, "_meta": { "totalTokens": used } }));
    }

    /// The approval in the thread that waits on the user.
    fn waiting(&self) -> Option<String> {
        self.thread.items.iter().rev().find_map(|item| match item {
            Item::Approval { id, state: ApprovalState::Pending, .. } => Some(id.clone()),
            _ => None,
        })
    }

    /// The user answers the approval that waits.
    fn answer(&mut self, answer: Answer) {
        let card = self.waiting().expect("an approval waits");
        self.run.answer(&card, answer).unwrap();
        settle_approval(&mut self.thread, &card, if matches!(answer, Answer::Deny) { ApprovalState::Denied } else { ApprovalState::Allowed });
        self.thread.status = Status::Working;
    }

    /// The user answers the questions that wait.
    fn tells(&mut self, answers: &[&str]) -> Result<(), String> {
        let card = self.waiting().expect("questions wait");
        let ask = self.thread.items.iter().find_map(|item| match item {
            Item::Approval { id, ask: Some(ask), .. } if *id == card => Some(ask.clone()),
            _ => None,
        });
        let answers: Vec<String> = answers.iter().map(|answer| answer.to_string()).collect();
        self.run.answer_questions(&card, &ask.expect("it asks"), &answers)?;
        settle_approval(&mut self.thread, &card, ApprovalState::Allowed);
        Ok(())
    }

    /// The user sends a message: it steers the turn under way, or starts the next one. Whether it was taken.
    fn sends(&mut self, text: &str) -> bool {
        self.sent += 1;
        let next = message(&format!("m{}", self.sent), text);
        self.thread.items.push(users(&next.id, text));
        if self.run.prompting {
            return self.run.steer(&next);
        }
        let effects = self.run.next_turn(vec![next]);
        self.take(effects);
        true
    }

    /// Plays a recording: what Grok said goes to the run, and what the user did there is done
    /// again. What Ruddy asks by itself has to be what the recording has, and gets the answer
    /// Grok gave. What it asks that was not asked there is how full the session is: `used` of `window`.
    fn play(&mut self, recorded: &[(bool, Value)], used: u64, window: u64) {
        let _alone = the_shared_list();
        // Ruddy's own id for each request in the recording, and those that are taken.
        let mut ids: HashMap<u64, u64> = HashMap::new();
        let mut taken: HashSet<u64> = HashSet::new();
        for (n, (ours, msg)) in recorded.iter().enumerate() {
            let method = msg["method"].as_str();
            match method {
                Some("session/cancel") if *ours => {
                    self.run.stopped = true;
                    assert!(self.run.cancel());
                    assert_eq!(self.wire.last(), *msg);
                }
                Some(method) if *ours => {
                    let open = |taken: &HashSet<u64>| self.wire.all(method).into_iter().find(|line| !taken.contains(&line["id"].as_u64().unwrap()));
                    let asked = open(&taken).or_else(|| {
                        let words = msg["params"]["prompt"][0]["text"].as_str().or(msg["params"]["text"].as_str())?.to_string();
                        assert!(self.sends(&words), "{words} is taken");
                        self.wire.all(method).into_iter().find(|line| !taken.contains(&line["id"].as_u64().unwrap()))
                    });
                    let asked = asked.unwrap_or_else(|| panic!("line {n}: Ruddy did not ask {method}: {:?}", self.wire.methods()));
                    for same in ["sessionId", "prompt", "text", "modeId", "sourceSessionId", "sourceCwd", "newCwd", "cwd"] {
                        assert_eq!(asked["params"][same], msg["params"][same], "{method} {same}");
                    }
                    let id = asked["id"].as_u64().unwrap();
                    taken.insert(id);
                    ids.insert(msg["id"].as_u64().unwrap(), id);
                }
                // What the user, or Ruddy for them, answered.
                None if *ours => self.replay_answer(msg),
                None => {
                    let mut msg = msg.clone();
                    msg["id"] = json!(ids[&msg["id"].as_u64().unwrap()]);
                    self.hear(&msg);
                }
                Some(_) => self.hear(msg),
            }
            while !recorded[n + 1..].iter().any(|(ours, msg)| *ours && msg["method"] == INFO) {
                let Some(id) = self.wire.all(INFO).iter().filter_map(|line| line["id"].as_u64()).find(|id| !taken.contains(id)) else { break };
                taken.insert(id);
                self.hear(&json!({ "jsonrpc": "2.0", "id": id, "result": { "result": { "context": { "used": used, "total": window } } } }));
            }
        }
    }

    fn replay_answer(&mut self, msg: &Value) {
        let result = &msg["result"];
        if self.wire.answer_to(&msg["id"]).is_none() {
            match result["outcome"].as_str() {
                Some("approved") => self.answer(Answer::Once),
                Some("accepted") => {
                    let asked = self.thread.items.iter().rev().find_map(|item| match item {
                        Item::Approval { ask: Some(ask), .. } => Some(ask.questions.iter().map(|question| question.question.clone()).collect::<Vec<_>>()),
                        _ => None,
                    });
                    let words = |said: &Value| said.as_array().map_or_else(|| said.as_str().unwrap().to_string(), |all| all.iter().map(|one| one.as_str().unwrap()).collect::<Vec<_>>().join(", "));
                    let answers: Vec<String> = asked.expect("it asks").iter().map(|question| words(&result["answers"][question])).collect();
                    self.tells(&answers.iter().map(String::as_str).collect::<Vec<_>>()).unwrap();
                }
                _ => {
                    let yes = result["outcome"]["optionId"].as_str().expect("an option was picked").starts_with("allow");
                    self.answer(if yes { Answer::Once } else { Answer::Deny });
                }
            }
        }
        // It goes back in the shape that Grok took. A yes of Ruddy's is for the one step, and a
        // single pick is not put in a list, which Grok takes as well.
        let said = self.wire.answer_to(&msg["id"]).expect("it was answered");
        let listed = |answers: &Value| -> Vec<(String, Value)> {
            let answers = answers.as_object().into_iter().flatten();
            answers.map(|(question, said)| (question.clone(), if said.is_string() { json!([said]) } else { said.clone() })).collect()
        };
        assert_eq!(said["error"]["code"], msg["error"]["code"]);
        assert_eq!(listed(&said["result"]["answers"]), listed(&result["answers"]));
        let once = result["outcome"]["optionId"].as_str().map(|option| if option == "allow-edits-session" { "allow-once" } else { option });
        assert_eq!(said["result"]["outcome"]["optionId"].as_str(), once);
        assert_eq!(said["result"]["outcome"].as_str(), result["outcome"].as_str());
    }

    fn steps(&self) -> Vec<(String, String, ToolState)> {
        let steps = self.thread.items.iter();
        steps.filter_map(|item| match item { Item::Tool { name, summary, state, .. } => Some((name.clone(), summary.clone(), *state)), _ => None }).collect()
    }

    /// What is kept of the step that reads `summary`, for when it is opened.
    fn detail(&self, summary: &str) -> Option<&details::Detail> {
        let id = self.thread.items.iter().find_map(|item| match item { Item::Tool { id, summary: mine, .. } if mine == summary => Some(id), _ => None });
        self.details.get(id.unwrap_or_else(|| panic!("no step {summary}: {:?}", self.steps())))
    }

    fn notices(&self) -> Vec<&str> {
        self.thread.items.iter().filter_map(|item| match item { Item::Notice { text, .. } => Some(text.as_str()), _ => None }).collect()
    }

    fn replies(&self) -> Vec<&str> {
        replies(&self.thread)
    }

    fn thoughts(&self) -> Vec<&str> {
        self.thread.items.iter().filter_map(|item| match item { Item::Thought { text, .. } => Some(text.as_str()), _ => None }).collect()
    }

    fn checklists(&self) -> Vec<Vec<(&str, TodoState)>> {
        let lists = self.thread.items.iter().filter_map(|item| match item { Item::Checklist { steps, .. } => Some(steps), _ => None });
        lists.map(|steps| steps.iter().map(|step| (step.title.as_str(), step.status)).collect()).collect()
    }

    /// How full the thread is, how much it can take, and where it compacts.
    fn count(&self) -> Option<(u64, Option<u64>, Option<u64>)> {
        self.thread.tokens.as_ref().map(|count| (count.context, count.window, count.compacts_at))
    }

    /// Whether the agent has a message, and whether that steered its turn.
    fn read(&self, message: &str) -> Option<bool> {
        self.thread.items.iter().find_map(|item| match item { Item::User { id, follow_up, steered, .. } if id == message => Some(follow_up.is_none().then_some(*steered)), _ => None }).flatten()
    }
}

fn replies(thread: &Thread) -> Vec<&str> {
    thread.items.iter().filter_map(|item| match item { Item::Text { text, .. } => Some(text.as_str()), _ => None }).collect()
}

/// A step Grok asks leave for, with the answers 2.0.31 offers.
fn asks(id: u64, tool: &str, input: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "method": "session/request_permission", "params": { "sessionId": "s1",
        "toolCall": { "toolCallId": format!("c{id}"), "title": tool, "rawInput": input, "_meta": { "x.ai/tool": { "name": tool } } },
        "options": [
            { "optionId": "always-allow", "name": "Yes, and don't ask again", "kind": "allow_always" },
            { "optionId": "allow-once", "name": "Yes", "kind": "allow_once" },
            { "optionId": "reject-once", "name": "No, and tell Grok what to do differently", "kind": "reject_once" },
            { "optionId": "reject-always", "name": "Never", "kind": "reject_always" },
        ] } })
}

fn picked_option(wire: &Wire, request: u64) -> Option<String> {
    wire.answer_to(&json!(request))?["result"]["outcome"]["optionId"].as_str().map(str::to_string)
}

fn step(name: &str, summary: &str, state: ToolState) -> (String, String, ToolState) {
    (name.to_string(), summary.to_string(), state)
}

/// A scene of the recording: who spoke, Ruddy or Grok, and the message.
fn scene(name: &str) -> Vec<(bool, Value)> {
    let recorded = include_str!("recorded-2.0.31.jsonl").lines().map(|line| serde_json::from_str::<Value>(line).unwrap());
    let found: Vec<(bool, Value)> = recorded
        .skip_while(|line| line["scene"] != name)
        .skip(1)
        .take_while(|line| line["scene"].is_null())
        .map(|line| (line["dir"] == "->", line["msg"].clone()))
        .collect();
    assert!(!found.is_empty(), "no scene {name}");
    found
}

/// The words the first turn of a scene began with.
fn first_words(recorded: &[(bool, Value)]) -> String {
    let prompt = recorded.iter().find(|(ours, msg)| *ours && msg["method"] == "session/prompt").expect("it has a turn");
    prompt.1["params"]["prompt"][0]["text"].as_str().unwrap().to_string()
}

// ---- What grok 2.0.31 really said ----

#[test]
fn a_recorded_turn_and_a_compaction_read_as_they_happened() {
    let recorded = scene("turns");
    // A level picked for a model that takes none is not asked for.
    let options = RunOptions { effort: Some("high".into()), ..on("grok-4.7", "default") };
    let mut stage = Stage::new(Opening::New, options, &first_words(&recorded));
    stage.play(&recorded, 4_200, 256_000);

    assert_eq!(stage.wire.methods(), ["initialize", "session/new", INFO, "session/prompt", "session/prompt", INFO]);
    assert_eq!(stage.outcomes, [Outcome::Completed, Outcome::Completed]);
    assert_eq!(stage.thread.session_id.as_deref(), Some("00000000-0000-4000-8000-000000000001"));
    assert_eq!(stage.thread.model.as_deref(), Some("grok-4.7"));
    assert_eq!(stage.steps(), [step("Read", "Read hello.txt", ToolState::Ok), step("Write", "Wrote note.txt", ToolState::Ok)]);
    assert_eq!(stage.replies(), ["DONE"]);
    let thoughts = stage.thoughts();
    assert_eq!(thoughts.len(), 3, "one before each step and one before the reply: {thoughts:#?}");
    assert!(thoughts[0].starts_with("The user wants me to:") && thoughts[0].ends_with("reply with DONE."), "{}", thoughts[0]);
    assert_eq!(stage.asked, [("Grok Build wants to change a file".to_string(), "note.txt".to_string(), "Write".to_string())]);
    // What each step did opens on it.
    match stage.detail("Read hello.txt") {
        Some(details::Detail::Read { path, from: 1, lines, .. }) => assert!(path == "hello.txt" && !lines.is_empty() && !lines[0].contains('→'), "{lines:?}"),
        other => panic!("{other:?}"),
    }
    match stage.detail("Wrote note.txt") {
        Some(details::Detail::Diff { path, added: 1, removed: 0, hunks, .. }) => assert!(path == "note.txt" && hunks[0].lines == ["+ok"], "{hunks:?}"),
        other => panic!("{other:?}"),
    }
    // Grok says the same number before and after: how full it is now was asked.
    assert_eq!(stage.notices(), ["Conversation compacted, down from 16.9k tokens."]);
    assert_eq!(stage.count(), Some((4_200, Some(256_000), Some(217_600))));
    assert!(stage.thread.compacting.is_none());
}

#[test]
fn a_recorded_plan_grok_could_not_ask_about_waits_for_its_answer() {
    // The question Ruddy does put to the user is left out, as if Grok had not got to ask it.
    let mut recorded = scene("plan-kept");
    let asked = recorded.iter().position(|(_, msg)| msg["method"] == "_x.ai/exit_plan_mode").unwrap();
    recorded.drain(asked..asked + 2);
    let mut stage = Stage::new(Opening::New, on("grok-4.7", PLAN_MODE), &first_words(&recorded));
    stage.play(&recorded, 1, 256_000);

    assert_eq!(stage.wire.methods(), ["initialize", "session/new", "session/set_mode", INFO, "session/prompt"]);
    assert_eq!(stage.steps(), [step("Glob", "Listed the folder", ToolState::Ok), step("Read", "Looked up CreatePlan", ToolState::Error)]);
    assert_eq!(stage.replies().len(), 2);
    assert!(stage.asked.is_empty());
    assert_eq!(stage.outcomes, [Outcome::Completed]);
    leave_plan(&mut stage.thread, &mut stage.run, true);
    let Some(Item::Approval { id, title, detail, tool, note, plan: true, .. }) = stage.thread.items.last() else { panic!("{:#?}", stage.thread) };
    assert_eq!((title.as_str(), tool.as_str(), note.as_deref()), (HAS_A_PLAN, "Plan", Some(CARRIES_OUT_NOTE)));
    assert!(detail.starts_with("# Three-line README") && !detail.contains("isProject"), "{detail}");
    assert_eq!(stage.thread.status, Status::Waiting);
    assert!(plan_waits(&stage.thread.id));

    // Approved, a run carries it out in the plan's session, and asks first.
    let args = carrying_out(&stage.thread.id, take_plan(&stage.thread.id, Some(id)).expect("its card answers it"));
    assert_eq!((args.resume.as_deref(), args.fork), (stage.thread.session_id.as_deref(), false));
    assert_eq!((args.options.mode.as_deref(), args.options.model.as_deref()), (Some("default"), Some("grok-4.7")));
    assert_eq!(args.messages.iter().map(|message| message.text.as_str()).collect::<Vec<_>>(), ["Approved. Go ahead."]);
    assert!(!plan_waits(&stage.thread.id));
}

#[test]
fn a_recorded_checklist_and_a_goal_met_in_its_turn() {
    let recorded = scene("todo-and-goal");
    let mut stage = Stage::new(Opening::New, on("grok-4.7", FULL_ACCESS), &first_words(&recorded));
    stage.play(&recorded, 1, 256_000);

    assert_eq!(stage.wire.all("session/new")[0]["params"]["_meta"], json!({ "yoloMode": true }));
    assert!(stage.asked.is_empty(), "Full access asks nothing");
    assert_eq!(stage.checklists(), [[("Run echo hi_grok", TodoState::Done), ("Confirm with OK", TodoState::Done)]]);
    assert_eq!(stage.printed, [outputs::Printed { output: "hi_grok\n".into(), code: Some(0), ms: None, stopped: false }]);
    // The checklist and the goal have places of their own, and are no steps.
    let steps: Vec<String> = stage.steps().into_iter().map(|(_, summary, _)| summary).collect();
    assert_eq!(steps, ["Ran echo hi_grok", "Looked up TodoWrite", "Looked up CreateGoal", "Looked up UpdateGoal", "Wrote done.txt", "Read done.txt"]);
    assert_eq!(stage.outcomes, [Outcome::Completed, Outcome::Completed]);
    let goal = stage.thread.goal.as_ref().expect("the thread has a goal");
    assert_eq!((goal.text.as_str(), goal.state, goal.tokens, goal.note.as_deref()), ("Create file done.txt with text yes", GoalState::Met, 201, None));
    assert!(goal.secs >= 2);
    assert_eq!(stage.count().map(|count| count.0), Some(20_530));
}

#[test]
fn recorded_steps_say_what_they_did_and_open_on_it() {
    let recorded = scene("steps");
    let mut stage = Stage::new(Opening::New, on("stub", "default"), &first_words(&recorded));
    // On an API key Grok wants it named before a session opens: that is all Ruddy names.
    let key = (true, json!({ "jsonrpc": "2.0", "id": 99, "method": "authenticate" }));
    let taken = (false, json!({ "jsonrpc": "2.0", "id": 99, "result": {} }));
    let recorded: Vec<_> = recorded[..2].iter().cloned().chain([key, taken]).chain(recorded[2..].iter().cloned()).collect();
    stage.play(&recorded, 1, 100_000);

    assert_eq!(stage.wire.all("authenticate")[0]["params"], json!({ "methodId": "xai.api_key" }));
    assert_eq!(
        stage.steps(),
        [
            step("Bash", "Ran sleep 3; echo first; echo oops >&2; exit 3", ToolState::Error),
            step("Read", "Read hello.txt", ToolState::Ok),
            step("Edit", "Edited hello.txt", ToolState::Ok),
            step("Grep", "Searched for hello", ToolState::Ok),
            step("Glob", "Listed **/*.txt", ToolState::Ok),
            step("Edit", "Deleted hello.txt", ToolState::Ok),
        ]
    );
    let asked: Vec<(&str, &str, &str)> = stage.asked.iter().map(|(title, detail, tool)| (title.as_str(), detail.as_str(), tool.as_str())).collect();
    assert_eq!(
        asked,
        [
            ("Grok Build wants to run a command", "sleep 3; echo first; echo oops >&2; exit 3", "Bash"),
            ("Grok Build wants to change a file", "hello.txt", "Edit"),
            ("Grok Build wants to delete a file", "hello.txt", "Edit"),
        ]
    );
    assert_eq!(stage.printed, [outputs::Printed { output: "first\noops\n".into(), code: Some(3), ms: None, stopped: false }]);
    match stage.detail("Edited hello.txt") {
        Some(details::Detail::Diff { path, added: 1, removed: 1, hunks, .. }) => {
            assert_eq!((path.as_str(), hunks.len(), hunks[0].old_start, hunks[0].new_start), ("hello.txt", 1, 2, 2), "on the file's own line");
            assert_eq!(hunks[0].lines, ["-line two", "+line 2"]);
        }
        other => panic!("{other:?}"),
    }
    assert!(stage.thread.items.iter().any(|item| matches!(item, Item::Tool { summary, marks: Some(marks), .. } if summary == "Edited hello.txt" && marks.added == Some(1))));
    assert_eq!(stage.detail("Searched for hello"), Some(&details::Detail::Text { text: "hello.txt:1: hello world".into(), cut: false }));
    assert_eq!(stage.detail("Listed **/*.txt"), Some(&details::Detail::Text { text: "hello.txt".into(), cut: false }));
    assert_eq!(stage.checklists(), [[("One", TodoState::Done), ("Two", TodoState::InProgress)]]);
    assert_eq!(stage.replies(), ["Running.", "all done"]);
}

#[test]
fn recorded_questions_are_asked_on_a_card_and_answered_as_grok_takes_it() {
    let recorded = scene("questions");
    let mut stage = Stage::new(Opening::New, on("stub", "default"), &first_words(&recorded));
    stage.play(&keyed(recorded), 1, 100_000);

    assert!(stage.steps().is_empty(), "the question is its card, not a step as well");
    assert_eq!(stage.asked, [("Grok Build asks".to_string(), "Pick a color\nPick many\nSay why".to_string(), "AskUserQuestion".to_string())]);
    let ask = stage.thread.items.iter().find_map(|item| match item { Item::Approval { ask: Some(ask), .. } => Some(ask), _ => None }).unwrap();
    assert_eq!(ask.questions.iter().map(|question| question.multi_select).collect::<Vec<_>>(), [false, true, false]);
    assert_eq!(ask.questions[1].options[0].label, "A, first");
    // A label with a comma in it is still one label.
    let sent = stage.wire.answer_to(&json!(0)).unwrap();
    assert_eq!(sent["result"], json!({ "outcome": "accepted", "answers": { "Pick a color": "Blue", "Pick many": ["A, first", "B"], "Say why": ["because I said so"] } }));
    assert_eq!(stage.replies(), ["thanks"]);
    assert_eq!(stage.outcomes, [Outcome::Completed]);
}

#[test]
fn a_recorded_plan_approved_in_its_turn_is_carried_out_in_it() {
    let recorded = scene("plan-approved");
    let mut stage = Stage::new(Opening::New, on("stub", PLAN_MODE), &first_words(&recorded));
    stage.play(&keyed(recorded), 1, 100_000);

    // Started in Plan, the session is in it already.
    assert!(stage.wire.all("session/set_mode").is_empty());
    assert_eq!(stage.asked, [(HAS_A_PLAN.to_string(), "# Tiny\n\n1. Create a.txt".to_string(), "Plan".to_string())]);
    assert!(stage.thread.items.iter().any(|item| matches!(item, Item::Approval { plan: true, can_always: false, note: Some(note), state: ApprovalState::Allowed, .. } if note == CARRIES_OUT_NOTE)));
    assert_eq!(stage.run.state.mode.as_deref(), Some("default"), "Grok leaves Plan by itself");
    assert_eq!(stage.outcomes, [Outcome::Completed], "one turn, though Grok began its prompt anew in it");
    assert!(stage.replies()[0].starts_with("After: "));
    assert!(stage.run.plan.is_none(), "nothing is left to approve");
}

#[test]
fn a_recorded_message_steers_the_turn_under_way() {
    let recorded = scene("steer");
    let mut stage = Stage::new(Opening::New, on("stub", AUTO_MODE), &first_words(&recorded));
    stage.play(&keyed(recorded), 1, 100_000);

    assert_eq!(stage.wire.all("session/new")[0]["params"]["_meta"], json!({ "autoMode": true }));
    assert_eq!(stage.wire.all("_x.ai/interject")[0]["params"]["interjectionId"], "m2");
    assert_eq!((stage.read("m1"), stage.read("m2")), (Some(false), Some(true)));
    assert_eq!(stage.replies(), ["Start.", "end: saw PINEAPPLE"]);
    assert_eq!(stage.printed.iter().map(|printed| printed.output.as_str()).collect::<Vec<_>>(), ["first\n", "second\n"]);
    assert_eq!(stage.outcomes, [Outcome::Completed]);
}

#[test]
fn recorded_browser_steps_ask_nothing_and_show_their_picture() {
    let recorded = scene("browser");
    let mut stage = Stage::new(Opening::New, on("stub", "default"), &first_words(&recorded));
    stage.play(&keyed(recorded), 1, 100_000);

    assert!(stage.asked.is_empty(), "Ruddy answered for the user");
    let steps = stage.steps();
    assert_eq!(steps.len(), 2);
    assert!(steps.iter().all(|(name, _, state)| name.starts_with("mcp__ruddy-browser__browser_") && *state == ToolState::Ok), "{steps:?}");
    assert!(steps[0].1.contains("localhost:5173"), "{steps:?}");
    // The picture comes written out in the tool's words. It is shown, and the words are kept without it.
    assert_eq!(stage.pictures.len(), 1);
    assert!(pictures::decode(&stage.pictures[0][0]).is_some());
    assert!(stage.details.values().all(|detail| !format!("{detail:?}").contains("base64")));
}

#[test]
fn a_recorded_deny_ends_the_turn_without_the_command_s_output() {
    let recorded = scene("denied");
    let mut stage = Stage::new(Opening::New, on("stub", "default"), &first_words(&recorded));
    stage.play(&keyed(recorded), 1, 100_000);

    assert_eq!(stage.steps(), [step("Bash", "Ran sleep 1; echo first; echo oops >&2; exit 3", ToolState::Error)]);
    assert_eq!(stage.printed, [outputs::Printed::default()], "it never ran, and Grok's words for that are not its output");
    assert_eq!(stage.notices(), [ENDED_THERE]);
    assert_eq!(stage.outcomes, [Outcome::Completed], "the user did not stop the turn");
}

#[test]
fn a_recorded_stop_keeps_what_the_command_had_printed() {
    let recorded = scene("cancelled");
    let mut stage = Stage::new(Opening::New, on("stub", AUTO_MODE), &first_words(&recorded));
    stage.play(&keyed(recorded), 1, 100_000);

    assert_eq!(stage.outcomes, [Outcome::Interrupted]);
    assert_eq!(stage.printed, [outputs::Printed { output: "one\n".into(), code: None, ms: None, stopped: true }]);
    assert_eq!(stage.steps(), [step("Bash", "Ran touch x; echo one; sleep 1; echo two", ToolState::Error)]);
    assert_eq!(stage.count().map(|count| count.0), Some(5_020));
}

#[test]
fn a_recorded_compaction_by_itself_is_said_and_counted() {
    let recorded = scene("auto-compact");
    let mut stage = Stage::new(Opening::New, on("stub", "default"), &first_words(&recorded));
    // Ruddy asks how full it is beside the prompt, and the recorded client asked before it.
    let recorded = keyed(recorded);
    let at = recorded.iter().position(|(ours, msg)| !*ours && msg["id"] == 3).unwrap();
    stage.play(&recorded[..at], 1, 100_000);
    assert!(stage.count().is_some_and(|count| count == (0, Some(100_000), Some(85_000))), "until it says otherwise: {:?}", stage.count());

    let mut stage = Stage::new(Opening::New, on("stub", "default"), &first_words(&recorded));
    stage.play(&recorded, 31_500, 100_000);
    assert_eq!(stage.notices(), ["Conversation compacted, down from 33k tokens."]);
    assert_eq!(stage.replies().len(), 2);
    assert_eq!(stage.outcomes, [Outcome::Completed, Outcome::Completed]);
    // It was told to compact at 31%, and says so. What is left was asked at the end.
    assert_eq!(stage.count(), Some((31_500, Some(100_000), Some(31_000))));
    assert!(stage.thread.compacting.is_none());
}

#[test]
fn a_recorded_goal_is_one_turn_through_its_rounds() {
    let recorded = scene("goal-in-rounds");
    let mut stage = Stage::new(Opening::New, on("stub", AUTO_MODE), &first_words(&recorded));
    let recorded = keyed(recorded);
    let answered = recorded.iter().position(|(ours, msg)| !*ours && msg["result"]["stopReason"] == "end_turn").unwrap();
    let mut early = Stage::new(Opening::New, on("stub", AUTO_MODE), &first_words(&recorded));
    early.play(&recorded[..=answered], 6_100, 100_000);
    assert!(early.outcomes.is_empty() && early.run.prompting, "the prompt is answered, and the goal is not met");
    assert_eq!(early.thread.goal.as_ref().map(|goal| goal.state), Some(GoalState::Active));

    stage.play(&recorded, 6_100, 100_000);
    assert_eq!(stage.replies(), ["round 2", "round 3", "finished"], "each round says its own");
    assert_eq!(stage.outcomes, [Outcome::Completed]);
    let goal = stage.thread.goal.as_ref().unwrap();
    assert_eq!((goal.text.as_str(), goal.state), ("make #it pass", GoalState::Met));
    assert_eq!(stage.count().map(|count| count.0), Some(6_100), "the rounds say nothing of it, so it was asked");
}

#[test]
fn a_recorded_fork_works_in_the_copy_its_own_process_made() {
    let recorded = keyed(scene("fork"));
    let forked = recorded.iter().position(|(_, msg)| msg["method"] == "_x.ai/session/fork").unwrap();
    let parent = "00000000-0000-4000-8000-000000000034";
    let greeting = 4;
    let recorded: Vec<_> = recorded[..greeting].iter().chain(&recorded[forked..]).cloned().collect();
    let mut stage = Stage::new(Opening::Fork(parent.into(), None), on("stub", "default"), &first_words(&recorded));
    stage.play(&recorded, 1, 100_000);

    assert_eq!(stage.wire.methods(), ["initialize", "authenticate", "_x.ai/session/fork", "session/resume", INFO, "session/prompt"]);
    assert_eq!(stage.thread.session_id.as_deref(), Some("00000000-0000-4000-8000-000000000036"));
    assert_eq!((stage.thoughts(), stage.replies()), (vec!["hm"], vec!["answer"]));
    assert_eq!(stage.outcomes, [Outcome::Completed]);
}

/// A scene that ran on an API key, with the key named after the greeting, as Ruddy does. The
/// recorded client had it in a file of Grok's own.
fn keyed(recorded: Vec<(bool, Value)>) -> Vec<(bool, Value)> {
    let key = (true, json!({ "jsonrpc": "2.0", "id": 99, "method": "authenticate" }));
    let taken = (false, json!({ "jsonrpc": "2.0", "id": 99, "result": {} }));
    recorded[..2].iter().cloned().chain([key, taken]).chain(recorded[2..].iter().cloned()).collect()
}

// ---- What Grok lists, and how it is started ----

#[test]
fn models_come_with_their_levels_and_a_fast_one_with_its_own() {
    let printed = "You are logged in with grok.com.\n\nDefault model: grok-4.7\n\nAvailable models:\n  * grok-4.7 (default)\n  * grok-4.6\n  * grok-4.7[fast=true]\n  - $(rm)\n  * grok-4.6\n";
    let (ids, default) = parse_models(printed);
    assert_eq!((ids.iter().map(String::as_str).collect::<Vec<_>>(), default.as_deref()), (vec!["grok-4.7", "grok-4.6", "grok-4.7[fast=true]"], Some("grok-4.7")));
    assert_eq!(parse_models("  * only-one (default)\n").1.as_deref(), Some("only-one"));
    assert_eq!(parse_models("Not signed in.\n"), (Vec::new(), None));

    let said = noted_in(&json!({ "currentModelId": "grok-4.7", "availableModels": [
        { "modelId": "grok-4.7", "name": "Grok 4.7", "_meta": { "totalContextTokens": 256000, "supportsReasoningEffort": true, "reasoningEffort": "medium" } },
        { "modelId": "grok-4.6", "name": "grok-4.6", "_meta": { "totalContextTokens": 131072, "supportsReasoningEffort": false } },
        { "modelId": "; rm", "name": "no" },
    ] }));
    assert_eq!(said.iter().map(|model| (model.id.as_str(), model.window)).collect::<Vec<_>>(), [("grok-4.7", Some(256_000)), ("grok-4.6", Some(131_072))]);
    let listing = listing_of(&ids, default, &said);
    let named: Vec<_> = listing.models.iter().map(|model| (model.value.as_str(), model.name.as_str(), model.levels.len(), model.fast.as_deref())).collect();
    assert_eq!(named, [("grok-4.7", "Grok 4.7", 4, Some("grok-4.7[fast=true]")), ("grok-4.6", "Grok 4.6", 0, None)]);

    let options = offered(&listing, None);
    assert_eq!((options.models[0].fast, options.models[1].fast), (true, false));
    assert_eq!(options.models[0].efforts, ["low", "medium", "high", "xhigh"]);
    assert_eq!((options.default_model.as_deref(), options.default_effort.as_deref(), options.default_source.as_deref()), (Some("grok-4.7"), Some("medium"), Some(OWN_DEFAULT_FROM)));
    // What a new session opened on goes before what was listed. Its fast one is the same model here.
    let seen = offered(&listing, Some(&("grok-4.7[fast=true]".to_string(), Some("high".to_string()))));
    assert_eq!((seen.default_model.as_deref(), seen.default_effort.as_deref()), (Some("grok-4.7"), Some("high")));
    let gone = offered(&Listing { default: None, ..listing.clone() }, Some(&("grok-0".to_string(), None)));
    assert_eq!((gone.default_model.as_deref(), gone.default_source.as_deref()), (Some("grok-4.7"), Some(FIRST_LISTED_FROM)));
    let modes: Vec<(&str, bool)> = options.modes.iter().map(|mode| (mode.name.as_str(), mode.risky)).collect();
    assert_eq!(modes, [("Ask first", false), ("Accept edits", false), ("Auto", false), ("Plan", false), ("Full access", true)]);
    assert_eq!(options.default_mode.as_deref(), Some("default"));
}

/// A session lists the levels of the model it is on. Later greetings only say that it takes one.
#[test]
fn what_was_said_of_a_model_is_kept_until_something_else_is() {
    let full = Noted { id: "m".into(), name: Some("M".into()), description: Some("Good at it.".into()), levels: vec!["low".into(), "high".into()], thinks: true, level: Some("high".into()), window: Some(9) };
    let bare = Noted { id: "m".into(), thinks: true, ..Default::default() };
    assert_eq!(laid_over(vec![full.clone()], vec![bare]), [full.clone()]);
    let none = Noted { id: "m".into(), window: Some(10), ..Default::default() };
    let now = laid_over(vec![full], vec![none]);
    assert_eq!((now[0].levels.len(), now[0].thinks, now[0].window), (0, false, Some(10)));
    assert_eq!(sorted(["xhigh", "turbo", "low", "low"].map(str::to_string).to_vec()), ["low", "xhigh"]);
}

#[test]
fn a_run_takes_only_what_grok_has_and_says_its_mode() {
    notes_here();
    assert!(Settings::from(&on("grok-4.7; rm", "default")).is_err());
    assert!(Settings::from(&on("--yolo", "default")).is_err());
    assert!(Settings::from(&on("grok-4.7", "full-access")).is_err());
    assert!(Settings::from(&RunOptions { effort: Some("turbo".into()), ..on("grok-4.7", "default") }).is_err());
    let none = Settings::from(&RunOptions::default()).unwrap();
    assert_eq!((none.model.as_deref(), none.effort.as_deref(), none.mode), (None, None, "default"));

    let stdio = ["agent", "--no-leader", "stdio"];
    let started = |mode: &str| {
        let settings = Settings::from(&on("grok-4.7", mode)).unwrap();
        (settings.args(), settings.meta(), settings.session_mode())
    };
    assert_eq!(started("default"), (stdio.to_vec(), None, "default"));
    assert_eq!(started("auto"), (stdio.to_vec(), Some(json!({ "autoMode": true })), "default"));
    assert_eq!(started("acceptEdits"), ([&["--permission-mode", "acceptEdits"][..], &stdio].concat(), None, "default"));
    assert_eq!(started("plan"), ([&["--permission-mode", "plan"][..], &stdio].concat(), None, "plan"));
    assert_eq!(started("bypassPermissions"), (vec!["agent", "--always-approve", "--no-leader", "stdio"], Some(json!({ "yoloMode": true })), "default"));

    // Fast is a model of its own to Grok, and only for one that has it.
    keep_noted(vec![Noted { id: "quick".into(), ..Default::default() }, Noted { id: "quick[fast=true]".into(), ..Default::default() }, Noted { id: "slow-only".into(), ..Default::default() }]);
    let at = |model: &str, speed: &str| Settings::from(&RunOptions { speed: Some(speed.into()), ..on(model, "default") });
    assert_eq!(at("quick", "fast").unwrap().model.as_deref(), Some("quick[fast=true]"));
    assert_eq!(at("quick", "standard").unwrap().model.as_deref(), Some("quick"));
    assert_eq!(at("slow-only", "fast").unwrap_err(), "Slow Only has no fast speed in Grok Build.");
    assert!(at("quick", "warp").is_err());
}

#[test]
fn pictures_and_files_go_with_a_message_and_a_pdf_does_not() {
    let file = |kind: AttachmentKind, name: &str, data: &str| Attachment { kind, name: name.into(), media_type: "image/png".into(), data: data.into(), detail: String::new(), thumb: None };
    let pdf = file(AttachmentKind::Pdf, "a.pdf", "");
    assert!(check(std::slice::from_ref(&pdf)).unwrap_err().contains("a.pdf"));
    let message = Message { id: "m".into(), text: "What is it?".into(), attachments: vec![file(AttachmentKind::Image, "a.png", "QUJD")] };
    let sent = blocks(std::slice::from_ref(&message), true).unwrap();
    assert_eq!(sent, [json!({ "type": "image", "data": "QUJD", "mimeType": "image/png" }), json!({ "type": "text", "text": "What is it?" })]);
    assert!(blocks(&[message], false).unwrap_err().contains("a.png"));
    let text = Message { id: "m".into(), text: "Read it".into(), attachments: vec![file(AttachmentKind::Text, "notes.txt", "pelican")] };
    let sent = blocks(&[text], false).unwrap();
    assert!(sent[0]["text"].as_str().unwrap().contains("pelican") && sent[1]["text"] == "Read it", "{sent:?}");
}

#[test]
fn a_process_is_told_where_to_compact_only_when_the_user_picked() {
    let told = |percent: Option<u64>| {
        let command = grok_command(Path::new("/bin/grok"), &["agent", "stdio"], "/work/project", percent);
        let said = command.get_envs().find(|(name, _)| *name == crate::context::GROK_PERCENT_ENV).and_then(|(_, value)| value).map(|value| value.to_string_lossy().into_owned());
        said
    };
    assert_eq!(told(Some(41)).as_deref(), Some("41"));
    assert_eq!(told(None), None);
}

// ---- Opening a session ----

/// Ruddy names the user's API key as the way in, where no one is signed in. It never names one
/// that begins a sign-in in the browser.
#[test]
fn only_an_api_key_is_ever_named_to_sign_in_with() {
    for (ways, named) in [(&["cached_token", "grok.com"][..], false), (&["cached_token", "xai.api_key", "grok.com"], false), (&["xai.api_key", "grok.com"], true), (&["grok.com"], false), (&[], false)] {
        let mut stage = Stage::new(Opening::New, on("made-up", "default"), "Hi");
        stage.answers("initialize", hello_back(ways));
        let asked = stage.wire.all("authenticate");
        assert_eq!(asked.len(), usize::from(named), "{ways:?}");
        assert!(asked.iter().all(|line| line["params"]["methodId"] == "xai.api_key"));
        if named {
            assert!(stage.wire.all("session/new").is_empty());
            stage.answers("authenticate", json!({}));
        }
        assert_eq!(stage.wire.all("session/new").len(), 1);
    }
    // No one signed in: the session says so, and the thread says where to sign in.
    let mut stage = Stage::new(Opening::New, on("made-up", "default"), "Hi");
    stage.answers("initialize", hello_back(&["grok.com"]));
    stage.refuses("session/new", json!({ "code": -32000, "message": "Authentication required" }));
    assert!(matches!(&stage.outcomes[..], [Outcome::Failed(why)] if why.contains("Sign in under Settings › Grok Build")), "{:?}", stage.outcomes);
    assert!(stage.wire.all("authenticate").is_empty());
}

#[test]
fn a_session_is_brought_to_the_picks_before_its_first_turn() {
    let options = RunOptions { effort: Some("high".into()), ..on("brought-to", PLAN_MODE) };
    let mut stage = Stage::new(Opening::New, options, "Plan it");
    stage.run.browser = Some(browser::ForAcp { server: json!({ "name": "ruddy-browser", "command": "b", "args": [], "env": [] }) });
    stage.answers("initialize", hello_back(&["cached_token"]));
    assert_eq!(stage.wire.last()["params"], json!({ "cwd": "/work/project", "mcpServers": [{ "name": "ruddy-browser", "command": "b", "args": [], "env": [] }] }));
    stage.answers("session/new", session_on("another", 200_000, &[]));
    assert_eq!(stage.wire.last()["params"], json!({ "sessionId": "s1", "configId": "model", "value": "brought-to" }));
    // The levels are the model's own, so they are looked at once it is on it.
    stage.answers(SET, json!({ "configOptions": session_on("brought-to", 0, &["xhigh", "high", "medium", "low"])["configOptions"] }));
    assert_eq!(stage.wire.last()["params"], json!({ "sessionId": "s1", "configId": "reasoning_effort", "value": "high" }));
    stage.answers(SET, json!({ "configOptions": session_on("brought-to", 0, &["xhigh", "high", "medium", "low"])["configOptions"] }));
    assert_eq!(stage.wire.last()["params"], json!({ "sessionId": "s1", "modeId": "plan" }));
    assert!(stage.wire.all("session/prompt").is_empty());
    stage.answers("session/set_mode", Value::Null);
    assert_eq!(stage.wire.methods()[5..], [INFO, "session/prompt"]);
    assert_eq!(stage.thread.model.as_deref(), Some("brought-to"));
    assert_eq!(stage.read("m1"), Some(false));
    // The picker has its levels from then on.
    assert_eq!(noted().into_iter().find(|model| model.id == "brought-to").unwrap().levels, ["low", "medium", "high", "xhigh"]);

    // One that Grok does not take ends the run, and says which.
    let mut stage = Stage::new(Opening::New, on("not-there", "default"), "Hi");
    stage.answers("initialize", hello_back(&["cached_token"]));
    stage.answers("session/new", session_on("another", 200_000, &[]));
    stage.refuses(SET, json!({ "code": -32602, "message": "Invalid params", "data": "unknown model" }));
    assert_eq!(stage.outcomes, [Outcome::Failed("Grok Build would not take the model that was picked: Invalid params: unknown model".into())]);
    assert!(stage.run.input.is_none(), "its process goes");
}

#[test]
fn the_fast_one_of_a_model_runs_under_the_model_s_own_name() {
    notes_here();
    keep_noted(vec![Noted { id: "swift".into(), ..Default::default() }, Noted { id: "swift[fast=true]".into(), ..Default::default() }]);
    let mut stage = Stage::new(Opening::New, RunOptions { speed: Some("fast".into()), ..on("swift", "default") }, "Hi");
    stage.answers("initialize", hello_back(&["cached_token"]));
    stage.answers("session/new", session_on("swift", 200_000, &[]));
    assert_eq!(stage.wire.last()["params"]["value"], "swift[fast=true]");
    stage.answers(SET, json!({ "configOptions": [{ "id": "model", "currentValue": "swift[fast=true]" }] }));
    assert_eq!(stage.thread.model.as_deref(), Some("swift"));
    // Grok moves the session to another model by itself: the thread says that one.
    stage.update(json!({ "sessionUpdate": "config_option_update", "configOptions": [{ "id": "model", "currentValue": "other" }] }));
    assert_eq!(stage.thread.model.as_deref(), Some("other"));
}

#[test]
fn a_session_that_cannot_be_carried_on_says_why() {
    let carried = |error: Value| {
        let mut stage = Stage::new(Opening::Resume("old".into()), on("made-up", "default"), "Go on");
        stage.answers("initialize", hello_back(&["cached_token"]));
        assert_eq!(stage.wire.last()["params"]["sessionId"], "old");
        stage.refuses("session/resume", error);
        stage
    };
    let gone = carried(json!({ "code": -32603, "message": "Path not found.", "data": { "detail": "/x/old", "code": "FS_NOT_FOUND" } }));
    assert!(gone.thread.marks.session_lost, "it can go on in a new one");
    assert!(matches!(&gone.outcomes[..], [Outcome::Failed(why)] if why.starts_with("Grok Build could not carry on this conversation: Path not found")), "{:?}", gone.outcomes);
    // Signed out, or open elsewhere, the session is still there.
    for error in [
        json!({ "code": -32000, "message": "Authentication required" }),
        json!({ "code": -32600, "message": "Invalid request", "data": { "code": "held_by_other_process", "message": "session 'old' is open in another grok process (pid 7)" } }),
    ] {
        let kept = carried(error);
        assert!(!kept.thread.marks.session_lost);
        assert!(matches!(&kept.outcomes[..], [Outcome::Failed(_)]));
    }
    let held = error_text(&json!({ "code": -32600, "message": "Invalid request", "data": { "message": "session 'old' is open in another grok process (pid 7)" } }));
    assert_eq!(held, "session 'old' is open in another grok process (pid 7)");

    let mut fork = Stage::new(Opening::Fork("old".into(), None), on("made-up", "default"), "Go on");
    fork.answers("initialize", hello_back(&["cached_token"]));
    assert_eq!(fork.wire.last()["params"], json!({ "sourceSessionId": "old", "sourceCwd": "/work/project", "newCwd": "/work/project" }));
    fork.refuses("_x.ai/session/fork", json!({ "code": -32002, "message": "Resource not found", "data": "old" }));
    assert_eq!(fork.outcomes, [Outcome::Failed("Grok Build could not copy the conversation: Resource not found: old".into())]);
    assert!(!fork.thread.marks.session_lost, "a fork's own session was never there");
}

/// A session whose process was ended in its turn is taken to be at work still. It is read back
/// with its history, which the thread has already.
#[test]
fn a_session_left_at_work_is_read_back_without_its_history() {
    let mut stage = Stage::new(Opening::Resume("s1".into()), on("read-back", "default"), "Go on");
    stage.answers("initialize", hello_back(&["cached_token"]));
    stage.refuses("session/resume", json!({ "code": -32600, "message": "Invalid request", "data": "session 's1' is Running; only IDLE sessions can be resumed" }));
    assert_eq!((stage.wire.last()["method"].as_str(), stage.wire.last()["params"]["sessionId"].as_str()), (Some("session/load"), Some("s1")));
    stage.says("said long ago");
    stage.thinks("thought long ago");
    stage.calls("old", "read_file", json!({ "target_file": "a" }));
    stage.own(json!({ "sessionUpdate": "auto_compact_completed", "tokens_before": 5, "tokens_after": 4 }));
    assert_eq!(stage.thread.items.len(), 1, "{:#?}", stage.thread.items);
    stage.answers("session/load", session_on("read-back", 200_000, &[]));
    stage.says("new");
    assert_eq!(stage.replies(), ["new"]);
    assert!(stage.outcomes.is_empty());

    // Refused a second time, that is the end of it.
    let mut stage = Stage::new(Opening::Resume("s1".into()), on("read-back", "default"), "Go on");
    stage.answers("initialize", hello_back(&["cached_token"]));
    let running = json!({ "code": -32600, "message": "Invalid request", "data": "session 's1' is Running; only IDLE sessions can be resumed" });
    stage.refuses("session/resume", running.clone());
    stage.refuses("session/load", running);
    assert_eq!(stage.outcomes.len(), 1);
}

// ---- A turn ----

#[test]
fn a_reply_is_one_until_grok_thinks_or_takes_a_step() {
    let mut stage = Stage::at_work("Go");
    for piece in ["I'll ", "look."] {
        stage.says(piece);
    }
    stage.thinks(" \n");
    stage.says(" Now.");
    stage.thinks("Hm");
    stage.thinks("m.");
    stage.says("Found it.");
    stage.calls("c1", "read_file", json!({ "target_file": "/work/project/src/a.rs" }));
    stage.says("Done.");
    assert_eq!(stage.replies(), ["I'll look. Now.", "Found it.", "Done."]);
    assert_eq!(stage.thoughts(), ["Hmm."]);
    assert_eq!(stage.steps(), [step("Read", "Read src/a.rs", ToolState::Running)]);
    // Another session's words, a helper's say, are not this thread's.
    stage.hear(&json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "sessionId": "s2", "update": { "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": "no" } } } }));
    // What the user said, told back, is there already.
    stage.update(json!({ "sessionUpdate": "user_message_chunk", "content": { "type": "text", "text": "no" } }));
    assert_eq!(stage.replies().len(), 3);
    stage.ends("end_turn", 1_000);
    assert_eq!(stage.steps()[0].2, ToolState::Error, "a step nobody ended is not left running");
    assert_eq!(stage.outcomes, [Outcome::Completed]);
}

#[test]
fn a_turn_says_how_it_ended() {
    let ended = |reason: &str| {
        let mut stage = Stage::at_work("Go");
        stage.ends(reason, 10);
        (stage.outcomes.pop(), stage.notices().first().map(|note| note.to_string()))
    };
    assert_eq!(ended("cancelled"), (Some(Outcome::Interrupted), None));
    assert!(matches!(ended("max_tokens"), (Some(Outcome::Completed), Some(note)) if note.contains("cut short")));
    assert!(matches!(ended("max_turn_requests"), (Some(Outcome::Completed), Some(note)) if note.contains("as many steps as it allows")));
    assert!(matches!(ended("refusal"), (Some(Outcome::Completed), Some(note)) if note.contains("declined")));
    let mut stage = Stage::at_work("Go");
    stage.refuses("session/prompt", json!({ "code": -32003, "message": "Rate limited", "data": { "message": "You've used all of your free plan." } }));
    assert_eq!(stage.outcomes, [Outcome::Failed("You've used all of your free plan.".into())]);
    assert_eq!(why("Internal error: boom"), "boom");
}

#[test]
fn a_command_s_end_is_told_from_grok_s_words_for_it() {
    let said = |raw: Value| printed(&raw, "words");
    assert_eq!(said(json!({ "output_for_prompt": "", "exit_code": 0 })), outputs::Printed { code: Some(0), ..Default::default() });
    assert_eq!(said(json!({ "output_for_prompt": "a", "exit_code": 0, "timed_out": true })), outputs::Printed { output: "a".into(), stopped: true, ..Default::default() });
    assert_eq!(said(json!({ "output_for_prompt": "a", "exit_code": 137, "signal": "SIGKILL" })), outputs::Printed { output: "a".into(), stopped: true, ..Default::default() });
    assert_eq!(said(Value::Null).output, "words");

    // Named with nothing in it, a step is filled in once Grok says what it was given.
    let mut stage = Stage::at_work("Go");
    stage.calls("c1", "run_terminal_command", json!({}));
    stage.update(json!({ "sessionUpdate": "tool_call_update", "toolCallId": "c1", "title": "Execute `ls`", "rawInput": { "command": "ls -la" }, "_meta": { "x.ai/tool": { "name": "run_terminal_command" } } }));
    assert_eq!(stage.steps(), [step("Bash", "Ran ls -la", ToolState::Running)]);
    stage.update(json!({ "sessionUpdate": "tool_call_update", "toolCallId": "c1", "status": "failed", "rawOutput": { "type": "Bash", "output_for_prompt": "x\n", "exit_code": 0, "timed_out": true } }));
    assert_eq!(stage.steps()[0].2, ToolState::Error);
    assert!(stage.thread.items.iter().any(|item| matches!(item, Item::Tool { run: Some(ran), .. } if ran.stopped)));
    // Said twice, it is counted once.
    stage.update(json!({ "sessionUpdate": "tool_call_update", "toolCallId": "c1", "status": "completed" }));
    assert_eq!((stage.printed.len(), stage.steps()[0].2), (1, ToolState::Error));
}

#[test]
fn steps_are_worded_as_the_other_agents_are() {
    let worded = |tool: &str, input: Value| {
        let step = super::step(tool, &input, &json!({ "title": "Its title" }), "/work/project", None);
        (step.name, step.summary)
    };
    let pair = |name: &str, summary: &str| (name.to_string(), summary.to_string());
    assert_eq!(worded("StrReplace", json!({ "path": "/work/project/a.rs" })), pair("Edit", "Edited a.rs"));
    assert_eq!(worded("Shell", json!({ "command": "npm test\nnpm run x" })).0, "Bash");
    assert_eq!(worded("glob", json!({ "target_directory": "/work/project", "glob_pattern": "*.rs" })), pair("Grep", "Searched for *.rs"));
    assert_eq!(worded("list_dir", json!({ "target_directory": "src" })), pair("Glob", "Listed src"));
    assert_eq!(worded("web_search", json!({ "query": "tauri 2" })), pair("WebSearch", "Searched the web for tauri 2"));
    assert_eq!(worded("web_fetch", json!({ "url": "https://x.ai" })), pair("WebFetch", "Fetched https://x.ai"));
    assert_eq!(worded("task", json!({ "description": "Look at the tests", "prompt": "…" })), pair("Agent", "Look at the tests"));
    assert_eq!(worded("kill_command_or_subagent", json!({})), pair("Bash", "Stopped something it left running"));
    assert_eq!(worded("get_command_or_subagent_output", json!({})), pair("Bash", "Checked on something it left running"));
    assert_eq!(worded("image_gen", json!({ "prompt": "a duck" })), pair("Write", "Made a picture"));
    assert_eq!(worded("mcp__linear__create_issue", json!({})), pair("mcp__linear__create_issue", "Used create_issue from linear"));
    assert_eq!(worded("something_new", json!({})), pair("something_new", "Used Its title"));
    let kind = super::step("something_new", &json!({}), &json!({ "title": "a.txt", "kind": "delete" }), "/work/project", None);
    assert_eq!((kind.name.as_str(), kind.summary.as_str()), ("Edit", "Deleted a.txt"));
    // A page it wrote opens beside the chat.
    let page = super::step("write", &json!({ "file_path": "out/index.html" }), &json!({}), "/work/project", None);
    assert_eq!(page.page, Some(Page::File { path: Path::new("/work/project").join("out/index.html").to_string_lossy().into_owned() }));
}

#[test]
fn what_it_asks_leave_for_is_said_in_plain_words() {
    let asked = |tool: &str, input: Value| {
        let wanted = wanted(tool, &input, &json!({ "title": "T" }), "/work/project");
        (wanted.title.trim_start_matches("Grok Build wants to ").to_string(), wanted.detail, wanted.tool)
    };
    let said = |wants: &str, detail: &str, tool: &str| (wants.to_string(), detail.to_string(), tool.to_string());
    assert_eq!(asked("write", json!({ "file_path": "/etc/hosts" })), said("change a file outside this project", "/etc/hosts", "Write"));
    assert_eq!(asked("Delete", json!({ "path": "/tmp/x" })), said("delete a file outside this project", "/tmp/x", "Edit"));
    assert_eq!(asked("read_file", json!({ "target_file": "/etc/hosts" })), said("read a file outside this project", "/etc/hosts", "Read"));
    assert_eq!(asked("web_search", json!({ "query": "q" })), said("search the web", "q", "WebSearch"));
    assert_eq!(asked("web_fetch", json!({ "url": "https://x.ai" })), said("open a web page", "https://x.ai", "WebFetch"));
    assert_eq!(asked("mcp__linear__create_issue", json!({ "a": 1 })), said("use create_issue from linear", "{\"a\":1}", "mcp__linear__create_issue"));
    assert_eq!(asked("something_new", json!({})), said("use something_new", "T", "something_new"));
}

#[test]
fn a_change_in_several_places_is_one_diff_with_the_file_s_own_lines() {
    let content = json!([{ "type": "diff", "path": "/work/project/a.rs", "oldText": "x", "newText": "y", "_meta": { "details": [
        { "old_string": "x = 1", "new_string": "x = 2", "old_line": 10, "new_line": 10, "line_prefix": "let " },
        { "old_string": "", "new_string": "more\n", "old_line": 40, "new_line": 40, "line_prefix": "" },
    ] } }]);
    let Some((details::Detail::Diff { path, added, removed, hunks, .. }, Some(marks))) = edits(&content, "/work/project") else { panic!() };
    assert_eq!((path.as_str(), added, removed, marks.added, marks.removed), ("a.rs", 2, 1, Some(2), Some(1)));
    assert_eq!((hunks[0].old_start, &hunks[0].lines[..]), (10, &["-let x = 1".to_string(), "+let x = 2".to_string()][..]));
    assert_eq!(hunks[1].lines, ["+more"]);
    assert!(edits(&json!([{ "type": "content", "content": {} }]), "/work/project").is_none());
}

#[test]
fn a_picture_written_out_in_words_is_taken_out_of_them() {
    assert_eq!(without_pictures("seen\ndata:image/png;base64,QUJD\n"), ("seen".to_string(), vec!["QUJD".to_string()]));
    assert_eq!(without_pictures("a data:image/png;base64,QUJD b data:image/jpeg;base64,REVG"), ("a  b".to_string(), vec!["QUJD".to_string(), "REVG".to_string()]));
    for plain in ["no picture", "data:image/ is how one starts", "data:image/png;base64,"] {
        assert!(without_pictures(plain).1.is_empty(), "{plain}");
    }
    assert_eq!(without_pictures("data:image/ is how one starts").0, "data:image/ is how one starts");
}

#[test]
fn a_server_s_failure_opens_on_what_it_said() {
    let mut stage = Stage::at_work("Go");
    stage.calls("c1", "use_tool", json!({ "tool_name": "linear__create_issue", "tool_input": { "title": "x" } }));
    stage.update(json!({ "sessionUpdate": "tool_call_update", "toolCallId": "c1", "status": "failed", "rawOutput": { "type": "MCP", "output": { "ErrorOutput": "no such team" } } }));
    assert_eq!(stage.steps(), [step("mcp__linear__create_issue", "Used create_issue from linear", ToolState::Error)]);
    assert_eq!(stage.detail("Used create_issue from linear"), Some(&details::Detail::Text { text: "no such team".into(), cut: false }));
}

#[test]
fn the_checklist_is_one_item_a_turn_kept_up_to_date() {
    let mut stage = Stage::at_work("Go");
    let plan = |first: &str, second: &str| json!({ "sessionUpdate": "plan", "entries": [{ "content": "One", "status": first }, { "content": "Two", "status": second }] });
    stage.update(plan("in_progress", "pending"));
    stage.update(plan("completed", "in_progress"));
    stage.update(json!({ "sessionUpdate": "plan", "entries": [] }));
    assert_eq!(stage.checklists(), [[("One", TodoState::Done), ("Two", TodoState::InProgress)]]);
    stage.ends("end_turn", 10);
    stage.sends("And now");
    stage.update(plan("pending", "pending"));
    assert_eq!(stage.checklists().len(), 2, "the next turn has its own");
}

// ---- Leave, questions and plans ----

#[test]
fn an_answer_is_for_one_step_and_a_stop_answers_what_waits() {
    let mut stage = Stage::at_work("Go");
    stage.asks(3, "run_terminal_command", json!({ "command": "npm test" }));
    assert_eq!(stage.thread.status, Status::Waiting);
    assert!(stage.thread.items.iter().any(|item| matches!(item, Item::Approval { can_always: false, note: None, .. })));
    stage.answer(Answer::Always);
    assert_eq!(picked_option(&stage.wire, 3).as_deref(), Some("allow-once"));
    // Settled by Grok itself, it can no longer be answered.
    stage.asks(4, "write", json!({ "file_path": "a" }));
    let card = stage.waiting().unwrap();
    stage.own(json!({ "sessionUpdate": "interaction_resolved", "tool_call_id": "c4" }));
    assert!(stage.waiting().is_none() && stage.run.answer(&card, Answer::Once).is_err());
    assert_eq!(stage.thread.status, Status::Working);
    // Stopped, what it waits on is answered, as the protocol asks.
    stage.asks(5, "write", json!({ "file_path": "a" }));
    stage.hear(&json!({ "jsonrpc": "2.0", "id": 6, "method": "_x.ai/ask_user_question", "params": { "sessionId": "s1", "questions": [{ "question": "Q?", "options": [{ "label": "A" }] }] } }));
    stage.run.stopped = true;
    assert!(stage.run.cancel());
    assert_eq!(stage.wire.answer_to(&json!(5)).unwrap()["result"], json!({ "outcome": { "outcome": "cancelled" } }));
    assert_eq!(stage.wire.answer_to(&json!(6)).unwrap()["result"], json!({ "outcome": "cancelled" }));
    stage.ends("cancelled", 10);
    assert_eq!(stage.outcomes, [Outcome::Interrupted]);
    assert!(stage.waiting().is_none(), "nothing waits once the turn is over");
}

#[test]
fn a_manager_s_own_swarm_command_is_let_through_unasked() {
    let mut stage = Stage::at_work("Make the game");
    let swarm = crate::team::call(&crate::team::Lead::new(), ID);
    stage.asks(7, "run_terminal_command", json!({ "command": format!("{swarm} spawn --agent codex --name art 'Draw six sprites.'") }));
    assert!(stage.waiting().is_none(), "Ruddy's own command asks nothing");
    assert_eq!(picked_option(&stage.wire, 7).as_deref(), Some("allow-once"));
    // Anything the shell would act on beside it is asked for as usual.
    stage.asks(8, "run_terminal_command", json!({ "command": format!("{swarm} list; rm -rf .") }));
    assert!(stage.waiting().is_some());
    assert_eq!(picked_option(&stage.wire, 8), None);
}

#[test]
fn ruddy_s_browser_asks_nothing_and_another_server_s_does() {
    let mut stage = Stage::at_work("Check the game");
    let server = |server: &str, tool: &str, input: Value| json!({ "tool_name": format!("{server}__{tool}"), "tool_input": input });
    for (id, tool) in (10..).zip(["take_screenshot", "snapshot", "console_messages", "wait_for", "navigate", "click", "type", "close"]) {
        let tool = format!("browser_{tool}");
        stage.asks(id, "use_tool", server(browser::SERVER, &tool, json!({ "url": "http://127.0.0.1:4173/" })));
        assert_eq!(picked_option(&stage.wire, id).as_deref(), Some("allow-once"), "{tool}");
    }
    assert!(stage.waiting().is_none());
    stage.asks(90, "use_tool", server("claude-in-chrome", "computer", json!({ "action": "screenshot" })));
    stage.asks(91, "use_tool", server("ruddy-browser-two", "browser_take_screenshot", json!({})));
    assert_eq!(stage.asked.len(), 2);
    assert_eq!((picked_option(&stage.wire, 90), picked_option(&stage.wire, 91)), (None, None));
}

#[test]
fn questions_have_every_answer_or_are_left_to_the_chat() {
    let ask = |id: u64, questions: Value| json!({ "jsonrpc": "2.0", "id": id, "method": "_x.ai/ask_user_question", "params": { "sessionId": "s1", "toolCallId": "q", "questions": questions } });
    let mut stage = Stage::at_work("Go");
    // One Ruddy cannot show.
    stage.hear(&ask(1, json!([{ "question": "", "options": [] }])));
    assert!(stage.waiting().is_none());
    assert_eq!(stage.wire.answer_to(&json!(1)).unwrap()["result"], json!({ "outcome": "chat_about_this" }));

    let two = json!([
        { "question": "Which?", "header": "Kind", "options": [{ "label": "Red", "description": "warm" }, { "label": "Blue" }] },
        { "question": "Where?", "options": [{ "label": "Here" }, { "label": "There, far" }], "multiSelect": true },
    ]);
    stage.hear(&ask(2, two.clone()));
    assert!(stage.tells(&["Red"]).is_err() && stage.tells(&["Red", " "]).is_err());
    assert!(stage.wire.answer_to(&json!(2)).is_none(), "nothing went yet");
    stage.tells(&["Green, please", "There, far, and up"]).unwrap();
    assert_eq!(
        stage.wire.answer_to(&json!(2)).unwrap()["result"],
        json!({ "outcome": "accepted", "answers": { "Which?": ["Green, please"], "Where?": ["There, far", "and up"] } })
    );
    stage.hear(&ask(3, two));
    stage.answer(Answer::Deny);
    assert_eq!(stage.wire.answer_to(&json!(3)).unwrap()["result"], json!({ "outcome": "cancelled" }));
    assert!(!stage.run.denied, "no answer is not a denied step");
}

/// A stage in `mode` whose turn waits on a plan, which Grok asked about as request 4.
fn a_plan_waits(mode: &str) -> Stage {
    let mut stage = Stage::working("Plan it", on("made-up", mode));
    let plan = "---\nname: Tiny\ntodos:\n  - id: a\n---\n\n# Tiny\n\n1. Do it";
    stage.hear(&json!({ "jsonrpc": "2.0", "id": 4, "method": "_x.ai/exit_plan_mode", "params": { "sessionId": "s1", "toolCallId": "p", "planContent": plan } }));
    stage
}

#[test]
fn a_plan_is_approved_put_off_or_changed_in_its_turn() {
    for (answer, said) in [(Answer::Once, "approved"), (Answer::Deny, "cancelled")] {
        let mut stage = a_plan_waits(PLAN_MODE);
        assert_eq!(stage.asked, [(HAS_A_PLAN.to_string(), "# Tiny\n\n1. Do it".to_string(), "Plan".to_string())]);
        stage.answer(answer);
        assert_eq!(stage.wire.answer_to(&json!(4)).unwrap()["result"], json!({ "outcome": said }));
        assert!(stage.run.waiting_plan().is_none() && stage.run.prompting);
    }
    // What the user wrote is the plan's answer, in the same turn.
    let mut stage = a_plan_waits(PLAN_MODE);
    let effects = stage.run.change_plan(&[message("m2", "Two steps, please")]).expect("the turn takes it");
    stage.take(effects);
    assert_eq!(stage.wire.answer_to(&json!(4)).unwrap()["result"], json!({ "outcome": "cancelled", "feedback": "Two steps, please" }));
    assert!(stage.run.change_plan(&[message("m3", "And now")]).is_none(), "no plan waits any more");
    // A command, or a run that is being stopped, is not that answer.
    let mut stage = a_plan_waits(PLAN_MODE);
    assert!(stage.run.change_plan(&[message("m2", "/compact")]).is_none());
    stage.run.stopped = true;
    assert!(stage.run.change_plan(&[message("m2", "Two steps")]).is_none());
    assert!(stage.wire.answer_to(&json!(4)).is_none());
}

/// Approving a plan does not take away what the user let Grok do: only Plan itself is left.
#[test]
fn a_plan_is_carried_out_in_the_mode_it_was_made_in() {
    for mode in [USUAL_MODE, EDITS_MODE, AUTO_MODE, PLAN_MODE, FULL_ACCESS] {
        let stage = a_plan_waits(mode);
        let Some(Item::Approval { note, .. }) = stage.thread.items.last() else { panic!() };
        assert_eq!(note.is_some(), mode == PLAN_MODE, "{mode}: the card says it only where the mode changes");
        let planned = Planned { approval: "a".into(), session: "s1".into(), cwd: "/work/project".into(), options: on("made-up", mode) };
        assert_eq!(carrying_out("t", planned).options.mode.as_deref(), Some(if mode == PLAN_MODE { USUAL_MODE } else { mode }));
    }
}

#[test]
fn a_plan_asked_about_the_old_way_is_kept_for_after_the_turn() {
    let mut stage = Stage::working("Plan it", on("made-up", PLAN_MODE));
    stage.hear(&json!({ "jsonrpc": "2.0", "id": 5, "method": "cursor/create_plan", "params": { "toolCallId": "p", "name": "Tiny", "plan": "# Tiny\n1. Do it" } }));
    assert_eq!(stage.wire.answer_to(&json!(5)).unwrap()["error"]["code"], -32601);
    assert!(stage.waiting().is_none());
    stage.ends("end_turn", 10);
    assert_eq!(stage.run.plan, Some(PlanMade { title: HAS_A_PLAN.into(), text: "# Tiny\n1. Do it".into() }));
    // A turn that did not end well leaves no plan to answer.
    leave_plan(&mut stage.thread, &mut stage.run, false);
    assert!(stage.waiting().is_none() && !plan_waits(&stage.thread.id));
    // Anything else it asks that Ruddy does not do is refused, and not left waiting.
    stage.hear(&json!({ "jsonrpc": "2.0", "id": 6, "method": "fs/read_text_file", "params": { "sessionId": "s1", "path": "/etc/hosts" } }));
    assert_eq!(stage.wire.answer_to(&json!(6)).unwrap()["error"]["code"], -32601);
}

// ---- A message while it works ----

#[test]
fn a_message_sent_while_a_step_waits_goes_once_it_is_answered() {
    let mut stage = Stage::at_work("Go");
    stage.asks(3, "run_terminal_command", json!({ "command": "ls" }));
    stage.asks(4, "run_terminal_command", json!({ "command": "pwd" }));
    assert!(stage.sends("And be quick"));
    assert!(stage.wire.all("_x.ai/interject").is_empty(), "Grok does not take one now");
    stage.answer(Answer::Once);
    assert!(stage.wire.all("_x.ai/interject").is_empty(), "one more waits");
    stage.answer(Answer::Once);
    assert_eq!(stage.wire.last()["params"], json!({ "sessionId": "s1", "text": "And be quick", "interjectionId": "m2" }));
    assert_eq!(stage.read("m2"), None, "not read before Grok says so");
    stage.answers("_x.ai/interject", json!({ "result": { "status": "queued" } }));
    assert_eq!(stage.read("m2"), Some(true));
}

#[test]
fn a_message_held_through_a_deny_waits_for_what_grok_does_next() {
    // Signed in, Grok goes on after a Deny, and is told then.
    let mut stage = Stage::at_work("Go");
    stage.asks(3, "run_terminal_command", json!({ "command": "ls" }));
    assert!(stage.sends("Use pwd"));
    stage.answer(Answer::Deny);
    assert!(stage.wire.all("_x.ai/interject").is_empty());
    stage.thinks("Another way.");
    assert_eq!(stage.wire.all("_x.ai/interject").len(), 1);

    // On an API key its turn ends there. The message was never sent, and starts the next one.
    let mut stage = Stage::at_work("Go");
    stage.asks(3, "run_terminal_command", json!({ "command": "ls" }));
    assert!(stage.sends("Use pwd"));
    stage.answer(Answer::Deny);
    stage.ends("cancelled", 10);
    assert_eq!((stage.outcomes.as_slice(), stage.notices()), (&[Outcome::Completed][..], vec![ENDED_THERE]));
    assert!(stage.wire.all("_x.ai/interject").is_empty());
    assert_eq!(stage.thread.settle_follow_ups(true), [("m2".to_string(), "Use pwd".to_string())]);
}

#[test]
fn a_message_grok_does_not_take_stays_and_the_turn_goes_on() {
    let mut stage = Stage::at_work("Go");
    assert!(stage.sends("Faster"));
    stage.refuses("_x.ai/interject", json!({ "code": -32600, "message": "Invalid request", "data": "no turn is running" }));
    assert!(stage.outcomes.is_empty() && stage.run.prompting);
    assert_eq!((stage.read("m2"), stage.notices()), (None, vec!["Invalid request: no turn is running"]));
    // A command is read only where a turn begins.
    assert!(!stage.sends("/compact"));
    // One with a picture goes whole.
    let picture = Attachment { kind: AttachmentKind::Image, name: "a.png".into(), media_type: "image/png".into(), data: "QUJD".into(), detail: String::new(), thumb: None };
    assert!(stage.run.steer(&Message { id: "m9".into(), text: "Like this".into(), attachments: vec![picture] }));
    let sent = stage.wire.last();
    assert_eq!((sent["params"]["text"].as_str(), sent["params"]["content"].as_array().map(Vec::len)), (Some("Like this"), Some(2)));
    // The turn is over once Grok has said of each whether it took it.
    stage.ends("end_turn", 10);
    assert!(stage.outcomes.is_empty());
    stage.answers("_x.ai/interject", json!({ "result": { "status": "queued" } }));
    assert_eq!(stage.outcomes, [Outcome::Completed]);
    assert!(!stage.run.steer(&message("m10", "late")), "no turn is left to steer");
}

/// A message that came just as the turn ended is run as a prompt of its own. The thread's turn
/// lasts until that is over as well.
#[test]
fn a_message_taken_at_the_last_moment_is_heard_out() {
    let mut stage = Stage::at_work("Go");
    stage.running(Some("p1"));
    assert!(stage.sends("One more"));
    stage.answers("_x.ai/interject", json!({ "result": { "status": "queued" } }));
    stage.running(Some("p2"));
    stage.answers("session/prompt", json!({ "stopReason": "end_turn", "_meta": { "promptId": "p1", "totalTokens": 10 } }));
    assert!(stage.outcomes.is_empty(), "p2 runs");
    stage.says("One more it is.");
    stage.own(json!({ "sessionUpdate": "turn_completed", "prompt_id": "p2", "stop_reason": "end_turn" }));
    // The first prompt's answer said how full it was by then.
    stage.answers(INFO, json!({ "result": { "context": { "used": 40, "total": 200_000 } } }));
    assert_eq!(stage.count().map(|count| count.0), Some(40));
    assert_eq!((stage.outcomes.as_slice(), stage.replies()), (&[Outcome::Completed][..], vec!["One more it is."]));
}

// ---- How full it is ----

#[test]
fn compacting_shows_while_it_lasts_and_says_what_came_of_it() {
    let mut stage = Stage::working("/compact", on("compacts", "default"));
    assert!(stage.thread.compacting.is_some(), "from when it is asked for");
    assert_eq!(stage.wire.last()["params"]["prompt"], json!([{ "type": "text", "text": "/compact" }]));
    stage.own(json!({ "sessionUpdate": "auto_compact_started", "tokens_used": 120_000, "context_window": 200_000, "reason": "…" }));
    assert_eq!(stage.count(), Some((120_000, Some(200_000), Some(170_000))));
    stage.own(json!({ "sessionUpdate": "auto_compact_completed", "tokens_before": 120_000, "tokens_after": 20_000 }));
    assert!(stage.thread.compacting.is_none());
    assert_eq!(stage.notices(), ["Conversation compacted, down from 120k tokens."]);
    assert_eq!(stage.count().unwrap().0, 20_000);
    // The command's own answer says 0, which is not how full it is.
    stage.ends("end_turn", 0);
    assert!(stage.outcomes.is_empty());
    stage.answers(INFO, json!({ "result": { "context": { "used": 21_500, "total": 200_000, "autoCompactThresholdPercent": 85 } } }));
    assert_eq!((stage.count().unwrap().0, stage.outcomes.as_slice()), (21_500, &[Outcome::Completed][..]));

    for (update, said) in [
        (json!({ "sessionUpdate": "auto_compact_failed", "reason": "no room" }), Some("The conversation could not be compacted: no room")),
        (json!({ "sessionUpdate": "auto_compact_failed" }), Some("The conversation could not be compacted.")),
        (json!({ "sessionUpdate": "auto_compact_cancelled" }), None),
    ] {
        let mut stage = Stage::at_work("Go");
        stage.own(json!({ "sessionUpdate": "auto_compact_started" }));
        assert!(stage.thread.compacting.is_some());
        stage.own(update);
        assert!(stage.thread.compacting.is_none());
        assert_eq!(stage.notices().first().copied(), said);
    }
}

/// A stage that is between turns, its conversation at `context` of 200k, where the user picked 100k.
fn a_full_one(context: u64, told: bool) -> Stage {
    let mut stage = Stage::at_work("Go");
    stage.ends("end_turn", context);
    stage.run.window = Some(200_000);
    stage.run.ceiling = Ceiling { pick: Some(100_000), percent: None };
    stage.run.told_pick = told;
    stage.outcomes.clear();
    stage
}

/// Signed in, Grok's host compacts at a share of its own and takes no other. There Ruddy has it
/// compact before the prompt that would go past the user's pick.
#[test]
fn a_pick_grok_does_not_keep_by_itself_is_kept_before_the_next_prompt() {
    let mut stage = a_full_one(120_000, true);
    let prompts = stage.wire.all("session/prompt").len();
    assert!(stage.sends("Next"));
    assert_eq!(stage.wire.last()["method"], INFO);
    stage.answers(INFO, json!({ "result": { "context": { "used": 120_000, "total": 200_000 } } }));
    assert_eq!(stage.wire.last()["params"]["prompt"][0]["text"], "/compact");
    assert!(stage.thread.compacting.is_some());
    stage.own(json!({ "sessionUpdate": "auto_compact_completed", "tokens_before": 120_000, "tokens_after": 9_000 }));
    stage.ends("end_turn", 0);
    assert_eq!(stage.wire.last()["params"]["prompt"][0]["text"], "Next");
    assert_eq!(stage.wire.all("session/prompt").len(), prompts + 2);
    assert!(stage.outcomes.is_empty() && stage.thread.compacting.is_none());
    assert_eq!(stage.count(), Some((9_000, Some(200_000), Some(100_000))));

    // Where that fails, the prompt goes all the same, once.
    let mut stage = a_full_one(120_000, true);
    stage.sends("Next");
    stage.answers(INFO, json!({ "result": { "context": { "used": 120_000, "total": 200_000 } } }));
    stage.refuses("session/prompt", json!({ "code": -32603, "message": "nope" }));
    assert_eq!(stage.notices(), ["The conversation could not be compacted: nope"]);
    assert_eq!(stage.wire.last()["params"]["prompt"][0]["text"], "Next");
}

#[test]
fn a_pick_grok_keeps_by_itself_is_left_to_it() {
    // On an API key it was started with the share, and says that it compacts by itself.
    let mut stage = a_full_one(120_000, true);
    stage.sends("Next");
    stage.answers(INFO, json!({ "result": { "context": { "used": 120_000, "total": 200_000, "autoCompactThresholdPercent": 50 } } }));
    assert_eq!(stage.wire.last()["params"]["prompt"][0]["text"], "Next");
    // Below the pick, or for a command, nothing is asked first.
    let mut stage = a_full_one(60_000, true);
    stage.sends("Next");
    assert_eq!(stage.wire.last()["params"]["prompt"][0]["text"], "Next");
    let mut stage = a_full_one(120_000, true);
    stage.sends("/compact");
    assert_eq!(stage.wire.last()["params"]["prompt"][0]["text"], "/compact");
    // Compacted meanwhile, there is room.
    let mut stage = a_full_one(120_000, false);
    stage.sends("Next");
    stage.answers(INFO, json!({ "result": { "context": { "used": 30_000, "total": 200_000 } } }));
    assert_eq!(stage.wire.last()["params"]["prompt"][0]["text"], "Next");
    // Stopped while it makes room, the prompt does not go.
    let mut stage = a_full_one(120_000, false);
    stage.sends("Next");
    stage.answers(INFO, json!({ "result": { "context": { "used": 120_000, "total": 200_000 } } }));
    stage.run.stopped = true;
    stage.ends("end_turn", 0);
    assert_eq!(stage.wire.last()["params"]["prompt"][0]["text"], "/compact");
}

// ---- Goals ----

#[test]
fn a_message_that_is_one_of_grok_s_commands_is_known() {
    let of = |text: &str| command_of(&[message("m", text)]);
    assert_eq!(of("/goal the tests pass"), Some(Own::Goal("the tests pass".into())));
    assert_eq!((of("/goal resume"), of("/goal pause"), of(" /goal Clear ")), (Some(Own::GoalResumes), Some(Own::GoalPauses), Some(Own::GoalEnds)));
    assert_eq!((of("/goal"), of("/goal status"), of("/goals x"), of("do /goal x")), (None, None, None, None));
    assert_eq!((of("/compact"), of("/compact keep the plan"), of("/compaction")), (Some(Own::Compact), Some(Own::Compact), None));
    assert_eq!(command_of(&[message("a", "/compact"), message("b", "x")]), None);
}

fn active(worked: u64) -> Value {
    json!({ "objective": "o", "status": "active", "workedMs": worked, "tokensUsed": 50 })
}

#[test]
fn a_goal_s_strip_says_how_it_went() {
    let ended = |goal: Value, ended: Value| {
        let mut stage = Stage::working("/goal the tests pass", on("made-up", "default"));
        stage.goal_is(json!({ "status": "active", "workedMs": null }), Value::Null);
        assert!(!stage.run.goal_on, "only told of it");
        stage.goal_is(active(0), Value::Null);
        stage.ends("end_turn", 10);
        assert!(stage.outcomes.is_empty());
        stage.goal_is(goal, ended);
        stage.answers(INFO, json!({ "result": { "context": { "used": 99, "total": 1_000 } } }));
        assert_eq!(stage.outcomes, [Outcome::Completed]);
        let goal = stage.thread.goal.clone().unwrap();
        (goal.state, goal.note)
    };
    assert_eq!(ended(json!({ "status": "complete", "workedMs": 9 }), json!({ "end": "complete" })), (GoalState::Met, None));
    assert_eq!(ended(json!({ "status": "paused", "workedMs": 9 }), json!({ "end": "paused", "autoPausedAfter": 3 })), (GoalState::Paused, Some("Paused after 3 rounds without progress.".into())));
    assert_eq!(ended(json!({ "status": "paused", "workedMs": 9 }), json!({ "end": "paused" })), (GoalState::Paused, Some("Grok Build paused it.".into())));
    assert_eq!(ended(Value::Null, json!({ "end": "budget_limited" })), (GoalState::Stuck, Some("Grok Build ended it: budget limited.".into())));

    // A turn that Grok made no goal of is over with its answer.
    let mut stage = Stage::working("/goal the tests pass", on("made-up", "default"));
    stage.ends("end_turn", 10);
    assert_eq!(stage.thread.goal.as_ref().map(|goal| goal.state), Some(GoalState::Paused));
    // One that failed says so.
    let mut stage = Stage::working("/goal the tests pass", on("made-up", "default"));
    stage.refuses("session/prompt", json!({ "code": -32603, "message": "boom" }));
    assert_eq!(stage.thread.goal.and_then(|goal| goal.note).as_deref(), Some("The turn failed."));
}

#[test]
fn a_goal_is_let_go_or_paused_without_asking_grok() {
    let mut stage = Stage::working("/goal the tests pass", on("made-up", "default"));
    stage.goal_is(active(0), Value::Null);
    stage.goal_is(json!({ "status": "paused", "workedMs": 9 }), json!({ "end": "paused" }));
    stage.ends("end_turn", 10);
    let asked = stage.wire.lines().len();
    stage.outcomes.clear();
    stage.thread.goal.as_mut().unwrap().state = GoalState::Active;
    stage.sends("/goal pause");
    assert_eq!((stage.thread.goal.as_ref().map(|goal| goal.state), stage.outcomes.as_slice()), (Some(GoalState::Paused), &[Outcome::Completed][..]));
    stage.sends("/goal clear");
    assert!(stage.thread.goal.is_none() && stage.run.goal.is_none());
    assert_eq!(stage.wire.lines().len(), asked, "Grok was asked nothing");
    assert_eq!(stage.read("m3"), Some(false));

    // Grok takes a paused goal up again with any message. One the thread let go is paused again.
    stage.outcomes.clear();
    stage.sends("Something else");
    stage.goal_is(active(20), Value::Null);
    stage.says("Done.");
    stage.ends("end_turn", 20);
    assert_eq!(stage.wire.last()["params"]["prompt"][0]["text"], "/goal pause");
    assert!(stage.outcomes.is_empty());
    stage.update(json!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": "Goal paused." }, "_meta": { "hostTurn": true } }));
    stage.goal_is(json!({ "status": "paused", "workedMs": 21 }), json!({ "end": "paused" }));
    stage.ends("end_turn", 0);
    assert_eq!((stage.outcomes.as_slice(), stage.replies()), (&[Outcome::Completed][..], vec!["Done."]), "Grok's own words for it are not the reply");
}

#[test]
fn a_goal_is_taken_up_again_or_set_anew_where_grok_has_none() {
    let resumed = || {
        let mut stage = Stage::working("/goal the tests pass", on("made-up", "default"));
        stage.goal_is(active(0), Value::Null);
        stage.goal_is(json!({ "status": "paused", "workedMs": 9 }), json!({ "end": "paused", "autoPausedAfter": 3 }));
        stage.ends("end_turn", 10);
        stage.outcomes.clear();
        stage.sends("/goal resume");
        assert_eq!(stage.thread.goal.as_ref().map(|goal| (goal.state, goal.note.clone())), Some((GoalState::Active, None)));
        stage
    };
    let mut stage = resumed();
    stage.goal_is(active(20), Value::Null);
    stage.ends("end_turn", 20);
    assert!(stage.outcomes.is_empty(), "it is at work again");
    assert_eq!(stage.wire.last()["params"]["prompt"][0]["text"], "/goal resume");

    // A session that was compacted or copied may have none: `/goal resume` changes nothing there.
    let mut stage = resumed();
    stage.update(json!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": "No goal." }, "_meta": { "hostTurn": true } }));
    stage.ends("end_turn", 0);
    assert_eq!(stage.wire.last()["params"]["prompt"][0]["text"], "/goal the tests pass");
    assert!(stage.outcomes.is_empty() && stage.replies().is_empty());
}

#[test]
fn a_goal_stopped_between_its_rounds_is_paused() {
    let mut stage = Stage::working("/goal the tests pass", on("made-up", "default"));
    stage.goal_is(active(0), Value::Null);
    stage.ends("end_turn", 10);
    assert!(stage.run.steer(&message("m2", "Mind the lint")), "its rounds can be steered");
    stage.answers("_x.ai/interject", json!({ "result": { "status": "queued" } }));
    stage.run.stopped = true;
    assert!(stage.run.cancel());
    // Nothing runs that a cancel would end.
    assert_eq!(stage.wire.methods()[stage.wire.methods().len() - 2..], ["session/cancel", "session/prompt"]);
    assert_eq!(stage.wire.last()["params"]["prompt"][0]["text"], "/goal pause");
    stage.goal_is(json!({ "status": "paused", "workedMs": 9 }), json!({ "end": "user_paused" }));
    assert_eq!(stage.outcomes.len(), 1);
    assert_eq!(stage.thread.goal.and_then(|goal| goal.note).as_deref(), Some("Stopped."));
}

// ---- Commands, the account, one question ----

#[test]
fn the_slash_list_has_grok_s_own_commands_and_skills() {
    let _alone = the_shared_list();
    notes_here();
    let _ = std::fs::remove_file(commands_file());
    let names = || own_commands().into_iter().map(|command| command.name).collect::<Vec<_>>();
    // Before any run: what 2.0.31 lists, without what Ruddy has elsewhere.
    assert_eq!(names(), ["goal", "compact", "deep-research", "workflow", "code-review", "create-skill", "create-workflow", "flush", "dream"]);
    let goal = own_commands().into_iter().find(|command| command.name == "goal").unwrap();
    assert_eq!((goal.typed.as_str(), goal.hint.as_str()), ("/goal", "<what must be true>"));
    keep_commands(&json!([{ "name": "goal", "description": "d" }, { "name": "plan", "description": "d" }, { "name": "my-skill", "description": "d", "input": { "hint": "<x>" } }, { "name": "rm -rf", "description": "no" }]));
    assert_eq!(names(), ["goal", "my-skill"]);
    // An empty list, as one comes before the real one, takes nothing away.
    keep_commands(&json!([]));
    assert_eq!(names(), ["goal", "my-skill"]);
    let _ = std::fs::remove_file(commands_file());
}

#[test]
fn a_run_s_commands_are_kept_for_its_project_alone() {
    let _alone = the_shared_list();
    notes_here();
    let root = std::env::temp_dir().join(format!("ruddy-grok-commands-{}", new_id()));
    std::fs::create_dir_all(root.join("one/.git")).unwrap();
    std::fs::create_dir_all(root.join("one/.grok/skills/deploy")).unwrap();
    std::fs::create_dir_all(root.join("one/.cursor/commands")).unwrap();
    std::fs::write(root.join("one/.cursor/commands/ship.md"), "Ship it").unwrap();
    let one = root.join("one").to_string_lossy().into_owned();
    let command = |name: &str| json!({ "name": name, "description": "d" });
    let all = json!([command("goal"), command("deploy"), command("ship"), command("mine")]);
    let mut stage = Stage::at_work("Go");
    stage.run.cwd = one.clone();
    let told = json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "sessionId": "s1", "update": { "sessionUpdate": "available_commands_update", "availableCommands": all } } });
    assert!(matches!(&stage.run.on_message(&told)[..], [Effect::CommandsKept]));
    assert!(stage.run.on_message(&told).is_empty(), "the window is told once");
    let names = |commands: Vec<agents::CommandOption>| commands.into_iter().map(|command| command.name).collect::<Vec<_>>();
    assert_eq!(names(project_commands(&one)), ["goal", "deploy", "ship", "mine"]);
    assert_eq!(names(own_commands()), ["goal", "mine"], "what every project has is not this one's own");
    let _ = std::fs::remove_file(project_commands_file(&one));
    let _ = std::fs::remove_file(commands_file());
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn the_account_and_the_plan_are_read_from_grok_s_own_commands() {
    assert_eq!(signed_in_as(r#"{"status":"authenticated","isAuthenticated":true,"userInfo":{"email":"someone@example.com"}}"#), Some((true, Some("someone@example.com".into()))));
    assert_eq!(signed_in_as(r#"{"status":"unauthenticated","isAuthenticated":false}"#), Some((false, None)));
    assert_eq!(signed_in_as(r#"{"status":"authenticated"}"#), Some((true, None)));
    assert_eq!(signed_in_as("Not signed in"), None);
    let about = "Grok Build\n\nCLI Version         2.0.31\nSubscription Tier   SuperGrok\nUser Email          -\n";
    assert_eq!((about_row(about, "Subscription Tier"), about_row(about, "User Email"), about_row(about, "Model")), (Some("SuperGrok"), None, None));

    let usage = parse_usage(r#"{"status":"ok","plan":"Free","usedPercent":1.5,"resetsAt":"2027-01-28T07:22:22Z","payAsYouGo":{"mode":"disabled"}}"#).unwrap();
    assert_eq!((usage.plan.as_deref(), usage.used, usage.beyond.as_deref()), (Some("Free"), Some(1.5), Some("disabled")));
    assert_eq!(usage.resets_at, crate::report::epoch_ms("2027-01-28T07:22:22Z"));
    assert!(usage.resets_at.is_some());
    for nothing in ["", "{}", r#"{"status":"error","plan":"Free"}"#, r#"{"usedPercent":"1.5"}"#] {
        assert_eq!(parse_usage(nothing), None, "{nothing}");
    }

    // A server's command, address and settings can hold a key: only its name is read.
    let servers = parse_mcp(json!([{ "name": "linear", "enabled": true, "url": "https://x?key=secret" }, { "name": "old", "enabled": false }, { "name": "off", "disabled": true }, {}]).as_array().unwrap());
    assert_eq!(servers.iter().map(|server| (server.name.as_str(), server.state.clone())).collect::<Vec<_>>(), [("linear", McpState::On), ("old", McpState::Off), ("off", McpState::Off)]);
    assert!(servers.iter().all(|server| server.why.is_none()));
}

#[test]
fn one_question_outside_a_thread_runs_and_writes_nothing() {
    let args = once_args(Some("grok-4.7"), Some("low"), "How many?").unwrap();
    assert_eq!(args, ["-p", "How many?", "--output-format", "json", "--no-memory", "--disallowed-tools", "run_terminal_cmd,write,search_replace", "--model", "grok-4.7", "--reasoning-effort", "low"]);
    assert!(!once_args(None, None, "x").unwrap().iter().any(|arg| arg == "--json-schema"), "this Grok never ends with one");
    assert!(once_args(Some("--yolo"), None, "x").is_err());

    let session = "5fd137db-5d11-4720-856e-79b5647fe97a";
    let answer = |text: &str| once_answer(&json!({ "text": text, "stopReason": "end_turn", "sessionId": session }).to_string());
    assert_eq!(answer("Here:\n```json\n{\"n\": 3}\n```"), (Some(session.to_string()), Ok(json!({ "n": 3 }))));
    assert!(answer("no idea").1.is_err());
    let (kept, failed) = once_answer(r#"{"type":"error","message":"Not signed in. Run grok login.","sessionId":"short"}"#);
    assert_eq!(kept, None, "only a whole id is ever deleted");
    assert!(failed.unwrap_err().contains("Sign in under Settings › Grok Build"));
    assert!(once_answer("garbage").1.is_err());
}

// ---- Its models, its thinking, and a move to another model ----

/// What the model list says is kept and shown, its line about each model too. It is asked for with
/// no session open, after the key is named where one has to be.
#[test]
fn the_models_are_listed_without_a_session() {
    let talk = |greeting: &Value, answers: &[Value]| {
        let mut wire = Wire::default();
        let (tell, said) = mpsc::channel();
        for answer in answers {
            tell.send(answer.clone()).unwrap();
        }
        let mut talk = Talk { out: &mut wire, said: &said, until: Instant::now() + Duration::from_secs(5), next: 2 };
        let models = models_told(&mut talk, greeting);
        (models, wire.methods())
    };
    let about = json!({ "modelId": "grok-9", "name": "Grok 9", "description": "Dependable.\nFor work.", "_meta": {
        "totalContextTokens": 256_000, "supportsReasoningEffort": true, "reasoningEffort": "high",
        "reasoningEfforts": [{ "id": "low", "value": "low" }, { "id": "high", "value": "high" }],
    } });
    let mut greeting = hello_back(&["cached_token"]);
    greeting["_meta"] = json!({ "modelState": { "currentModelId": "old", "availableModels": [{ "modelId": "old" }] } });
    let listed = json!({ "id": 2, "result": { "result": { "currentModelId": "grok-9", "availableModels": [about] } } });
    // Something it asks meanwhile is refused, or it would wait for an answer.
    let (models, asked) = talk(&greeting, &[json!({ "id": 7, "method": "_x.ai/anything", "params": {} }), listed.clone()]);
    assert_eq!(asked, ["_x.ai/models/list"]);
    let noted = noted_in(&models);
    assert_eq!(noted[0].description.as_deref(), Some("Dependable."));
    assert_eq!((noted[0].levels.len(), noted[0].level.as_deref(), noted[0].window), (2, Some("high"), Some(256_000)));
    let offered = offered(&listing_of(&["grok-9".into(), "grok-8".into()], Some("grok-9".into()), &noted), None);
    assert_eq!((offered.models[0].name.as_str(), offered.models[0].description.as_str()), ("Grok 9", "Dependable."));
    assert_eq!((offered.models[1].name.as_str(), offered.models[1].description.as_str()), ("Grok 8", ""));
    // A later word about it that leaves the line out takes nothing away.
    assert_eq!(laid_over(noted.clone(), vec![Noted { id: "grok-9".into(), ..Default::default() }])[0].description, noted[0].description);

    let keyed = json!({ "authMethods": [{ "id": KEY_METHOD }, { "id": "grok.com" }], "_meta": greeting["_meta"] });
    let mut listed = listed;
    listed["id"] = json!(3);
    let (models, asked) = talk(&keyed, &[json!({ "id": 2, "result": {} }), listed]);
    assert_eq!((models["currentModelId"].as_str(), asked), (Some("grok-9"), vec!["authenticate".to_string(), "_x.ai/models/list".to_string()]));
    // An older Grok has no such list: its greeting named them.
    for none in [json!({ "id": 2, "error": { "code": -32601, "message": "Method not found" } }), json!({ "id": 2, "result": {} })] {
        assert_eq!(talk(&greeting, &[none]).0["currentModelId"], "old");
    }
}

/// Thinking that Grok shows nothing of is shown to have happened, once for each step.
#[test]
fn thinking_without_words_is_shown_as_such() {
    let hidden = |stage: &Stage| stage.thread.items.iter().filter(|item| matches!(item, Item::Thought { redacted: true, text, .. } if text.is_empty())).count();
    let thought = json!({ "sessionUpdate": "reasoning_completed", "message_id": "r1", "signature": "SECRET" });
    let mut stage = Stage::at_work("Go");
    stage.thinks("Let me see.");
    stage.own(thought.clone());
    stage.says("On it.");
    assert_eq!((stage.thoughts(), hidden(&stage)), (vec!["Let me see."], 0), "its words are there");
    stage.calls("c1", "read_file", json!({ "target_file": "a.rs" }));
    stage.own(thought.clone());
    stage.own(thought.clone());
    assert_eq!(hidden(&stage), 1, "once for the step");
    stage.calls("c2", "read_file", json!({ "target_file": "b.rs" }));
    stage.thinks("  ");
    stage.own(thought.clone());
    assert_eq!(hidden(&stage), 2, "blanks are no words");
    assert!(!serde_json::to_string(&stage.thread.items).unwrap().contains("SECRET"));
    stage.ends("end_turn", 5);
    stage.own(thought);
    assert_eq!(hidden(&stage), 2, "no turn is under way");
}

/// Grok moves the session to another model: the thread says which, and how long a conversation
/// that one takes and where it compacts in it.
#[test]
fn a_move_to_another_model_changes_the_window_and_where_it_compacts() {
    let mut stage = Stage::at_work("Go");
    keep_noted(vec![Noted { id: "moved-to".into(), name: Some("Moved To".into()), levels: vec!["low".into()], thinks: true, window: Some(400_000), ..Default::default() }]);
    stage.run.picks = BTreeMap::from([("moved-to".to_string(), 120_000)]);
    stage.run.told_pick = true;
    stage.run.state.model = Some("made-up".into());
    stage.thread.tokens = Some(Tokens { context: 50, window: Some(200_000), compacts_at: Some(1), ..Default::default() });
    stage.own(json!({ "sessionUpdate": "model_auto_switched", "previous_model_id": "made-up", "new_model_id": "moved-to", "reason": "overloaded" }));
    assert_eq!((stage.thread.model.as_deref(), stage.notices()), (Some("moved-to"), vec!["Grok Build switched to Moved To."]));
    assert_eq!(stage.count(), Some((50, Some(400_000), Some(120_000))));
    assert_eq!((stage.run.state.model.as_deref(), stage.run.state.levels.as_slice(), stage.run.told_pick), (Some("moved-to"), &["low".to_string()][..], false));
    // The user's other client did this one, and knows. Its window comes with it.
    stage.own(json!({ "sessionUpdate": "model_changed", "model_id": "made-up-too", "reasoning_effort": "high", "context_window": 90_000 }));
    assert_eq!((stage.thread.model.as_deref(), stage.notices().len(), stage.run.state.level.as_deref()), (Some("made-up-too"), 1, Some("high")));
    assert_eq!(stage.count().and_then(|count| count.1), Some(90_000));
    for not in [json!({ "sessionUpdate": "model_changed", "model_id": "made-up-too" }), json!({ "sessionUpdate": "model_changed" }), json!({ "sessionUpdate": "model_changed", "model_id": "$(rm)" })] {
        stage.own(not);
    }
    assert_eq!((stage.thread.model.as_deref(), stage.notices().len()), (Some("made-up-too"), 1));
    // What it is on by now is asked as the turn ends: the answer may have counted for another model.
    stage.ends("end_turn", 60);
    assert_eq!(stage.wire.last()["method"], INFO);

    // A change Ruddy asked for is the answer's to tell.
    let mut stage = Stage::new(Opening::New, on("picked-one", "default"), "Hi");
    stage.answers("initialize", hello_back(&["cached_token"]));
    stage.answers("session/new", session_on("made-up", 200_000, &[]));
    stage.run.told_pick = true;
    stage.own(json!({ "sessionUpdate": "model_changed", "model_id": "picked-one" }));
    assert_eq!((stage.run.state.model.as_deref(), stage.run.told_pick), (Some("made-up"), true));
}

// ---- Pictures it makes ----

/// A PNG of one pixel.
const DOT: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

#[test]
fn a_picture_it_makes_is_found_in_whatever_it_comes_in() {
    let whole = format!("data:image/png;base64,{DOT}");
    for raw in [
        json!({ "type": "ImageGen", "success": { "file_path": "/p/a.png", "image_data": DOT } }),
        json!({ "success": { "filePath": "/p/a.png", "imageData": whole } }),
        json!({ "image_data": DOT, "saved_path": "/p/a.png" }),
        json!({ "imageData": DOT, "savedPath": "/p/a.png" }),
        json!({ "type": "ImageGen", "ImageGenerated": { "images": [{ "image_data": DOT, "output_path": "file:///p/a.png" }, { "image_data": DOT, "path": "/p/a.png" }] } }),
    ] {
        assert_eq!((images_in(&raw), files_in(&raw, "/work")), (vec![DOT.to_string()], vec![PathBuf::from("/p/a.png")]), "{raw}");
    }
    assert_eq!(files_in(&json!({ "success": { "path": "out/a.png" } }), "/work"), [PathBuf::from("/work/out/a.png")], "from the project's folder");
    assert_eq!(images_in(&json!({ "type": "ReadFile", "ImageContent": { "data": DOT, "mime_type": "image/png" } })), [DOT]);
    let none = json!({ "error": "no", "data": "words", "file_path": "", "x": { "data": "abc", "mime_type": "text/plain" } });
    assert!(images_in(&none).is_empty() && files_in(&none, "/work").is_empty());
}

#[test]
fn a_picture_shows_once_on_its_step_and_never_in_its_words() {
    let done = |tool: &str, input: Value, update: Value| {
        let mut stage = Stage::at_work("Draw");
        stage.calls("c1", tool, input);
        let mut over = json!({ "sessionUpdate": "tool_call_update", "toolCallId": "c1", "status": "completed" });
        over.as_object_mut().unwrap().extend(update.as_object().unwrap().clone());
        stage.update(over);
        assert!(!stage.details.values().any(|detail| serde_json::to_string(detail).unwrap().contains(DOT)), "{tool}");
        stage
    };
    let given = json!([{ "type": "content", "content": { "type": "image", "data": DOT, "mimeType": "image/png" } }]);
    let made = json!({ "success": { "file_path": "art/a.png", "image_data": DOT } });
    for tool in ["image_gen", "GenerateImage", "image_edit"] {
        let stage = done(tool, json!({ "prompt": "a duck" }), json!({ "rawOutput": made }));
        assert_eq!((&stage.pictures, &stage.files), (&vec![vec![DOT.to_string()]], &vec![PathBuf::from("/work/project/art/a.png")]), "{tool}");
        assert_eq!(stage.steps(), [step("Write", "Made a picture", ToolState::Ok)]);
    }
    // Given back as a picture as well, it is the same one.
    assert_eq!(done("image_gen", json!({}), json!({ "rawOutput": made, "content": given })).pictures, [[DOT]]);
    // Only saved: the file is what there is.
    let saved = done("image_gen", json!({}), json!({ "rawOutput": { "success": { "filePath": "/p/b.png" } } }));
    assert_eq!((&saved.pictures, &saved.files), (&vec![Vec::new()], &vec![PathBuf::from("/p/b.png")]));
    let read = json!({ "type": "ReadFile", "ImageContent": { "data": DOT, "mime_type": "image/png" } });
    assert_eq!(done("read_file", json!({ "target_file": "a.png" }), json!({ "rawOutput": read })).pictures, [[DOT]]);
    assert_eq!(done("read_file", json!({ "target_file": "a.png" }), json!({ "rawOutput": read, "content": given })).pictures, [[DOT]]);
    // One that failed, and a file any other tool names, are none of a step's pictures.
    for (tool, update) in [("image_gen", json!({ "status": "failed", "rawOutput": made })), ("write", json!({ "rawOutput": { "file_path": "/p/c.png" } }))] {
        let stage = done(tool, json!({}), update);
        assert!(stage.pictures.is_empty() && stage.files.is_empty(), "{tool}");
    }
}

/// What the step shows is kept from what it returned, or else from the file it saved.
#[test]
fn a_picture_it_only_saved_is_kept_from_its_file() {
    let (app, root) = app_with_a_project();
    let file = root.join("made.png");
    std::fs::write(&file, crate::pictures::decode(DOT).unwrap()).unwrap();
    let mut thread = a_thread();
    thread.items.push(Item::Tool {
        id: "made".into(), at: 0, name: "Write".into(), summary: String::new(), state: ToolState::Ok, pictures: Vec::new(), sent_files: None, page: None, app: None, run: None, marks: None,
    });
    let id = thread.id.clone();
    let shown = |images: Vec<String>, files: Vec<PathBuf>| {
        let mut thread = thread.clone();
        if let Some((_, apply)) = worked_out(&app, &id, "/", Effect::Picture { step: "made".into(), images, said: Vec::new(), files }) {
            apply(&mut thread);
        }
        thread.items.iter().map(|item| if let Item::Tool { pictures, .. } = item { pictures.len() } else { 0 }).sum::<usize>()
    };
    assert_eq!(shown(Vec::new(), vec![file.clone()]), 1);
    assert_eq!(shown(vec![DOT.into()], vec![file.clone()]), 1, "once, though it came both ways");
    assert_eq!(shown(vec!["bm90IGEgcGljdHVyZQ==".into()], vec![file]), 1, "what came back was none");
    assert_eq!(shown(Vec::new(), vec![root.join("gone.png"), root.clone()]), 0);
    let _ = std::fs::remove_dir_all(root);
}

// ---- Where a turn ended, for a fork and an undo ----

/// Where a turn ended is the last prompt of Grok's record by then: one that steered it is a
/// prompt there too. The thread's messages are known by Grok's id of their turn.
#[test]
fn a_turn_s_end_is_the_last_prompt_grok_has() {
    let ids = |stage: &Stage| -> Vec<(String, Option<String>, Option<String>)> {
        stage.thread.items.iter().filter_map(|item| match item { Item::User { id, turn_id, after, .. } => Some((id.clone(), turn_id.clone(), after.clone())), _ => None }).collect()
    };
    let mut stage = Stage::at_work("Go");
    assert!(stage.sends("And this"));
    stage.answers("_x.ai/interject", json!({ "result": { "status": "queued" } }));
    stage.points = Some(vec!["q0", "m2"]);
    stage.answers("session/prompt", json!({ "stopReason": "end_turn", "_meta": { "promptId": "q0", "totalTokens": 10 } }));
    assert_eq!(stage.wire.all(POINTS).len(), 1);
    assert_eq!(stage.thread.leaf.as_deref(), Some("1:m2"));
    assert!(stage.sends("Next"));
    // A turn that failed names no turn: what Grok ran is it.
    stage.running(Some("q2"));
    stage.points = Some(vec!["q0", "m2", "q2"]);
    stage.refuses("session/prompt", json!({ "code": -32603, "message": "no" }));
    assert_eq!(stage.thread.leaf.as_deref(), Some("2:q2"));
    assert_eq!(
        ids(&stage),
        [("m1".into(), Some("q0".into()), None), ("m2".into(), None, None), ("m3".into(), Some("q2".into()), Some("1:m2".into()))]
    );

    // Where Grok does not say, the last place it did say stays. The turn is over all the same.
    let mut stage = Stage::at_work("Go");
    stage.thread.leaf = Some("4:q4".into());
    stage.points = None;
    stage.ends("end_turn", 10);
    assert!(stage.outcomes.is_empty(), "it is over with the answer");
    stage.refuses(POINTS, json!({ "code": -32601, "message": "Method not found" }));
    assert_eq!((stage.thread.leaf.as_deref(), stage.outcomes.as_slice()), (Some("4:q4"), &[Outcome::Completed][..]));

    // It began a turn of its own in between, and does not say while that runs: asked again after.
    let mut stage = Stage::at_work("Go");
    stage.points = None;
    stage.ends("end_turn", 10);
    stage.running(Some("remote-turn-1"));
    stage.refuses(POINTS, json!({ "code": -32600, "message": "Invalid request", "data": "the session is answering; rewind once the turn ends" }));
    assert!(stage.outcomes.is_empty());
    stage.points = Some(vec!["q0"]);
    stage.own(json!({ "sessionUpdate": "turn_completed", "prompt_id": "task-completed-x", "stop_reason": "end_turn" }));
    stage.answers(INFO, json!({ "result": { "context": { "used": 20 } } }));
    assert_eq!((stage.thread.leaf.as_deref(), stage.outcomes.as_slice(), stage.wire.all(POINTS).len()), (Some("0:q0"), &[Outcome::Completed][..], 2));
}

/// A fork from a message copies up to the turn before it, and one cut while a turn runs up to the
/// last that is over. Grok takes the number of the last prompt to copy, that one too.
#[test]
fn a_fork_is_cut_after_the_last_turn_it_takes() {
    let mut stage = Stage::at_work("One");
    stage.points = Some(vec!["q0"]);
    stage.ends("end_turn", 10);
    stage.says("Done.");
    assert!(stage.sends("Two"));
    stage.points = Some(vec!["q0", "q1"]);
    stage.ends("end_turn", 20);
    assert!(stage.sends("Three"));
    let params = |cut: &model::Cut| {
        let upto = cut.point.as_deref().map(|point| prompt_at(point).unwrap());
        let mut fork = Stage::new(Opening::Fork("s1".into(), upto), on("made-up", "default"), "Instead");
        fork.answers("initialize", hello_back(&["cached_token"]));
        fork.wire.last()["params"].clone()
    };
    let from = json!({ "sourceSessionId": "s1", "sourceCwd": "/work/project", "newCwd": "/work/project" });
    let upto = |n: u64| {
        let mut upto = from.clone();
        upto["targetPromptIndex"] = json!(n);
        upto
    };
    // From "Two": the first turn alone. While "Three" runs: both that are over.
    assert_eq!(params(&stage.thread.cut(Some("m2"), false).unwrap()), upto(0));
    assert_eq!(params(&stage.thread.cut(Some("m3"), false).unwrap()), upto(1));
    assert_eq!(params(&stage.thread.cut(None, true).unwrap()), upto(1));
    assert_eq!(params(&stage.thread.cut(None, false).unwrap()), from, "all of it");
    assert!(stage.thread.cut(Some("m1"), false).is_err());
    assert_eq!((prompt_at("7:x"), prompt_at("7"), prompt_at("x"), prompt_at("")), (Some(7), Some(7), None, None));
    assert_eq!((place(3, "q"), place(3, "")), ("3:q".to_string(), "3".to_string()));
}

/// How long a copy is, Ruddy knows only once Grok says. Where the user had it compact sooner,
/// that is asked before the fork's first prompt.
#[test]
fn a_fork_keeps_the_user_s_pick_from_its_first_turn() {
    let forked = |pick: Option<u64>| {
        let mut stage = Stage::new(Opening::Fork("s1".into(), None), on("made-up", "default"), "Go on");
        stage.run.ceiling = Ceiling { pick, percent: None };
        stage.answers("initialize", hello_back(&["cached_token"]));
        stage.answers("_x.ai/session/fork", json!({ "newSessionId": "s1" }));
        stage.answers("session/resume", session_on("made-up", 200_000, &[]));
        stage
    };
    assert_eq!(forked(None).wire.last()["method"], "session/prompt", "nothing was picked");
    let mut full = forked(Some(100_000));
    assert!(full.wire.all("session/prompt").is_empty());
    full.answers(INFO, json!({ "result": { "context": { "used": 150_000, "total": 200_000 } } }));
    assert_eq!(full.wire.last()["params"]["prompt"][0]["text"], "/compact");
    full.ends("end_turn", 0);
    assert_eq!(full.wire.last()["params"]["prompt"][0]["text"], "Go on");
    let mut short = forked(Some(100_000));
    short.answers(INFO, json!({ "result": { "context": { "used": 50_000, "total": 200_000 } } }));
    assert_eq!(short.wire.last()["params"]["prompt"][0]["text"], "Go on");
    assert_eq!(short.wire.all("session/prompt").len(), 1);
}

#[test]
fn a_copy_no_thread_has_is_the_one_to_delete() {
    let mut stage = Stage::new(Opening::Fork("s1".into(), None), on("made-up", "default"), "Go on");
    stage.answers("initialize", hello_back(&["cached_token"]));
    assert_eq!(stage.run.unused_copy(), None, "there is none yet");
    stage.answers("_x.ai/session/fork", json!({ "newSessionId": "copy" }));
    stage.refuses("session/resume", json!({ "code": -32603, "message": "no room" }));
    assert!(matches!(&stage.outcomes[..], [Outcome::Failed(why)] if why == "Grok Build could not copy the conversation: no room"));
    assert_eq!((stage.thread.session_id.as_deref(), stage.run.unused_copy().as_deref(), stage.run.unused_copy()), (None, Some("copy"), None));
    // One that opened is the thread's, and so is a session that is only carried on.
    let mut stage = Stage::new(Opening::Fork("s1".into(), None), on("made-up", "default"), "Go on");
    stage.answers("initialize", hello_back(&["cached_token"]));
    stage.answers("_x.ai/session/fork", json!({ "newSessionId": "copy" }));
    stage.answers("session/resume", session_on("made-up", 200_000, &[]));
    assert_eq!(stage.run.unused_copy(), None);
    let mut stage = Stage::new(Opening::Resume("s1".into()), on("made-up", "default"), "Go on");
    stage.run.session = Some("s1".into());
    assert_eq!(stage.run.unused_copy(), None);
}

/// An undo goes back to before the turn's first prompt in Grok's record.
#[test]
fn an_undo_finds_where_the_turn_began() {
    let point = |index: u64, message: &str| Point { index, message: message.into() };
    let sent = |id: &str, text: &str, turn: Option<&str>, after: Option<&str>, joined: bool| {
        let mut item = users(id, text);
        if let Item::User { follow_up, turn_id, after: at, steered, .. } = &mut item {
            (*follow_up, *turn_id, *at, *steered) = (None, turn.map(str::to_string), after.map(str::to_string), joined);
        }
        item
    };
    let of = |items: Vec<Item>, points: &[Point]| {
        let thread = Thread { items, ..a_thread() };
        undone_from(&thread, thread.last_turn().unwrap(), points)
    };
    let one = || sent("m1", "One", Some("q0"), None, false);
    let record = [point(0, "q0"), point(1, "q1"), point(2, "m3")];
    // A message that steered the turn is a prompt after it: the turn goes, and that with it.
    assert_eq!(of(vec![one(), sent("m2", "Two", Some("q1"), Some("0:q0"), false), sent("m3", "And", None, Some("0:q0"), true)], &record), Ok(Some(1)));
    // Grok named no turn for it: it is what came after the turn before.
    assert_eq!(of(vec![one(), sent("m2", "Two", None, Some("0:q0"), false)], &record), Ok(Some(1)));
    assert_eq!(of(vec![sent("m2", "Two", None, None, false)], &record), Ok(Some(0)), "the first there is");
    // Grok never had it: only the thread lets it go.
    assert_eq!(of(vec![one(), sent("m2", "Two", None, Some("0:q0"), false)], &record[..1]), Ok(None));
    // A command is no prompt, and what it did stays done.
    assert!(of(vec![one(), sent("m2", "/compact", None, Some("0:q0"), false)], &record[..1]).unwrap_err().contains("own commands"));
    // From before Ruddy noted where turns end: a guess could take out more than the turn.
    assert!(of(vec![one(), sent("m2", "Two", None, None, false)], &record).unwrap_err().contains("nothing was undone"));
    assert_eq!(points_in(&json!({ "result": { "rewind_points": [{ "prompt_index": 1, "messageId": "b" }, { "prompt_index": 0 }, { "messageId": "x" }] } })), [point(0, ""), point(1, "b")]);
}

// ---- Tools and commands ----

#[test]
fn grok_s_other_tools_are_worded_too() {
    let worded = |tool: &str, input: Value| step_of(tool, &input);
    for (tool, input, name, summary) in [
        ("x_keyword_search", json!({ "query": "rust ducks" }), "WebSearch", "Searched X for rust ducks"),
        ("x_semantic_search", json!({ "query": "ducks" }), "WebSearch", "Searched X for ducks"),
        ("x_user_search", json!({ "query": "xai" }), "WebSearch", "Searched X for xai"),
        ("XSearch", json!({ "query": "xai" }), "WebSearch", "Searched X for xai"),
        ("x_thread_fetch", json!({ "post_id": "1" }), "WebFetch", "Read a thread on X"),
        ("lsp", json!({ "operation": "goToDefinition", "file_path": "/work/project/src/a.rs" }), "Grep", "Looked up a definition in src/a.rs"),
        ("lsp", json!({ "operation": "workspaceSymbol", "query": "Duck" }), "Grep", "Looked up Duck"),
        ("lsp", json!({}), "Grep", "Looked something up in the code"),
        ("monitor", json!({ "command": "tail -f log", "description": "errors in the log" }), "Bash", "Started watching errors in the log"),
        ("monitor", json!({ "command": "tail -f log" }), "Bash", "Started watching tail -f log"),
        ("scheduler_create", json!({ "interval": "5m", "prompt": "check the deploy" }), "Agent", "Scheduled check the deploy"),
        ("scheduler_list", json!({}), "Agent", "Checked the schedule"),
        ("scheduler_delete", json!({ "id": "1" }), "Agent", "Took something off the schedule"),
    ] {
        assert_eq!(worded(tool, input), (name.to_string(), summary.to_string()), "{tool}");
    }
    // Turning to a plan is no step. What asks leave for it says so.
    let mut stage = Stage::at_work("Go");
    for tool in ["enter_plan_mode", "EnterPlanMode", "SwitchMode"] {
        stage.calls(tool, tool, json!({}));
    }
    assert!(stage.steps().is_empty());
    let asked = |tool: &str, input: Value| {
        let wanted = wanted(tool, &input, &json!({ "title": "t" }), "/work/project");
        (wanted.title, wanted.detail, wanted.tool)
    };
    let says = |title: &str, detail: &str, tool: &str| (format!("Grok Build wants to {title}"), detail.to_string(), tool.to_string());
    for tool in ["enter_plan_mode", "EnterPlanMode"] {
        assert_eq!(asked(tool, json!({})), says("plan first", "", "Plan"));
    }
    assert_eq!(asked("SwitchMode", json!({ "target_mode_id": "plan", "explanation": "It is a big change." })), says("plan first", "It is a big change.", "Plan"));
    assert_eq!(asked("SwitchMode", json!({ "target_mode_id": "agent" })), says("switch to agent mode", "", "Plan"));
    assert_eq!(asked("x_keyword_search", json!({ "query": "ducks" })), says("search X", "ducks", "WebSearch"));
    assert_eq!(asked("monitor", json!({ "command": "tail -f log" })), says("run a command in the background", "tail -f log", "Bash"));
    assert_eq!(asked("scheduler_create", json!({ "prompt": "check" })), says("schedule a task", "check", "scheduler_create"));
    assert_eq!(asked("lsp", json!({ "file_path": "/work/project/a.rs" })), says("look something up in the code", "a.rs", "Read"));
}

/// How a step of this tool reads: the name its icon goes by, and its words.
fn step_of(tool: &str, input: &Value) -> (String, String) {
    let step = super::step(tool, input, &json!({ "title": tool }), "/work/project", None);
    (step.name, step.summary)
}

#[test]
fn commands_of_grok_s_own_window_are_not_offered() {
    let listed = |name: &str| (name.to_string(), String::new(), String::new());
    let own = ["changelog", "config-agents", "docs", "doctor", "import-claude", "personas", "privacy", "release-notes", "team", "timestamps", "workflows"];
    let offered: Vec<String> = offered_of(own.into_iter().chain(["workflow", "goal"]).map(listed).collect()).into_iter().map(|command| command.name).collect();
    assert_eq!(offered, ["workflow", "goal"]);
}

// ---- What runs in the background ----

/// What Grok sends as it leaves a command running (`r5-bg`, grok 2.0.31 with a stand-in model).
fn leaves_running(stage: &mut Stage, task: &str) {
    stage.calls(task, "Shell", json!({ "command": "sleep 60", "description": "Wait a while", "block_until_ms": 0 }));
    let left = json!({ "sessionUpdate": "task_backgrounded", "tool_call_id": task, "task_id": task, "command": "sleep 60", "cwd": "/work/project", "description": "Wait a while" });
    stage.hear(&json!({ "jsonrpc": "2.0", "method": "_x.ai/task_backgrounded", "params": { "sessionId": "s1", "update": left } }));
    // It says so among its other notes as well, in some versions.
    stage.own(left);
    stage.update(json!({ "sessionUpdate": "tool_call_update", "toolCallId": task, "status": "completed", "title": "[bg] sleep 60", "rawOutput": { "type": "BackgroundTaskStarted", "task_id": task, "status": "running" } }));
}

fn cards(thread: &Thread) -> Vec<(String, String, Option<String>, BackgroundState)> {
    let items = thread.items.iter();
    items.filter_map(|item| match item { Item::Background { task, what, command, state, .. } => Some((task.clone(), what.clone(), command.clone(), *state)), _ => None }).collect()
}

/// The turn is over with the process still there, as `turn_ended` leaves it.
fn waits_for_it(stage: &mut Stage) {
    stage.run.show_left(&mut stage.thread);
    stage.run.waiting = true;
}

#[test]
fn what_it_leaves_running_shows_and_says_how_it_ended() {
    let mut stage = Stage::at_work("Go");
    leaves_running(&mut stage, "b1");
    leaves_running(&mut stage, "b2");
    leaves_running(&mut stage, "b3");
    stage.own(json!({ "sessionUpdate": "subagent_spawned", "subagent_id": "h1", "parent_session_id": "s1", "child_session_id": "h1", "description": "Look around" }));
    stage.own(json!({ "sessionUpdate": "subagent_spawned", "subagent_id": "h2", "parent_session_id": "h1", "description": "a helper's own" }));
    assert!(cards(&stage.thread).is_empty(), "the steps say it while the turn goes on");
    // One that ends in the turn is no card of its own.
    let over = |task: &str, code: Value, signal: Value, killed: bool| json!({ "sessionUpdate": "task_completed", "task_snapshot": { "task_id": task, "exit_code": code, "signal": signal, "explicitly_killed": killed } });
    stage.own(over("b3", json!(0), Value::Null, false));
    stage.ends("end_turn", 10);
    waits_for_it(&mut stage);
    let command = Some("sleep 60".to_string());
    let running = BackgroundState::Running;
    let mut shown = cards(&stage.thread);
    shown.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(
        shown,
        [
            ("b1".into(), "Wait a while".into(), command.clone(), running),
            ("b2".into(), "Wait a while".into(), command, running),
            ("h1".into(), "Look around".into(), None, running)
        ]
    );
    stage.hear(&json!({ "jsonrpc": "2.0", "method": "_x.ai/task_completed", "params": { "sessionId": "s1", "update": over("b1", json!(1), Value::Null, false) } }));
    stage.own(json!({ "sessionUpdate": "subagent_finished", "subagent_id": "h1", "status": "completed" }));
    assert_eq!(stage.run.background.len(), 1);
    // The last is over: unless Grok begins a turn about it, the process goes.
    let effects = stage.run.on_message(&json!({ "method": "_x.ai/session_notification", "params": { "sessionId": "s1", "update": over("b2", Value::Null, json!("killed"), true) } }));
    assert!(matches!(effects.last(), Some(Effect::Quiet)));
    stage.take(effects);
    let mut ended: Vec<(String, BackgroundState)> = cards(&stage.thread).into_iter().map(|(task, _, _, state)| (task, state)).collect();
    ended.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(ended, [("b1".into(), BackgroundState::Failed), ("b2".into(), BackgroundState::Stopped), ("h1".into(), BackgroundState::Done)]);
    // Said twice, it ended once.
    stage.own(over("b1", json!(0), Value::Null, false));
    assert!(cards(&stage.thread).iter().any(|(task, _, _, state)| task == "b1" && *state == BackgroundState::Failed));
}

/// Something ended, and Grok begins a turn of its own about it. It is a turn like any other, but
/// no prompt of the session's, and a message waits for its end.
#[test]
fn a_turn_grok_begins_itself_is_shown_as_one() {
    let mut stage = Stage::at_work("Go");
    leaves_running(&mut stage, "b1");
    stage.points = Some(vec!["q0"]);
    stage.ends("end_turn", 10);
    waits_for_it(&mut stage);
    let asked = stage.wire.all(POINTS).len();
    stage.says("The /rewind was cancelled because a background task started a turn.");
    assert!(stage.replies().is_empty(), "a note of Grok's own window");
    stage.running(Some("remote-turn-1"));
    assert!(matches!(stage.thread.items.last(), Some(Item::Woke { .. })));
    assert_eq!((stage.thread.status, stage.run.at_work()), (Status::Working, Some(Status::Working)));
    stage.update(json!({ "sessionUpdate": "user_message_chunk", "content": { "type": "text", "text": "<system-reminder>" }, "_meta": { "hideFromScrollback": true } }));
    stage.says("It is done.");
    assert!(!stage.run.steer(&message("m9", "And?")), "it waits for the turn to end");
    stage.own(json!({ "sessionUpdate": "turn_completed", "prompt_id": "task-completed-b1", "stop_reason": "end_turn" }));
    stage.answers(INFO, json!({ "result": { "context": { "used": 77, "total": 200_000 } } }));
    assert_eq!((stage.replies(), stage.outcomes.len(), stage.count().map(|count| count.0)), (vec!["It is done."], 2, Some(77)));
    assert_eq!((stage.wire.all(POINTS).len(), stage.thread.leaf.as_deref()), (asked, Some("0:q0")));

    // Stopped in it, it is over as any turn is.
    waits_for_it(&mut stage);
    stage.running(Some("remote-turn-2"));
    stage.run.stopped = true;
    assert!(stage.run.cancel());
    stage.own(json!({ "sessionUpdate": "turn_completed", "prompt_id": "task-completed-b1", "stop_reason": "cancelled" }));
    assert_eq!(stage.outcomes.last(), Some(&Outcome::Interrupted));
}

/// A helper in the background asks for leave while no turn is under way.
#[test]
fn a_helper_may_ask_between_two_turns() {
    let mut stage = Stage::at_work("Go");
    stage.own(json!({ "sessionUpdate": "subagent_spawned", "subagent_id": "h1", "parent_session_id": "s1", "description": "Look around" }));
    stage.ends("end_turn", 10);
    waits_for_it(&mut stage);
    stage.asks(50, "run_terminal_command", json!({ "command": "ls" }));
    assert_eq!(stage.thread.status, Status::Waiting);
    let card = stage.waiting().unwrap();
    stage.run.answer(&card, Answer::Once).unwrap();
    settle_approval(&mut stage.thread, &card, ApprovalState::Allowed);
    let now = stage.run.at_work();
    goes_back_to(&mut stage.thread, now);
    assert_eq!((stage.thread.status, picked_option(&stage.wire, 50).as_deref()), (Status::Idle, Some("allow-once")));
    // One it still waits on as a turn ends is told no, or the helper would wait for good.
    let mut stage = Stage::at_work("Go");
    stage.own(json!({ "sessionUpdate": "subagent_spawned", "subagent_id": "h1", "parent_session_id": "s1", "description": "Look around" }));
    stage.asks(51, "run_terminal_command", json!({ "command": "ls" }));
    stage.ends("end_turn", 10);
    assert_eq!(stage.wire.answer_to(&json!(51)).unwrap()["result"]["outcome"]["outcome"], "cancelled");
}

/// The next message goes to the process that waits, on the picks it is sent with.
#[test]
fn the_next_message_goes_to_the_process_that_waits() {
    let waits = || {
        let mut stage = Stage::at_work("Go");
        stage.run.state.model = Some("made-up".into());
        leaves_running(&mut stage, "b1");
        stage.ends("end_turn", 10);
        waits_for_it(&mut stage);
        stage
    };
    let takes = |stage: &mut Stage, session: &str, options: RunOptions| {
        let effects = stage.run.takes_up(session, Settings::from(&options).unwrap(), &options, Ceiling { pick: Some(7), percent: None }, &[message("m2", "Next")]);
        effects.map(|effects| stage.take(effects)).is_some()
    };
    let mut stage = waits();
    stage.thread.items.push(users("m2", "Next"));
    let prompts = stage.wire.all("session/prompt").len();
    assert!(takes(&mut stage, "s1", on("another", "default")));
    assert!(!stage.run.waiting && !stage.run.settled, "the turn is under way");
    assert_eq!((stage.wire.last()["params"]["configId"].as_str(), stage.wire.last()["params"]["value"].as_str()), (Some("model"), Some("another")));
    stage.answers(SET, json!({ "configOptions": [{ "id": "model", "currentValue": "another" }] }));
    // Past the new pick, room is made first.
    stage.answers(INFO, json!({ "result": { "context": { "used": 5, "total": 200_000 } } }));
    assert_eq!((stage.wire.last()["params"]["prompt"][0]["text"].as_str(), stage.wire.all("session/prompt").len()), (Some("Next"), prompts + 1));
    assert_eq!((stage.read("m2"), stage.run.background.len()), (Some(false), 1));

    // Another mode is said only as a process starts, and another session is not this one's.
    assert!(!takes(&mut waits(), "s1", on("made-up", "auto")));
    assert!(!takes(&mut waits(), "s2", on("made-up", "default")));
    let mut busy = waits();
    busy.run.waiting = false;
    assert!(!takes(&mut busy, "s1", on("made-up", "default")));
    let mut stopped = waits();
    stopped.run.stopped = true;
    assert!(!takes(&mut stopped, "s1", on("made-up", "default")));
}

#[test]
fn something_in_the_background_is_stopped_by_grok_s_id_of_it() {
    let mut stage = Stage::at_work("Go");
    leaves_running(&mut stage, "b1");
    stage.ends("end_turn", 10);
    waits_for_it(&mut stage);
    stage.run.ask("_x.ai/task/kill", json!({}), Asked::Kill("b1".into()));
    stage.refuses("_x.ai/task/kill", json!({ "code": -32603, "message": "not now" }));
    assert_eq!((stage.notices(), cards(&stage.thread)[0].3), (vec!["not now"], BackgroundState::Running));
    // Grok knows nothing of it any more: it runs no longer.
    stage.run.ask("_x.ai/task/kill", json!({}), Asked::Kill("b1".into()));
    stage.answers("_x.ai/task/kill", json!({ "result": { "taskId": "b1", "outcome": "not_found" } }));
    assert_eq!((cards(&stage.thread)[0].3, stage.run.background.len()), (BackgroundState::Stopped, 0));
}

// ---- With a script in place of `grok` ----

/// The copy the stand-in makes of a session.
#[cfg(unix)]
const COPY: &str = "5fd137db-5d11-4720-856e-79b5647fe97a";

/// Stands in for `grok`. Over the protocol, what a turn does goes by its first word: "Build" goes
/// on until it is stopped or told something, "Plan" asks about a plan, "Die" ends the process,
/// "Say" answers at once, and "Leave" does too, with a command left running in the background:
/// "Leave briefly" has it end by itself. Its record of prompts is a line for each in a file.
/// What it is asked and when it goes is written down beside it, in order. Its other commands
/// print what a test put in the file named for them.
#[cfg(unix)]
const STANDS_IN: &str = r##"#!/bin/sh
log="$0.log"
note() { echo "$$ $1" >> "$log"; }
case "$1" in
  whoami|about|usage|models|inspect|mcp) cat "$0.$1" 2>/dev/null; exit ;;
  sessions) note "$2 $3"; exit ;;
esac
id_of() { printf '%s' "$1" | sed -n 's/.*"id":\([0-9]*\).*/\1/p'; }
answer() { echo "{\"jsonrpc\":\"2.0\",\"id\":$1,\"result\":$2}"; }
update() { echo "{\"jsonrpc\":\"2.0\",\"method\":\"$1\",\"params\":{\"sessionId\":\"$session\",\"update\":$2}}"; }
says() { update session/update "{\"sessionUpdate\":\"agent_message_chunk\",\"content\":{\"type\":\"text\",\"text\":\"$1\"}}"; }
asks() { echo "{\"jsonrpc\":\"2.0\",\"id\":$1,\"method\":\"$2\",\"params\":{\"sessionId\":\"$session\",$3}}"; }
plan() { asks "$1" _x.ai/exit_plan_mode '"toolCallId":"p","planContent":"1. Do it"'; }
own() { update _x.ai/session_notification "$1"; }
runs() { echo "{\"jsonrpc\":\"2.0\",\"method\":\"_x.ai/queue/changed\",\"params\":{\"sessionId\":\"$session\",\"entries\":[]$1}}"; }
done_with() { answer "$prompt" "{\"stopReason\":\"$1\",\"_meta\":{\"totalTokens\":$2,\"promptId\":\"$turn\"}}"; }
points() { n=0; sep=; while read -r p; do printf '%s{"prompt_index":%s,"messageId":"%s"}' "$sep" "$n" "$p"; n=$((n+1)); sep=,; done < "$0.record"; }
leaves() { update _x.ai/task_backgrounded '{"sessionUpdate":"task_backgrounded","tool_call_id":"b1","task_id":"b1","command":"sleep 60","description":"Wait a while"}'; }
over() { update _x.ai/task_completed "{\"sessionUpdate\":\"task_completed\",\"task_snapshot\":{\"task_id\":\"b1\",\"exit_code\":$1,\"signal\":$2,\"explicitly_killed\":$3}}"; }
touch "$0.record"
mode=default
case "$*" in *plan*) mode=plan ;; esac
opened='"modes":{"currentModeId":"'$mode'"},"configOptions":[{"id":"model","currentValue":"stood-in"}],"models":{"currentModelId":"stood-in","availableModels":[{"modelId":"stood-in","name":"Stood In","_meta":{"totalContextTokens":200000}}]}'
session=s1
[ "$1" = --no-memory ] && note apart
note begun
while IFS= read -r line; do
  id=$(id_of "$line")
  case "$line" in
    *'"initialize"'*) answer "$id" '{"protocolVersion":1,"authMethods":[{"id":"cached_token"}],"_meta":{"modelState":{"currentModelId":"default","availableModels":[{"modelId":"stood-in","name":"Stood In","_meta":{"totalContextTokens":200000}}]},"availableCommands":[]}}' ;;
    *'"session/new"'*) note new; answer "$id" "{\"sessionId\":\"s1\",$opened}" ;;
    *'"_x.ai/models/list"'*) answer "$id" '{"result":{"currentModelId":"stood-in","availableModels":[{"modelId":"stood-in","name":"Stood In","description":"Stands in for one.","_meta":{"totalContextTokens":200000}}]}}' ;;
    *'"_x.ai/session/rename"'*) note "rename $(printf '%s' "$line" | sed -n 's/.*"title":"\([^"]*\)".*/\1/p')"; answer "$id" '{"success":true}' ;;
    *'"_x.ai/rewind/points"'*) answer "$id" "{\"rewind_points\":[$(points)]}" ;;
    *'"_x.ai/rewind/execute"'*)
      case "$line" in *'"force":true'*) ;; *) answer "$id" '{"success":false,"error":null}'; continue ;; esac
      to=$(printf '%s' "$line" | sed -n 's/.*"targetPromptIndex":\([0-9]*\).*/\1/p')
      note "back $to"; head -n "$to" "$0.record" > "$0.record.new"; mv "$0.record.new" "$0.record"; answer "$id" '{"success":true}' ;;
    *'"_x.ai/task/kill"'*) note kill; over null '"killed"' true; answer "$id" '{"result":{"taskId":"b1","outcome":"killed"}}' ;;
    *'"_x.ai/session/fork"'*) case "$line" in *targetPromptIndex*) note "fork to $(printf '%s' "$line" | sed -n 's/.*"targetPromptIndex":\([0-9]*\).*/\1/p')" ;; *) note fork ;; esac; answer "$id" '{"newSessionId":"5fd137db-5d11-4720-856e-79b5647fe97a","chatMessagesCopied":2}' ;;
    *'"session/resume"'*)
      case "$line" in *5fd137db*) session=5fd137db-5d11-4720-856e-79b5647fe97a ;; esac
      note resume
      if [ -f "$0.shut" ]; then echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"error\":{\"code\":-32603,\"message\":\"no room\"}}"; else answer "$id" "{$opened}"; fi ;;
    *'"_x.ai/session/info"'*) answer "$id" '{"result":{"context":{"used":700,"total":200000}}}' ;;
    *'"session/cancel"'*)
      note cancel
      [ -f "$0.deaf" ] && continue
      sleep 0.7
      note answered; done_with cancelled 500 ;;
    *'"_x.ai/interject"'*) note told; answer "$id" '{"result":{"status":"queued"}}'; says 'Heard.'; done_with end_turn 800 ;;
    *'"session/prompt"'*)
      prompt=$id
      turn="q$(($(wc -l < "$0.record")))"
      case "$line" in *'"text":"/'*) turn= ;; *) echo "$turn" >> "$0.record" ;; esac
      case "$line" in
        *Which\ file*)
          note question
          asks 900 session/request_permission '"toolCall":{"toolCallId":"c1","title":"ls"},"options":[{"optionId":"allow-once","kind":"allow_once"},{"optionId":"reject-once","kind":"reject_once"}]' ;;
        *No\ answer*) note question; echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"error\":{\"code\":-32603,\"message\":\"no\"}}" ;;
        */compact*) note compact; update _x.ai/session_notification '{"sessionUpdate":"auto_compact_completed","tokens_before":800,"tokens_after":800}'; done_with end_turn 0 ;;
        *Leave*)
          note leave; leaves; says 'Left it.'; done_with end_turn 600
          case "$line" in *briefly*) (
            sleep 0.5; over 0 null false; runs ',"runningPromptId":"remote-turn-1"'
            says 'It ended.'; own '{"sessionUpdate":"turn_completed","prompt_id":"task-completed-b1","stop_reason":"end_turn"}'; runs ) & ;; esac ;;
        *Say*) note say; says 'Said.'; done_with end_turn 650 ;;
        *Plan*) note plan; plan 901 ;;
        *Die*) note die; echo 'panicked at the disco' >&2; exit 3 ;;
        *Approved*) note approved; says 'Carried out.'; done_with end_turn 900 ;;
        *) note prompt; says 'On it.' ;;
      esac ;;
    *'"id":900'*) case "$line" in *reject-once*) note refused; says 'main'; says '.rs'; done_with end_turn 10 ;; *) note allowed ;; esac ;;
    *'"id":90'*)
      case "$line" in
        *feedback*) note changed; plan 902 ;;
        *approved*) note approved; says 'Carried out.'; done_with end_turn 900 ;;
        *) note put-off; says 'What should change?'; done_with end_turn 900 ;;
      esac ;;
    *) [ -n "$id" ] && answer "$id" '{}' ;;
  esac
done
note closed
sleep 0.3
note gone
"##;

/// An app with a project that the stand-in runs in. Returns it with the folder to remove
/// afterwards, the script, and the project's own folder.
#[cfg(unix)]
fn app_with_a_stand_in() -> (tauri::AppHandle<tauri::test::MockRuntime>, PathBuf, PathBuf, String) {
    use crate::sys::RealPath;
    use std::os::unix::fs::PermissionsExt;
    notes_here();
    let (app, root) = app_with_a_project();
    let script = root.join("grok-stand-in.sh");
    std::fs::write(&script, STANDS_IN).unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let folder = root.join("project").real_path().unwrap().to_string_lossy().into_owned();
    STAND_INS.lock().unwrap().insert(folder.clone(), script.clone());
    (app, root, script, folder)
}

/// What the stand-in wrote down, each process by the order it came in: "1 begun", "2 resume".
#[cfg(unix)]
fn noted_by(script: &Path) -> Vec<String> {
    let said = std::fs::read_to_string(format!("{}.log", script.display())).unwrap_or_default();
    let mut seen: Vec<&str> = Vec::new();
    let mut lines = Vec::new();
    for (pid, what) in said.lines().filter_map(|line| line.split_once(' ')) {
        if !seen.contains(&pid) {
            seen.push(pid);
        }
        lines.push(format!("{} {what}", seen.iter().position(|one| *one == pid).unwrap() + 1));
    }
    lines
}

#[cfg(unix)]
fn until(what: &str, test: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(15);
    while !test() {
        assert!(Instant::now() < deadline, "never: {what}");
        thread::sleep(Duration::from_millis(20));
    }
}

#[cfg(unix)]
fn waits_on_a_card(thread: &Thread) -> Option<String> {
    thread.items.iter().rev().find_map(|item| match item { Item::Approval { id, state: ApprovalState::Pending, .. } => Some(id.clone()), _ => None })
}

/// Stop gives the turn up and hears Grok out: its input is closed only once it has said that the
/// turn is over. Resume at once waits until that process has gone before another asks for the
/// same session, which Grok holds for one process at a time.
#[cfg(unix)]
#[test]
fn stop_hears_a_turn_out_and_resume_waits_for_its_process_to_go() {
    let (app, root, script, _) = app_with_a_stand_in();
    let sent = dispatch(&app, "p", "Build it.", Choice::New, on("stood-in", "default"), Vec::new()).unwrap();
    let id = sent.thread_id;
    until("the reply", || !replies(&current(&app, &id)).is_empty());
    crate::stop(app.clone(), id.clone());
    assert!(current(&app, &id).marks.stopping.is_some());
    let stopped = settled(&app, &id);
    assert!(stopped.halted().is_some_and(|halt| !halt.forced), "{stopped:#?}");
    assert_eq!(stopped.session_id.as_deref(), Some("s1"));
    assert_eq!(noted_by(&script)[..5], ["1 begun", "1 new", "1 prompt", "1 cancel", "1 answered"], "not closed before it had answered");

    crate::thread_do(app.clone(), id.clone(), "resume".into(), None).unwrap();
    until("the next turn", || noted_by(&script).iter().any(|line| line == "2 prompt"));
    assert_eq!(noted_by(&script)[5..], ["1 closed", "1 gone", "2 begun", "2 resume", "2 prompt"]);

    // One that does not answer is ended at once when Stop is pressed again.
    std::fs::write(format!("{}.deaf", script.display()), "").unwrap();
    crate::stop(app.clone(), id.clone());
    until("the cancel", || noted_by(&script).last().is_some_and(|line| line == "2 cancel"));
    let pressed = Instant::now();
    crate::stop(app.clone(), id.clone());
    let forced = settled(&app, &id);
    assert!(pressed.elapsed() < Duration::from_secs(3), "{:?}", pressed.elapsed());
    assert!(forced.halted().is_some_and(|halt| halt.forced), "{forced:#?}");
    until("its run is let go", || !has_run(&id));
    let _ = std::fs::remove_dir_all(root);
}

#[cfg(unix)]
#[test]
fn a_message_steers_the_turn_and_a_command_waits_for_the_next_in_the_same_process() {
    let (app, root, script, _) = app_with_a_stand_in();
    let sent = dispatch(&app, "p", "Build it.", Choice::New, on("stood-in", "auto"), Vec::new()).unwrap();
    let id = sent.thread_id;
    until("the reply", || !replies(&current(&app, &id)).is_empty());
    let more = |text: &str| dispatch(&app, "p", text, Choice::Resume { thread_id: id.clone() }, on("stood-in", "auto"), Vec::new()).unwrap();
    more("/compact");
    more("Mind the tests.");
    until("both turns over", || !has_run(&id));
    let thread = current(&app, &id);
    assert_eq!(noted_by(&script), ["1 begun", "1 new", "1 prompt", "1 told", "1 compact", "1 closed", "1 gone"], "{thread:#?}");
    assert_eq!((thread.status, replies(&thread)), (Status::Idle, vec!["On it.", "Heard."]), "{thread:#?}");
    assert!(thread.items.iter().any(|item| matches!(item, Item::Notice { text, .. } if text == "Conversation compacted, down from 800 tokens.")), "{thread:#?}");
    assert!(thread.items.iter().any(|item| matches!(item, Item::User { text, follow_up: None, steered: true, .. } if text == "Mind the tests.")), "{thread:#?}");
    let count = thread.tokens.unwrap();
    assert_eq!((count.context, count.window, count.compacts_at, thread.model.as_deref()), (700, Some(200_000), Some(170_000), Some("stood-in")));
    assert!(thread.compacting.is_none());
    let _ = std::fs::remove_dir_all(root);
}

/// What the user writes while a plan waits is its answer, and Grok plans on in the same turn. That
/// holds without a model picked as well: the thread then names the one Grok is on.
#[cfg(unix)]
#[test]
fn a_plan_is_talked_over_and_approved_in_one_turn() {
    let (app, root, script, _) = app_with_a_stand_in();
    let options = || RunOptions { agent: Some(ID.into()), mode: Some(PLAN_MODE.into()), ..Default::default() };
    let id = dispatch(&app, "p", "Plan it.", Choice::New, options(), Vec::new()).unwrap().thread_id;
    until("the plan", || plan_waits(&id) && waits_on_a_card(&current(&app, &id)).is_some());
    assert_eq!(current(&app, &id).status, Status::Waiting);
    let first = waits_on_a_card(&current(&app, &id)).unwrap();
    dispatch(&app, "p", "In two steps.", Choice::Resume { thread_id: id.clone() }, options(), Vec::new()).unwrap();
    until("the next plan", || waits_on_a_card(&current(&app, &id)).is_some_and(|card| card != first));
    let state = |thread: &Thread, card: &str| thread.items.iter().find_map(|item| match item { Item::Approval { id, state, .. } if id == card => Some(*state), _ => None });
    assert_eq!(state(&current(&app, &id), &first), Some(ApprovalState::Denied));
    let second = waits_on_a_card(&current(&app, &id)).unwrap();
    crate::runner::answer(&app, &id, &second, Answer::Once).unwrap();
    until("it is over", || !has_run(&id));
    let thread = current(&app, &id);
    assert_eq!(noted_by(&script), ["1 begun", "1 new", "1 plan", "1 changed", "1 approved", "1 closed", "1 gone"]);
    assert_eq!((thread.status, state(&thread, &second), replies(&thread)), (Status::Idle, Some(ApprovalState::Allowed), vec!["Carried out."]));
    let _ = std::fs::remove_dir_all(root);
}

/// A plan Grok ended its turn on waits with no process. Approving it starts one.
#[cfg(unix)]
#[test]
fn a_plan_left_after_its_turn_is_carried_out_by_a_new_run() {
    let (app, root, script, folder) = app_with_a_stand_in();
    let left = || {
        let mut thread = a_thread();
        thread.session_id = Some("s1".into());
        thread.status = Status::Idle;
        let mut run = Stage::at_work("Plan it").run;
        run.options = on("stood-in", PLAN_MODE);
        run.cwd = folder.clone();
        run.plan = Some(PlanMade { title: HAS_A_PLAN.into(), text: "1. Do it".into() });
        leave_plan(&mut thread, &mut run, true);
        let id = thread.id.clone();
        app.state::<AppState>().store.lock().unwrap().data.threads.push(thread);
        assert!(plan_waits(&id));
        id
    };
    let id = left();
    let card = waits_on_a_card(&current(&app, &id)).unwrap();
    crate::runner::answer(&app, &id, &card, Answer::Once).unwrap();
    until("it is over", || !has_run(&id) && current(&app, &id).status == Status::Idle);
    let thread = current(&app, &id);
    assert_eq!(noted_by(&script), ["1 begun", "1 resume", "1 approved", "1 closed", "1 gone"]);
    assert_eq!(replies(&thread), ["Carried out."]);
    assert!(!thread.items.iter().any(|item| matches!(item, Item::User { .. })), "what Ruddy told Grok is no message of the user's");

    // Put off, nothing is started, and the thread is ready for what should change.
    let id = left();
    let card = waits_on_a_card(&current(&app, &id)).unwrap();
    crate::runner::answer(&app, &id, &card, Answer::Deny).unwrap();
    assert!(!plan_waits(&id) && !has_run(&id) && current(&app, &id).status == Status::Idle);
    // Stopped, it is left unanswered.
    let id = left();
    crate::stop(app.clone(), id.clone());
    let thread = current(&app, &id);
    assert!(!plan_waits(&id) && thread.status == Status::Idle);
    assert!(thread.items.iter().any(|item| matches!(item, Item::Approval { plan: true, state: ApprovalState::Expired, .. })), "{thread:#?}");
    assert_eq!(noted_by(&script).len(), 5);
    let _ = std::fs::remove_dir_all(root);
}

#[cfg(unix)]
#[test]
fn a_process_that_goes_in_its_turn_says_its_last_words() {
    let (app, root, _, _) = app_with_a_stand_in();
    let id = dispatch(&app, "p", "Die now.", Choice::New, on("stood-in", "default"), Vec::new()).unwrap().thread_id;
    let thread = settled(&app, &id);
    assert_eq!(thread.status, Status::Failed);
    assert!(thread.items.iter().any(|item| matches!(item, Item::Notice { text, .. } if text == "panicked at the disco")), "{thread:#?}");
    until("its run is let go", || !has_run(&id));
    let _ = std::fs::remove_dir_all(root);
}

#[cfg(unix)]
#[test]
fn a_fork_s_first_turn_runs_in_the_copy() {
    let (app, root, script, _) = app_with_a_stand_in();
    let id = dispatch(&app, "p", "Build it.", Choice::New, on("stood-in", "default"), Vec::new()).unwrap().thread_id;
    until("the reply", || !replies(&current(&app, &id)).is_empty());
    crate::stop(app.clone(), id.clone());
    until("it is over", || !has_run(&id));
    let fork = dispatch(&app, "p", "Build the other.", Choice::Fork { thread_id: id.clone(), at: None }, on("stood-in", "default"), Vec::new()).unwrap().thread_id;
    until("the fork's reply", || replies(&current(&app, &fork)).len() > replies(&current(&app, &id)).len());
    assert_eq!(noted_by(&script)[7..], ["2 begun", "2 fork", "2 resume", "2 prompt"]);
    assert_eq!((current(&app, &id).session_id.as_deref(), current(&app, &fork).session_id.as_deref()), (Some("s1"), Some(COPY)));
    crate::stop(app.clone(), fork.clone());
    until("the fork is over", || !has_run(&fork));
    let _ = std::fs::remove_dir_all(root);
}

/// Sends a message in the thread and waits until its reply is there and the turn is over.
#[cfg(unix)]
fn say(app: &tauri::AppHandle<tauri::test::MockRuntime>, thread: Option<&str>, text: &str, options: RunOptions) -> String {
    let choice = thread.map_or(Choice::New, |id| Choice::Resume { thread_id: id.to_string() });
    let before = thread.map_or(0, |id| replies(&current(app, id)).len());
    let id = dispatch(app, "p", text, choice, options, Vec::new()).unwrap().thread_id;
    until(text, || {
        let now = current(app, &id);
        replies(&now).len() > before && now.status == Status::Idle
    });
    id
}

/// Undo goes back in Grok's own record, in a process of its own, and the thread lets the turn go.
/// The next turn begins where the one before it ended.
#[cfg(unix)]
#[test]
fn an_undo_takes_the_last_turn_back() {
    let (app, root, script, _) = app_with_a_stand_in();
    let id = say(&app, None, "Say one.", on("stood-in", "default"));
    say(&app, Some(&id), "Say two.", on("stood-in", "default"));
    let before = current(&app, &id);
    assert_eq!((before.leaf.as_deref(), replies(&before).len()), (Some("1:q1"), 2));
    crate::thread_do(app.clone(), id.clone(), "undo".into(), None).unwrap();
    let after = current(&app, &id);
    assert_eq!((after.leaf.as_deref(), replies(&after).len(), after.status), (Some("0:q0"), 1, Status::Idle));
    assert!(!after.items.iter().any(|item| matches!(item, Item::User { text, .. } if text == "Say two.")));
    assert!(matches!(after.items.last(), Some(Item::Notice { text, .. }) if text == crate::codex::UNDID));
    assert_eq!(after.tokens.map(|count| (count.context, count.window)), Some((700, Some(200_000))), "what Grok counts now");
    let noted = noted_by(&script);
    let back = noted.iter().position(|line| line.ends_with(" back 1")).expect("it went back");
    assert!(noted[back - 1].ends_with(" resume") && noted[back + 1].ends_with(" closed"), "a process with no turn: {noted:?}");

    // A message that goes at once waits until that process has gone.
    say(&app, Some(&id), "Say three.", on("stood-in", "default"));
    assert_eq!(current(&app, &id).leaf.as_deref(), Some("1:q1"));
    for _ in 0..2 {
        undo(&app, &id).unwrap();
    }
    let empty = current(&app, &id);
    assert_eq!((empty.leaf, replies(&current(&app, &id)).len()), (None, 0));
    assert_eq!(undo(&app, &id), Err("There is no turn to undo.".into()));
    assert_eq!(std::fs::read_to_string(format!("{}.record", script.display())).unwrap(), "");
    until("it is over", || !has_run(&id));
    let _ = std::fs::remove_dir_all(root);
}

/// While the agent works nothing is undone. What was left in the background goes with an undo.
#[cfg(unix)]
#[test]
fn an_undo_waits_for_no_turn_and_ends_the_background() {
    let (app, root, script, _) = app_with_a_stand_in();
    let id = say(&app, None, "Say one.", on("stood-in", "default"));
    dispatch(&app, "p", "Build it.", Choice::Resume { thread_id: id.clone() }, on("stood-in", "default"), Vec::new()).unwrap();
    until("the reply", || replies(&current(&app, &id)).len() == 2);
    assert!(undo(&app, &id).unwrap_err().contains("at work"));
    crate::stop(app.clone(), id.clone());
    until("it is over", || !has_run(&id));
    undo(&app, &id).unwrap();
    say(&app, Some(&id), "Leave it.", on("stood-in", "default"));
    assert!(has_run(&id) && current(&app, &id).background_running() == 1);
    undo(&app, &id).unwrap();
    let after = current(&app, &id);
    assert!(!has_run(&id));
    assert_eq!((replies(&after), after.background_running(), after.leaf.as_deref()), (vec!["Said."], 0, Some("0:q0")));
    assert_eq!(noted_by(&script).iter().filter(|line| line.ends_with(" back 1")).count(), 2);
    let _ = std::fs::remove_dir_all(root);
}

/// The process stays for what it left running: a message goes to it, and Stop on the card ends
/// that alone. Then there is nothing to stay for.
#[cfg(unix)]
#[test]
fn a_process_stays_for_what_it_left_running() {
    let (app, root, script, _) = app_with_a_stand_in();
    let id = say(&app, None, "Leave it.", on("stood-in", "default"));
    let left = current(&app, &id);
    assert_eq!(cards(&left), [("b1".to_string(), "Wait a while".to_string(), Some("sleep 60".to_string()), BackgroundState::Running)]);
    say(&app, Some(&id), "Say more.", on("stood-in", "default"));
    assert_eq!(noted_by(&script), ["1 begun", "1 new", "1 leave", "1 say"], "one process");
    assert_eq!((current(&app, &id).leaf.as_deref(), current(&app, &id).background_running()), (Some("1:q1"), 1));
    crate::thread_do(app.clone(), id.clone(), "background-stop:b1".into(), None).unwrap();
    until("it has stopped", || current(&app, &id).background_running() == 0);
    until("the process has gone", || !has_run(&id));
    assert_eq!(noted_by(&script)[4..], ["1 kill", "1 closed", "1 gone"]);
    let thread = current(&app, &id);
    assert_eq!((thread.status, cards(&thread)[0].3), (Status::Idle, BackgroundState::Stopped));
    assert!(!thread.items.iter().any(|item| matches!(item, Item::Notice { .. } | Item::Woke { .. })), "{:#?}", thread.items);
    // With no process left to ask, the card is settled all the same.
    crate::runner::stop_background(&app, &id, "b1").unwrap();
    let _ = std::fs::remove_dir_all(root);
}

/// Something ends by itself: Grok tells its agent in a turn it begins, and then the process goes.
#[cfg(unix)]
#[test]
fn a_command_that_ends_by_itself_wakes_the_agent() {
    let (app, root, script, _) = app_with_a_stand_in();
    let id = say(&app, None, "Leave briefly.", on("stood-in", "default"));
    until("its own turn", || replies(&current(&app, &id)).len() == 2);
    until("the process has gone", || !has_run(&id));
    let thread = current(&app, &id);
    assert_eq!((replies(&thread), cards(&thread)[0].3, thread.status), (vec!["Left it.", "It ended."], BackgroundState::Done, Status::Idle));
    assert_eq!(thread.items.iter().filter(|item| matches!(item, Item::Woke { .. })).count(), 1);
    assert_eq!((thread.leaf.as_deref(), noted_by(&script)[3..].to_vec()), (Some("0:q0"), vec!["1 closed".to_string(), "1 gone".to_string()]));
    let _ = std::fs::remove_dir_all(root);
}

/// Another mode takes another process, and Stop with no turn under way ends the one that waits:
/// either way what ran in the background is over, and its card says so.
#[cfg(unix)]
#[test]
fn what_runs_in_the_background_goes_with_its_process() {
    let (app, root, script, _) = app_with_a_stand_in();
    let id = say(&app, None, "Leave it.", on("stood-in", "default"));
    say(&app, Some(&id), "Say more.", on("stood-in", "auto"));
    assert_eq!(current(&app, &id).background_running(), 0);
    let noted = noted_by(&script);
    assert_eq!(noted[3..8], ["1 closed", "1 gone", "2 begun", "2 resume", "2 say"], "the first is gone before the next asks for the session");
    until("it is over", || !has_run(&id));
    let other = say(&app, None, "Leave it.", on("stood-in", "default"));
    crate::stop(app.clone(), other.clone());
    until("it is over", || !has_run(&other));
    assert_eq!((current(&app, &other).background_running(), cards(&current(&app, &other))[0].3), (0, BackgroundState::Stopped));
    assert!(noted_by(&script).last().unwrap().ends_with(" gone"), "its input was closed, and it was not killed");
    let _ = std::fs::remove_dir_all(root);
}

/// A fork from a message begins after the turn before it. A copy that could not be opened is
/// deleted, once the process that made it has gone.
#[cfg(unix)]
#[test]
fn a_fork_is_cut_in_grok_s_record_and_leaves_no_copy_unused() {
    let (app, root, script, _) = app_with_a_stand_in();
    let id = say(&app, None, "Say one.", on("stood-in", "default"));
    say(&app, Some(&id), "Say two.", on("stood-in", "default"));
    until("it is over", || !has_run(&id));
    let second = current(&app, &id).items.iter().rev().find_map(|item| match item { Item::User { id, .. } => Some(id.clone()), _ => None });
    let choice = || Choice::Fork { thread_id: id.clone(), at: second.clone() };
    let before = noted_by(&script).len();
    let fork = dispatch(&app, "p", "Say other.", choice(), on("stood-in", "default"), Vec::new()).unwrap().thread_id;
    until("the fork's reply", || current(&app, &fork).status == Status::Idle);
    until("it is over", || !has_run(&fork));
    assert_eq!(noted_by(&script)[before..before + 4], ["3 begun", "3 fork to 0", "3 resume", "3 say"]);
    assert_eq!(replies(&current(&app, &fork)).len(), 2, "one it took along, and its own");

    std::fs::write(format!("{}.shut", script.display()), "").unwrap();
    let failed = dispatch(&app, "p", "Say other.", choice(), on("stood-in", "default"), Vec::new()).unwrap().thread_id;
    until("it failed", || current(&app, &failed).status == Status::Failed);
    until("the copy is deleted", || noted_by(&script).last().is_some_and(|line| line.ends_with(&format!("delete {COPY}"))));
    let noted = noted_by(&script);
    assert!(noted[noted.len() - 2].ends_with(" gone"), "{noted:?}");
    assert_eq!(current(&app, &failed).session_id, None);
    let _ = std::fs::remove_dir_all(root);
}

/// A thread's new title goes to Grok's record: through the run that has the session open, or a
/// process that opens none.
#[cfg(unix)]
#[test]
fn a_new_title_goes_to_grok_s_record() {
    let (app, root, script, _) = app_with_a_stand_in();
    let id = dispatch(&app, "p", "Build it.", Choice::New, on("stood-in", "default"), Vec::new()).unwrap().thread_id;
    until("the reply", || !replies(&current(&app, &id)).is_empty());
    crate::rename_thread(app.clone(), id.clone(), "While it works".into()).unwrap();
    until("it was told", || noted_by(&script).iter().any(|line| line == "1 rename While it works"));
    crate::stop(app.clone(), id.clone());
    until("it is over", || !has_run(&id));
    let before = noted_by(&script).len();
    crate::rename_thread(app.clone(), id.clone(), "  At   rest ".into()).unwrap();
    assert_eq!(noted_by(&script)[before..], ["2 begun", "2 rename At rest", "2 closed", "2 gone"]);
    assert_eq!(current(&app, &id).title, "At rest");
    let _ = std::fs::remove_dir_all(root);
}

/// What fills a session is asked of the run that has it open, or of a process that only opens
/// it. It is not asked again of a conversation that is as long as when Grok last said.
#[cfg(unix)]
#[test]
fn what_fills_a_session_is_asked_without_a_turn() {
    let (app, root, script, folder) = app_with_a_stand_in();
    let id = dispatch(&app, "p", "Build it.", Choice::New, on("stood-in", "default"), Vec::new()).unwrap().thread_id;
    until("the reply", || !replies(&current(&app, &id)).is_empty());
    let begun = || noted_by(&script).iter().filter(|line| line.ends_with(" begun")).count();
    assert_eq!(context_now(&id, &folder, "s1", None).unwrap()["used"], 700);
    assert_eq!(begun(), 1, "its own process said");
    crate::stop(app.clone(), id.clone());
    until("it is over", || !has_run(&id));
    // A session no other test has, as what Grok said last of one is kept by its id.
    let session = "asked-about-alone";
    assert_eq!(context_now(&id, &folder, session, Some(700)).unwrap()["total"], 200_000);
    assert_eq!(begun(), 2);
    assert!(context_now(&id, &folder, session, Some(700)).is_some());
    assert_eq!(begun(), 2, "it said so already");
    assert!(context_now(&id, &folder, session, Some(900)).is_some());
    assert_eq!(begun(), 3, "it is longer by now");
    assert!(!noted_by(&script).iter().any(|line| line.ends_with("prompt") && !line.starts_with("1 ")));
    let held = Borrowed::of(session).unwrap();
    assert_eq!(context_now(&id, &folder, session, Some(1)), None, "one process at a time");
    drop(held);
    let _ = std::fs::remove_dir_all(root);
}

/// A question on the side is asked in a copy that may do nothing, and the copy is deleted, whether
/// or not there was an answer.
#[cfg(unix)]
#[test]
fn a_question_on_the_side_leaves_no_copy_behind() {
    let (_app, root, script, folder) = app_with_a_stand_in();
    assert_eq!(side::ask(&folder, "s1", Some("stood-in"), "Which file?").as_deref(), Ok("main.rs"));
    assert!(side::ask(&folder, "s1", None, "No answer?").is_err());
    let noted = noted_by(&script);
    let forgot = format!("delete {COPY}");
    let said = |line: &String| line.split_once(' ').map(|(_, what)| what.to_string()).unwrap();
    // The process that made the copy is gone before the copy is deleted: Grok keeps one in use.
    let first: Vec<String> = noted.iter().map(said).take_while(|what| *what != forgot).collect();
    assert_eq!(first[..6], ["apart", "begun", "fork", "resume", "question", "refused"], "{noted:?}");
    assert_eq!(noted.iter().map(said).filter(|what| *what == forgot).count(), 2, "{noted:?}");
    let _ = std::fs::remove_dir_all(root);
}

/// The talk a question on the side is, as Ruddy writes it.
#[test]
fn a_question_on_the_side_is_asked_of_a_copy_with_no_servers() {
    let copy = "5fd137db-5d11-4720-856e-79b5647fe97b";
    let wire = Wire::default();
    let (tell, said) = mpsc::channel();
    let answer = |id: u64, result: Value| tell.send(json!({ "jsonrpc": "2.0", "id": id, "result": result })).unwrap();
    let words = |session: &str, text: &str| json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "sessionId": session, "update": { "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": text } } } });
    // Grok's answers wait in the order they are asked for.
    answer(1, hello_back(&["cached_token"]));
    answer(2, json!({ "newSessionId": copy }));
    tell.send(words(copy, "of the history")).unwrap();
    let mut opened = session_on("another", 200_000, &[]);
    opened["modes"]["currentModeId"] = json!("plan");
    answer(3, opened);
    answer(4, json!({ "configOptions": session_on("picked", 0, &["low", "high"])["configOptions"] }));
    answer(5, json!({}));
    answer(6, Value::Null);
    tell.send(words("s1", "busy")).unwrap();
    tell.send(words(copy, "main.rs")).unwrap();
    answer(7, json!({ "stopReason": "end_turn" }));
    answer(8, Value::Null);
    let asking = side::Asking { cwd: "/work/project", session: "s1", model: Some("picked"), question: "Which file?" };
    let mut made = None;
    let said = side::converse(&mut wire.clone(), &said, Instant::now() + Duration::from_secs(5), &asking, &mut made);
    assert_eq!((said.as_deref(), made.as_deref()), (Ok("main.rs"), Some(copy)));
    assert_eq!(wire.methods(), ["initialize", "_x.ai/session/fork", "session/resume", SET, SET, "session/set_mode", "session/prompt", "session/close"]);
    let lines = wire.lines();
    assert_eq!(lines[1]["params"], json!({ "sourceSessionId": "s1", "sourceCwd": "/work/project", "newCwd": "/work/project" }));
    assert_eq!(lines[2]["params"], json!({ "sessionId": copy, "cwd": "/work/project", "mcpServers": [] }));
    assert_eq!(lines[4]["params"], json!({ "sessionId": copy, "configId": "reasoning_effort", "value": "low" }));
    assert_eq!(lines[5]["params"], json!({ "sessionId": copy, "modeId": "ask" }));
    assert_eq!(lines[6]["params"]["prompt"][0]["text"], crate::side::prompt("Which file?"));
    for not in ["5fd137db", "", "--all", "5fd137db-5d11-4720-856e-79b5647fe97a-x", "5fd137db-5d11-4720-856e-79b5647fe97g"] {
        assert!(!side::whole_id(not), "{not} would be deleted");
    }
}

/// The copy is put in the mode that changes nothing. Where Grok has none, or will not take it, the
/// copy asks before each step, and is refused.
#[test]
fn a_question_on_the_side_is_asked_in_the_mode_that_only_answers() {
    let copy = "5fd137db-5d11-4720-856e-79b5647fe97c";
    let modes_set = |now: &str, offered: Option<&[&str]>, takes_it: bool| {
        let wire = Wire::default();
        let (tell, said) = mpsc::channel();
        let mut opened = session_on("made-up", 200_000, &[]);
        opened["modes"] = json!({ "currentModeId": now });
        if let Some(offered) = offered {
            opened["modes"]["availableModes"] = offered.iter().map(|mode| json!({ "id": mode })).collect();
        }
        let asks = offered.is_none_or(|offered| offered.contains(&"ask"));
        let mut answers = vec![json!({ "result": hello_back(&["cached_token"]) }), json!({ "result": { "newSessionId": copy } }), json!({ "result": opened })];
        if asks {
            answers.push(if takes_it { json!({ "result": {} }) } else { json!({ "error": { "code": -32602, "message": "no such mode" } }) });
        }
        if !(asks && takes_it) && now != "default" {
            answers.push(json!({ "result": {} }));
        }
        answers.extend([json!({ "result": { "stopReason": "end_turn" } }), json!({ "result": null })]);
        let prompt = answers.len() - 1;
        for (i, answer) in answers.into_iter().enumerate() {
            if i + 1 == prompt {
                tell.send(json!({ "method": "session/update", "params": { "sessionId": copy, "update": { "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": "Yes." } } } })).unwrap();
            }
            let mut answer = answer;
            answer["id"] = json!(i + 1);
            tell.send(answer).unwrap();
        }
        let asking = side::Asking { cwd: "/work/project", session: "s1", model: None, question: "Is it?" };
        let answer = side::converse(&mut wire.clone(), &said, Instant::now() + Duration::from_secs(5), &asking, &mut None);
        assert_eq!(answer.as_deref(), Ok("Yes."), "{now} {offered:?} {takes_it}");
        wire.all("session/set_mode").iter().map(|line| line["params"]["modeId"].as_str().unwrap().to_string()).collect::<Vec<_>>()
    };
    let all: &[&str] = &["default", "plan", "ask"];
    assert_eq!(modes_set("default", Some(all), true), ["ask"]);
    assert_eq!(modes_set("plan", None, true), ["ask"], "it does not say which it has");
    assert_eq!(modes_set("plan", Some(all), false), ["ask", "default"]);
    assert_eq!(modes_set("default", Some(all), false), ["ask"]);
    assert_eq!(modes_set("plan", Some(&all[..2]), true), ["default"]);
    assert!(modes_set("default", Some(&all[..2]), true).is_empty());
}

/// Its own switches go before `agent`: after it, Grok does not start.
#[test]
fn a_question_on_the_side_starts_without_tools_or_memory() {
    let at = |word: &str| side::STARTS.iter().position(|one| *one == word).unwrap();
    assert_eq!(side::STARTS[at("agent")..], ["agent", "--no-leader", "stdio"]);
    assert!(at("--no-memory") < at("agent") && at("--disable-web-search") < at("agent"));
    let tools: Vec<&str> = side::STARTS[at("--disallowed-tools") + 1].split(',').collect();
    for tool in ["read_file", "Read", "write", "Write", "search_replace", "StrReplace", "delete", "Delete", "run_terminal_cmd", "Shell", "grep", "web_search", "WebSearch", "web_fetch", "task", "Task", "image_gen", "GenerateImage", "GenerateVideo", "monitor", "workflow"] {
        assert!(tools.contains(&tool), "{tool}");
    }
    assert!(tools.iter().all(|tool| !tool.is_empty() && tool.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')));
}

/// Ruddy knows the models of an account, and what it opens on. `model` is a name no other test
/// uses: they keep lists and defaults in the same place, at the same time.
fn an_account_is_known(model: &str) {
    let listed = Listed { value: model.into(), name: model.into(), level: None, ..Default::default() };
    let listing = Listing { models: vec![listed], default: Some(model.into()) };
    *KNOWN.lock().unwrap() = Some(Known { bin: model.into(), at: Instant::now(), listing: Ok(listing) });
    *OWN_DEFAULT.lock().unwrap() = Some((model.into(), Some("high".into())));
}

/// Whether that account's list is still kept, and its default.
fn still_known(model: &str) -> (bool, bool) {
    let listed = KNOWN.lock().unwrap().as_ref().is_some_and(|known| known.bin == Path::new(model));
    let opened = OWN_DEFAULT.lock().unwrap().as_ref().is_some_and(|(id, _)| id == model);
    (listed, opened)
}

#[test]
fn a_forgotten_account_leaves_no_models_and_no_default() {
    an_account_is_known("of-a-forgotten-account");
    forget_account();
    assert_eq!(still_known("of-a-forgotten-account"), (false, false));
}

#[cfg(unix)]
#[test]
fn what_grok_says_of_itself_is_read_from_its_commands() {
    let (_app, root, script, folder) = app_with_a_stand_in();
    let prints = |command: &str, text: &str| std::fs::write(format!("{}.{command}", script.display()), text).unwrap();
    prints("whoami", r#"{"status":"unauthenticated","isAuthenticated":false}"#);
    let status = |key: bool| {
        let status = status_of(&script, key);
        (status.signed_in, status.plan, status.hint, status.email)
    };
    an_account_is_known("of-who-was-signed-in");
    assert_eq!(status(false), (Some(false), None, Some("sign in".into()), None));
    assert_eq!(still_known("of-who-was-signed-in"), (false, false), "no one is signed in");
    assert_eq!(status(true), (Some(true), Some("API key".into()), None, None));
    let key_of = |key: bool| status_of(&script, key).key_source;
    assert_eq!((key_of(true).as_deref(), key_of(false)), (Some("XAI_API_KEY"), None));
    prints("whoami", r#"{"status":"authenticated","isAuthenticated":true,"userInfo":{"email":"someone@example.com"}}"#);
    prints("usage", r#"{"status":"ok","plan":"SuperGrok","usedPercent":12.5,"resetsAt":"2027-01-28T07:22:22Z","payAsYouGo":{"mode":"disabled"}}"#);
    assert_eq!(status(true), (Some(true), Some("SuperGrok".into()), None, Some("someone@example.com".into())), "from its usage, where `about` has no plan");
    assert_eq!((key_of(true).as_deref(), key_of(false)), (Some("XAI_API_KEY"), None), "signed in, with a key as well");
    prints("about", "CLI Version   2.0.31\nSubscription Tier   Free\n");
    assert_eq!(status(false).1.as_deref(), Some("Free"));
    assert_eq!(usage_from(&script).unwrap().used, Some(12.5));
    prints("whoami", "panicked");
    assert_eq!(status(false), (None, None, Some("sign-in unknown".into()), None));

    // Its models: the ids it lists, with what it says of each as it is greeted.
    prints("models", "Default model: stood-in\n\nAvailable models:\n  * stood-in (default)\n  * grok-9\n");
    let models = list(&script).unwrap();
    assert_eq!(models.models.iter().map(|model| (model.value.as_str(), model.name.as_str())).collect::<Vec<_>>(), [("stood-in", "Stood In"), ("grok-9", "Grok 9")]);
    assert_eq!((models.default.as_deref(), window_of("stood-in")), (Some("stood-in"), Some(200_000)));
    assert_eq!(offered(&models, None).models[0].description, "Stands in for one.");
    prints("models", "");
    assert_eq!(list(&script).unwrap().models.iter().map(|model| model.value.as_str()).collect::<Vec<_>>(), ["stood-in"]);

    // Its servers, as it finds them in the project, or as its settings have them.
    prints("mcp", r#"[{"name":"docs","enabled":false,"command":"x","args":["--key","secret"]}]"#);
    assert_eq!(mcp_servers(&folder).unwrap(), [McpServer { name: "docs".into(), state: McpState::Off, tools: None, why: None }]);
    prints("inspect", r#"{"mcpServers":[{"name":"linear"}],"skills":[{"name":"deploy","description":"Ship it","userInvocable":true},{"name":"hidden","userInvocable":false}]}"#);
    assert_eq!(mcp_servers(&folder).unwrap(), [McpServer { name: "linear".into(), state: McpState::On, tools: None, why: None }]);
    // Before a run in it, a project's skills are those Grok finds there.
    let _alone = the_shared_list();
    let commands = project_commands(&folder);
    assert!(commands.iter().any(|command| command.name == "deploy") && !commands.iter().any(|command| command.name == "hidden"));
    let _ = std::fs::remove_dir_all(root);
}

/// As Ruddy closes, a turn is cancelled and its thread left as it is: it is marked as closed when
/// Ruddy is next opened, and its manager is not told that the worker is done.
#[test]
fn closing_ruddy_leaves_a_worker_s_turn_for_the_next_start() {
    let (app, root) = app_with_a_project();
    let state = app.state::<AppState>();
    let mut stage = Stage::at_work("Check progress");
    let mut worker = a_thread();
    worker.asked = Some(crate::team::Asked { by: "lead".into(), name: "worker".into(), ..Default::default() });
    let id = worker.id.clone();
    state.store.lock().unwrap().data.threads.push(worker);
    let (serial, cwd) = (stage.run.serial, stage.run.cwd.clone());
    let chunk = json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "sessionId": "s1", "update": { "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": "Checking." } } } });
    for effect in stage.run.on_message(&chunk) {
        carry_out(&app, &id, serial, &cwd, effect);
    }
    state.begin_exit();
    stage.run.stopped = true;
    assert!(stage.run.cancel());
    let mut effects = stage.run.on_message(&json!({ "id": stage.run.last_prompt, "result": { "stopReason": "cancelled" } }));
    let asked = stage.wire.all(POINTS)[0]["id"].clone();
    effects.extend(stage.run.on_message(&json!({ "id": asked, "result": { "rewind_points": [] } })));
    assert!(matches!(effects.last(), Some(Effect::TurnEnded(Outcome::Interrupted))));
    RUNS.lock().unwrap().insert(id.clone(), stage.run);
    for effect in effects {
        carry_out(&app, &id, serial, &cwd, effect);
    }
    ended(&app, &id, serial, &cwd, String::new());
    assert!(!has_run(&id));
    let worker = current(&app, &id);
    assert_eq!((worker.status, worker.asked.map(|asked| asked.owes)), (Status::Working, Some(false)));
    state.save_on_exit();
    *state.store.lock().unwrap() = crate::store::Store::load(root.join("state.json"));
    let worker = current(&app, &id);
    assert_eq!((worker.status, replies(&worker)), (Status::Idle, vec!["Checking."]));
    assert!(worker.items.iter().any(|item| matches!(item, Item::Notice { text, .. } if text == crate::store::CLOSED)));
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_goal_s_strip_lets_it_go() {
    let (app, root) = app_with_a_project();
    let mut thread = a_thread();
    thread.status = Status::Idle;
    thread.goal = Stage::working("/goal the tests pass", on("made-up", "default")).thread.goal;
    let id = thread.id.clone();
    app.state::<AppState>().store.lock().unwrap().data.threads.push(thread);
    assert!(goal_do(&app, &id, "goal-dance").is_err());
    crate::thread_do(app.clone(), id.clone(), "goal-clear".into(), None).unwrap();
    assert!(current(&app, &id).goal.is_none());
    assert!(goal_do(&app, &id, "goal-resume").is_err(), "there is none any more");
    let _ = std::fs::remove_dir_all(root);
}
