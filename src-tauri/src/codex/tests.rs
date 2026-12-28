//! Tests of the Codex runner. None of them needs Codex.
//!
//! The first half replays what Codex 0.171.0 really sent on 2026-11-27
//! (`recorded-0.171.0.jsonl`, with this Mac's paths and account taken out)
//! through a run that writes to memory. The runs that were given a browser are
//! in `recorded-0.171.0-browser.jsonl`: there the settings Codex read back are
//! cut down to the three a runner might read, and the browser's folder is
//! called /data/browser/out/thread-1. The second half starts runs for real,
//! against a stand-in for Codex's app-server (`stand-in.sh`). Plans come last,
//! with tests of both kinds.

// The stand-in is a shell script: on Windows its tests, and some helpers, go unused.
#![cfg_attr(windows, allow(dead_code, unused_imports))]

use crate::sys::RealPath;
use super::*;
use crate::e2e::{app_with_a_project, current, last_reply, left_in, settled};
use crate::model::FollowUp;
use crate::{dispatch, runner, Choice};
use std::sync::Arc;
use tauri::test::MockRuntime;

/// The Codex thread the recordings were made on, and the branch taken from it.
const RECORDED_THREAD: &str = "01a21c56-dae8-72f3-a414-a0b91fdeeb19";
const RECORDED_BRANCH: &str = "01a21c59-239a-74f1-b739-c1e6de75f291";

/// Keeps what a run writes to Codex.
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
    fn lines(&self) -> Vec<Value> {
        let written = self.0.lock().unwrap();
        String::from_utf8_lossy(&written).lines().map(|line| serde_json::from_str(line).unwrap()).collect()
    }

    fn last(&self) -> Value {
        self.lines().pop().expect("something was written")
    }

    /// The one request made with this method.
    fn asked(&self, method: &str) -> Value {
        let mut found: Vec<Value> = self.lines().into_iter().filter(|line| line["method"] == method).collect();
        assert_eq!(found.len(), 1, "{method} in {:#?}", self.lines());
        found.remove(0)
    }
}

fn message(id: &str, text: &str) -> Message {
    Message { id: id.into(), text: text.into(), attachments: Vec::new() }
}

fn turn(id: &str, text: &str) -> Prepared {
    Prepared::from(&[message(id, text)]).unwrap()
}

/// A run on the project the recordings were made in, which has said hello.
fn a_run(wire: &Wire, opening: Opening, options: RunOptions, first: &str) -> Run {
    let settings = Settings::from(&options, None).unwrap();
    let mut run = Run::new(None, Box::new(wire.clone()), "/work/project", settings, opening, turn(first, "…"), options);
    run.hello();
    run
}

fn a_thread() -> Thread {
    Thread {
        id: new_id(),
        project_id: "p".into(),
        title: "t".into(),
        agent: "codex".into(),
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

/// Everything Codex sent in one of the recorded runs.
fn recorded_whole(run: &str) -> Vec<Value> {
    include_str!("recorded-0.171.0.jsonl")
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .filter(|line| line["run"] == run)
        .map(|line| line["msg"].clone())
        .collect()
}

/// What Codex sent in one of the recorded runs, leaving out what was about the branch.
fn recorded(run: &str) -> Vec<Value> {
    recorded_whole(run).into_iter().filter(|line| !line.to_string().contains(RECORDED_BRANCH)).collect()
}

thread_local! {
    /// The pictures of the steps played on this thread so far, each with its step.
    static SHOWN: std::cell::RefCell<Vec<(String, Shown)>> = const { std::cell::RefCell::new(Vec::new()) };
}

thread_local! {
    /// What the commands on this thread printed so far, by step.
    static PRINTED: std::cell::RefCell<Vec<(String, crate::outputs::Printed)>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn printed() -> Vec<(String, crate::outputs::Printed)> {
    PRINTED.with(|all| all.take())
}

/// Puts on the step how its command ended, as the app does once what it printed is kept.
fn ran(thread: &mut Thread, step: String, printed: crate::outputs::Printed) {
    let kept = (printed.output.trim().len() as u64, false);
    crate::outputs::ended(&mut thread.items, &step, &printed, kept);
    PRINTED.with(|all| all.borrow_mut().push((step, printed)));
}

thread_local! {
    /// What the steps on this thread did, kept for when they are opened, by step.
    static DETAILS: std::cell::RefCell<Vec<(String, details::Detail)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// The details of the steps played since this was last asked.
fn kept_details() -> Vec<(String, details::Detail)> {
    DETAILS.with(|all| all.take())
}

/// Keeps a step's detail and puts its marks on its line, as the app does.
fn detailed(thread: &mut Thread, step: String, detail: details::Detail, marks: Option<Marks>) {
    if let Some(marks) = marks {
        for item in &mut thread.items {
            if let Item::Tool { id, marks: shown, .. } = item {
                if *id == step {
                    *shown = Some(marks.clone());
                }
            }
        }
    }
    DETAILS.with(|all| all.borrow_mut().push((step, detail)));
}

/// The pictures of the steps played since this was last asked.
fn shown() -> Vec<(String, Shown)> {
    SHOWN.with(|all| all.take())
}

/// Gives the run one message and does to the thread what the run says it
/// means. Returns how the turn ended, if this message ended it.
fn play(run: &mut Run, thread: &mut Thread, message: &Value) -> Option<Outcome> {
    let mut ended = None;
    for effect in run.on_message(message) {
        match effect {
            Effect::Change { apply, .. } => apply(thread),
            Effect::Picture { step, shown } => SHOWN.with(|all| all.borrow_mut().push((step, shown))),
            Effect::Output { step, printed } => ran(thread, step, printed),
            Effect::Detail { step, detail, marks } => detailed(thread, step, detail, marks),
            Effect::TurnEnded(outcome) => ended = Some(outcome),
            // The next turn of a goal starts by itself; these tests play it when it comes.
            Effect::GoalTurn(_) => {}
        }
    }
    ended
}

/// Plays messages until one ends the turn, and returns how, with what is left.
fn play_a_turn<'a>(run: &mut Run, thread: &mut Thread, mut left: &'a [Value]) -> (Outcome, &'a [Value]) {
    while let [message, rest @ ..] = left {
        left = rest;
        if let Some(outcome) = play(run, thread, message) {
            return (outcome, left);
        }
    }
    panic!("the turn never ended: {thread:#?}");
}

/// Plays messages up to and including the first that `until` says yes to.
fn play_until<'a>(
    run: &mut Run,
    thread: &mut Thread,
    mut left: &'a [Value],
    until: impl Fn(&Value) -> bool,
) -> &'a [Value] {
    while let [message, rest @ ..] = left {
        left = rest;
        assert_eq!(play(run, thread, message), None, "the turn ended early");
        if until(message) {
            return left;
        }
    }
    panic!("the message never came: {thread:#?}");
}

/// The thread's items in a few words each, in order.
fn told(thread: &Thread) -> Vec<String> {
    thread
        .items
        .iter()
        .map(|item| match item {
            Item::User { id, follow_up: Some(FollowUp::Queued), .. } => format!("you? {id}"),
            Item::User { id, follow_up: Some(FollowUp::NotSent), .. } => format!("you! {id}"),
            Item::User { id, .. } => format!("you {id}"),
            Item::Text { text, .. } => format!("says {text}"),
            Item::Thought { text, .. } => format!("thought {text}"),
            Item::Tool { name, summary, state, .. } => format!("{name} {state:?}: {summary}"),
            Item::Approval { title, state, .. } => format!("asks {state:?}: {title}"),
            Item::Notice { text, .. } => format!("note {text}"),
            Item::Asked { name, .. } => format!("asked {name}"),
            Item::Background { what, state, .. } => format!("left {state:?}: {what}"),
            Item::Woke { .. } => "woke".to_string(),
            Item::Checklist { steps, .. } => format!("steps {}", steps.len()),
        })
        .collect()
}

fn the_approval(thread: &Thread) -> (String, String, String, bool, Option<String>, Option<String>) {
    thread
        .items
        .iter()
        .rev()
        .find_map(|item| match item {
            Item::Approval { id, title, detail, can_always, always_label, always_note, .. } => {
                Some((id.clone(), title.clone(), detail.clone(), *can_always, always_label.clone(), always_note.clone()))
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("no approval in {thread:#?}"))
}

fn queued(id: &str) -> Item {
    Item::User {
        id: id.into(),
        at: 0,
        text: "Also: what is 7 times 6? Put the number in your reply.".into(),
        attachments: Vec::new(),
        follow_up: Some(FollowUp::Queued),
        steered: false,
        after: None,
        turn_id: None,
        lead: None,
        by: None,
        device: None,
        about: Vec::new(),
        team_note: Vec::new(), team_shown: Vec::new(),
    }
}

// ---- What Codex really sent ----

#[test]
fn a_recorded_turn_becomes_a_reply_in_a_thread_ruddy_can_carry_on() {
    let wire = Wire::default();
    let options = RunOptions { model: Some("gpt-6-luna".into()), effort: Some("low".into()), ..Default::default() };
    let mut run = a_run(&wire, Opening::New, options, "msg-1");
    let mut thread = a_thread();
    let lines = recorded("reply");

    let (outcome, left) = play_a_turn(&mut run, &mut thread, &lines);
    assert_eq!(outcome, Outcome::Completed);
    assert!(left.is_empty(), "{left:#?}");
    assert_eq!(told(&thread), ["says pineapple"]);
    assert_eq!(thread.session_id.as_deref(), Some(RECORDED_THREAD));
    assert_eq!(thread.model.as_deref(), Some("gpt-6-luna"));

    // What Ruddy said to get there: hello, then a thread in the project, then the turn.
    let said: Vec<String> = wire.lines().iter().map(|line| line["method"].as_str().unwrap_or("answer").to_string()).collect();
    assert_eq!(said, ["initialize", "initialized", "thread/start", "turn/start"]);
    assert_eq!(wire.asked("initialize")["params"]["clientInfo"]["name"], "ruddy");
    let asked = wire.asked("thread/start");
    assert_eq!(
        asked["params"],
        json!({ "cwd": "/work/project", "approvalPolicy": "on-request", "sandbox": "workspace-write", "model": "gpt-6-luna" })
    );
    let started = wire.asked("turn/start");
    assert_eq!(started["params"]["threadId"], RECORDED_THREAD);
    assert_eq!(started["params"]["clientUserMessageId"], "msg-1");
    assert_eq!(started["params"]["effort"], "low");
    assert_eq!(started["params"]["summary"], "detailed", "the agent's reasoning comes as a summary in words");
    assert_eq!(started["params"]["input"], json!([{ "type": "text", "text": "…", "text_elements": [] }]));
}

#[test]
fn a_recorded_command_waits_for_an_answer_and_runs_once_allowed() {
    let wire = Wire::default();
    let options = RunOptions { mode: Some("read-only".into()), ..Default::default() };
    let mut run = a_run(&wire, Opening::Resume(RECORDED_THREAD.into()), options, "msg-A");
    let mut thread = a_thread();
    let lines = recorded("resume-and-command");

    // The thread is carried on in a new process, and the agent remembers it.
    let (outcome, left) = play_a_turn(&mut run, &mut thread, &lines);
    assert_eq!(outcome, Outcome::Completed);
    assert_eq!(told(&thread), ["says pineapple"]);
    let resumed = wire.asked("thread/resume");
    assert_eq!(resumed["params"]["threadId"], RECORDED_THREAD);
    assert_eq!(resumed["params"]["excludeTurns"], true);
    assert_eq!((&resumed["params"]["approvalPolicy"], &resumed["params"]["sandbox"]), (&json!("untrusted"), &json!("read-only")));

    // The next turn, in the same process, wants to run a command.
    run.start_turn(turn("msg-B", "…"));
    let left = play_until(&mut run, &mut thread, left, |line| line["method"] == "item/commandExecution/requestApproval");
    assert_eq!(thread.status, Status::Waiting);
    let (approval, title, detail, can_always, label, note) = the_approval(&thread);
    assert_eq!(title, "Codex wants to run a command");
    assert_eq!(detail, "mkdir made-by-probe");
    assert!(can_always);
    assert_eq!(label.as_deref(), Some("Always allow mkdir made-by-probe"));
    assert!(note.is_some_and(|note| note.contains("`mkdir made-by-probe`") && note.contains("Codex’s own rules")));
    assert_eq!(
        told(&thread)[1..],
        [
            "says I’ll run that exact shell command now.",
            "Bash Running: Ran mkdir made-by-probe",
            "asks Pending: Codex wants to run a command"
        ]
    );

    run.answer(&approval, Answer::Once).unwrap();
    assert_eq!(wire.last(), json!({ "id": 0, "result": { "decision": "accept" } }));
    assert!(run.answer(&approval, Answer::Once).is_err(), "an approval is answered once");

    let (outcome, left) = play_a_turn(&mut run, &mut thread, left);
    assert_eq!(outcome, Outcome::Completed);
    assert!(left.is_empty());
    // It printed nothing: its card says so, and how it ended.
    let [(_, ran)] = &printed()[..] else { panic!("one command") };
    assert_eq!((ran.output.as_str(), ran.code, ran.ms), ("", Some(0), Some(0)));
    assert_eq!(
        told(&thread)[2..],
        [
            "Bash Ok: Ran mkdir made-by-probe",
            // Ruddy answered this one itself, so Codex settling it changes nothing.
            "asks Pending: Codex wants to run a command",
            "says `mkdir made-by-probe` completed successfully."
        ]
    );
}

#[test]
fn a_recorded_file_change_asks_with_its_files_and_a_follow_up_joins_the_turn() {
    let wire = Wire::default();
    let mut run = a_run(&wire, Opening::Resume(RECORDED_THREAD.into()), RunOptions::default(), "msg-C");
    let mut thread = a_thread();
    let lines = recorded("file-change-and-follow-up");

    let left = play_until(&mut run, &mut thread, &lines, |line| line["method"] == "item/fileChange/requestApproval");
    let (approval, title, detail, can_always, label, _) = the_approval(&thread);
    assert_eq!((title.as_str(), detail.as_str()), ("Codex wants to change a file", "note.txt   +1 −0"));
    assert!(!can_always && label.is_none());
    run.answer(&approval, Answer::Always).unwrap();
    assert_eq!(wire.last(), json!({ "id": 0, "result": { "decision": "accept" } }));

    let (outcome, left) = play_a_turn(&mut run, &mut thread, left);
    assert_eq!(outcome, Outcome::Completed);
    assert_eq!(told(&thread)[1], "Write Ok: Wrote note.txt");

    // While the agent is on a command, a second message arrives.
    run.start_turn(turn("msg-D", "…"));
    let left = play_until(&mut run, &mut thread, left, |line| {
        line["method"] == "item/started" && line["params"]["item"]["type"] == "commandExecution"
    });
    thread.items.push(queued("msg-steer"));
    run.steer(turn("msg-steer", "Also: what is 7 times 6? Put the number in your reply."));
    let steered = wire.asked("turn/steer");
    assert_eq!(steered["params"]["threadId"], RECORDED_THREAD);
    assert_eq!(steered["params"]["expectedTurnId"], "01a21c58-0613-79e3-9ef1-87dc24102d72");
    assert_eq!(steered["params"]["clientUserMessageId"], "msg-steer");
    assert_eq!(told(&thread).last().unwrap(), "you? msg-steer");

    // Codex takes it at once, and the reply answers both.
    let (outcome, left) = play_a_turn(&mut run, &mut thread, left);
    assert_eq!(outcome, Outcome::Completed);
    assert!(left.is_empty());
    let after: Vec<String> = told(&thread).into_iter().skip_while(|line| line != "you msg-steer").collect();
    assert_eq!(after, ["you msg-steer", "says DONE 42"]);
    assert!(thread.items.iter().any(|item| matches!(item, Item::User { id, steered: true, follow_up: None, .. } if id == "msg-steer")));
    assert!(told(&thread).contains(&"Bash Ok: Ran sleep 8".to_string()), "{:#?}", told(&thread));
}

#[test]
fn a_recorded_stop_ends_the_turn_as_stopped() {
    let wire = Wire::default();
    let mut run = a_run(&wire, Opening::Resume(RECORDED_THREAD.into()), RunOptions::default(), "msg-E");
    let mut thread = a_thread();
    let lines = recorded("stop");

    let left = play_until(&mut run, &mut thread, &lines, |line| {
        line["method"] == "item/started" && line["params"]["item"]["type"] == "commandExecution"
    });
    assert!(run.interrupt());
    let stop = wire.asked("turn/interrupt");
    assert_eq!(stop["params"], json!({ "threadId": RECORDED_THREAD, "turnId": "01a21c58-5fe9-7a02-bf28-6ef014e43f74" }));

    let (outcome, left) = play_a_turn(&mut run, &mut thread, left);
    assert_eq!(outcome, Outcome::Interrupted);
    assert!(left.is_empty());
    // Codex never says how the command it was on ended. Tidying up after the turn does.
    assert_eq!(told(&thread).last().unwrap(), "Bash Running: Ran sleep 30");
    tidy(&mut thread);
    assert_eq!(told(&thread).last().unwrap(), "Bash Error: Ran sleep 30");
    assert!(!run.interrupt(), "there is no turn left to stop");
}

#[test]
fn a_recorded_denial_leaves_the_command_and_the_agent_carries_on() {
    let wire = Wire::default();
    let mut run = a_run(&wire, Opening::Resume(RECORDED_THREAD.into()), RunOptions::default(), "msg-F");
    let mut thread = a_thread();
    let lines = recorded("deny-and-branch");

    let left = play_until(&mut run, &mut thread, &lines, |line| line["method"] == "item/commandExecution/requestApproval");
    let (approval, ..) = the_approval(&thread);
    run.answer(&approval, Answer::Deny).unwrap();
    assert_eq!(wire.last(), json!({ "id": 0, "result": { "decision": "decline" } }));
    let (outcome, left) = play_a_turn(&mut run, &mut thread, left);
    assert_eq!(outcome, Outcome::Completed);
    assert_eq!(
        told(&thread)[1..],
        [
            "Bash Error: Ran mkdir declined-by-probe",
            "asks Pending: Codex wants to run a command",
            "says The command was not run; approval was rejected."
        ]
    );

    // In the next turn Codex settles the request itself, as when the turn is stopped
    // while it waits. The approval can no longer be answered, here or in the thread.
    run.start_turn(turn("msg-G", "…"));
    let left = play_until(&mut run, &mut thread, left, |line| line["method"] == "serverRequest/resolved");
    assert_eq!(told(&thread).last().unwrap(), "asks Expired: Codex wants to run a command");
    assert_eq!(thread.status, Status::Working);
    let (approval, ..) = the_approval(&thread);
    assert!(run.answer(&approval, Answer::Once).is_err());
    let (outcome, _) = play_a_turn(&mut run, &mut thread, left);
    assert_eq!(outcome, Outcome::Interrupted);
}

#[test]
fn a_branch_asks_codex_for_a_copy_and_carries_on_in_it() {
    let wire = Wire::default();
    let mut run = a_run(&wire, Opening::Fork(RECORDED_THREAD.into(), None), RunOptions::default(), "msg-H");
    let mut thread = a_thread();
    // The recording branched in the middle of a longer run, so its answers carry later ids:
    // the copy was the fifth thing asked there, and the turn in it the sixth.
    let lines = recorded_whole("deny-and-branch");
    let answer = |was: u64, id: u64| {
        let mut line = lines.iter().find(|line| line["method"].is_null() && line["id"] == was).unwrap().clone();
        line["id"] = json!(id);
        line
    };
    let (forked, started) = (answer(5, 2), answer(6, 3));
    assert_eq!(forked["result"]["thread"]["forkedFromId"], RECORDED_THREAD);

    play(&mut run, &mut thread, &json!({ "id": 1, "result": {} }));
    let asked = wire.asked("thread/fork");
    assert_eq!((&asked["params"]["threadId"], &asked["params"]["excludeTurns"]), (&json!(RECORDED_THREAD), &json!(true)));
    play(&mut run, &mut thread, &forked);
    assert_eq!(thread.session_id.as_deref(), Some(RECORDED_BRANCH));
    assert_eq!(wire.asked("turn/start")["params"]["threadId"], RECORDED_BRANCH);

    play(&mut run, &mut thread, &started);
    // What Codex then said about the branch. The original's turns are not this run's.
    let notes: Vec<Value> = lines
        .iter()
        .filter(|line| !line["method"].is_null() && line.to_string().contains(RECORDED_BRANCH))
        .cloned()
        .collect();
    let (outcome, _) = play_a_turn(&mut run, &mut thread, &notes);
    assert_eq!(outcome, Outcome::Completed);
    assert_eq!(told(&thread), ["says pineapple"]);
}

// ---- What Codex really sent to a run with a browser ----

/// What Codex sent in one of the recorded runs that were given a browser. When they were
/// recorded Ruddy asked for the user's settings second, which it no longer does for a browser:
/// that answer is left out, and the ones after it answer the request before.
fn recorded_browser(run: &str) -> Vec<Value> {
    include_str!("recorded-0.171.0-browser.jsonl")
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .filter(|line| line["run"] == run)
        .map(|line| line["msg"].clone())
        .filter_map(|mut message| {
            let answers = if message["method"].is_null() { message["id"].as_u64() } else { None };
            match answers {
                Some(2) => return None,
                Some(id) if id > 2 => message["id"] = json!(id - 1),
                _ => {}
            }
            Some(message)
        })
        .collect()
}

/// A browser as `browser.rs` gives one to a run.
fn a_browser(allowed: bool) -> browser::ForCodex {
    browser::ForCodex {
        server: json!({ "command": "/opt/node/bin/node", "args": ["cli.js", "--headless"] }),
        allowed,
    }
}

/// A run that was given a browser, and has said hello.
fn a_run_with_a_browser(wire: &Wire, opening: Opening, options: RunOptions, allowed: bool) -> Run {
    let settings = Settings::from(&options, None).unwrap();
    let mut run = Run::new(None, Box::new(wire.clone()), "/work/project", settings, opening, turn("msg-1", "…"), options);
    run.give(Some(a_browser(allowed)));
    run.hello();
    run
}

/// The thread's steps in order: the tool without its server, how it ended, and what it says.
fn steps(thread: &Thread) -> Vec<String> {
    thread
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Tool { name, summary, state, .. } => {
                Some(format!("{} {state:?}: {summary}", name.rsplit("__").next().unwrap_or(name)))
            }
            _ => None,
        })
        .collect()
}

fn asks_about_a_tool(line: &Value) -> bool {
    line["method"] == "mcpServer/elicitation/request"
}

#[test]
fn a_recorded_browser_turn_asks_before_it_acts_and_reads_as_claude_codes_does() {
    let wire = Wire::default();
    let options = RunOptions { model: Some("gpt-6-luna".into()), effort: Some("low".into()), ..Default::default() };
    let mut run = a_run_with_a_browser(&wire, Opening::New, options, false);
    let mut thread = a_thread();
    let lines = recorded_browser("asks");

    // Opening a page asks first, and shows the address.
    let left = play_until(&mut run, &mut thread, &lines, asks_about_a_tool);
    assert_eq!(thread.status, Status::Waiting);
    let (approval, title, detail, can_always, label, note) = the_approval(&thread);
    assert_eq!((title.as_str(), detail.as_str()), ("Codex wants to open a page", "http://127.0.0.1:61320/"));
    // "Always" is kept for the project, as Claude Code's is, so the button needs no words of Codex's.
    assert!(can_always && label.is_none() && note.is_none());
    assert_eq!(steps(&thread), ["browser_navigate Running: Opened 127.0.0.1:61320"]);

    // What Ruddy said to get there. The thread is given the browser with not a word about it: the
    // browser's own tools say what Codex has to know, and the user's instructions stay theirs.
    let said: Vec<String> = wire.lines().iter().map(|line| line["method"].as_str().unwrap_or("answer").to_string()).collect();
    assert_eq!(said, ["initialize", "initialized", "thread/start", "turn/start"]);
    let asked = wire.asked("thread/start");
    assert_eq!(asked["params"]["config"], json!({ "mcp_servers.ruddy-browser": a_browser(false).server }));
    assert!(asked["params"]["developerInstructions"].is_null(), "{asked}");
    assert_eq!((&asked["params"]["approvalPolicy"], &asked["params"]["sandbox"]), (&json!("on-request"), &json!("workspace-write")));

    assert_eq!(run.answer(&approval, Answer::Once), Ok(false));
    assert_eq!(wire.last(), json!({ "id": 0, "result": { "action": "accept", "content": {}, "_meta": null } }));

    // Reading the page does not ask. Clicking does, and says what would be clicked and where.
    let left = play_until(&mut run, &mut thread, left, asks_about_a_tool);
    let (approval, title, detail, ..) = the_approval(&thread);
    assert_eq!((title.as_str(), detail.as_str()), ("Codex wants to click on a page", "PELICAN button\non 127.0.0.1:61320"));
    assert_eq!(run.answer(&approval, Answer::Once), Ok(false));
    assert_eq!(wire.last(), json!({ "id": 1, "result": { "action": "accept", "content": {}, "_meta": null } }));

    let (outcome, left) = play_a_turn(&mut run, &mut thread, left);
    assert_eq!(outcome, Outcome::Completed);
    assert!(left.is_empty(), "{left:#?}");
    assert_eq!(
        steps(&thread),
        [
            "browser_navigate Ok: Opened 127.0.0.1:61320",
            "browser_snapshot Ok: Read the page 127.0.0.1:61320",
            "browser_click Ok: Clicked PELICAN button",
            "browser_take_screenshot Ok: Took a screenshot 127.0.0.1:61320",
        ]
    );
    assert!(last_reply(&thread).contains("clicked"), "{thread:#?}");
    // Both requests were answered here, so Codex settling them changed nothing.
    assert!(!told(&thread).iter().any(|line| line.starts_with("asks Expired")), "{:#?}", told(&thread));

    // The screenshot came back with its picture, which goes on its step: the page as the browser drew it.
    let shot = thread.items.iter().find_map(|item| match item {
        Item::Tool { id, name, .. } if name == "mcp__ruddy-browser__browser_take_screenshot" => Some(id.clone()),
        _ => None,
    });
    let pictures = shown();
    let [(step, Shown::Returned { images, said })] = pictures.as_slice() else { panic!("{pictures:?}") };
    assert_eq!(Some(step), shot.as_ref());
    assert!(said.is_empty(), "the picture itself came back, so the file it was saved in is not needed");
    let dir = std::env::temp_dir().join(format!("ruddy-codex-{}", new_id()));
    let images: Vec<&str> = images.iter().map(String::as_str).collect();
    let kept = pictures::keep(&dir, "thread-1", step, &images);
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert_eq!((kept[0].media_type.as_str(), kept[0].width, kept[0].height), ("image/png", 1280, 720));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_recorded_refusal_fails_the_browsers_step_and_the_agent_says_so() {
    let wire = Wire::default();
    let options = RunOptions { mode: Some("read-only".into()), ..Default::default() };
    let mut run = a_run_with_a_browser(&wire, Opening::New, options, false);
    let mut thread = a_thread();
    let lines = recorded_browser("denied");

    let left = play_until(&mut run, &mut thread, &lines, asks_about_a_tool);
    assert_eq!(wire.asked("thread/start")["params"]["approvalPolicy"], "untrusted");
    let (approval, title, detail, ..) = the_approval(&thread);
    assert_eq!((title.as_str(), detail.as_str()), ("Codex wants to open a page", "http://127.0.0.1:61345/"));
    assert_eq!(run.answer(&approval, Answer::Deny), Ok(false));
    assert_eq!(wire.last(), json!({ "id": 0, "result": { "action": "decline", "content": null, "_meta": null } }));

    let (outcome, left) = play_a_turn(&mut run, &mut thread, left);
    assert_eq!(outcome, Outcome::Completed);
    assert!(left.is_empty(), "{left:#?}");
    assert_eq!(steps(&thread), ["browser_navigate Error: Opened 127.0.0.1:61345"]);
    assert!(last_reply(&thread).contains("rejected"), "{thread:#?}");
    // The page never opened, so the browser is not on it, and there is nothing to show.
    assert_eq!(run.browser_at, None);
    assert!(shown().is_empty());
}

#[test]
fn a_recorded_screenshot_under_a_name_comes_back_as_the_file_it_was_saved_in() {
    let wire = Wire::default();
    let options = RunOptions { mode: Some("full-access".into()), ..Default::default() };
    // Full access never asks, and the browser is told so with the thread.
    let mut run = a_run_with_a_browser(&wire, Opening::New, options, true);
    let mut thread = a_thread();
    let lines = recorded_browser("named");

    let (outcome, left) = play_a_turn(&mut run, &mut thread, &lines);
    assert_eq!(outcome, Outcome::Completed);
    assert!(left.is_empty(), "{left:#?}");
    // Asking about nothing but a step that wants approval in an app: the browser's never do.
    assert_eq!(wire.asked("thread/start")["params"]["approvalPolicy"], policy_value("never"));
    assert!(!thread.items.iter().any(|item| matches!(item, Item::Approval { .. })), "{thread:#?}");
    assert_eq!(
        steps(&thread),
        [
            "browser_navigate Ok: Opened 127.0.0.1:61361",
            "browser_take_screenshot Ok: Took a screenshot 127.0.0.1:61361",
            // The agent was asked for the file in the project, and copied it there itself.
            "Bash Ok: Ran mkdir -p shots && cp /data/browser/out/thread-1/shots/home.png shots/home.png",
        ]
    );
    assert_eq!(last_reply(&thread), "done");

    // The browser saved the picture and answered with a link to it. The step's words are
    // kept, so the file can be found and shown on the step all the same.
    let pictures = shown();
    let [(_, Shown::Returned { images, said })] = pictures.as_slice() else { panic!("{pictures:?}") };
    assert!(images.is_empty());
    assert_eq!(said.len(), 1);
    assert_eq!(browser::saved(&said[0]), ["/data/browser/out/thread-1/shots/home.png"]);
}

// ---- The run's own rules ----

/// Codex asking leave for a tool of another server, as it was recorded doing.
fn asks_for(id: u64, server: &str, tool: &str, input: Value) -> Value {
    json!({ "id": id, "method": "mcpServer/elicitation/request", "params": {
        "threadId": "x", "turnId": "t", "serverName": server, "environmentId": null, "mode": "form",
        "_meta": { "codex_approval_kind": "mcp_tool_call", "persist": ["session", "always"], "tool_name": tool, "tool_params": input },
        "message": format!("Allow the {server} MCP server to run tool \"{tool}\"?"),
        "requestedSchema": { "type": "object", "properties": {} },
    } })
}

/// A step Codex asks to take in an app on the computer, as Codex's computer use asks.
fn asks_for_app(id: u64, tool: &str, app: &str) -> Value {
    asks_for(id, "cua_repl", tool, json!({ "app": app }))
}

#[test]
fn an_app_on_the_computer_is_asked_for_once_and_its_later_steps_go_ahead() {
    let wire = Wire::default();
    let mut run = a_run(&wire, Opening::New, RunOptions::default(), "msg-1");
    let mut thread = a_thread();
    let accepted = |id: u64| json!({ "id": id, "result": { "action": "accept", "content": {}, "_meta": null } });

    // The first step asks for the app, by its name, with what it would do first.
    play(&mut run, &mut thread, &asks_for_app(0, "press_key", "/Applications/QuickTime Player.app"));
    let (first, title, detail, can_always, label, _) = the_approval(&thread);
    assert_eq!((title.as_str(), detail.as_str()), ("Codex wants to use QuickTime Player", "Press a key"));
    assert!(can_always && label.is_none());
    let card = serde_json::to_value(thread.items.last().unwrap()).unwrap();
    assert_eq!((card["app"].as_str(), card["tool"].as_str()), (Some("QuickTime Player"), Some("mcp__cua_repl__press_key")));
    // A step in another app that asks meanwhile is a card of its own.
    play(&mut run, &mut thread, &asks_for_app(1, "click", "Preview"));
    // And a second step in the same app waits for the same answer.
    play(&mut run, &mut thread, &asks_for_app(2, "get_app_state", "QuickTime Player"));
    let waiting = |thread: &Thread| thread.items.iter().filter(|i| matches!(i, Item::Approval { state: ApprovalState::Pending, .. })).count();
    assert_eq!(waiting(&thread), 3);

    // Yes for this thread: Codex is told yes, for the step that asked and for the one that waited on the same app.
    assert_eq!(run.answer(&first, Answer::Once), Ok(false));
    let told: Vec<Value> = wire.lines().into_iter().filter(|line| line.get("result").is_some()).collect();
    assert!(told.contains(&accepted(0)) && told.contains(&accepted(2)), "{told:?}");
    assert!(!told.contains(&accepted(1)), "Preview was not answered");
    let (app, always, also) = run.kept_app.take().expect("the app is handed on to be kept");
    assert_eq!((app.name.as_str(), always, also.len()), ("QuickTime Player", false, 1));

    // From then on its steps go ahead with no card, each a line in the thread.
    let before = waiting(&thread);
    play(&mut run, &mut thread, &asks_for_app(3, "type_text", "/Applications/QuickTime Player.app"));
    assert_eq!(wire.last(), accepted(3));
    assert_eq!(waiting(&thread), before);
    assert_eq!(steps(&thread).last().map(String::as_str), Some("App Ok: Typed in QuickTime Player"));

    // Deny refuses the step, keeps nothing, and the app asks again next time.
    let (preview, ..) = thread
        .items
        .iter()
        .find_map(|item| match item {
            Item::Approval { id, app: Some(app), state: ApprovalState::Pending, .. } if app == "Preview" => Some((id.clone(), ())),
            _ => None,
        })
        .unwrap();
    assert_eq!(run.answer(&preview, Answer::Deny), Ok(false));
    assert_eq!(wire.last(), json!({ "id": 1, "result": { "action": "decline", "content": null, "_meta": null } }));
    assert!(run.kept_app.is_none());
    play(&mut run, &mut thread, &asks_for_app(4, "click", "Preview"));
    assert_eq!(the_approval(&thread).1, "Codex wants to use Preview");

    // Apps the thread may use already, given when the run starts, never ask.
    run.apps.push(crate::apps::App { id: "com.example.blender".into(), name: "Blender".into() });
    play(&mut run, &mut thread, &asks_for_app(5, "click", "Blender"));
    assert_eq!(wire.last(), accepted(5));

    // A tool of the same server that names no app is asked for as any other tool is.
    play(&mut run, &mut thread, &asks_for(6, "cua_repl", "list_apps", json!({})));
    assert_eq!(the_approval(&thread).1, "Codex wants to use mcp__cua_repl__list_apps");
    // And an `app` on a server that is not the computer is only words.
    play(&mut run, &mut thread, &asks_for(7, "deploys", "ship", json!({ "app": "shop" })));
    assert_eq!(the_approval(&thread).1, "Codex wants to use mcp__deploys__ship");
}

/// Full control: a thread with every app allowed is never asked about one, nor about a step on
/// the computer that names none. Another server's tool still asks.
#[test]
fn a_thread_with_every_app_never_asks_for_one() {
    let wire = Wire::default();
    let mut run = a_run(&wire, Opening::New, RunOptions::default(), "msg-1");
    let mut thread = a_thread();
    let accepted = |id: u64| json!({ "id": id, "result": { "action": "accept", "content": {}, "_meta": null } });
    run.apps.push(crate::apps::App::every());

    play(&mut run, &mut thread, &asks_for_app(0, "click", "/Applications/QuickTime Player.app"));
    assert_eq!(wire.last(), accepted(0));
    play(&mut run, &mut thread, &asks_for_app(1, "type_text", "Preview"));
    assert_eq!(wire.last(), accepted(1));
    play(&mut run, &mut thread, &asks_for(2, "cua_repl", "list_apps", json!({})));
    assert_eq!(wire.last(), accepted(2));
    assert!(!thread.items.iter().any(|item| matches!(item, Item::Approval { .. })));
    assert_eq!(steps(&thread), ["App Ok: Clicked in QuickTime Player", "App Ok: Typed in Preview", "App Ok: List apps"]);

    play(&mut run, &mut thread, &asks_for(3, "deploys", "ship", json!({ "app": "shop" })));
    assert_eq!(the_approval(&thread).1, "Codex wants to use mcp__deploys__ship");
}

#[test]
fn always_for_the_runs_browser_is_ruddys_to_keep_and_other_servers_tools_ask_too() {
    let wire = Wire::default();
    let mut run = a_run_with_a_browser(&wire, Opening::New, RunOptions::default(), false);
    let mut thread = a_thread();
    let accepted = |id: u64| json!({ "id": id, "result": { "action": "accept", "content": {}, "_meta": null } });

    play(&mut run, &mut thread, &asks_for(0, "ruddy-browser", "browser_navigate", json!({ "url": "http://localhost:1420/" })));
    let (first, title, detail, can_always, label, _) = the_approval(&thread);
    assert_eq!((title.as_str(), detail.as_str()), ("Codex wants to open a page", "http://localhost:1420/"));
    assert!(can_always && label.is_none());
    // Codex is told a plain yes. Its own "always" would be written into the user's Codex
    // settings, for a server those settings do not have. The caller is told to keep it.
    assert_eq!(run.answer(&first, Answer::Always), Ok(true));
    assert_eq!(wire.last(), accepted(0));

    // From then on the browser's steps are allowed in this run, with no card.
    let before = thread.items.len();
    thread.status = Status::Working;
    play(&mut run, &mut thread, &asks_for(1, "ruddy-browser", "browser_click", json!({ "element": "Send", "target": "e3" })));
    assert_eq!(wire.last(), accepted(1));
    assert_eq!((thread.items.len(), thread.status), (before, Status::Working));

    // A browser the user set up in Codex themself reads the same way, but is not Ruddy's to allow for good.
    play(&mut run, &mut thread, &asks_for(2, "playwright", "browser_click", json!({ "element": "Send", "target": "e3" })));
    let (theirs, title, detail, can_always, ..) = the_approval(&thread);
    assert_eq!((title.as_str(), detail.as_str()), ("Codex wants to click on a page", "Send"));
    assert!(!can_always);
    assert_eq!(run.answer(&theirs, Answer::Always), Ok(false));
    assert_eq!(wire.last(), accepted(2));

    // Any other server's tool asks under its name, with what it was given.
    play(&mut run, &mut thread, &asks_for(3, "notes", "search", json!({ "query": "tauri" })));
    let (other, title, detail, can_always, ..) = the_approval(&thread);
    assert_eq!((title.as_str(), detail.as_str()), ("Codex wants to use mcp__notes__search", r#"{"query":"tauri"}"#));
    assert!(!can_always);
    assert_eq!(serde_json::to_value(thread.items.last().unwrap()).unwrap()["tool"], "mcp__notes__search");
    assert_eq!(run.answer(&other, Answer::Deny), Ok(false));
    assert_eq!(wire.last(), json!({ "id": 3, "result": { "action": "decline", "content": null, "_meta": null } }));
    // One that was given nothing shows Codex's own question.
    play(&mut run, &mut thread, &asks_for(4, "notes", "sync", Value::Null));
    assert_eq!(the_approval(&thread).2, "Allow the notes MCP server to run tool \"sync\"?");

    // A run that was given no browser has none to allow for good, whatever a server calls itself.
    let wire = Wire::default();
    let mut run = a_run(&wire, Opening::New, RunOptions::default(), "m");
    play(&mut run, &mut thread, &asks_for(0, "ruddy-browser", "browser_navigate", json!({ "url": "http://localhost:1420/" })));
    let (approval, title, _, can_always, ..) = the_approval(&thread);
    assert_eq!(title, "Codex wants to open a page");
    assert!(!can_always);
    assert_eq!(run.answer(&approval, Answer::Always), Ok(false));
}

#[test]
fn the_browser_goes_with_a_thread_carried_on_and_says_nothing_to_codex() {
    // A thread carried on in a new process has a new browser, so it is given one again, and so is
    // a branch. The browser alone is no reason to read the user's instructions, or to send any.
    let mut thread = a_thread();
    let fork = Opening::Fork(RECORDED_THREAD.into(), None);
    for (opening, method, allowed) in [(Opening::Resume(RECORDED_THREAD.into()), "thread/resume", false), (fork, "thread/fork", true)] {
        let wire = Wire::default();
        let mut run = a_run_with_a_browser(&wire, opening, RunOptions::default(), allowed);
        play(&mut run, &mut thread, &json!({ "id": 1, "result": {} }));
        assert!(!wire.lines().iter().any(|line| line["method"] == "config/read"));
        let asked = wire.asked(method);
        assert!(asked["params"]["developerInstructions"].is_null(), "{asked}");
        assert_eq!(asked["params"]["config"], json!({ "mcp_servers.ruddy-browser": a_browser(allowed).server }));
        assert_eq!((&asked["params"]["threadId"], &asked["params"]["excludeTurns"]), (&json!(RECORDED_THREAD), &json!(true)));
    }

    // A run with no browser reads no settings, and sends neither.
    let wire = Wire::default();
    let mut run = a_run(&wire, Opening::New, RunOptions::default(), "m");
    play(&mut run, &mut thread, &json!({ "id": 1, "result": {} }));
    let asked = wire.asked("thread/start");
    assert!(asked["params"]["config"].is_null() && asked["params"]["developerInstructions"].is_null());
    assert!(!wire.lines().iter().any(|line| line["method"] == "config/read"));
}

#[test]
fn a_codex_that_will_not_take_the_browser_still_runs_and_the_thread_says_so() {
    let hello = json!({ "id": 1, "result": {} });

    // As Codex 0.171.0 answered when the browser's settings had a value it did not know.
    let wire = Wire::default();
    let mut run = a_run_with_a_browser(&wire, Opening::New, RunOptions::default(), false);
    let mut thread = a_thread();
    play(&mut run, &mut thread, &hello);
    let refused = json!({ "id": 2, "error": { "code": -32600, "message":
        "failed to load configuration: unknown variant `sometimes`, expected one of `auto`, `prompt`, `writes`, `approve`\nin `mcp_servers.ruddy-browser.default_tools_approval_mode`\n" } });
    assert_eq!(play(&mut run, &mut thread, &refused), None);
    // The thread is asked for again, with no browser.
    let asked: Vec<Value> = wire.lines().into_iter().filter(|line| line["method"] == "thread/start").collect();
    assert_eq!(asked.len(), 2, "{asked:#?}");
    assert!(asked[0]["params"]["config"].is_object() && asked[1]["params"]["config"].is_null());
    assert_eq!(
        told(&thread),
        ["note Codex would not take the browser’s settings, so this run goes without it. failed to load configuration: \
          unknown variant `sometimes`, expected one of `auto`, `prompt`, `writes`, `approve`"]
    );
    play(&mut run, &mut thread, &json!({ "id": 3, "result": { "thread": { "id": "main" } } }));
    assert_eq!(wire.asked("turn/start")["params"]["threadId"], "main");
    // Refused a second time, the run ends.
    let wire = Wire::default();
    let mut run = a_run_with_a_browser(&wire, Opening::New, RunOptions::default(), false);
    play(&mut run, &mut thread, &hello);
    play(&mut run, &mut thread, &refused);
    let mut again = refused.clone();
    again["id"] = json!(3);
    assert!(matches!(play(&mut run, &mut thread, &again), Some(Outcome::Failed(why)) if why.starts_with("Codex could not start: failed to load")));

    // Refused for a reason that has nothing to do with settings, the run ends at once, as it did.
    let wire = Wire::default();
    let mut run = a_run_with_a_browser(&wire, Opening::New, RunOptions::default(), false);
    play(&mut run, &mut thread, &hello);
    let no_model = json!({ "id": 2, "error": { "code": -32600, "message": "model not found" } });
    assert_eq!(play(&mut run, &mut thread, &no_model), Some(Outcome::Failed("Codex could not start: model not found".into())));

    // The thread may start and the browser's server not: as Codex 0.171.0 said it, twice, when
    // the server's command was not there. The thread says so once.
    let wire = Wire::default();
    let mut run = a_run_with_a_browser(&wire, Opening::New, RunOptions::default(), false);
    let mut thread = a_thread();
    play(&mut run, &mut thread, &hello);
    play(&mut run, &mut thread, &json!({ "id": 2, "result": { "thread": { "id": "main" } } }));
    let status = |name: &str, status: &str, error: Value| {
        json!({ "method": "mcpServer/startupStatus/updated", "params": {
            "threadId": "main", "name": name, "environmentId": null, "status": status, "error": error, "failureReason": null } })
    };
    let why = "MCP client for `ruddy-browser` failed to start: MCP startup failed: No such file or directory (os error 2)";
    play(&mut run, &mut thread, &status("ruddy-browser", "starting", Value::Null));
    // A server of the user's own that fails is theirs to see to.
    play(&mut run, &mut thread, &status("notes", "failed", json!("MCP client for `notes` failed to start")));
    assert!(thread.items.is_empty(), "{thread:#?}");
    play(&mut run, &mut thread, &status("ruddy-browser", "failed", json!(why)));
    play(&mut run, &mut thread, &status("ruddy-browser", "starting", Value::Null));
    play(&mut run, &mut thread, &status("ruddy-browser", "failed", json!(why)));
    assert_eq!(told(&thread), [format!("note The browser did not start, so this run goes without it. {why}")]);
    // A run that was given no browser says nothing about one.
    let wire = Wire::default();
    let mut run = a_run(&wire, Opening::New, RunOptions::default(), "m");
    let mut thread = a_thread();
    play(&mut run, &mut thread, &status("ruddy-browser", "failed", json!(why)));
    assert!(thread.items.is_empty());
}

#[test]
fn browser_steps_say_where_the_browser_is_and_a_page_that_never_opened_is_not_it() {
    let wire = Wire::default();
    let mut run = a_run_with_a_browser(&wire, Opening::New, RunOptions::default(), true);
    let mut thread = a_thread();
    let step = |id: &str, tool: &str, input: Value, status: &str| {
        let method = if status == "inProgress" { "item/started" } else { "item/completed" };
        let error = if status == "failed" { json!({ "message": "user rejected MCP tool call" }) } else { Value::Null };
        json!({ "method": method, "params": { "threadId": "x", "turnId": "t", "item": {
            "type": "mcpToolCall", "id": id, "server": "ruddy-browser", "tool": tool, "status": status, "arguments": input, "error": error } } })
    };
    let shop = json!({ "url": "http://localhost:1420/shop" });
    let elsewhere = json!({ "url": "https://example.com/" });
    let script = [
        // Before any page is open a step has no address to add.
        step("s0", "browser_snapshot", json!({}), "completed"),
        step("n1", "browser_navigate", shop.clone(), "inProgress"),
        step("n1", "browser_navigate", shop, "completed"),
        step("s1", "browser_take_screenshot", json!({}), "inProgress"),
        // A page the user would not have opened: the browser stays where it was.
        step("n2", "browser_navigate", elsewhere.clone(), "inProgress"),
        step("n2", "browser_navigate", elsewhere.clone(), "failed"),
        step("s2", "browser_console_messages", json!({}), "completed"),
        // A step Codex reports only once it is over still moves the browser.
        step("n3", "browser_navigate", elsewhere, "completed"),
        step("s3", "browser_take_screenshot", json!({ "element": "Send button" }), "completed"),
        step("s4", "browser_snapshot", json!({}), "completed"),
    ];
    for message in &script {
        play(&mut run, &mut thread, message);
    }
    assert_eq!(
        steps(&thread),
        [
            "browser_snapshot Ok: Read the page",
            "browser_navigate Ok: Opened localhost:1420/shop",
            "browser_take_screenshot Running: Took a screenshot localhost:1420/shop",
            "browser_navigate Error: Opened example.com",
            "browser_console_messages Ok: Read the console localhost:1420/shop",
            "browser_navigate Ok: Opened example.com",
            "browser_take_screenshot Ok: Took a screenshot of Send button",
            "browser_snapshot Ok: Read the page example.com",
        ]
    );
    // None of these returned a picture or named a file.
    assert!(shown().is_empty());

    // A file the browser wrote for the agent is named for what it holds, however the agent reads it.
    let out = "/Users/me/Library/Application Support/dev.ruddy.desktop/browser/out/thread-1";
    let outline = format!("{out}/page-2026-11-27T17-19-26-800Z.yml");
    let read = json!({ "command": format!("/bin/zsh -lc 'cat {outline}'"), "commandActions": [
        { "type": "read", "command": format!("cat {outline}"), "name": "page-2026-11-27T17-19-26-800Z.yml", "path": outline }] });
    assert_eq!(command_step(&read, "/work"), ("Read", "Read the page".to_string()));
    let looked = json!({ "type": "imageView", "id": "i1", "path": format!("{out}/page-2026-11-27T17-19-31-266Z.png") });
    assert_eq!(run.step(&looked).map(|step| step.summary), Some("Looked at its screenshot".to_string()));
}

/// A run whose Codex can use the Mac's apps itself, and has said hello.
fn a_run_with_computer_use(wire: &Wire, opening: Opening, browser: Option<browser::ForCodex>) -> Run {
    let options = RunOptions::default();
    let settings = Settings::from(&options, None).unwrap();
    let mut run = Run::new(None, Box::new(wire.clone()), "/work/project", settings, opening, turn("msg-1", "…"), options);
    run.give(browser);
    run.codex_cua = true;
    run.hello();
    run
}

#[test]
fn a_codex_that_can_use_the_mac_is_told_so_with_no_browser_to_give_it() {
    let hello = json!({ "id": 1, "result": {} });
    let wire = Wire::default();
    let mut run = a_run_with_computer_use(&wire, Opening::New, None);
    let mut thread = a_thread();
    assert!(run.browser.is_none());
    play(&mut run, &mut thread, &hello);
    // The user's own instructions are read first, as they are for a browser, and stay ahead.
    assert_eq!(wire.last()["method"], "config/read");
    assert_eq!(wire.last()["params"], json!({ "cwd": "/work/project", "includeLayers": false }));
    play(&mut run, &mut thread, &json!({ "id": 2, "result": { "config": { "developer_instructions": " Answer in French.\n" } } }));
    let asked = wire.asked("thread/start");
    let told = asked["params"]["developerInstructions"].as_str().unwrap();
    assert_eq!(told, format!("Answer in French.\n\n{}", apps::codex_note(false)));
    assert!(!told.contains("ruddy-browser"), "{told}");
    // It is Codex's own plugin, so no server is given for it.
    assert!(asked["params"]["config"].is_null(), "{asked}");

    // A thread carried on, or copied, is told again.
    for (opening, method) in [
        (Opening::Resume(RECORDED_THREAD.into()), "thread/resume"),
        (Opening::Fork(RECORDED_THREAD.into(), None), "thread/fork"),
    ] {
        let wire = Wire::default();
        let mut run = a_run_with_computer_use(&wire, opening, None);
        play(&mut run, &mut thread, &hello);
        play(&mut run, &mut thread, &json!({ "id": 2, "result": { "config": {} } }));
        assert_eq!(wire.asked(method)["params"]["developerInstructions"], apps::codex_note(false));
    }
}

#[test]
fn a_codex_that_can_use_the_mac_gets_the_hidden_browser_too_and_one_line_on_both() {
    let hello = json!({ "id": 1, "result": {} });
    let settings = json!({ "id": 2, "result": { "config": {} } });
    let state = crate::browser::Browser::default();
    let dir = std::env::temp_dir().join(format!("ruddy-cua-run-{}", new_id()));
    state.settle(&dir, Ok(browser::stand_in()));
    let given = state.for_codex("thread-1", "/work/project", true).unwrap();
    let _ = std::fs::remove_dir_all(&dir);

    let wire = Wire::default();
    let mut run = a_run_with_computer_use(&wire, Opening::New, Some(given.clone()));
    let mut thread = a_thread();
    play(&mut run, &mut thread, &hello);
    play(&mut run, &mut thread, &settings);
    let asked = wire.asked("thread/start");
    assert_eq!(asked["params"]["config"], json!({ "mcp_servers.ruddy-browser": given.server }));
    assert_eq!(asked["params"]["developerInstructions"], apps::codex_note(true));

    // Codex refuses the browser's settings: asked again without it, and told only of the computer.
    let refused = |id: u64| json!({ "id": id, "error": { "code": -32600, "message": "failed to load configuration" } });
    assert_eq!(play(&mut run, &mut thread, &refused(3)), None);
    let asked: Vec<Value> = wire.lines().into_iter().filter(|line| line["method"] == "thread/start").collect();
    assert_eq!(asked.len(), 2, "{asked:#?}");
    assert!(asked[1]["params"]["config"].is_null());
    assert_eq!(asked[1]["params"]["developerInstructions"], apps::codex_note(false));
    // There is nothing more to leave out, so a second refusal ends the run and is not asked again.
    assert!(matches!(play(&mut run, &mut thread, &refused(4)), Some(Outcome::Failed(_))));
    assert_eq!(wire.lines().iter().filter(|line| line["method"] == "thread/start").count(), 2);

    // With no browser to begin with, the first refusal ends it.
    let wire = Wire::default();
    let mut run = a_run_with_computer_use(&wire, Opening::New, None);
    play(&mut run, &mut thread, &hello);
    play(&mut run, &mut thread, &settings);
    assert!(matches!(play(&mut run, &mut thread, &refused(3)), Some(Outcome::Failed(_))));
    wire.asked("thread/start");
}

#[test]
fn a_users_own_instructions_are_never_replaced_unread() {
    // What Ruddy sends takes the place of the user's own instructions to Codex. When those could
    // not be read it says nothing, and the thread starts on theirs.
    let answers = [
        json!({ "id": 2, "error": { "code": -32600, "message": "no settings" } }),
        json!({ "id": 2, "result": {} }),
        json!({ "id": 2, "result": { "config": null } }),
        json!({ "id": 2, "result": { "config": { "developer_instructions": ["Answer in French."] } } }),
    ];
    for answer in &answers {
        for (opening, method) in [
            (Opening::New, "thread/start"),
            (Opening::Resume(RECORDED_THREAD.into()), "thread/resume"),
            (Opening::Fork(RECORDED_THREAD.into(), None), "thread/fork"),
        ] {
            let wire = Wire::default();
            let mut run = a_run_with_computer_use(&wire, opening, Some(a_browser(true)));
            let mut thread = a_thread();
            play(&mut run, &mut thread, &json!({ "id": 1, "result": {} }));
            assert_eq!(play(&mut run, &mut thread, answer), None);
            let asked = wire.asked(method);
            assert!(asked["params"].get("developerInstructions").is_none(), "{answer}: {asked}");
            // The browser comes all the same.
            assert_eq!(asked["params"]["config"]["mcp_servers.ruddy-browser"], a_browser(true).server);
        }
    }
    // Read, and with none of their own in it: only Ruddy's line is sent.
    for config in [json!({}), json!({ "developer_instructions": null }), json!({ "developer_instructions": "  " })] {
        let wire = Wire::default();
        let mut run = a_run_with_computer_use(&wire, Opening::New, None);
        let mut thread = a_thread();
        play(&mut run, &mut thread, &json!({ "id": 1, "result": {} }));
        play(&mut run, &mut thread, &json!({ "id": 2, "result": { "config": config } }));
        assert_eq!(wire.asked("thread/start")["params"]["developerInstructions"], apps::codex_note(false));
    }
}

#[test]
fn computer_use_that_does_not_start_is_said_once() {
    let status = |status: &str, error: Value| {
        json!({ "method": "mcpServer/startupStatus/updated", "params": {
            "threadId": "main", "name": "cua_repl", "environmentId": null, "status": status, "error": error, "failureReason": null } })
    };
    let why = "MCP client for `cua_repl` failed to start: No such file or directory (os error 2)";
    let mut run = a_run_with_computer_use(&Wire::default(), Opening::New, None);
    let mut thread = a_thread();
    play(&mut run, &mut thread, &status("starting", Value::Null));
    play(&mut run, &mut thread, &status("ready", Value::Null));
    assert!(thread.items.is_empty(), "{thread:#?}");
    play(&mut run, &mut thread, &status("failed", json!(why)));
    play(&mut run, &mut thread, &status("starting", Value::Null));
    play(&mut run, &mut thread, &status("failed", json!(why)));
    assert_eq!(told(&thread), [format!("note Codex computer use did not start, so this run cannot control Mac apps. {why}")]);

    // Codex may give no reason.
    let mut run = a_run_with_computer_use(&Wire::default(), Opening::New, None);
    let mut thread = a_thread();
    play(&mut run, &mut thread, &status("failed", Value::Null));
    assert_eq!(told(&thread), ["note Codex computer use did not start, so this run cannot control Mac apps."]);

    // A run that was not told of it says nothing: the server is the user's own to see to.
    let mut run = a_run(&Wire::default(), Opening::New, RunOptions::default(), "m");
    let mut thread = a_thread();
    play(&mut run, &mut thread, &status("failed", json!(why)));
    assert!(thread.items.is_empty());
}

#[test]
fn a_step_on_the_computer_is_called_what_codex_titled_it() {
    let mut run = a_run(&Wire::default(), Opening::New, RunOptions::default(), "m");
    let mut thread = a_thread();
    let step = |id: &str, server: &str, tool: &str, arguments: Value, method: &str| {
        let status = if method == "item/started" { "inProgress" } else { "completed" };
        json!({ "method": method, "params": { "threadId": "x", "turnId": "t", "item": {
            "type": "mcpToolCall", "id": id, "server": server, "tool": tool, "status": status, "arguments": arguments } } })
    };
    let script = json!({ "code": "await cua.getApp('com.google.Chrome')", "title": " Opening the orders page in Chrome\nand more " });
    play(&mut run, &mut thread, &step("c1", "cua_repl", "js", script.clone(), "item/started"));
    assert_eq!(steps(&thread), ["js Running: Opening the orders page in Chrome"]);
    play(&mut run, &mut thread, &step("c1", "cua_repl", "js", script, "item/completed"));
    // A long title is cut. With none, or an empty one, the step is named as any tool's is.
    play(&mut run, &mut thread, &step("c2", "cua_repl", "js", json!({ "title": "x".repeat(200) }), "item/completed"));
    play(&mut run, &mut thread, &step("c3", "cua_repl", "js", json!({ "title": "  " }), "item/completed"));
    play(&mut run, &mut thread, &step("c4", "cua_repl", "js_reset", json!({}), "item/completed"));
    // A title given to another server's tool is only one of its arguments.
    play(&mut run, &mut thread, &step("c5", "notes", "add", json!({ "title": "Groceries" }), "item/completed"));
    assert_eq!(
        steps(&thread),
        [
            "js Ok: Opening the orders page in Chrome".to_string(),
            format!("js Ok: {}", first_line(&"x".repeat(200), 140)),
            "js Ok: Used mcp__cua_repl__js".into(),
            "js_reset Ok: Used mcp__cua_repl__js_reset".into(),
            "add Ok: Used mcp__notes__add".into(),
        ]
    );
}

#[test]
fn each_mode_is_a_policy_and_a_sandbox_of_codexs() {
    let with = |mode: &str| Settings::from(&RunOptions { mode: Some(mode.into()), ..Default::default() }, None).unwrap();
    // Read only has Codex ask, where its own preset would leave asking to the agent.
    assert_eq!((with("read-only").policy, with("read-only").sandbox), ("untrusted", "read-only"));
    assert_eq!((with("auto").policy, with("auto").sandbox), ("on-request", "workspace-write"));
    assert_eq!((with("full-access").policy, with("full-access").sandbox), ("never", "danger-full-access"));
    // A plan is made where nothing can be written, and the agent need not ask before it reads.
    assert_eq!((with("plan").policy, with("plan").sandbox), ("on-request", "read-only"));
    assert!(with("plan").plans && !with("read-only").plans && !with("auto").plans && !with("full-access").plans);
    // With none picked, a run works inside the project and asks before leaving it.
    let usual = Settings::from(&RunOptions::default(), None).unwrap();
    assert_eq!((usual.policy, usual.sandbox, usual.model.as_deref(), usual.tier), ("on-request", "workspace-write", None, None));
}

#[test]
fn picks_that_are_not_codexs_are_refused() {
    let with = |options| Settings::from(&options, None);
    // Claude Code's modes mean nothing to Codex.
    assert!(with(RunOptions { mode: Some("acceptEdits".into()), ..Default::default() }).is_err());
    assert!(with(RunOptions { model: Some("--config".into()), ..Default::default() }).is_err());
    assert!(with(RunOptions { effort: Some("very high".into()), ..Default::default() }).is_err());
    assert!(with(RunOptions { speed: Some("ludicrous".into()), ..Default::default() }).is_err());
    // A level Ruddy has not heard of is Codex's to judge.
    let picked = with(RunOptions {
        model: Some("gpt-6.2-sol".into()),
        effort: Some("ultra".into()),
        speed: Some("fast".into()),
        ..Default::default()
    })
    .unwrap();
    assert_eq!((picked.effort.as_deref(), picked.tier), (Some("ultra"), Some("priority")));
    // The fallback only fills in for a model that was not picked.
    assert_eq!(Settings::from(&RunOptions::default(), Some("gpt-6-luna".into())).unwrap().model.as_deref(), Some("gpt-6-luna"));
}

fn file(kind: AttachmentKind, name: &str, media_type: &str, data: &str) -> Attachment {
    Attachment { kind, name: name.into(), media_type: media_type.into(), data: data.into(), detail: String::new(), thumb: None }
}

#[test]
fn pictures_and_text_go_with_the_message_and_a_pdf_is_refused() {
    let mut sent = message("m", "What is this?");
    sent.attachments = vec![
        file(AttachmentKind::Image, "red.png", "image/png", "aGVsbG8="),
        file(AttachmentKind::Text, "Pasted \"text\"", "text/plain", "lighthouse"),
    ];
    let prepared = Prepared::from(std::slice::from_ref(&sent)).unwrap();
    assert_eq!(prepared.ids, ["m"]);
    assert_eq!(
        prepared.input,
        [
            json!({ "type": "image", "url": "data:image/png;base64,aGVsbG8=" }),
            json!({ "type": "text", "text": "<attachment name=\"Pasted 'text'\">\nlighthouse\n</attachment>", "text_elements": [] }),
            json!({ "type": "text", "text": "What is this?", "text_elements": [] }),
        ]
    );

    sent.attachments.push(file(AttachmentKind::Pdf, "word.pdf", "application/pdf", "aGVsbG8="));
    let refused = Prepared::from(std::slice::from_ref(&sent)).unwrap_err();
    assert!(refused.contains("word.pdf") && refused.contains("PDF"), "{refused}");
    assert!(check(&sent.attachments).is_err() && check(&sent.attachments[..2]).is_ok());
}

#[test]
fn a_command_is_shown_without_the_shell_it_runs_in() {
    assert_eq!(unwrap_shell("/bin/zsh -lc 'mkdir out'"), "mkdir out");
    assert_eq!(unwrap_shell("/bin/bash -lc \"echo \\\"hi\\\"\""), "echo \"hi\"");
    assert_eq!(unwrap_shell("/bin/zsh -lc 'echo '\\''hi'\\'''"), "echo 'hi'");
    assert_eq!(unwrap_shell("sh -c ls"), "ls");
    // Not a shell being handed a script: left as it is.
    assert_eq!(unwrap_shell("git commit -c user.name=x"), "git commit -c user.name=x");

    let piped = json!({
        "command": "/bin/zsh -lc 'cat a.txt | wc -l'",
        "commandActions": [{ "type": "read", "command": "cat a.txt", "name": "a.txt", "path": "a.txt" }, { "type": "unknown", "command": "wc -l" }],
    });
    assert_eq!(bare_command(&piped), "cat a.txt | wc -l");
    assert_eq!(command_step(&piped, "/work"), ("Bash", "Ran cat a.txt | wc -l".to_string()));
}

#[test]
fn steps_are_worded_as_claude_codes_are() {
    let read = json!({ "command": "/bin/zsh -lc 'sed -n 1,40p src/main.rs'", "commandActions": [
        { "type": "read", "command": "sed -n 1,40p src/main.rs", "name": "main.rs", "path": "/work/src/main.rs" }] });
    assert_eq!(command_step(&read, "/work"), ("Read", "Read src/main.rs".to_string()));
    let search = json!({ "command": "/bin/zsh -lc 'rg dryRun'", "commandActions": [
        { "type": "search", "command": "rg dryRun", "query": "dryRun", "path": null }] });
    assert_eq!(command_step(&search, "/work"), ("Grep", "Searched for dryRun".to_string()));
    let list = json!({ "command": "/bin/zsh -lc 'ls src'", "commandActions": [{ "type": "listFiles", "command": "ls src", "path": "src" }] });
    assert_eq!(command_step(&list, "/work"), ("Bash", "Ran ls src".to_string()));

    let wire = Wire::default();
    let mut run = a_run(&wire, Opening::New, RunOptions::default(), "m");
    let mut step = |item: Value| run.step(&item).map(|step| (step.name, step.summary));
    let named = |name: &str, summary: &str| Some((name.to_string(), summary.to_string()));
    assert_eq!(
        step(json!({ "type": "webSearch", "id": "w1", "query": "tauri drag region", "action": { "type": "search", "query": null, "queries": ["tauri drag region"] } })),
        named("WebSearch", "Searched the web for tauri drag region")
    );
    assert_eq!(
        step(json!({ "type": "webSearch", "id": "w2", "query": "", "action": { "type": "openPage", "url": "https://tauri.app/" } })),
        named("WebFetch", "Fetched https://tauri.app/")
    );
    assert_eq!(
        step(json!({ "type": "mcpToolCall", "id": "m1", "server": "browser", "tool": "take_screenshot" })),
        named("mcp__browser__take_screenshot", "Took a screenshot")
    );
    assert_eq!(
        step(json!({ "type": "mcpToolCall", "id": "m2", "server": "notes", "tool": "search" })),
        named("mcp__notes__search", "Used mcp__notes__search")
    );
    assert_eq!(step(json!({ "type": "imageView", "id": "i1", "path": "/work/project/shot.png" })), named("Read", "Read shot.png"));
    assert_eq!(
        step(json!({ "type": "collabAgentToolCall", "id": "c1", "tool": "spawnAgent", "prompt": "Check the tests\nand report" })),
        named("Agent", "Started a helper: Check the tests")
    );
    // Waiting on a helper is a short step of its own; what the agent thinks is not a step.
    assert_eq!(step(json!({ "type": "collabAgentToolCall", "id": "c2", "tool": "wait" })), named("Agent", "Waited for a helper"));
    assert_eq!(step(json!({ "type": "reasoning", "id": "r1", "summary": [] })), None);
}

#[test]
fn a_file_change_says_what_it_changes() {
    let one = json!({ "changes": [{ "path": "/work/docs/page.html", "kind": { "type": "add" }, "diff": "<h1>Hi</h1>\n<p>There</p>\n" }] });
    let changed = Changed::from(&one, "/work");
    assert_eq!((changed.name, changed.summary.as_str(), changed.detail.as_str()), ("Write", "Wrote docs/page.html", "docs/page.html   +2 −0"));
    // A page the Page tab can show is offered there.
    assert_eq!(changed.page, Some(Page::File { path: "/work/docs/page.html".into() }));

    let edit = "--- a/src/a.rs\n+++ b/src/a.rs\n@@ -1,3 +1,4 @@\n fn a() {\n-    old();\n+    new();\n+    more();\n }\n";
    let several = json!({ "changes": [
        { "path": "/work/src/a.rs", "kind": { "type": "update", "move_path": null }, "diff": edit },
        { "path": "/work/src/b.rs", "kind": { "type": "delete" }, "diff": "gone\ntoo\n" },
        { "path": "/elsewhere/c.rs", "kind": { "type": "add" }, "diff": "new\n" },
    ] });
    let changed = Changed::from(&several, "/work");
    assert_eq!((changed.name, changed.summary.as_str()), ("Edit", "Edited src/a.rs and 2 more"));
    assert_eq!(changed.detail, "src/a.rs   +2 −1\nsrc/b.rs   +0 −2\n/elsewhere/c.rs   +1 −0");
    assert_eq!(changed.page, None);

    let gone = json!({ "changes": [{ "path": "/work/old.html", "kind": { "type": "delete" }, "diff": "x\n" }] });
    let changed = Changed::from(&gone, "/work");
    assert_eq!((changed.summary.as_str(), changed.page), ("Deleted old.html", None));
}

#[test]
fn a_rule_is_only_offered_when_codex_will_take_it() {
    let listed = json!({
        "proposedExecpolicyAmendment": ["npm", "run", "build"],
        "availableDecisions": ["accept", { "acceptWithExecpolicyAmendment": { "execpolicy_amendment": ["npm", "run", "build"] } }, "cancel"],
    });
    let rule = Rule::from(&listed).unwrap();
    assert_eq!(rule.label(), "Always allow npm run build");
    assert_eq!(rule.answer, json!({ "acceptWithExecpolicyAmendment": { "execpolicy_amendment": ["npm", "run", "build"] } }));

    // Codex proposes one but does not list it among its answers, as for a command that reaches the network.
    let not_listed = json!({ "proposedExecpolicyAmendment": ["curl"], "availableDecisions": ["accept", "cancel"] });
    assert!(Rule::from(&not_listed).is_none());
    // An older Codex lists no answers and takes the rule it proposed.
    let older = json!({ "proposedExecpolicyAmendment": ["cargo", "test"] });
    assert_eq!(Rule::from(&older).unwrap().answer, json!({ "acceptWithExecpolicyAmendment": { "execpolicy_amendment": ["cargo", "test"] } }));
    assert!(Rule::from(&json!({ "availableDecisions": ["accept", "cancel"] })).is_none());
}

#[test]
fn an_approval_is_answered_in_the_form_of_what_was_asked() {
    let wire = Wire::default();
    let mut run = a_run(&wire, Opening::New, RunOptions::default(), "m");
    let mut thread = a_thread();
    let command = |id: u64| {
        json!({ "id": id, "method": "item/commandExecution/requestApproval", "params": {
            "threadId": "x", "itemId": "exec-1", "command": "/bin/zsh -lc 'npm run build'", "reason": "It writes to dist.",
            "commandActions": [{ "type": "unknown", "command": "npm run build" }],
            "availableDecisions": ["accept", { "acceptWithExecpolicyAmendment": { "execpolicy_amendment": ["npm", "run", "build"] } }, "cancel"],
        } })
    };

    play(&mut run, &mut thread, &command(0));
    let (first, _, detail, ..) = the_approval(&thread);
    assert_eq!(detail, "npm run build\n\nIt writes to dist.");
    run.answer(&first, Answer::Always).unwrap();
    assert_eq!(
        wire.last(),
        json!({ "id": 0, "result": { "decision": { "acceptWithExecpolicyAmendment": { "execpolicy_amendment": ["npm", "run", "build"] } } } })
    );

    // Codex numbers its requests from nought again in every process. Each still gets an item of its own.
    play(&mut run, &mut thread, &command(0));
    let (second, ..) = the_approval(&thread);
    assert_ne!(first, second);
    run.answer(&second, Answer::Deny).unwrap();
    assert_eq!(wire.last(), json!({ "id": 0, "result": { "decision": "decline" } }));

    // More access than the mode gives: what was asked for is what is granted, for this turn.
    let wanted = json!({ "network": { "enabled": true }, "fileSystem": { "read": null, "write": ["/work/project/out"] } });
    let access = json!({ "id": "r-7", "method": "item/permissions/requestApproval", "params": {
        "threadId": "x", "itemId": "i", "cwd": "/work/project", "reason": "To publish the build.", "permissions": wanted } });
    play(&mut run, &mut thread, &access);
    let (third, title, detail, can_always, ..) = the_approval(&thread);
    assert_eq!((title.as_str(), detail.as_str()), ("Codex wants more access", "To publish the build.\n\nUse the network\nChange out"));
    assert!(!can_always);
    run.answer(&third, Answer::Once).unwrap();
    assert_eq!(wire.last(), json!({ "id": "r-7", "result": { "permissions": wanted, "scope": "turn" } }));
    play(&mut run, &mut thread, &access);
    run.answer(&the_approval(&thread).0, Answer::Deny).unwrap();
    assert_eq!(wire.last(), json!({ "id": "r-7", "result": { "permissions": {}, "scope": "turn" } }));
}

#[test]
fn what_ruddy_cannot_show_is_answered_so_the_agent_is_not_left_waiting() {
    let wire = Wire::default();
    let mut run = a_run(&wire, Opening::New, RunOptions::default(), "m");
    let mut thread = a_thread();
    let ask = |method: &str| json!({ "id": 4, "method": method, "params": { "threadId": "x" } });

    assert!(play(&mut run, &mut thread, &ask("item/tool/requestUserInput")).is_none());
    assert_eq!(wire.last(), json!({ "id": 4, "result": { "answers": {} } }));
    play(&mut run, &mut thread, &ask("mcpServer/elicitation/request"));
    assert_eq!(wire.last()["result"]["action"], "decline");
    play(&mut run, &mut thread, &ask("something/new"));
    assert_eq!(wire.last()["error"]["message"], "Not supported by Ruddy.");
    assert!(thread.items.is_empty() && thread.status == Status::Working);
}

#[test]
fn a_follow_up_between_turns_goes_to_the_agent_once() {
    let wire = Wire::default();
    let mut run = a_run(&wire, Opening::New, RunOptions::default(), "first");
    let mut thread = a_thread();
    play(&mut run, &mut thread, &json!({ "id": 1, "result": {} }));
    play(&mut run, &mut thread, &json!({ "id": 2, "result": { "thread": { "id": "main" } } }));
    play(&mut run, &mut thread, &json!({ "id": 3, "result": { "turn": { "id": "t1" } } }));
    let ended = json!({ "method": "turn/completed", "params": { "threadId": "main", "turn": { "id": "t1", "status": "completed" } } });
    assert_eq!(play(&mut run, &mut thread, &ended), Some(Outcome::Completed));

    // Two messages arrive with no turn to add them to. The first is found waiting
    // when the turn's end is recorded, and starts the next turn.
    thread.items.push(queued("early"));
    thread.items.push(queued("late"));
    run.steer(turn("early", "…"));
    run.steer(turn("late", "…"));
    run.start_turn(turn("early", "…"));
    play(&mut run, &mut thread, &json!({ "id": 4, "result": { "turn": { "id": "t2" } } }));

    // Only the other one is added to that turn.
    let steered = wire.asked("turn/steer");
    assert_eq!((&steered["params"]["clientUserMessageId"], &steered["params"]["expectedTurnId"]), (&json!("late"), &json!("t2")));
    assert_eq!(told(&thread), ["you? late", "you early"]);
    assert!(matches!(thread.items.last(), Some(Item::User { id, steered: false, follow_up: None, .. }) if id == "early"));

    // The user message can arrive before the steer reply. Both report the same follow-up.
    play(&mut run, &mut thread, &says("item/started", json!({
        "threadId": "main", "turnId": "t2",
        "item": { "type": "userMessage", "id": "user-late", "clientId": "late", "content": [] }
    })));
    assert!(matches!(thread.items.last(), Some(item) if serde_json::to_value(item).unwrap()["steered"] == true));
    play(&mut run, &mut thread, &json!({ "id": 5, "result": { "turnId": "t2" } }));
    assert_eq!(told(&thread), ["you early", "you late"]);

    // A message the turn would not take stays queued, for the next turn.
    thread.items.push(queued("refused"));
    run.steer(turn("refused", "…"));
    play(&mut run, &mut thread, &json!({ "id": 6, "error": { "code": -32600, "message": "no active turn to steer" } }));
    assert_eq!(told(&thread).last().unwrap(), "you? refused");
}

#[test]
fn a_helpers_thread_is_not_shown() {
    let wire = Wire::default();
    let mut run = a_run(&wire, Opening::New, RunOptions::default(), "m");
    let mut thread = a_thread();
    play(&mut run, &mut thread, &json!({ "id": 1, "result": {} }));
    play(&mut run, &mut thread, &json!({ "id": 2, "result": { "thread": { "id": "main" }, "model": "gpt-6.2-sol" } }));
    let says = |from: &str, text: &str| {
        json!({ "method": "item/completed", "params": { "threadId": from, "turnId": "t", "item": { "type": "agentMessage", "id": text, "text": text } } })
    };
    play(&mut run, &mut thread, &says("a-helper", "I am the helper."));
    play(&mut run, &mut thread, &says("main", "I am the agent."));
    assert_eq!(told(&thread), ["says I am the agent."]);
    // A turn ending in a helper's thread is not this thread's turn ending.
    play(&mut run, &mut thread, &json!({ "id": 3, "result": { "turn": { "id": "t" } } }));
    let ended = |from: &str| json!({ "method": "turn/completed", "params": { "threadId": from, "turn": { "id": "t", "status": "completed" } } });
    assert_eq!(play(&mut run, &mut thread, &ended("a-helper")), None);
    assert_eq!(play(&mut run, &mut thread, &ended("main")), Some(Outcome::Completed));
}

#[test]
fn a_failed_turn_says_why_and_a_refused_start_ends_the_run() {
    let wire = Wire::default();
    let mut run = a_run(&wire, Opening::New, RunOptions::default(), "m");
    let mut thread = a_thread();
    play(&mut run, &mut thread, &json!({ "id": 1, "result": {} }));
    play(&mut run, &mut thread, &json!({ "id": 2, "result": { "thread": { "id": "main" } } }));
    play(&mut run, &mut thread, &json!({ "id": 3, "result": { "turn": { "id": "t" } } }));
    let failed = json!({ "method": "turn/completed", "params": { "threadId": "main", "turn": {
        "id": "t", "status": "failed", "error": { "message": " You've hit your usage limit. " } } } });
    assert_eq!(play(&mut run, &mut thread, &failed), Some(Outcome::Failed("You've hit your usage limit.".into())));

    // Codex refusing the thread itself, as for a model it does not have.
    let wire = Wire::default();
    let mut run = a_run(&wire, Opening::New, RunOptions::default(), "m");
    play(&mut run, &mut thread, &json!({ "id": 1, "result": {} }));
    let refused = json!({ "id": 2, "error": { "code": -32600, "message": "model not found" } });
    assert_eq!(play(&mut run, &mut thread, &refused), Some(Outcome::Failed("Codex could not start: model not found".into())));
    assert!(run.closing && run.settled && run.input.is_none());
}

#[test]
fn the_model_list_comes_from_codexs_own_answer() {
    let listed = json!({ "data": [
        { "id": "gpt-6.2-sol", "model": "gpt-6.2-sol", "displayName": "GPT-6.2-Sol", "description": "Fast, go-to model.", "hidden": false,
          "isDefault": true, "supportedReasoningEfforts": [{ "reasoningEffort": "low" }, { "reasoningEffort": "ultra" }],
          "serviceTiers": [{ "id": "priority", "name": "Fast" }, { "id": "ultrafast", "name": "Ultrafast" }] },
        { "id": "gpt-6.2-astra", "model": "gpt-6.2-astra", "displayName": "GPT-6.2-Astra", "description": "Most capable.", "hidden": false,
          "isDefault": false, "supportedReasoningEfforts": [{ "reasoningEffort": "low" }, { "reasoningEffort": "max" }], "serviceTiers": [] },
        { "id": "gpt-internal", "model": "gpt-internal", "displayName": "Internal", "hidden": true },
    ], "nextCursor": null });

    let config = json!({ "model": "gpt-6.2-astra", "model_reasoning_effort": "max" });
    let options = parse_options(&listed, Some(&config));
    let names: Vec<&str> = options.models.iter().map(|model| model.name.as_str()).collect();
    assert_eq!(names, ["Default", "GPT-6.2-Sol", "GPT-6.2-Astra"]);
    // Default passes no model, and takes its levels from the model the user's own settings name.
    assert_eq!((options.models[0].value.as_deref(), options.models[0].resolved.as_deref()), (None, Some("gpt-6.2-astra")));
    // It names that model and level, and where they came from.
    assert_eq!((options.default_model.as_deref(), options.default_effort.as_deref()), (Some("gpt-6.2-astra"), Some("max")));
    assert_eq!(options.default_source.as_deref(), Some(SETTINGS_FROM));
    assert_eq!(options.models[0].efforts, ["low", "max"]);
    assert!(!options.models[0].fast);
    assert_eq!(options.models[1].value.as_deref(), Some("gpt-6.2-sol"));
    assert_eq!(options.models[1].efforts, ["low", "ultra"]);
    assert!(options.models[1].fast && !options.models[2].fast);
    // Every model takes the mode called auto, which the picker would otherwise hide.
    assert!(options.models.iter().all(|model| model.auto_mode));
    let modes: Vec<&str> = options.modes.iter().map(|mode| mode.value.as_str()).collect();
    assert_eq!(modes, ["read-only", "plan", "auto", "full-access"]);
    assert!(options.modes[3].risky && options.modes[..3].iter().all(|mode| !mode.risky));
    assert_eq!(options.default_mode.as_deref(), Some("auto"));

    // With the settings unread, Default stands for the model Codex itself marks, at the level Codex gives it.
    assert_eq!(parse_options(&listed, None).models[0].efforts, ["low", "ultra"]);
    let mut marked = listed.clone();
    marked["data"][0]["defaultReasoningEffort"] = json!("ultra");
    let own = parse_options(&marked, Some(&json!({ "model": null })));
    assert_eq!((own.default_model.as_deref(), own.default_effort.as_deref()), (Some("gpt-6.2-sol"), Some("ultra")));
    assert_eq!(own.default_source.as_deref(), Some(OWN_DEFAULT_FROM));
    assert_eq!(parse_options(&listed, None).default_effort, None);
    // A level alone from the settings is theirs; one the model does not take is not.
    let level = parse_options(&marked, Some(&json!({ "model_reasoning_effort": "low" })));
    assert_eq!((level.default_effort.as_deref(), level.default_source.as_deref()), (Some("low"), Some(SETTINGS_FROM)));
    let odd = parse_options(&marked, Some(&json!({ "model_reasoning_effort": "max" })));
    assert_eq!((odd.default_effort.as_deref(), odd.default_source.as_deref()), (Some("ultra"), Some(OWN_DEFAULT_FROM)));
    // A model the settings name that Codex does not list is still named.
    let unlisted = parse_options(&listed, Some(&json!({ "model": "gpt-7-new", "model_reasoning_effort": "high" })));
    assert_eq!((unlisted.default_model.as_deref(), unlisted.default_effort.as_deref()), (Some("gpt-7-new"), Some("high")));
    assert_eq!(parse_options(&json!({}), None).default_model, None);
    assert_eq!(parse_options(&json!({}), None).models.len(), 1);
    assert!(parse_options(&listed, None).commands.is_empty());

    // Its skills, each once, as Codex spells a call for one. One switched off is left out.
    let skills = json!({ "data": [
        { "cwd": "/tmp", "skills": [
            { "name": "imagegen", "description": "Generate or edit raster images when the task benefits.", "shortDescription": null, "enabled": true, "path": "/s/imagegen/SKILL.md" },
            { "name": "pdf:pdf", "description": "long", "shortDescription": "Read and make PDFs", "enabled": true },
            { "name": "imagegen", "description": "again", "enabled": true },
            { "name": "quiet", "description": "off", "enabled": false },
        ] },
        { "cwd": "/other", "skills": [{ "name": "review-agent", "description": "A read-only review." }] },
    ] });
    let listed = parse_skills(&skills);
    assert_eq!(listed.iter().map(|c| c.typed.as_str()).collect::<Vec<_>>(), ["$imagegen", "$pdf:pdf", "$review-agent"]);
    assert_eq!(listed[0].description, "Generate or edit raster images when the task benefits.");
    assert_eq!(listed[1].description, "Read and make PDFs");
    assert!(parse_skills(&json!({})).is_empty());
}

// Its stand-in is a shell script.
#[cfg(unix)]
#[test]
fn a_projects_skills_are_asked_for_in_its_folder_and_kept_for_it() {
    use std::os::unix::fs::PermissionsExt;
    let root = std::env::temp_dir().join(format!("ruddy-codex-skills-{}", new_id()));
    std::fs::create_dir_all(root.join("project")).unwrap();
    let script = root.join("codex");
    let text = concat!(
        "#!/bin/sh\nwhile IFS= read -r line; do\n  case \"$line\" in\n",
        "    *'\"initialize\"'*) echo '{\"id\":1,\"result\":{}}' ;;\n",
        "    *'\"skills/list\"'*) echo \"$line\" >> \"$(dirname \"$0\")/asked\"\n",
        "      echo '{\"id\":2,\"result\":{\"data\":[{\"skills\":[{\"name\":\"ship\",\"description\":\"Ship it\",\"scope\":\"repo\"}]}]}}' ;;\n",
        "  esac\ndone\n",
    );
    std::fs::write(&script, text).unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let project = root.join("project");
    let cwd = project.to_string_lossy().into_owned();
    STAND_INS.lock().unwrap().insert(cwd.clone(), script);
    let typed = || project_commands(&cwd).unwrap().into_iter().map(|skill| skill.typed).collect::<Vec<_>>();
    let asked = || -> Vec<Value> { std::fs::read_to_string(root.join("asked")).unwrap().lines().map(|line| serde_json::from_str(line).unwrap()).collect() };
    assert_eq!((typed(), typed()), (vec!["$ship".to_string()], vec!["$ship".to_string()]));
    assert_eq!(asked().len(), 1);
    assert_eq!(asked()[0]["params"], json!({ "cwds": [cwd] }));
    // A skill added to the project: Codex is asked again.
    std::fs::create_dir_all(project.join(".agents/skills/ship")).unwrap();
    typed();
    assert_eq!(asked().len(), 2);
    let _ = std::fs::remove_dir_all(root);
}

/// The window and the backend name these the same way, or the picks and the "always" never arrive.
#[test]
fn the_window_and_the_backend_agree_on_the_new_names() {
    let sent = r#"{"agent":"codex","model":"gpt-6.2-sol","effort":"xhigh","mode":"read-only","speed":"fast"}"#;
    let options: RunOptions = serde_json::from_str(sent).unwrap();
    assert_eq!((options.agent.as_deref(), options.mode.as_deref()), (Some("codex"), Some("read-only")));
    // An older window names no agent, and gets Claude Code.
    assert_eq!(serde_json::from_str::<RunOptions>(r#"{"model":null}"#).unwrap().agent, None);

    let wire = Wire::default();
    let mut run = a_run(&wire, Opening::New, RunOptions::default(), "m");
    let mut thread = a_thread();
    let asks = json!({ "id": 0, "method": "item/commandExecution/requestApproval", "params": {
        "command": "/bin/zsh -lc 'npm run build'", "proposedExecpolicyAmendment": ["npm", "run", "build"] } });
    play(&mut run, &mut thread, &asks);
    let shown = serde_json::to_value(thread.items.last().unwrap()).unwrap();
    assert_eq!(shown["kind"], "approval");
    assert_eq!(shown["alwaysLabel"], "Always allow npm run build");
    assert!(shown["alwaysNote"].as_str().is_some_and(|note| note.contains("`npm run build`")));
    assert_eq!((&shown["canAlways"], &shown["plan"]), (&json!(true), &json!(false)));

    // Claude Code's approvals carry neither, and are saved as they always were.
    let saved = r#"{"kind":"approval","id":"a","at":1,"tool":"Bash","title":"t","detail":"d","canAlways":true,"plan":false,"state":"pending"}"#;
    let old: Item = serde_json::from_str(saved).unwrap();
    assert!(serde_json::to_string(&old).unwrap().find("always").is_none());
}

// ---- Runs against the stand-in ----

/// Project folders whose runs go to the stand-in, not to the Codex on this machine.
static STAND_INS: LazyLock<Mutex<HashMap<String, PathBuf>>> = LazyLock::new(Default::default);

pub(super) fn stand_in_for(cwd: &str) -> Option<PathBuf> {
    STAND_INS.lock().unwrap().get(cwd).cloned()
}

/// An app with one project, "p", whose Codex is the stand-in. Returns the folder to remove afterwards.
// Its stand-in is a shell script, or its paths are Unix paths.
#[cfg(unix)]
#[test]
fn a_paste_names_its_thread_and_can_be_read_back_whole() {
    let (app, root) = app_with_a_stand_in();
    let state = app.state::<AppState>();
    let spec = "# Settings export and import\n\nAdd a way to move settings to another Mac.";
    let paste = file(AttachmentKind::Text, "Pasted text", "text/plain", spec);
    let parent = dispatch(&app, "p", "", Choice::New, on_codex(), vec![paste]).unwrap().thread_id;
    settled(&app, &parent);
    gone(&parent);
    let log = file(AttachmentKind::Text, "Pasted text", "text/plain", "running 141 tests\ntest round_trip ... FAILED");
    let again = Choice::Resume { thread_id: parent.clone() };
    dispatch(&app, "p", "This fails.", again, on_codex(), vec![log]).unwrap();
    let thread = settled(&app, &parent);
    gone(&parent);

    // Nothing was written with the first message, so its paste named the thread.
    assert_eq!(thread.title, "Settings export and import");
    let asked: Vec<(String, Option<String>)> = thread
        .items
        .iter()
        .filter_map(|item| match item {
            Item::User { id, attachments, .. } => Some((id.clone(), attachments.first().and_then(|a| a.preview.clone()))),
            _ => None,
        })
        .collect();
    // The thread keeps a paste's first lines, and the whole of it comes back when asked for.
    assert_eq!(asked[0].1.as_deref(), Some(spec));
    let back = crate::message_attachments(state.clone(), asked[1].0.clone()).unwrap();
    assert_eq!(back[0].data, "running 141 tests\ntest round_trip ... FAILED");
    // Only for a message Ruddy has, so no id reaches another file.
    assert!(crate::message_attachments(state.clone(), "../state".into()).is_err());

    // Fork from here puts the message back in the box with its paste.
    let draft = crate::fork_draft(state.clone(), parent.clone(), Some(asked[1].0.clone())).unwrap();
    assert_eq!((draft.text.as_str(), draft.attachments.len()), ("This fails.", 1));
    assert_eq!(draft.attachments[0].data, back[0].data);
    let _ = std::fs::remove_dir_all(root);
}

/// Full access disables sandbox escalation prompts and keeps MCP approvals enabled so steps
/// in an app can ask. Codex also retains approval checks for commands it flags as dangerous.
#[test]
fn full_access_still_lets_an_app_step_ask() {
    let (.., policy, sandbox) = MODES.iter().find(|mode| mode.0 == "full-access").unwrap();
    assert_eq!(*sandbox, "danger-full-access");
    let granular = json!({ "sandbox_approval": false, "rules": false, "skill_approval": false, "request_permissions": false, "mcp_elicitations": true });
    assert_eq!(policy_value(policy), json!({ "granular": granular }));
    assert_eq!(policy_value("on-request"), json!("on-request"));
    assert_eq!(policy_value("untrusted"), json!("untrusted"));
}

pub(crate) fn app_with_a_stand_in() -> (AppHandle<MockRuntime>, PathBuf) {
    let (app, root) = app_with_a_project();
    let script = root.join("codex-stand-in.sh");
    std::fs::write(&script, include_str!("stand-in.sh")).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let folder = root.join("project").real_path().unwrap();
    STAND_INS.lock().unwrap().insert(folder.to_string_lossy().into_owned(), script);
    (app, root)
}

fn on_codex() -> RunOptions {
    RunOptions { agent: Some("codex".into()), ..Default::default() }
}

/// Waits for the thread's process to have gone.
fn gone(thread_id: &str) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while has_run(thread_id) {
        assert!(Instant::now() < deadline, "the run of {thread_id} never ended");
        thread::sleep(Duration::from_millis(20));
    }
}

/// Waits until the thread shows a step.
fn on_a_step<R: Runtime>(app: &AppHandle<R>, thread_id: &str) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !current(app, thread_id).items.iter().any(|item| matches!(item, Item::Tool { .. })) {
        assert!(Instant::now() < deadline, "the agent never started a step");
        thread::sleep(Duration::from_millis(20));
    }
}

fn by_hand(app: &AppHandle<MockRuntime>, agent: &str, session: Option<&str>) -> String {
    let mut thread = a_thread();
    thread.agent = agent.into();
    thread.session_id = session.map(str::to_string);
    thread.status = Status::Idle;
    thread.last_active_at = now_ms();
    let id = thread.id.clone();
    app.state::<AppState>().store.lock().unwrap().data.threads.push(thread);
    id
}

// Its stand-in is a shell script, or its paths are Unix paths.
#[cfg(unix)]
#[test]
fn a_prompt_for_codex_runs_there_and_never_joins_another_agents_thread() {
    let (app, root) = app_with_a_stand_in();
    // A thread on Claude Code that was active a moment ago. It is left alone.
    let other = by_hand(&app, "claude", Some("claude-session"));

    let first = dispatch(&app, "p", "Name a fruit.", Choice::New, on_codex(), Vec::new()).unwrap();
    assert_ne!(first.thread_id, other);
    let thread = settled(&app, &first.thread_id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert_eq!((thread.agent.as_str(), thread.session_id.as_deref(), thread.model.as_deref()), ("codex", Some("stand-in-thread"), Some("stand-in-model")));
    assert_eq!(last_reply(&thread), "pineapple");
    gone(&first.thread_id);

    // A reply in that thread carries it on, in a new process.
    let resume = Choice::Resume { thread_id: first.thread_id.clone() };
    let second = dispatch(&app, "p", "And another.", resume, on_codex(), Vec::new()).unwrap();
    assert_eq!(second.thread_id, first.thread_id);
    assert!(current(&app, &other).items.is_empty());
    let thread = settled(&app, &second.thread_id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert_eq!(thread.items.iter().filter(|item| matches!(item, Item::Text { .. })).count(), 2);
    gone(&second.thread_id);

    // A branch stays on its thread's agent, and asks Codex for a copy to carry on in.
    let branch = Choice::Fork { thread_id: first.thread_id.clone(), at: None };
    let third = dispatch(&app, "p", "A third.", branch, RunOptions::default(), Vec::new()).unwrap();
    let thread = settled(&app, &third.thread_id);
    assert_eq!((thread.agent.as_str(), thread.session_id.as_deref()), ("codex", Some("branch-of-stand-in-thread")), "{thread:#?}");
    gone(&third.thread_id);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_fork_from_a_message_asks_codex_for_a_copy_that_stops_before_it() {
    let wire = Wire::default();
    let opening = Opening::Fork(RECORDED_THREAD.into(), Some("turn-7".into()));
    let mut run = a_run(&wire, opening, RunOptions::default(), "msg-H");
    let mut thread = a_thread();
    play(&mut run, &mut thread, &json!({ "id": 1, "result": {} }));
    let asked = wire.asked("thread/fork");
    assert_eq!((&asked["params"]["threadId"], &asked["params"]["lastTurnId"]), (&json!(RECORDED_THREAD), &json!("turn-7")));
}

// Its stand-in is a shell script, or its paths are Unix paths.
#[cfg(unix)]
#[test]
fn a_fork_takes_the_earlier_turns_along_and_leaves_its_thread_as_it_was() {
    let (app, root) = app_with_a_stand_in();
    let state = app.state::<AppState>();
    let first = dispatch(&app, "p", "Name a fruit.", Choice::New, on_codex(), Vec::new()).unwrap();
    let parent = first.thread_id.clone();
    settled(&app, &parent);
    gone(&parent);
    let again = Choice::Resume { thread_id: parent.clone() };
    dispatch(&app, "p", "And another.", again, on_codex(), Vec::new()).unwrap();
    let before = settled(&app, &parent);
    gone(&parent);
    assert_eq!(before.leaf.as_deref(), Some("turn-1"), "{before:#?}");
    let asked: Vec<(String, Option<String>)> = before
        .items
        .iter()
        .filter_map(|item| match item {
            Item::User { id, after, .. } => Some((id.clone(), after.clone())),
            _ => None,
        })
        .collect();
    // The first message began where nothing was yet; the second where the first turn ended.
    assert_eq!((asked[0].1.as_deref(), asked[1].1.as_deref()), (None, Some("turn-1")), "{before:#?}");

    // What the fork would start with, before anything is sent: the first turn, and the message to send again.
    let draft = crate::fork_draft(state.clone(), parent.clone(), Some(asked[1].0.clone())).unwrap();
    assert_eq!((draft.text.as_str(), draft.at.as_deref()), ("And another.", Some(asked[1].0.as_str())));
    assert_eq!(told(&draft.thread), told(&before)[..draft.thread.items.len()]);
    assert!(matches!(draft.thread.items.as_slice(), [Item::User { .. }, .., Item::Text { .. }]), "{:#?}", draft.thread);
    assert_eq!((draft.thread.carried, current(&app, &parent).items.len()), (draft.thread.items.len(), before.items.len()));
    // Nothing comes before the first message.
    assert!(crate::fork_draft(state.clone(), parent.clone(), Some(asked[0].0.clone())).is_err());

    // Sent, it is a thread of its own, on a copy of Codex's that stops after the first turn.
    let sent = crate::fork(app.clone(), state.clone(), parent.clone(), Some(asked[1].0.clone()), "A vegetable instead.".into(), Some(on_codex()), None)
        .unwrap();
    let fork = settled(&app, &sent.thread_id);
    assert_eq!(fork.status, Status::Idle, "{fork:#?}");
    assert_eq!(fork.session_id.as_deref(), Some("branch-of-stand-in-thread-through-turn-1"), "{fork:#?}");
    assert_eq!((fork.parent_id.as_deref(), fork.forked_at.as_deref()), (Some(parent.as_str()), Some(asked[1].0.as_str())));
    assert_eq!(fork.carried, draft.thread.items.len());
    assert_eq!(told(&fork)[..fork.carried], told(&draft.thread)[..]);
    assert!(matches!(&fork.items[fork.carried], Item::User { text, after: Some(point), .. } if text == "A vegetable instead." && point == "turn-1"));
    assert_eq!(current(&app, &parent).items.len(), before.items.len());
    gone(&sent.thread_id);

    // A fork of the whole thread takes everything, and Codex copies every turn.
    let whole = crate::fork(app.clone(), state, parent.clone(), None, "One more.".into(), Some(on_codex()), None).unwrap();
    let fork = settled(&app, &whole.thread_id);
    assert_eq!((fork.session_id.as_deref(), fork.carried, fork.forked_at.as_deref()), (Some("branch-of-stand-in-thread"), before.items.len(), None));
    gone(&whole.thread_id);
    let _ = std::fs::remove_dir_all(root);
}

// Its stand-in is a shell script, or its paths are Unix paths.
#[cfg(unix)]
#[test]
fn a_reply_with_another_agents_model_starts_a_thread_of_its_own() {
    let (app, root) = app_with_a_stand_in();
    let claudes = by_hand(&app, "claude", Some("claude-session"));
    let sent = crate::reply(app.clone(), app.state::<AppState>(), claudes.clone(), "Name a fruit.".into(), Some(on_codex()), None, None).unwrap();
    assert_ne!(sent.thread_id, claudes);
    let thread = settled(&app, &sent.thread_id);
    assert_eq!((thread.agent.as_str(), thread.status), ("codex", Status::Idle), "{thread:#?}");
    assert!(matches!(&thread.items[0], Item::User { text, .. } if text == "Name a fruit."), "{thread:#?}");
    assert!(current(&app, &claudes).items.is_empty());
    gone(&sent.thread_id);
    let _ = std::fs::remove_dir_all(root);
}

// Its stand-in is a shell script, or its paths are Unix paths.
#[cfg(unix)]
#[test]
fn an_approval_makes_the_thread_wait_and_each_answer_reaches_codex() {
    let cases = [
        (Answer::Once, ApprovalState::Allowed, "made it.", true),
        (Answer::Always, ApprovalState::AlwaysAllowed, "made it, and kept the rule.", true),
        (Answer::Deny, ApprovalState::Denied, "left it.", false),
    ];
    for (answer, state, said, made) in cases {
        let (app, root) = app_with_a_stand_in();
        let sent = dispatch(&app, "p", "This one needs approval.", Choice::New, on_codex(), Vec::new()).unwrap();
        let thread = settled(&app, &sent.thread_id);
        assert_eq!(thread.status, Status::Waiting, "{thread:#?}");
        let (approval, title, detail, can_always, label, _) = the_approval(&thread);
        assert_eq!((title.as_str(), detail.as_str()), ("Codex wants to run a command", "mkdir made-by-ruddy"));
        assert!(can_always);
        assert_eq!(label.as_deref(), Some("Always allow mkdir made-by-ruddy"));

        runner::answer(&app, &sent.thread_id, &approval, answer).unwrap();
        let thread = settled(&app, &sent.thread_id);
        assert_eq!(thread.status, Status::Idle, "{thread:#?}");
        assert_eq!(last_reply(&thread), said);
        assert_eq!(root.join("project").join("made-by-ruddy").is_dir(), made);
        let step = if made { "Bash Ok: Ran mkdir made-by-ruddy" } else { "Bash Error: Ran mkdir made-by-ruddy" };
        assert!(told(&thread).contains(&step.to_string()), "{:#?}", told(&thread));
        assert!(thread.items.iter().any(|item| matches!(item, Item::Approval { state: now, .. } if *now == state)), "{thread:#?}");
        gone(&sent.thread_id);
        let _ = std::fs::remove_dir_all(root);
    }
}

// Its stand-in is a shell script, or its paths are Unix paths.
#[cfg(unix)]
#[test]
fn a_follow_up_joins_the_turn_the_agent_is_on() {
    let (app, root) = app_with_a_stand_in();
    let sent = dispatch(&app, "p", "Start, then wait for me.", Choice::New, on_codex(), Vec::new()).unwrap();
    on_a_step(&app, &sent.thread_id);

    let resume = Choice::Resume { thread_id: sent.thread_id.clone() };
    dispatch(&app, "p", "Also: what is 7 times 6?", resume, on_codex(), Vec::new()).unwrap();
    let thread = settled(&app, &sent.thread_id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    // Codex took it at once: it sits where the agent read it, with the reply after it.
    let said = told(&thread);
    assert!(!said.iter().any(|line| line.starts_with("you?") || line.starts_with("you!")), "{said:#?}");
    let read_at = thread.items.iter().rposition(|item| matches!(item, Item::User { .. })).unwrap();
    assert!(matches!(&thread.items[read_at], Item::User { text, .. } if text.starts_with("Also")), "{said:#?}");
    assert_eq!(said[read_at + 1..], ["says DONE, and 42."]);
    assert!(said.contains(&"Bash Ok: Ran sleep 30".to_string()), "{said:#?}");
    gone(&sent.thread_id);
    let _ = std::fs::remove_dir_all(root);
}

// Its stand-in is a shell script, or its paths are Unix paths.
#[cfg(unix)]
#[test]
fn a_follow_up_that_missed_the_turn_gets_the_next_one() {
    let (app, root) = app_with_a_stand_in();
    let sent = dispatch(&app, "p", "Name a fruit.", Choice::New, on_codex(), Vec::new()).unwrap();
    // As if it was sent when the turn could no longer take it.
    update_thread(&app, &sent.thread_id, true, |thread| thread.items.push(queued(&new_id())));

    let deadline = Instant::now() + Duration::from_secs(30);
    let thread = loop {
        let thread = current(&app, &sent.thread_id);
        let waiting = thread.items.iter().any(|item| matches!(item, Item::User { follow_up: Some(_), .. }));
        if !waiting && thread.status != Status::Working {
            break thread;
        }
        assert!(Instant::now() < deadline, "{thread:#?}");
        thread::sleep(Duration::from_millis(20));
    };
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    let said = told(&thread);
    assert_eq!(said.iter().filter(|line| *line == "says pineapple").count(), 2, "{said:#?}");
    assert_eq!(said.last().unwrap(), "says pineapple");
    gone(&sent.thread_id);
    let _ = std::fs::remove_dir_all(root);
}

// Its stand-in is a shell script, or its paths are Unix paths.
#[cfg(unix)]
#[test]
fn stop_ends_the_turn_and_a_follow_up_it_never_read_is_kept_as_not_sent() {
    let (app, root) = app_with_a_stand_in();
    let sent = dispatch(&app, "p", "Start, then wait for me.", Choice::New, on_codex(), Vec::new()).unwrap();
    on_a_step(&app, &sent.thread_id);

    runner::stop(&app, &sent.thread_id);
    // Sent after Stop: the run takes nothing more.
    let resume = Choice::Resume { thread_id: sent.thread_id.clone() };
    let late = dispatch(&app, "p", "Too late.", resume, on_codex(), Vec::new());
    let thread = settled(&app, &sent.thread_id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    let said = told(&thread);
    assert!(said.contains(&"Bash Error: Ran sleep 30".to_string()), "{said:#?}");
    assert!(said.contains(&"note Stopped.".to_string()), "{said:#?}");
    assert_eq!(said.iter().filter(|line| line.starts_with("note")).count(), 1, "{said:#?}");
    // Stop may have settled the thread before the late message reached it. If it had not, the message is kept.
    if late.is_ok_and(|late| late.thread_id == sent.thread_id) {
        let last = current(&app, &sent.thread_id);
        let unsent = last.items.iter().any(|item| matches!(item, Item::User { follow_up: Some(FollowUp::NotSent), .. }));
        let answered = last.status != Status::Idle || last.items.len() > thread.items.len();
        assert!(unsent || answered, "{last:#?}");
    }
    gone(&sent.thread_id);
    let _ = std::fs::remove_dir_all(root);
}

// Its stand-in is a shell script, or its paths are Unix paths.
#[cfg(unix)]
#[test]
fn a_codex_that_dies_leaves_the_thread_failed_with_what_it_said() {
    let (app, root) = app_with_a_stand_in();
    let sent = dispatch(&app, "p", "Now fall over.", Choice::New, on_codex(), Vec::new()).unwrap();
    let thread = settled(&app, &sent.thread_id);
    assert_eq!(thread.status, Status::Failed, "{thread:#?}");
    let said = told(&thread);
    assert_eq!(said.last().unwrap(), "note the stand-in fell over");
    assert!(said.contains(&"Bash Error: Ran true".to_string()), "{said:#?}");
    gone(&sent.thread_id);
    let _ = std::fs::remove_dir_all(root);
}

// Its stand-in is a shell script, or its paths are Unix paths.
#[cfg(unix)]
#[test]
fn a_thread_archived_in_codex_is_brought_back_and_carried_on() {
    let (app, root) = app_with_a_stand_in();
    let archived = by_hand(&app, "codex", Some("archived-thread"));
    let resume = Choice::Resume { thread_id: archived.clone() };
    dispatch(&app, "p", "Carry on.", resume, on_codex(), Vec::new()).unwrap();
    let thread = settled(&app, &archived);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert_eq!((thread.session_id.as_deref(), last_reply(&thread).as_str()), (Some("archived-thread"), "pineapple"));
    gone(&archived);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_pdf_for_codex_is_refused_before_anything_starts() {
    let (app, root) = app_with_a_stand_in();
    let pdf = vec![file(AttachmentKind::Pdf, "word.pdf", "application/pdf", "JVBERi0=")];
    let refused = dispatch(&app, "p", "What does it say?", Choice::New, on_codex(), pdf).err().unwrap();
    assert!(refused.contains("Codex cannot read PDFs"), "{refused}");
    assert!(app.state::<AppState>().store.lock().unwrap().data.threads.is_empty());
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn an_agent_ruddy_does_not_know_is_refused() {
    let (app, root) = app_with_a_stand_in();
    let options = RunOptions { agent: Some("gemini".into()), ..Default::default() };
    assert!(dispatch(&app, "p", "Hello.", Choice::New, options, Vec::new()).is_err());
    let _ = std::fs::remove_dir_all(root);
}

/// An app whose Codex is the stand-in and whose browser is ready. The stand-in never
/// starts the browser, so neither Node nor Chrome is needed: it says what a browser
/// would have, and saves a picture where the browser would have saved one.
fn app_with_a_stand_in_and_a_browser() -> (AppHandle<MockRuntime>, PathBuf) {
    let (app, root) = app_with_a_stand_in();
    app.state::<AppState>().browser.settle(&root.join("browser"), Ok(browser::stand_in()));
    (app, root)
}

const OPEN_THE_SHOP: &str = "Open the shop in the browser.";
const BROWSED: [&str; 4] = [
    "browser_navigate Ok: Opened 127.0.0.1:1420",
    "browser_click Ok: Clicked Buy",
    "browser_take_screenshot Ok: Took a screenshot 127.0.0.1:1420",
    "browser_take_screenshot Ok: Took a screenshot 127.0.0.1:1420",
];

/// The pictures on each of the thread's screenshot steps.
fn screenshots(thread: &Thread) -> Vec<Vec<crate::model::Picture>> {
    thread
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Tool { name, pictures, .. } if name == "mcp__ruddy-browser__browser_take_screenshot" => Some(pictures.clone()),
            _ => None,
        })
        .collect()
}

fn approvals(thread: &Thread) -> Vec<ApprovalState> {
    thread.items.iter().filter_map(|item| match item { Item::Approval { state, .. } => Some(*state), _ => None }).collect()
}

// Its stand-in is a shell script, or its paths are Unix paths.
#[cfg(unix)]
#[test]
fn a_page_codex_opens_shows_its_screenshots_and_always_covers_the_browser_in_the_project() {
    let (app, root) = app_with_a_stand_in_and_a_browser();
    let project = root.join("project").real_path().unwrap();
    let sent = dispatch(&app, "p", OPEN_THE_SHOP, Choice::New, on_codex(), Vec::new()).unwrap();
    let thread = settled(&app, &sent.thread_id);
    assert_eq!(thread.status, Status::Waiting, "{thread:#?}");
    let (approval, title, detail, can_always, label, note) = the_approval(&thread);
    assert_eq!((title.as_str(), detail.as_str()), ("Codex wants to open a page", "http://127.0.0.1:1420/"));
    assert!(can_always && label.is_none() && note.is_none());
    // The run's browser has a folder of its own for as long as the run lasts.
    let out = root.join("browser").join("out").join(&sent.thread_id);
    assert!(out.is_dir());

    // "Always": the click would have asked next, and is allowed without a card.
    runner::answer(&app, &sent.thread_id, &approval, Answer::Always).unwrap();
    let thread = settled(&app, &sent.thread_id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert_eq!(approvals(&thread), [ApprovalState::AlwaysAllowed]);
    assert_eq!(steps(&thread), BROWSED);
    assert_eq!(last_reply(&thread), "pelican");

    // Both screenshots carry their picture: one came back with the step, the other the
    // browser saved under the name the agent gave it, and answered with a link.
    let shots = screenshots(&thread);
    assert_eq!(shots.iter().map(Vec::len).collect::<Vec<_>>(), [1, 1], "{thread:#?}");
    for picture in shots.iter().flatten() {
        assert_eq!((picture.media_type.as_str(), picture.width, picture.height), ("image/png", 64, 64));
        let served = pictures::respond(&root.join("pictures"), &format!("/{}~{}", thread.id, picture.file));
        assert_eq!(served.status(), tauri::http::StatusCode::OK);
        assert_eq!(served.body().len() as u64, picture.bytes);
    }
    gone(&sent.thread_id);
    // What the browser saved went with the run, and none of it was in the project.
    assert!(!out.exists());
    assert!(left_in(&project).is_empty(), "{:?}", left_in(&project));

    // The answer is kept by Ruddy, for this project: Codex has nowhere to keep it for one.
    let kept: Value = serde_json::from_str(&std::fs::read_to_string(root.join("browser").join("allowed.json")).unwrap()).unwrap();
    assert_eq!(kept, json!({ "codex": [project.to_string_lossy()] }));

    // So a later thread in the project opens the page without asking,
    let later = dispatch(&app, "p", OPEN_THE_SHOP, Choice::New, on_codex(), Vec::new()).unwrap();
    assert_ne!(later.thread_id, sent.thread_id);
    let thread = settled(&app, &later.thread_id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert!(approvals(&thread).is_empty(), "{thread:#?}");
    assert_eq!(steps(&thread), BROWSED);
    gone(&later.thread_id);

    // and so does the first thread when it is carried on, in a new process with a new browser.
    let resume = Choice::Resume { thread_id: sent.thread_id.clone() };
    dispatch(&app, "p", "Open it in the browser once more.", resume, on_codex(), Vec::new()).unwrap();
    let thread = settled(&app, &sent.thread_id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert_eq!(approvals(&thread), [ApprovalState::AlwaysAllowed]);
    assert_eq!(steps(&thread).len(), 2 * BROWSED.len());
    assert_eq!(screenshots(&thread).iter().map(Vec::len).collect::<Vec<_>>(), [1, 1, 1, 1], "{thread:#?}");
    gone(&sent.thread_id);
    assert!(!out.exists());
    let _ = std::fs::remove_dir_all(root);
}

// Its stand-in is a shell script, or its paths are Unix paths.
#[cfg(unix)]
#[test]
fn each_answer_about_a_page_reaches_codex_and_only_always_is_kept() {
    let (app, root) = app_with_a_stand_in_and_a_browser();

    // Deny: the step fails, the agent is told, and it says so.
    let sent = dispatch(&app, "p", OPEN_THE_SHOP, Choice::New, on_codex(), Vec::new()).unwrap();
    let thread = settled(&app, &sent.thread_id);
    assert_eq!(thread.status, Status::Waiting, "{thread:#?}");
    runner::answer(&app, &sent.thread_id, &the_approval(&thread).0, Answer::Deny).unwrap();
    let thread = settled(&app, &sent.thread_id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert_eq!(approvals(&thread), [ApprovalState::Denied]);
    assert_eq!(steps(&thread), ["browser_navigate Error: Opened 127.0.0.1:1420"]);
    assert_eq!(last_reply(&thread), "could not open it.");
    gone(&sent.thread_id);

    // Allow once: the next step that acts on the page asks again, and says where.
    let again = dispatch(&app, "p", OPEN_THE_SHOP, Choice::New, on_codex(), Vec::new()).unwrap();
    let thread = settled(&app, &again.thread_id);
    assert_eq!(thread.status, Status::Waiting, "{thread:#?}");
    runner::answer(&app, &again.thread_id, &the_approval(&thread).0, Answer::Once).unwrap();
    let thread = settled(&app, &again.thread_id);
    assert_eq!(thread.status, Status::Waiting, "{thread:#?}");
    let (approval, title, detail, can_always, ..) = the_approval(&thread);
    assert_eq!((title.as_str(), detail.as_str()), ("Codex wants to click on a page", "Buy\non 127.0.0.1:1420"));
    assert!(can_always);
    runner::answer(&app, &again.thread_id, &approval, Answer::Once).unwrap();
    let thread = settled(&app, &again.thread_id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert_eq!(approvals(&thread), [ApprovalState::Allowed, ApprovalState::Allowed]);
    assert_eq!(steps(&thread), BROWSED);
    gone(&again.thread_id);
    // Neither answer was one to keep.
    assert!(!root.join("browser").join("allowed.json").exists());

    // Full access never asks, for the browser either.
    let free = RunOptions { mode: Some("full-access".into()), ..on_codex() };
    let third = dispatch(&app, "p", OPEN_THE_SHOP, Choice::New, free, Vec::new()).unwrap();
    let thread = settled(&app, &third.thread_id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert!(approvals(&thread).is_empty(), "{thread:#?}");
    assert_eq!(steps(&thread), BROWSED);
    gone(&third.thread_id);
    assert!(!root.join("browser").join("allowed.json").exists());
    let _ = std::fs::remove_dir_all(root);
}

// Its stand-in is a shell script, or its paths are Unix paths.
#[cfg(unix)]
#[test]
fn a_codex_run_without_a_browser_still_shows_what_its_steps_returned() {
    // The browser is not ready, so the thread is given none. Steps of a server the user set up
    // themself, here one that calls itself as Ruddy's does, still read and show the same way.
    let (app, root) = app_with_a_stand_in();
    let sent = dispatch(&app, "p", OPEN_THE_SHOP, Choice::New, on_codex(), Vec::new()).unwrap();
    let thread = settled(&app, &sent.thread_id);
    assert_eq!(thread.status, Status::Waiting, "{thread:#?}");
    let (approval, title, _, can_always, ..) = the_approval(&thread);
    assert_eq!(title, "Codex wants to open a page");
    // It is not the browser Ruddy gave, so there is no "always" for Ruddy to keep.
    assert!(!can_always);
    runner::answer(&app, &sent.thread_id, &approval, Answer::Once).unwrap();
    let thread = settled(&app, &sent.thread_id);
    runner::answer(&app, &sent.thread_id, &the_approval(&thread).0, Answer::Once).unwrap();
    let thread = settled(&app, &sent.thread_id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert_eq!(steps(&thread), BROWSED[..3]);
    assert_eq!(screenshots(&thread).iter().map(Vec::len).collect::<Vec<_>>(), [1]);
    gone(&sent.thread_id);
    let _ = std::fs::remove_dir_all(root);
}

// ---- Plans ----
//
// The recorded lines are from three runs of 2026-11-27. "plan": two turns in
// plan mode in one process, in a sandbox that cannot write. The first ends on a
// plan, the second, asked to change it, on the whole plan anew. "carry-out-plan":
// another thread, which a plan turn had left in plan mode, carried on in a new
// process and told to implement its plan. "plan-question": the agent asks the
// user something before it plans. In the answers that say how a thread was
// left, Codex's own instructions for the mode are taken out.

/// The Codex thread "plan" was recorded on, and the one "carry-out-plan" carried on.
const PLANNED_THREAD: &str = "01a21dfb-998d-7b21-bcde-baf290cdc132";
const LEFT_PLANNING: &str = "01a21df8-0a1c-7fe2-a4bd-b4cd9ef10ff6";

/// What the recorded runs were asked with, but for the mode.
fn picked(mode: &str) -> RunOptions {
    RunOptions { model: Some("gpt-6-luna".into()), effort: Some("low".into()), mode: Some(mode.into()), ..Default::default() }
}

/// Every turn the run has asked for so far.
fn turns_asked(wire: &Wire) -> Vec<Value> {
    wire.lines().into_iter().filter(|line| line["method"] == "turn/start").collect()
}

/// The thread's plan cards in order: the id of each, where it stands, and the plan.
fn plans(thread: &Thread) -> Vec<(String, ApprovalState, String)> {
    thread
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Approval { id, state, detail, plan: true, .. } => Some((id.clone(), *state, detail.clone())),
            _ => None,
        })
        .collect()
}

#[test]
fn a_recorded_plan_becomes_a_card_once_its_turn_has_ended() {
    let wire = Wire::default();
    let mut run = a_run(&wire, Opening::New, picked("plan"), "msg-1");
    let mut thread = a_thread();
    let lines = recorded("plan");

    // The agent looks at a file and says its plan. Codex asks for nothing: the turn just ends.
    let (outcome, left) = play_a_turn(&mut run, &mut thread, &lines);
    assert_eq!(outcome, Outcome::Completed);
    let said = told(&thread);
    assert_eq!(said.len(), 2, "{said:#?}");
    assert_eq!(said[0], "Read Ok: Read app.py");
    assert!(said[1].starts_with("says # Rename `greet` to `hello`\n\n## Summary"), "{said:#?}");
    assert_eq!(thread.session_id.as_deref(), Some(PLANNED_THREAD));

    // What Ruddy asked for: leave to say how a turn works, a thread that cannot write, and a turn that plans.
    assert_eq!(wire.asked("initialize")["params"]["capabilities"], json!({ "experimentalApi": true }));
    let asked = wire.asked("thread/start");
    assert_eq!(
        asked["params"],
        json!({ "cwd": "/work/project", "approvalPolicy": "on-request", "sandbox": "read-only", "model": "gpt-6-luna" })
    );
    let started = wire.asked("turn/start");
    assert_eq!(
        started["params"]["collaborationMode"],
        json!({ "mode": "plan", "settings": { "model": "gpt-6-luna", "reasoning_effort": "low", "developer_instructions": null } })
    );
    assert_eq!(started["params"]["effort"], "low");

    // The turn ended well, so the plan becomes a card, where the plan stood in the thread.
    let planned = run.planned().expect("the turn made a plan");
    assert_eq!((planned.codex_thread.as_str(), planned.cwd.as_str()), (PLANNED_THREAD, "/work/project"));
    assert_eq!(planned.options, picked("plan"));
    assert!(present(&mut thread, &planned.approval));
    assert_eq!(told(&thread), ["Read Ok: Read app.py", "asks Pending: Codex has a plan"]);
    let card = serde_json::to_value(thread.items.last().unwrap()).unwrap();
    assert_eq!((&card["kind"], &card["id"], &card["plan"], &card["canAlways"]), (&json!("approval"), &json!(planned.approval), &json!(true), &json!(false)));
    let plan = card["detail"].as_str().unwrap();
    assert!(plan.starts_with("# Rename `greet` to `hello`\n\n## Summary") && plan.ends_with("both use `hello`."), "{plan}");
    // The picker says Plan, so the card says what approving gives the agent.
    assert!(card["note"].as_str().is_some_and(|note| note.contains("carries the plan out in Auto")), "{card}");
    assert!(card.get("alwaysNote").is_none() && card.get("alwaysLabel").is_none(), "{card}");
    // A plan is presented once.
    assert!(run.planned().is_none() && !present(&mut thread, &planned.approval));

    // Asked to change it, in the same process: the next turn plans too, and ends on the whole plan anew.
    run.start_turn(turn("msg-2", "…"));
    assert_eq!(turns_asked(&wire).len(), 2);
    assert_eq!(turns_asked(&wire)[1]["params"]["collaborationMode"]["mode"], "plan");
    let (outcome, left) = play_a_turn(&mut run, &mut thread, left);
    assert_eq!(outcome, Outcome::Completed);
    assert!(left.is_empty(), "{left:#?}");
    let again = run.planned().expect("the second turn made a plan too");
    assert_ne!(again.approval, planned.approval);
    assert!(present(&mut thread, &again.approval));
    let all = plans(&thread);
    assert_eq!(all.len(), 2, "{thread:#?}");
    assert!(all[1].2.contains("2. If a README exists, update references to `greet` to `hello`."), "{all:#?}");
}

#[test]
fn a_thread_left_planning_is_told_it_no_longer_plans_and_the_recorded_plan_is_carried_out() {
    let wire = Wire::default();
    let mut run = a_run(&wire, Opening::Resume(LEFT_PLANNING.into()), picked("auto"), "msg-2");
    let mut thread = a_thread();
    let lines = recorded("carry-out-plan");

    let (outcome, left) = play_a_turn(&mut run, &mut thread, &lines);
    assert_eq!(outcome, Outcome::Completed);
    assert!(left.is_empty(), "{left:#?}");

    // The thread is carried on where the agent may write. Codex said it was left in plan mode,
    // and nothing the user writes ends that: the turn itself says it is over.
    let resumed = wire.asked("thread/resume");
    assert_eq!(resumed["params"]["threadId"], LEFT_PLANNING);
    assert_eq!((&resumed["params"]["approvalPolicy"], &resumed["params"]["sandbox"]), (&json!("on-request"), &json!("workspace-write")));
    let started = wire.asked("turn/start");
    assert_eq!(
        started["params"]["collaborationMode"],
        json!({ "mode": "default", "settings": { "model": "gpt-6-luna", "reasoning_effort": "low", "developer_instructions": null } })
    );

    // The agent did what the plan said, without asking, and replied.
    let said = told(&thread);
    assert_eq!(said.len(), 3, "{said:#?}");
    assert!(said[0].starts_with("Bash Ok: Ran pwd && rg --files") && said[1].starts_with("Bash Ok: Ran python3 -c"), "{said:#?}");
    // What each command printed is kept, with its code and how long it took, and the step keeps
    // the whole command, without the shell Codex wrapped it in.
    let printed: Vec<_> = printed().into_iter().map(|(_, ran)| (ran.output, ran.code, ran.ms)).collect();
    assert_eq!(printed, [("/work/project\n".to_string(), Some(0), Some(24)), ("hi".to_string(), Some(0), Some(0))]);
    let commands: Vec<_> = thread.items.iter().filter_map(|item| match item { Item::Tool { run: Some(run), .. } => Some((run.command.as_str(), run.code, run.bytes)), _ => None }).collect();
    assert_eq!(commands[0], ("pwd && rg --files -g 'hello.txt' -g 'AGENTS.md' -g '!node_modules' | head -40", Some(0), 13));
    assert_eq!(commands[1], ("python3 -c 'from pathlib import Path; Path(\"hello.txt\").write_text(\"hi\")' && cat hello.txt", Some(0), 2));
    assert_eq!(said[2], "says Created [hello.txt](/work/project/hello.txt) with the single word `hi`.");
    assert!(run.planned().is_none(), "a run that does not plan has no plan to present");

    // It is said once: the thread is out of plan mode now.
    run.start_turn(turn("msg-3", "…"));
    let next = turns_asked(&wire).pop().unwrap();
    assert_eq!(next["params"]["clientUserMessageId"], "msg-3");
    assert!(next["params"].get("collaborationMode").is_none(), "{next}");
}

#[test]
fn a_recorded_question_before_a_plan_is_a_card_to_answer_or_skip() {
    let lines = recorded("plan-question");
    // The question card, as the recorded question makes it.
    let asked = |run: &mut Run, thread: &mut Thread, wire: &Wire| -> (String, &[Value]) {
        let left = play_until(run, thread, &lines, |line| line["method"] == "item/tool/requestUserInput");
        assert!(wire.lines().iter().all(|line| line["id"] != 0 || line.get("result").is_none()), "nothing is answered before the user");
        assert_eq!(thread.status, Status::Waiting);
        let card = thread.items.iter().find_map(|item| match item {
            Item::Approval { id, title, tool, ask: Some(ask), state: ApprovalState::Pending, can_always: false, .. } => {
                Some((id.clone(), title.clone(), tool.clone(), ask.clone()))
            }
            _ => None,
        });
        let (approval, title, tool, ask) = card.expect("the question has a card");
        assert_eq!((title.as_str(), tool.as_str()), ("Codex asks", "AskUserQuestion"));
        assert_eq!(ask.questions.len(), 1);
        let question = &ask.questions[0];
        assert_eq!((question.question.as_str(), question.header.as_str()), ("Which language should the greeting script use?", "Language"));
        let labels: Vec<&str> = question.options.iter().map(|option| option.label.as_str()).collect();
        assert_eq!(labels, ["Python", "Ruby"]);
        assert_eq!(question.options[0].description, "Use a short Python script to print the greeting.");
        (approval, left)
    };

    // Answered: Codex gets the label under the question's id, in its own form.
    let wire = Wire::default();
    let mut run = a_run(&wire, Opening::New, picked("plan"), "msg-q");
    let mut thread = a_thread();
    let (approval, left) = asked(&mut run, &mut thread, &wire);
    assert_eq!(run.answer_questions(&approval, &[]), Err("Answer every question first.".to_string()));
    run.answer_questions(&approval, &["Python".to_string()]).unwrap();
    assert_eq!(wire.last(), json!({ "id": 0, "result": { "answers": { "language": { "answers": ["Python"] } } } }));
    assert_eq!(run.answer_questions(&approval, &["Ruby".to_string()]), Err("These questions were already answered.".to_string()));
    settle_approval(&mut thread, &approval, ApprovalState::Allowed);
    // Codex says the request is settled; the card stays answered. The turn ends with no plan.
    let (outcome, left) = play_a_turn(&mut run, &mut thread, left);
    assert_eq!(outcome, Outcome::Completed);
    assert!(left.is_empty(), "{left:#?}");
    assert_eq!(told(&thread), ["asks Allowed: Codex asks", "says Which language should the greeting script use: Python or Ruby?"]);
    assert!(run.planned().is_none());

    // Skipped: Codex gets no answers, and goes on.
    let wire = Wire::default();
    let mut run = a_run(&wire, Opening::New, picked("plan"), "msg-q");
    let mut thread = a_thread();
    let (approval, left) = asked(&mut run, &mut thread, &wire);
    run.answer(&approval, Answer::Deny).unwrap();
    assert_eq!(wire.last(), json!({ "id": 0, "result": { "answers": {} } }));
    let (outcome, _) = play_a_turn(&mut run, &mut thread, left);
    assert_eq!(outcome, Outcome::Completed);
}

#[test]
fn questions_that_do_not_read_as_questions_get_no_card_and_no_answers() {
    let wire = Wire::default();
    let mut run = a_run(&wire, Opening::New, RunOptions::default(), "m");
    let mut thread = a_thread();
    let ask = |id: u64, questions: Value| json!({ "id": id, "method": "item/tool/requestUserInput", "params": { "questions": questions } });
    let cases = [
        json!([]),
        json!("nothing"),
        json!([{ "id": "", "question": "No id?" }]),
        json!([{ "id": "q", "question": "  " }]),
        // What the user types on a card stays in the thread: a secret is not asked there.
        json!([{ "id": "key", "question": "Your API key?", "isSecret": true, "options": null }]),
    ];
    for (id, questions) in cases.into_iter().enumerate() {
        play(&mut run, &mut thread, &ask(id as u64, questions));
        assert_eq!(wire.last(), json!({ "id": id, "result": { "answers": {} } }));
    }
    assert!(thread.items.is_empty() && thread.status == Status::Working);

    // A question with no options is answered in the user's own words; several go back by id.
    let both = json!([{ "id": "name", "header": "Name", "question": "What is it called?", "options": null },
        { "id": "lang", "question": "Which language?", "options": [{ "label": "Rust", "description": "" }] }]);
    play(&mut run, &mut thread, &ask(9, both));
    let (approval, ..) = the_approval(&thread);
    run.answer_questions(&approval, &["Ruddy".to_string(), "Rust".to_string()]).unwrap();
    assert_eq!(wire.last(), json!({ "id": 9, "result": { "answers": { "name": { "answers": ["Ruddy"] }, "lang": { "answers": ["Rust"] } } } }));
}

#[test]
fn a_plan_streams_in_and_stays_the_turns_plan() {
    let wire = Wire::default();
    let mut run = a_run(&wire, Opening::New, picked("plan"), "m");
    let mut thread = a_thread();
    let delta = |more: &str| json!({ "method": "item/plan/delta", "params": { "itemId": "p1", "delta": more } });
    play(&mut run, &mut thread, &delta("# Plan\n"));
    assert_eq!(told(&thread), ["says # Plan"]);
    run.told = None;
    play(&mut run, &mut thread, &delta("1. Move it."));
    assert_eq!(told(&thread), ["says # Plan\n1. Move it."]);
    play(&mut run, &mut thread, &json!({ "method": "item/completed", "params": { "item": { "type": "plan", "id": "p1", "text": "# Plan\n\n1. Move it.\n2. Test it." } } }));
    assert_eq!(told(&thread), ["says # Plan\n\n1. Move it.\n2. Test it."]);
    let shown_as = match &thread.items[0] {
        Item::Text { id, .. } => id.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!(run.plan.as_deref(), Some(shown_as.as_str()), "the plan that streamed in is the one to approve");
}

#[test]
fn the_turns_plan_is_one_checklist_that_follows_codex() {
    let wire = Wire::default();
    let mut run = a_run(&wire, Opening::New, RunOptions::default(), "m");
    let mut thread = a_thread();
    let plan = |steps: Value| json!({ "method": "turn/plan/updated", "params": { "turnId": "t1", "explanation": null, "plan": steps } });
    play(&mut run, &mut thread, &plan(json!([
        { "step": "Read the code", "status": "inProgress" },
        { "step": "Fix it", "status": "pending" },
        { "step": "  ", "status": "pending" },
    ])));
    play(&mut run, &mut thread, &plan(json!([
        { "step": "Read the code", "status": "completed" },
        { "step": "Fix it", "status": "inProgress" },
        { "step": "Test it", "status": "pending" },
    ])));
    // Nothing to show changes nothing.
    play(&mut run, &mut thread, &plan(json!([])));
    assert_eq!(told(&thread), ["steps 3"]);
    let Item::Checklist { steps, .. } = &thread.items[0] else { panic!() };
    let states: Vec<(&str, TodoState)> = steps.iter().map(|step| (step.title.as_str(), step.status)).collect();
    assert_eq!(states, [("Read the code", TodoState::Done), ("Fix it", TodoState::InProgress), ("Test it", TodoState::Pending)]);
}

#[test]
fn a_picture_codex_made_shows_once_it_is_saved() {
    let wire = Wire::default();
    let mut run = a_run(&wire, Opening::New, RunOptions::default(), "m");
    let mut thread = a_thread();
    shown();
    let made = |id: &str, saved: Value| json!({ "method": "item/completed", "params": { "item": { "type": "imageGeneration", "id": id, "status": "completed", "revisedPrompt": "a duck", "result": "", "savedPath": saved } } });
    play(&mut run, &mut thread, &made("ig1", json!("/work/project/duck.png")));
    play(&mut run, &mut thread, &made("ig2", json!("")));
    play(&mut run, &mut thread, &made("ig3", json!(null)));
    assert_eq!(steps_of(&thread), ["ImageGeneration Ok: Made a picture"; 3]);
    assert_eq!(shown(), [("ig1".to_string(), Shown::File(PathBuf::from("/work/project/duck.png")))]);
}

fn completed(item: Value) -> Value {
    json!({ "method": "item/completed", "params": { "threadId": "x", "turnId": "t", "item": item } })
}

/// A file change opens to its diff, new and deleted files as all added or removed, and its
/// line carries the counts of all its files.
#[test]
fn a_file_change_opens_to_its_diff_and_its_line_counts_it() {
    let wire = Wire::default();
    let mut run = a_run(&wire, Opening::New, RunOptions::default(), "m");
    let mut thread = a_thread();
    kept_details();
    play(&mut run, &mut thread, &completed(json!({ "type": "fileChange", "id": "fc1", "status": "completed", "changes": [
        { "path": "/work/project/src/a.ts", "kind": { "type": "update", "move_path": null }, "diff": "@@ -3,2 +3,2 @@\n a\n-b\n+B\n" },
        { "path": "/work/project/new.ts", "kind": { "type": "add" }, "diff": "x\ny\n" },
        { "path": "/work/project/old.ts", "kind": { "type": "delete" }, "diff": "gone\n" },
    ] })));
    let Item::Tool { marks, .. } = thread.items.iter().find(|item| matches!(item, Item::Tool { id, .. } if id == "fc1")).unwrap() else { panic!() };
    assert_eq!(*marks, Some(Marks { added: Some(3), removed: Some(2), ..Marks::default() }));
    let kept = kept_details();
    assert_eq!(kept.len(), 1);
    let (step, details::Detail::Diff { path, added, removed, hunks, cut }) = &kept[0] else { panic!("{kept:?}") };
    assert_eq!((step.as_str(), path.as_str(), *added, *removed, *cut), ("fc1", "src/a.ts, new.ts, old.ts", 3, 2, false));
    let lines: Vec<(u64, &[String])> = hunks.iter().map(|hunk| (hunk.new_start, hunk.lines.as_slice())).collect();
    assert_eq!(lines, [(3, &[" a".to_string(), "-b".into(), "+B".into()][..]), (1, &["+x".to_string(), "+y".into()][..]), (0, &["-gone".to_string()][..])]);
}

#[test]
fn what_a_tool_returned_opens_as_text() {
    let wire = Wire::default();
    let mut run = a_run(&wire, Opening::New, RunOptions::default(), "m");
    let mut thread = a_thread();
    kept_details();
    let text = |said: &str| details::Detail::Text { text: said.into(), cut: false };
    play(&mut run, &mut thread, &completed(json!({ "type": "mcpToolCall", "id": "mc1", "server": "docs", "tool": "lookup", "status": "completed", "arguments": {},
        "result": { "content": [{ "type": "text", "text": "Found it." }, { "type": "image", "data": "AAAA", "mimeType": "image/png" }, { "type": "text", "text": "Page 2." }] }, "error": null })));
    play(&mut run, &mut thread, &completed(json!({ "type": "mcpToolCall", "id": "mc2", "server": "docs", "tool": "lookup", "status": "failed", "arguments": {},
        "result": null, "error": { "message": "MCP error: no such page" } })));
    play(&mut run, &mut thread, &completed(json!({ "type": "mcpToolCall", "id": "mc3", "server": "docs", "tool": "count", "status": "completed", "arguments": {},
        "result": { "content": [], "structuredContent": { "n": 2 } }, "error": null })));
    play(&mut run, &mut thread, &completed(json!({ "type": "dynamicToolCall", "id": "dt1", "tool": "look", "status": "completed", "success": true, "arguments": {},
        "contentItems": [{ "type": "inputText", "text": "Two files." }, { "type": "inputImage", "imageUrl": "data:x" }] })));
    // Nothing returned, nothing kept.
    play(&mut run, &mut thread, &completed(json!({ "type": "mcpToolCall", "id": "mc4", "server": "docs", "tool": "ping", "status": "completed", "arguments": {},
        "result": { "content": [] }, "error": null })));
    assert_eq!(
        kept_details(),
        [
            ("mc1".to_string(), text("Found it.\n\nPage 2.")),
            ("mc2".to_string(), text("MCP error: no such page")),
            ("mc3".to_string(), text("{\n  \"n\": 2\n}")),
            ("dt1".to_string(), text("Two files.")),
        ]
    );
}

#[test]
fn a_web_search_opens_to_what_it_found_or_asked() {
    let wire = Wire::default();
    let mut run = a_run(&wire, Opening::New, RunOptions::default(), "m");
    let mut thread = a_thread();
    kept_details();
    let text = |said: &str| details::Detail::Text { text: said.into(), cut: false };
    play(&mut run, &mut thread, &completed(json!({ "type": "webSearch", "id": "ws1", "query": "tauri", "action": { "type": "search", "query": "tauri" },
        "results": [{ "title": "Tauri 3", "url": "https://tauri.app/blog" }, { "url": "https://v2.tauri.app" }] })));
    play(&mut run, &mut thread, &completed(json!({ "type": "webSearch", "id": "ws2", "query": "", "action": { "type": "search", "queries": ["tauri updater", "tauri dmg"] } })));
    play(&mut run, &mut thread, &completed(json!({ "type": "webSearch", "id": "ws3", "query": "", "action": { "type": "findInPage", "url": "https://x.test", "pattern": "notary" } })));
    play(&mut run, &mut thread, &completed(json!({ "type": "webSearch", "id": "ws4", "query": "rust serde", "action": null })));
    assert_eq!(
        kept_details(),
        [
            ("ws1".to_string(), text("Tauri 3\nhttps://tauri.app/blog\n\nhttps://v2.tauri.app")),
            ("ws2".to_string(), text("tauri updater\ntauri dmg")),
            ("ws3".to_string(), text("https://x.test\nnotary")),
            ("ws4".to_string(), text("rust serde")),
        ]
    );
}

#[test]
fn a_helper_step_opens_to_what_it_was_told_and_how_its_helpers_are() {
    let wire = Wire::default();
    let mut run = a_run(&wire, Opening::New, RunOptions::default(), "m");
    let mut thread = a_thread();
    kept_details();
    let text = |said: &str| details::Detail::Text { text: said.into(), cut: false };
    play(&mut run, &mut thread, &completed(json!({ "type": "collabAgentToolCall", "id": "ca1", "tool": "spawnAgent", "status": "completed", "senderThreadId": "main",
        "receiverThreadIds": ["h1"], "prompt": " Count the tests. ", "agentsStates": { "h1": { "status": "running", "message": null } } })));
    play(&mut run, &mut thread, &completed(json!({ "type": "collabAgentToolCall", "id": "ca2", "tool": "wait", "status": "completed", "senderThreadId": "main",
        "receiverThreadIds": ["h2", "h1"], "prompt": null, "agentsStates": { "h1": { "status": "completed", "message": "12 tests." }, "h2": { "status": "errored", "message": "No folder." } } })));
    assert_eq!(
        kept_details(),
        [
            ("ca1".to_string(), text("Count the tests.\n\nWorking")),
            ("ca2".to_string(), text("Helper 1 · Failed\nNo folder.\n\nHelper 2 · Done\n12 tests.")),
        ]
    );
}

/// The thread's steps in a few words each.
fn steps_of(thread: &Thread) -> Vec<String> {
    told(thread).into_iter().filter(|line| !line.starts_with("note ")).collect()
}

#[test]
fn a_helpers_other_tools_are_short_agent_steps() {
    let wire = Wire::default();
    let mut run = a_run(&wire, Opening::New, RunOptions::default(), "m");
    let mut step = |tool: &str, more: Value| {
        let mut item = json!({ "type": "collabAgentToolCall", "id": "c1", "tool": tool, "receiverThreadIds": ["h1"], "prompt": null });
        for (key, value) in more.as_object().unwrap() {
            item[key] = value.clone();
        }
        run.step(&item).map(|step| (step.name, step.summary))
    };
    let agent = |summary: &str| Some(("Agent".to_string(), summary.to_string()));
    assert_eq!(step("spawnAgent", json!({ "prompt": "Look at the tests" })), agent("Started a helper: Look at the tests"));
    assert_eq!(step("sendInput", json!({ "prompt": "Also the docs" })), agent("Told a helper: Also the docs"));
    assert_eq!(step("sendInput", json!({})), agent("Wrote to a helper"));
    assert_eq!(step("wait", json!({ "receiverThreadIds": ["h1", "h2"] })), agent("Waited for 2 helpers"));
    assert_eq!(step("closeAgent", json!({})), agent("Closed a helper"));
    assert_eq!(step("resumeAgent", json!({ "receiverThreadIds": [] })), agent("Resumed a helper"));
    assert_eq!(step("somethingNew", json!({})), None);
}

#[test]
fn warnings_are_said_once_and_retries_share_one_notice() {
    let wire = Wire::default();
    let mut run = a_run(&wire, Opening::New, RunOptions::default(), "m");
    let mut thread = a_thread();
    let note = |method: &str, params: Value| json!({ "method": method, "params": params });
    play(&mut run, &mut thread, &note("warning", json!({ "message": "The model is busy." })));
    play(&mut run, &mut thread, &note("warning", json!({ "message": "The model is busy." })));
    play(&mut run, &mut thread, &note("configWarning", json!({ "summary": "Unknown key in config.toml", "details": "`foo` is not a setting." })));
    play(&mut run, &mut thread, &note("deprecationNotice", json!({ "summary": "`--old` is going away.", "details": null })));
    play(&mut run, &mut thread, &note("warning", json!({ "message": "  " })));
    let retry = |why: &str, again: bool| note("error", json!({ "error": { "message": why }, "willRetry": again, "threadId": "x", "turnId": "t" }));
    play(&mut run, &mut thread, &retry("Reconnecting... 1/5", true));
    play(&mut run, &mut thread, &retry("Reconnecting... 2/5", true));
    // An error Codex does not try again ends the turn, which says why.
    play(&mut run, &mut thread, &retry("Out of credit", false));
    assert_eq!(
        told(&thread),
        [
            "note The model is busy.",
            "note Unknown key in config.toml `foo` is not a setting.",
            "note `--old` is going away.",
            "note Retrying… Reconnecting... 2/5",
        ]
    );
    // A later turn that has to try again says so anew.
    play(&mut run, &mut thread, &note("turn/started", json!({ "turn": { "id": "t2" } })));
    play(&mut run, &mut thread, &retry("", true));
    assert_eq!(told(&thread).last().map(String::as_str), Some("note Retrying…"));
    assert_eq!(told(&thread).len(), 5);
}

#[test]
fn a_turn_that_says_how_to_work_names_the_threads_own_model_and_level() {
    let opened = |run: &mut Run, thread: &mut Thread, result: Value| {
        play(run, thread, &json!({ "id": 1, "result": {} }));
        play(run, thread, &json!({ "id": 2, "result": result }))
    };
    let planning = || RunOptions { mode: Some("plan".into()), ..Default::default() };
    let mut thread = a_thread();

    // Nothing was picked: the model and the level are the ones Codex says the thread runs on.
    let wire = Wire::default();
    let mut run = a_run(&wire, Opening::New, planning(), "m");
    opened(&mut run, &mut thread, json!({ "thread": { "id": "main" }, "model": "gpt-6.2-sol", "reasoningEffort": "max" }));
    let started = wire.asked("turn/start");
    assert_eq!(
        started["params"]["collaborationMode"],
        json!({ "mode": "plan", "settings": { "model": "gpt-6.2-sol", "reasoning_effort": "max", "developer_instructions": null } })
    );
    assert!(started["params"].get("effort").is_none(), "{started}");

    // With no level known, none is named, which leaves it to the model.
    let wire = Wire::default();
    let mut run = a_run(&wire, Opening::New, planning(), "m");
    opened(&mut run, &mut thread, json!({ "thread": { "id": "main" }, "model": "gpt-6.2-sol" }));
    assert_eq!(wire.asked("turn/start")["params"]["collaborationMode"]["settings"]["reasoning_effort"], json!(null));

    // Codex will not take a way of working without a model. With none known, the run ends and says why.
    let wire = Wire::default();
    let mut run = a_run(&wire, Opening::New, planning(), "m");
    let ended = opened(&mut run, &mut thread, json!({ "thread": { "id": "main" } }));
    assert!(matches!(ended, Some(Outcome::Failed(why)) if why.contains("cannot be asked for a plan")));
    assert!(turns_asked(&wire).is_empty() && run.closing);

    // A run that does not plan says nothing of the kind in a thread that was not left planning:
    // a new one, one carried on, or a branch, which Codex starts out of plan mode whatever it came from.
    let way = |mode: &str| json!({ "mode": mode, "settings": { "model": "gpt-6.2-sol", "reasoning_effort": "max", "developer_instructions": null } });
    let cases = [
        (Opening::New, json!({ "thread": { "id": "main" }, "model": "gpt-6.2-sol" }), false),
        (Opening::Resume("main".into()), json!({ "thread": { "id": "main" }, "model": "gpt-6.2-sol", "collaborationMode": way("default") }), false),
        (Opening::Fork("main".into(), None), json!({ "thread": { "id": "copy" }, "model": "gpt-6.2-sol" }), false),
        (Opening::Resume("main".into()), json!({ "thread": { "id": "main" }, "model": "gpt-6.2-sol", "collaborationMode": way("plan") }), true),
    ];
    for (opening, result, says) in cases {
        let wire = Wire::default();
        let mut run = a_run(&wire, opening.clone(), RunOptions::default(), "m");
        opened(&mut run, &mut thread, result);
        let started = wire.asked("turn/start");
        assert_eq!(!started["params"]["collaborationMode"].is_null(), says, "{opening:?}: {started}");
        if says {
            // No level was picked and Codex named none, so none is named.
            assert_eq!(
                started["params"]["collaborationMode"],
                json!({ "mode": "default", "settings": { "model": "gpt-6.2-sol", "reasoning_effort": null, "developer_instructions": null } })
            );
        }
    }
}

#[test]
fn only_a_run_that_plans_makes_a_card_of_a_plan_and_only_of_its_last_turns() {
    let said = |turn: &str, text: &str| {
        json!({ "method": "item/completed", "params": { "threadId": "main", "turnId": turn, "item": { "type": "plan", "id": text, "text": text } } })
    };
    let ended = |turn: &str| json!({ "method": "turn/completed", "params": { "threadId": "main", "turn": { "id": turn, "status": "completed" } } });
    let opened = |run: &mut Run, thread: &mut Thread| {
        play(run, thread, &json!({ "id": 1, "result": {} }));
        play(run, thread, &json!({ "id": 2, "result": { "thread": { "id": "main" }, "model": "gpt-6.2-sol" } }));
        play(run, thread, &json!({ "id": 3, "result": { "turn": { "id": "t1" } } }));
    };

    // In Auto, a plan the agent says is something it said, as it always was.
    let wire = Wire::default();
    let mut run = a_run(&wire, Opening::New, RunOptions::default(), "m");
    let mut thread = a_thread();
    opened(&mut run, &mut thread);
    play(&mut run, &mut thread, &said("t1", "## A plan"));
    assert_eq!(play(&mut run, &mut thread, &ended("t1")), Some(Outcome::Completed));
    assert_eq!(told(&thread), ["says ## A plan"]);
    assert!(run.planned().is_none());

    // In Plan, an empty plan is none, and the turn's last plan is the one to approve.
    let wire = Wire::default();
    let mut run = a_run(&wire, Opening::New, RunOptions { mode: Some("plan".into()), ..Default::default() }, "m");
    let mut thread = a_thread();
    opened(&mut run, &mut thread);
    play(&mut run, &mut thread, &said("t1", "  "));
    assert!(run.plan.is_none() && thread.items.is_empty());
    play(&mut run, &mut thread, &said("t1", "## First thoughts"));
    play(&mut run, &mut thread, &said("t1", "## The plan"));
    assert_eq!(play(&mut run, &mut thread, &ended("t1")), Some(Outcome::Completed));

    // A message that was waiting starts the next turn instead: the plan stays as it was said,
    // and that turn's plan is the one that waits.
    run.start_turn(turn("next", "…"));
    assert!(run.planned().is_none());
    play(&mut run, &mut thread, &json!({ "id": 4, "result": { "turn": { "id": "t2" } } }));
    play(&mut run, &mut thread, &said("t2", "## The plan, changed"));
    assert_eq!(play(&mut run, &mut thread, &ended("t2")), Some(Outcome::Completed));
    let planned = run.planned().unwrap();
    assert!(present(&mut thread, &planned.approval));
    assert_eq!(told(&thread), ["says ## First thoughts", "says ## The plan", "asks Pending: Codex has a plan"]);
    assert_eq!(plans(&thread), [(planned.approval.clone(), ApprovalState::Pending, "## The plan, changed".to_string())]);
}

fn planning_on_codex() -> RunOptions {
    RunOptions { mode: Some("plan".into()), ..on_codex() }
}

/// Sends the first message of a thread in Plan, and waits for the plan it ends on.
/// Returns the thread's id and the id of the plan's card.
fn a_waiting_plan(app: &AppHandle<MockRuntime>) -> (String, String) {
    let sent = dispatch(app, "p", "Plan a folder.", Choice::New, planning_on_codex(), Vec::new()).unwrap();
    let thread = settled(app, &sent.thread_id);
    assert_eq!(thread.status, Status::Waiting, "{thread:#?}");
    assert_eq!(told(&thread)[1..], ["Read Ok: Read notes.txt", "asks Pending: Codex has a plan"]);
    let all = plans(&thread);
    assert_eq!(all.len(), 1, "{thread:#?}");
    assert_eq!(all[0].2, "## Make the folder, draft 1\n\n1. Run `mkdir made-by-plan`.");
    // The turn is over, and its process goes like any other, though the thread waits.
    gone(&sent.thread_id);
    assert!(plan_waits(&sent.thread_id));
    assert_eq!(current(app, &sent.thread_id).status, Status::Waiting);
    (sent.thread_id, all[0].0.clone())
}

// Its stand-in is a shell script, or its paths are Unix paths.
#[cfg(unix)]
#[test]
fn a_plan_waits_with_no_process_behind_it_and_approving_has_codex_carry_it_out() {
    let (app, root) = app_with_a_stand_in();
    let made = root.join("project").join("made-by-plan");
    let (thread_id, plan) = a_waiting_plan(&app);
    assert!(!made.exists());

    runner::answer(&app, &thread_id, &plan, Answer::Once).unwrap();
    let thread = settled(&app, &thread_id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    // The work follows the card, in the turn the plan was made in. What Ruddy told Codex is not
    // a message of the user's. The thread was carried on in Auto, and told it no longer plans:
    // the stand-in would have ended on a plan again otherwise.
    assert_eq!(
        told(&thread)[1..],
        [
            "Read Ok: Read notes.txt",
            "asks Allowed: Codex has a plan",
            "Bash Ok: Ran mkdir made-by-plan",
            "says Made it as planned, in a workspace-write sandbox."
        ]
    );
    assert!(made.is_dir() && !plan_waits(&thread_id));
    assert!(runner::answer(&app, &thread_id, &plan, Answer::Once).is_err(), "a plan is answered once");
    gone(&thread_id);

    // The thread is out of plan mode: the next message is answered, not planned.
    let resume = Choice::Resume { thread_id: thread_id.clone() };
    dispatch(&app, "p", "Name a fruit.", resume, on_codex(), Vec::new()).unwrap();
    let thread = settled(&app, &thread_id);
    assert_eq!((thread.status, last_reply(&thread).as_str()), (Status::Idle, "pineapple"), "{thread:#?}");
    assert_eq!(plans(&thread).len(), 1);
    gone(&thread_id);
    let _ = std::fs::remove_dir_all(root);
}

// Its stand-in is a shell script, or its paths are Unix paths.
#[cfg(unix)]
#[test]
fn not_yet_keeps_the_plan_and_a_message_in_its_place_starts_the_next_turn() {
    let (app, root) = app_with_a_stand_in();
    let (thread_id, first) = a_waiting_plan(&app);
    let resume = || Choice::Resume { thread_id: thread_id.clone() };

    // Not yet: the card says so and stays, the thread is ready for what to change, and
    // nothing is said to Codex.
    runner::answer(&app, &thread_id, &first, Answer::Deny).unwrap();
    let thread = current(&app, &thread_id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert_eq!(told(&thread).last().unwrap(), "asks Denied: Codex has a plan");
    assert!(!has_run(&thread_id) && !plan_waits(&thread_id));
    assert!(runner::answer(&app, &thread_id, &first, Answer::Once).is_err(), "it cannot be approved after all");

    // What to change is the next message. Still in Plan, it gets the plan anew, and that one waits.
    dispatch(&app, "p", "Call the folder something else.", resume(), planning_on_codex(), Vec::new()).unwrap();
    let thread = settled(&app, &thread_id);
    assert_eq!(thread.status, Status::Waiting, "{thread:#?}");
    let all = plans(&thread);
    assert_eq!(all.iter().map(|plan| plan.1).collect::<Vec<_>>(), [ApprovalState::Denied, ApprovalState::Pending]);
    assert!(all[1].2.starts_with("## Make the folder, draft 2"), "{all:#?}");
    gone(&thread_id);

    // A message sent while a plan waits is the plan's answer too: not yet. There is no run it
    // could be a follow-up for, so it starts a turn. Sent in Auto, the thread is told it no
    // longer plans, and the agent answers.
    let sent = dispatch(&app, "p", "Never mind. Name a fruit.", resume(), on_codex(), Vec::new()).unwrap();
    assert_eq!(sent.thread_id, thread_id);
    let waiting = current(&app, &thread_id);
    assert!(plans(&waiting).iter().all(|plan| plan.1 == ApprovalState::Denied) && !plan_waits(&thread_id), "{waiting:#?}");
    let thread = settled(&app, &thread_id);
    assert_eq!((thread.status, last_reply(&thread).as_str()), (Status::Idle, "pineapple"), "{thread:#?}");
    let said = told(&thread);
    assert!(!said.iter().any(|line| line.starts_with("you?") || line.starts_with("you!")), "{said:#?}");
    assert_eq!(plans(&thread).len(), 2, "{said:#?}");
    assert!(!root.join("project").join("made-by-plan").exists());
    gone(&thread_id);
    let _ = std::fs::remove_dir_all(root);
}

// Its stand-in is a shell script, or its paths are Unix paths.
#[cfg(unix)]
#[test]
fn stop_leaves_a_waiting_plan_unanswered() {
    let (app, root) = app_with_a_stand_in();
    let (thread_id, plan) = a_waiting_plan(&app);

    runner::stop(&app, &thread_id);
    let thread = current(&app, &thread_id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    let said = told(&thread);
    assert_eq!(said[said.len() - 2..], ["asks Expired: Codex has a plan", "note Stopped."], "{said:#?}");
    assert!(!plan_waits(&thread_id));
    assert!(runner::answer(&app, &thread_id, &plan, Answer::Once).is_err(), "a plan that was left cannot be approved");

    // Stopped again, there is nothing left to stop. The thread can be carried on.
    runner::stop(&app, &thread_id);
    assert_eq!(told(&current(&app, &thread_id)), said);
    let resume = Choice::Resume { thread_id: thread_id.clone() };
    dispatch(&app, "p", "Plan it again.", resume, planning_on_codex(), Vec::new()).unwrap();
    let thread = settled(&app, &thread_id);
    assert_eq!(thread.status, Status::Waiting, "{thread:#?}");
    assert_eq!(plans(&thread).iter().map(|plan| plan.1).collect::<Vec<_>>(), [ApprovalState::Expired, ApprovalState::Pending]);
    gone(&thread_id);
    let _ = std::fs::remove_dir_all(root);
}

// Its stand-in is a shell script, or its paths are Unix paths.
#[cfg(unix)]
#[test]
fn a_message_that_missed_the_planning_turn_gets_a_plan_of_its_own() {
    let (app, root) = app_with_a_stand_in();
    let sent = dispatch(&app, "p", "Plan a folder.", Choice::New, planning_on_codex(), Vec::new()).unwrap();
    // As if it was sent when the turn could no longer take it.
    update_thread(&app, &sent.thread_id, true, |thread| thread.items.push(queued(&new_id())));

    let deadline = Instant::now() + Duration::from_secs(30);
    let thread = loop {
        let thread = current(&app, &sent.thread_id);
        let waiting = thread.items.iter().any(|item| matches!(item, Item::User { follow_up: Some(_), .. }));
        if !waiting && thread.status != Status::Working {
            break thread;
        }
        assert!(Instant::now() < deadline, "{thread:#?}");
        thread::sleep(Duration::from_millis(20));
    };
    // The first plan was overtaken by the message, so it stays as it was said. The plan the
    // message got is the one that waits.
    assert_eq!(thread.status, Status::Waiting, "{thread:#?}");
    let said = told(&thread);
    assert_eq!(said.iter().filter(|line| line.starts_with("says ## Make the folder, draft 1")).count(), 1, "{said:#?}");
    assert_eq!(said.last().unwrap(), "asks Pending: Codex has a plan");
    let all = plans(&thread);
    assert_eq!(all.len(), 1, "{said:#?}");
    assert!(all[0].2.starts_with("## Make the folder, draft 2"), "{all:#?}");
    gone(&sent.thread_id);
    assert!(plan_waits(&sent.thread_id));
    let _ = std::fs::remove_dir_all(root);
}

// Its stand-in is a shell script, or its paths are Unix paths.
#[cfg(unix)]
#[test]
fn a_plan_not_approved_is_carried_out_in_read_only_once_its_change_is_allowed() {
    let cases = [(Answer::Once, true, "Bash Ok: Ran mkdir made-by-plan", "says Made it as planned, in a read-only sandbox."),
        (Answer::Deny, false, "Bash Error: Ran mkdir made-by-plan", "says Left it.")];
    for (answer, makes, step, reply) in cases {
        let (app, root) = app_with_a_stand_in();
        let made = root.join("project").join("made-by-plan");
        let (thread_id, plan) = a_waiting_plan(&app);

        // Not yet, then the go-ahead with Read only picked: the way to have Codex ask before each
        // change, where Approve plan would have let it work in Auto.
        runner::answer(&app, &thread_id, &plan, Answer::Deny).unwrap();
        let read_only = RunOptions { mode: Some("read-only".into()), ..on_codex() };
        let resume = Choice::Resume { thread_id: thread_id.clone() };
        dispatch(&app, "p", "Go ahead with the plan.", resume, read_only, Vec::new()).unwrap();

        // The thread was told it no longer plans, so the agent sets about the plan and does not
        // plan again. In Read only it asks first, and nothing is made until it is allowed.
        let thread = settled(&app, &thread_id);
        assert_eq!(thread.status, Status::Waiting, "{thread:#?}");
        let (approval, title, detail, ..) = the_approval(&thread);
        assert_eq!((title.as_str(), detail.as_str()), ("Codex wants to run a command", "mkdir made-by-plan"));
        assert_eq!(plans(&thread).iter().map(|plan| plan.1).collect::<Vec<_>>(), [ApprovalState::Denied]);
        assert!(!made.exists() && !plan_waits(&thread_id) && has_run(&thread_id));

        runner::answer(&app, &thread_id, &approval, answer).unwrap();
        let thread = settled(&app, &thread_id);
        assert_eq!(thread.status, Status::Idle, "{thread:#?}");
        assert_eq!(made.is_dir(), makes);
        let said = told(&thread);
        assert_eq!((said[said.len() - 3].as_str(), said[said.len() - 1].as_str()), (step, reply), "{said:#?}");
        gone(&thread_id);
        let _ = std::fs::remove_dir_all(root);
    }
}

/// Codex no longer has the thread it was to carry on: the thread can go on in a new session.
/// Anything else it says of one leaves the session as it is, and so does a new thread's failure.
#[test]
fn a_thread_codex_no_longer_has_is_marked_so() {
    let gone = "no rollout found for thread id th-1";
    for (opening, said, lost) in [(Opening::Resume("th-1".into()), gone, true), (Opening::Resume("th-1".into()), "model not found", false), (Opening::New, gone, false)] {
        let wire = Wire::default();
        let mut run = a_run(&wire, opening.clone(), RunOptions::default(), "msg-1");
        let mut thread = a_thread();
        play(&mut run, &mut thread, &json!({ "id": 1, "result": {} }));
        let asked = wire.lines().pop().unwrap();
        let outcome = play(&mut run, &mut thread, &json!({ "id": asked["id"], "error": { "code": -32600, "message": said } }));
        assert!(matches!(outcome, Some(Outcome::Failed(why)) if why.contains(said)));
        assert_eq!(thread.marks.session_lost, lost, "{said}");
    }
}

/// A run of a new thread that has said hello and been given its thread, `th-1`.
fn opened(run: &mut Run, wire: &Wire, thread: &mut Thread) {
    play(run, thread, &json!({ "id": 1, "result": {} }));
    let asked = wire.asked("thread/start");
    play(run, thread, &json!({ "id": asked["id"], "result": { "thread": { "id": "th-1" }, "model": "gpt-test" } }));
}

fn says(method: &str, params: Value) -> Value {
    json!({ "method": method, "params": params })
}

#[test]
fn a_goal_is_set_in_place_of_a_first_turn_and_codex_starts_its_turns_itself() {
    assert_eq!(goal_command("/goal every test passes "), Some(GoalOp::Set("every test passes".into())));
    assert_eq!(goal_command("  /goal Clear"), Some(GoalOp::Clear));
    assert_eq!(goal_command("/goal"), None, "nothing to work towards");
    assert_eq!(goal_command("/goals are good"), None);
    assert_eq!(goal_command("set a /goal"), None);

    let wire = Wire::default();
    let mut run = a_run(&wire, Opening::New, RunOptions::default(), "msg-1");
    run.goal_first = goal_command("/goal every test passes");
    let mut thread = a_thread();
    opened(&mut run, &wire, &mut thread);
    let set = wire.asked("thread/goal/set");
    assert_eq!(set["params"], json!({ "threadId": "th-1", "objective": "every test passes", "status": "active", "origin": "user" }));
    assert!(wire.lines().iter().all(|line| line["method"] != "turn/start"), "Codex starts the turn itself");
    let goal = |status: &str, tokens: u64| {
        json!({ "threadId": "th-1", "objective": "every test passes", "status": status, "tokensUsed": tokens, "timeUsedSeconds": 3, "createdAt": 1_795_945_761u64 })
    };
    assert_eq!(play(&mut run, &mut thread, &json!({ "id": set["id"], "result": { "goal": goal("active", 0) } })), None);
    let kept = thread.goal.clone().expect("the thread has the goal");
    assert_eq!((kept.text.as_str(), kept.state, kept.since), ("every test passes", GoalState::Active, 1_795_945_761_000));

    // A turn ends with the goal still being worked towards: the thread is not done.
    let turn = |id: &str, status: &str| json!({ "threadId": "th-1", "turn": { "id": id, "status": status } });
    play(&mut run, &mut thread, &says("turn/started", turn("turn-1", "inProgress")));
    assert_eq!(play(&mut run, &mut thread, &says("turn/completed", turn("turn-1", "completed"))), None, "the next turn follows by itself");
    assert_eq!(thread.leaf.as_deref(), Some("turn-1"));
    assert!(run.turn.is_none() && !run.settled && !run.closing);

    // The next one meets it, and the thread is done when that turn is.
    play(&mut run, &mut thread, &says("turn/started", turn("turn-2", "inProgress")));
    play(&mut run, &mut thread, &says("thread/goal/updated", json!({ "threadId": "th-1", "turnId": "turn-2", "goal": goal("complete", 22019) })));
    assert_eq!(thread.goal.as_ref().map(|goal| (goal.state, goal.tokens, goal.secs)), Some((GoalState::Met, 22019, 3)));
    assert_eq!(play(&mut run, &mut thread, &says("turn/completed", turn("turn-2", "completed"))), Some(Outcome::Completed));

    // Stop pauses a goal that is being worked towards, and the thread keeps why.
    let wire = Wire::default();
    let mut run = a_run(&wire, Opening::New, RunOptions::default(), "msg-1");
    run.goal_first = goal_command("/goal every test passes");
    let mut thread = a_thread();
    opened(&mut run, &wire, &mut thread);
    let set = wire.asked("thread/goal/set");
    play(&mut run, &mut thread, &json!({ "id": set["id"], "result": { "goal": goal("active", 0) } }));
    play(&mut run, &mut thread, &says("turn/started", turn("turn-1", "inProgress")));
    if let Some(goal) = thread.goal.as_mut() {
        goal.state = GoalState::Paused;
        goal.note = Some("You pressed Stop.".into());
    }
    run.stopped = true;
    run.pause_goal();
    assert_eq!(wire.last()["params"], json!({ "threadId": "th-1", "status": "paused", "origin": "user" }));
    play(&mut run, &mut thread, &says("thread/goal/updated", json!({ "threadId": "th-1", "turnId": null, "goal": goal("paused", 900) })));
    assert_eq!(thread.goal.as_ref().map(|goal| (goal.state, goal.note.as_deref())), Some((GoalState::Paused, Some("You pressed Stop."))));
    assert_eq!(play(&mut run, &mut thread, &says("turn/completed", turn("turn-1", "interrupted"))), Some(Outcome::Interrupted));

    // Cleared, the thread has none, and a run that had nothing else to do is over.
    let wire = Wire::default();
    let mut run = a_run(&wire, Opening::Resume("th-1".into()), RunOptions::default(), "msg-1");
    run.goal_first = goal_command("/goal clear");
    let mut thread = a_thread();
    thread.goal = kept.clone().into();
    play(&mut run, &mut thread, &json!({ "id": 1, "result": {} }));
    let resumed = wire.asked("thread/resume");
    play(&mut run, &mut thread, &json!({ "id": resumed["id"], "result": { "thread": { "id": "th-1" } } }));
    let clear = wire.asked("thread/goal/clear");
    assert_eq!(play(&mut run, &mut thread, &json!({ "id": clear["id"], "result": { "cleared": true } })), Some(Outcome::Completed));
    assert!(thread.goal.is_none());
}

#[test]
fn a_goal_ruddy_holds_as_paused_is_paused_in_codex_before_the_thread_is_opened() {
    let wire = Wire::default();
    let mut run = a_run(&wire, Opening::Resume("th-1".into()), RunOptions::default(), "msg-1");
    run.pause_first = true;
    let mut thread = a_thread();
    play(&mut run, &mut thread, &json!({ "id": 1, "result": {} }));
    let pause = wire.asked("thread/goal/set");
    assert_eq!(pause["params"], json!({ "threadId": "th-1", "status": "paused", "origin": "user" }));
    assert!(wire.lines().iter().all(|line| line["method"] != "thread/resume"), "not opened yet");
    // Codex may have no goal for the thread any more. The thread is opened all the same, and the message goes.
    play(&mut run, &mut thread, &json!({ "id": pause["id"], "error": { "message": "cannot update goal: no goal exists" } }));
    let resumed = wire.asked("thread/resume");
    play(&mut run, &mut thread, &json!({ "id": resumed["id"], "result": { "thread": { "id": "th-1" } } }));
    assert_eq!(wire.asked("turn/start")["params"]["threadId"], "th-1");
    assert_eq!(thread.status, Status::Working);
}

#[test]
fn a_question_on_the_side_is_answered_in_a_copy_and_says_nothing_to_the_thread() {
    let wire = Wire::default();
    let mut run = a_run(&wire, Opening::New, RunOptions::default(), "msg-1");
    let mut thread = a_thread();
    opened(&mut run, &wire, &mut thread);
    let turn = wire.asked("turn/start");
    play(&mut run, &mut thread, &json!({ "id": turn["id"], "result": { "turn": { "id": "turn-1" } } }));

    let answer = run.ask_aside("Which file holds the import code?").expect("a run at work can be asked");
    let fork = wire.asked("thread/fork");
    assert_eq!(fork["params"], json!({ "threadId": "th-1", "ephemeral": true, "excludeTurns": true, "sandbox": "read-only", "approvalPolicy": "never" }));
    play(&mut run, &mut thread, &json!({ "id": fork["id"], "result": { "thread": { "id": "side-1" } } }));
    let turns: Vec<Value> = wire.lines().into_iter().filter(|line| line["method"] == "turn/start").collect();
    assert_eq!(turns.len(), 2);
    assert_eq!(turns[1]["params"]["threadId"], "side-1");
    assert!(turns[1]["params"]["input"][0]["text"].as_str().unwrap().ends_with("Which file holds the import code?"));

    let before = told(&thread);
    let seen = run.turns;
    play(&mut run, &mut thread, &says("turn/started", json!({ "threadId": "side-1", "turn": { "id": "side-turn" } })));
    play(&mut run, &mut thread, &says("item/completed", json!({ "threadId": "side-1", "item": { "type": "agentMessage", "id": "m-1", "text": " settings.rs\n" } })));
    // Something the copy asks leave for is refused: it only answers.
    play(&mut run, &mut thread, &json!({ "id": 77, "method": "item/commandExecution/requestApproval", "params": { "threadId": "side-1", "command": "rm -rf ." } }));
    assert_eq!(wire.last(), json!({ "id": 77, "result": { "decision": "decline" } }));
    assert_eq!(play(&mut run, &mut thread, &says("turn/completed", json!({ "threadId": "side-1", "turn": { "id": "side-turn", "status": "completed" } }))), None);
    assert_eq!(told(&thread), before, "nothing of it is in the thread");
    assert_eq!(answer.try_recv().unwrap(), Ok("settings.rs".to_string()));
    assert_eq!((run.turn.as_deref(), run.turns), (Some("turn-1"), seen), "the thread's own turn goes on");

    // A copy Codex would not make says why, and a run that is ending cannot be asked.
    let refused = run.ask_aside("And again?").expect("still at work");
    let fork = wire.last();
    assert_eq!(fork["method"], "thread/fork");
    play(&mut run, &mut thread, &json!({ "id": fork["id"], "error": { "message": "thread not found" } }));
    assert_eq!(refused.try_recv().unwrap(), Err("thread not found".to_string()));
    run.close();
    assert!(run.ask_aside("Too late?").is_none());
}

/// The messages you sent in the thread, each with the command it was sent under and who sent it.
fn sent(thread: &Thread) -> Vec<(String, Option<String>, Option<String>)> {
    thread
        .items
        .iter()
        .filter_map(|item| match item {
            Item::User { text, lead, by, .. } => Some((text.clone(), lead.clone(), by.clone())),
            _ => None,
        })
        .collect()
}

// Its stand-in is a shell script, or its paths are Unix paths.
#[cfg(unix)]
#[test]
fn a_loop_sends_its_message_again_when_its_time_has_come() {
    let (app, root) = app_with_a_stand_in();
    let how = crate::How { lead: Some("/loop 2m".into()), every: Some(120), ..Default::default() };
    let began = now_ms();
    let id = crate::dispatch_as(&app, "p", "Say the word tick.", Choice::New, on_codex(), Vec::new(), how).unwrap().thread_id;
    let first = settled(&app, &id);
    gone(&id);
    assert_eq!(first.status, Status::Idle, "{first:#?}");
    assert_eq!(sent(&first), [("Say the word tick.".to_string(), Some("/loop 2m".to_string()), None)]);
    let repeat = first.repeat.clone().expect("the thread has a loop");
    assert_eq!((repeat.text.as_str(), repeat.every, repeat.runs, repeat.held.as_deref()), ("Say the word tick.", 120, 1, None));
    assert!(repeat.next_at >= began + 120_000 && repeat.next_at <= now_ms() + 120_000);

    // Before its time nothing goes out. When it has come the message is sent again, as the loop's own.
    assert_eq!(crate::loops::tick(&app, now_ms()), 0);
    let later = repeat.next_at + 1_000;
    assert_eq!(crate::loops::tick(&app, later), 1);
    assert_eq!(crate::loops::tick(&app, later), 0, "once");
    let second = settled(&app, &id);
    gone(&id);
    assert_eq!(second.status, Status::Idle, "{second:#?}");
    assert_eq!(
        sent(&second),
        [
            ("Say the word tick.".to_string(), Some("/loop 2m".to_string()), None),
            ("Say the word tick.".to_string(), None, Some("loop".to_string())),
        ]
    );
    let repeat = second.repeat.clone().unwrap();
    assert_eq!((repeat.runs, repeat.next_at), (2, later + 120_000));
    assert!(second.items.iter().filter(|item| matches!(item, Item::Text { .. })).count() >= 2, "each sending was answered: {second:#?}");

    // Stop holds it, and it says why. Carried on, it counts down again; stopped, it is gone.
    crate::stop(app.clone(), id.clone());
    assert_eq!(current(&app, &id).repeat.unwrap().held.as_deref(), Some("stopped"));
    assert_eq!(crate::loops::tick(&app, later * 2), 0);
    crate::thread_do(app.clone(), id.clone(), "loop-resume".into(), None).unwrap();
    let carried = current(&app, &id).repeat.unwrap();
    assert!(carried.held.is_none() && carried.next_at > now_ms());
    crate::thread_do(app.clone(), id.clone(), "loop-now".into(), None).unwrap();
    assert_eq!(crate::loops::tick(&app, now_ms()), 1);
    let third = settled(&app, &id);
    gone(&id);
    assert_eq!(sent(&third).len(), 3);
    crate::thread_do(app.clone(), id.clone(), "loop-stop".into(), None).unwrap();
    assert!(current(&app, &id).repeat.is_none());
    assert!(crate::thread_do(app.clone(), id.clone(), "loop-now".into(), None).is_err());

    // A loop started while the agent is at work does not join that turn: its message waits and starts the next.
    let busy = dispatch(&app, "p", "Hello.", Choice::New, on_codex(), Vec::new()).unwrap().thread_id;
    let how = crate::How { lead: Some("/loop".into()), every: Some(600), ..Default::default() };
    crate::dispatch_as(&app, "p", "Say the word tock.", Choice::Resume { thread_id: busy.clone() }, on_codex(), Vec::new(), how).unwrap();
    let after = settled(&app, &busy);
    gone(&busy);
    assert_eq!(after.status, Status::Idle, "{after:#?}");
    assert!(after.repeat.is_some());
    assert!(!after.items.iter().any(|item| matches!(item, Item::User { follow_up: Some(_), .. })), "it was sent: {after:#?}");
    let _ = std::fs::remove_dir_all(root);
}

// ---- Codex's own commands: compact, review and init, and what a thread has used ----

#[test]
fn codexs_own_commands_are_read_from_a_message() {
    assert_eq!(own_command("/compact"), Some(Own::Compact));
    assert_eq!(own_command("  /compact now please "), Some(Own::Compact));
    assert_eq!(own_command("/review"), Some(Own::Review(None)));
    assert_eq!(own_command("/review  the retry logic "), Some(Own::Review(Some("the retry logic".into()))));
    assert_eq!(own_command("/reviewer"), None);
    assert_eq!(own_command("please /compact"), None);
    assert_eq!(own_command("/goal x"), None);
    // With a file, or with another message beside it, a message is a message.
    let mut with_file = message("m", "/compact");
    with_file.attachments.push(file(AttachmentKind::Text, "notes.txt", "text/plain", "x"));
    assert_eq!(own_of(&[with_file]), None);
    assert_eq!(own_of(&[message("a", "/compact"), message("b", "and this")]), None);
    assert_eq!(own_of(&[message("a", "/review")]), Some(Own::Review(None)));

    // `/init` stands for Codex's own instruction, with what follows it added.
    assert!(INIT.starts_with("Generate a file named AGENTS.md") && INIT.contains("Repository Guidelines"));
    assert_eq!(as_said("/init"), INIT.trim_end());
    assert_eq!(as_said(" /init keep it short "), format!("{}\n\nkeep it short", INIT.trim_end()));
    assert_eq!(as_said("/initial"), "/initial");
    assert_eq!(as_said("run /init"), "run /init");
    assert_eq!(turn("m", "/init").input[0]["text"], INIT.trim_end());

    let listed: Vec<String> = own_commands().into_iter().map(|command| command.typed).collect();
    assert_eq!(listed, ["/goal", "/compact", "/review", "/init"]);
}

/// A run that carries on `th-1`, has said hello and been given the thread.
fn carried_on(wire: &Wire, thread: &mut Thread, first: &str) -> Run {
    let mut run = a_run(wire, Opening::Resume("th-1".into()), RunOptions::default(), "msg-1");
    run.own_first = own_command(first);
    play(&mut run, thread, &json!({ "id": 1, "result": {} }));
    let resumed = wire.asked("thread/resume");
    play(&mut run, thread, &json!({ "id": resumed["id"], "result": { "thread": { "id": "th-1" } } }));
    run
}

#[test]
fn a_point_picked_to_compact_at_goes_with_the_thread_and_nothing_else_with_it() {
    let mut thread = a_thread();
    // A new thread: the point, and no instructions of Ruddy's, as there is no browser.
    let wire = Wire::default();
    let mut run = a_run(&wire, Opening::New, RunOptions { model: Some("gpt-6.3-astra".into()), ..Default::default() }, "m");
    run.saved_compact = Some(200_000);
    play(&mut run, &mut thread, &json!({ "id": 1, "result": {} }));
    let asked = wire.asked("thread/start");
    assert_eq!(asked["params"]["config"], json!({ "model_auto_compact_token_limit": 200_000 }));
    assert!(asked["params"].get("developerInstructions").is_none(), "{asked}");
    // Carried on: the same.
    let wire = Wire::default();
    let mut run = a_run(&wire, Opening::Resume("th-1".into()), RunOptions::default(), "m");
    run.saved_compact = Some(150_000);
    play(&mut run, &mut thread, &json!({ "id": 1, "result": {} }));
    let asked = wire.asked("thread/resume");
    assert_eq!(asked["params"]["config"]["model_auto_compact_token_limit"], 150_000);
    assert!(asked["params"].get("developerInstructions").is_none(), "{asked}");
    // Copied: the same, with the browser beside it.
    let wire = Wire::default();
    let mut run = a_run_with_a_browser(&wire, Opening::Fork(RECORDED_THREAD.into(), None), RunOptions::default(), true);
    run.saved_compact = Some(400_000);
    play(&mut run, &mut thread, &json!({ "id": 1, "result": {} }));
    let asked = wire.asked("thread/fork");
    assert_eq!(asked["params"]["config"]["model_auto_compact_token_limit"], 400_000);
    assert_eq!(asked["params"]["config"]["mcp_servers.ruddy-browser"], a_browser(true).server);
    assert!(asked["params"].get("developerInstructions").is_none(), "{asked}");
    // None picked: no config at all.
    let wire = Wire::default();
    let mut run = a_run(&wire, Opening::New, RunOptions::default(), "m");
    play(&mut run, &mut thread, &json!({ "id": 1, "result": {} }));
    assert!(wire.asked("thread/start")["params"].get("config").is_none());
}

#[test]
fn codex_s_count_keeps_the_point_the_thread_compacts_at() {
    let count = |window: u64| json!({ "threadId": "th-1", "tokenUsage": {
        "total": { "totalTokens": 30_000, "inputTokens": 29_000, "cachedInputTokens": 0, "outputTokens": 1_000 },
        "last": { "totalTokens": 30_000 },
        "modelContextWindow": window,
    } });
    let wire = Wire::default();
    let mut thread = a_thread();
    let mut run = carried_on(&wire, &mut thread, "hello");
    play(&mut run, &mut thread, &says("thread/tokenUsage/updated", count(258_400)));
    assert_eq!(thread.tokens.as_ref().map(|c| (c.window, c.compacts_at)), Some((Some(258_400), Some(244_800))), "Codex's own 90%");
    run.saved_compact = Some(200_000);
    play(&mut run, &mut thread, &says("thread/tokenUsage/updated", count(258_400)));
    assert_eq!(thread.tokens.as_ref().map(|c| (c.context, c.window, c.compacts_at)), Some((30_000, Some(258_400), Some(200_000))), "the window stays the model's");
    // Never past Codex's own, on a smaller model.
    run.saved_compact = Some(400_000);
    play(&mut run, &mut thread, &says("thread/tokenUsage/updated", count(258_400)));
    assert_eq!(thread.tokens.as_ref().and_then(|c| c.compacts_at), Some(244_800));
    // Codex's own config.toml, with nothing picked.
    run.saved_compact = None;
    run.config_compact = Some(180_000);
    play(&mut run, &mut thread, &says("thread/tokenUsage/updated", count(258_400)));
    assert_eq!(thread.tokens.as_ref().and_then(|c| c.compacts_at), Some(180_000));
}

#[test]
fn compact_is_asked_for_in_place_of_a_turn_and_the_thread_says_it_was_done() {
    let wire = Wire::default();
    let mut thread = a_thread();
    let mut run = carried_on(&wire, &mut thread, "/compact");
    let asked = wire.asked("thread/compact/start");
    assert_eq!(asked["params"], json!({ "threadId": "th-1" }));
    assert!(wire.lines().iter().all(|line| line["method"] != "turn/start"), "Codex starts the turn itself");

    // What Codex 0.171 sent on 2026-11-29: an empty answer, a turn of its own that holds one item, its end.
    assert_eq!(play(&mut run, &mut thread, &json!({ "id": asked["id"], "result": {} })), None);
    let turn = |id: &str, status: &str| json!({ "threadId": "th-1", "turn": { "id": id, "rootTurnId": id, "status": status } });
    play(&mut run, &mut thread, &says("turn/started", turn("turn-c", "inProgress")));
    let count = json!({ "threadId": "th-1", "turnId": "turn-c", "tokenUsage": {
        "total": { "totalTokens": 19929, "inputTokens": 19924, "cachedInputTokens": 13056, "cacheWriteInputTokens": 0, "outputTokens": 5, "reasoningOutputTokens": 0 },
        "last": { "totalTokens": 23574, "inputTokens": 0, "cachedInputTokens": 0, "outputTokens": 0 },
        "modelContextWindow": 258400,
    } });
    play(&mut run, &mut thread, &says("thread/tokenUsage/updated", count));
    let item = json!({ "threadId": "th-1", "turnId": "turn-c", "item": { "type": "contextCompaction", "id": "c-1" } });
    play(&mut run, &mut thread, &says("item/started", item.clone()));
    play(&mut run, &mut thread, &says("item/completed", item));
    // Codex has said it this way too. The thread says it once.
    play(&mut run, &mut thread, &says("thread/compacted", json!({ "threadId": "th-1" })));
    assert_eq!(play(&mut run, &mut thread, &says("turn/completed", turn("turn-c", "completed"))), Some(Outcome::Completed));
    // With how full it was by Codex's last count, which it says again after its next reply.
    assert_eq!(told(&thread), ["note Conversation compacted, down from 23.6k tokens."]);
    assert_eq!(thread.tokens, Some(Tokens { input: 19924, cached: 13056, output: 5, context: 0, window: Some(258400), compacts_at: Some(244800) }));
    assert_eq!(thread.leaf.as_deref(), Some("turn-c"));

    // A second time, later, is said again.
    play(&mut run, &mut thread, &says("item/completed", json!({ "threadId": "th-1", "item": { "type": "agentMessage", "id": "m", "text": "On we go." } })));
    play(&mut run, &mut thread, &says("thread/compacted", json!({ "threadId": "th-1" })));
    assert_eq!(told(&thread), ["note Conversation compacted, down from 23.6k tokens.", "says On we go.", "note Conversation compacted."]);

    // A helper's count, and a count with nothing in it, are not the thread's.
    let other = json!({ "threadId": "th-other", "tokenUsage": { "total": { "inputTokens": 1 }, "last": { "totalTokens": 1 } } });
    play(&mut run, &mut thread, &says("thread/tokenUsage/updated", other));
    play(&mut run, &mut thread, &says("thread/tokenUsage/updated", json!({ "threadId": "th-1", "tokenUsage": {} })));
    assert_eq!(thread.tokens.as_ref().map(|count| count.input), Some(19924));

    // A Codex that will not shorten it ends the run, and the thread says why.
    let wire = Wire::default();
    let mut thread = a_thread();
    let mut run = carried_on(&wire, &mut thread, "/compact");
    let asked = wire.asked("thread/compact/start");
    let refused = json!({ "id": asked["id"], "error": { "code": -32600, "message": "nothing to compact" } });
    assert_eq!(play(&mut run, &mut thread, &refused), Some(Outcome::Failed("Codex could not shorten the conversation: nothing to compact".into())));
    assert!(run.closing);
}

#[test]
fn a_review_runs_in_a_turn_inside_the_one_codex_names_and_ends_under_that_ones_id() {
    let wire = Wire::default();
    let mut thread = a_thread();
    let mut run = carried_on(&wire, &mut thread, "/review");
    let asked = wire.asked("review/start");
    assert_eq!(asked["params"], json!({ "threadId": "th-1", "target": { "type": "uncommittedChanges" } }));

    // What Codex 0.171 sent on 2026-11-29, cut short. The request names one turn, the work
    // starts under another whose root is the first, and the end comes under the first.
    let answer = json!({ "id": asked["id"], "result": { "turn": { "id": "turn-outer", "rootTurnId": null, "status": "inProgress" }, "reviewThreadId": "th-1" } });
    assert_eq!(play(&mut run, &mut thread, &answer), None);
    assert_eq!(run.turn.as_deref(), Some("turn-outer"));
    let item = |turn: &str, item: Value| says("item/completed", json!({ "threadId": "th-1", "turnId": turn, "item": item }));
    play(&mut run, &mut thread, &item("turn-outer", json!({ "type": "enteredReviewMode", "id": "r-1", "review": "current changes" })));
    play(&mut run, &mut thread, &says("turn/started", json!({ "threadId": "th-1", "turn": { "id": "turn-inner", "rootTurnId": "turn-outer", "status": "inProgress" } })));
    assert_eq!(run.turn.as_deref(), Some("turn-outer"), "the turn Ruddy follows is the one that will end");
    play(&mut run, &mut thread, &item("turn-outer", json!({ "type": "userMessage", "id": "u-1", "clientId": null, "content": [] })));
    let ran = json!({ "type": "commandExecution", "id": "exec-1", "command": "/bin/zsh -lc 'git status --short'", "cwd": "/work/project", "status": "completed", "exitCode": 0,
        "commandActions": [{ "type": "unknown", "command": "git status --short" }] });
    play(&mut run, &mut thread, &item("turn-outer", ran));
    let found = "The new median function raises a TypeError.";
    play(&mut run, &mut thread, &item("turn-outer", json!({ "type": "exitedReviewMode", "id": "r-2", "review": found })));
    play(&mut run, &mut thread, &item("turn-outer", json!({ "type": "agentMessage", "id": "m-1", "text": found, "phase": "final_answer" })));
    let ended = says("turn/completed", json!({ "threadId": "th-1", "turn": { "id": "turn-outer", "rootTurnId": "turn-outer", "status": "completed" } }));
    assert_eq!(play(&mut run, &mut thread, &ended), Some(Outcome::Completed));
    let said = told(&thread);
    assert_eq!(said.len(), 2, "one step and the review, once: {said:#?}");
    assert!(said[0].starts_with("Bash Ok: ") && said[1] == format!("says {found}"), "{said:#?}");
    assert_eq!(thread.leaf.as_deref(), Some("turn-outer"));

    // Asked to look at something, it is told what; a turn of the ordinary kind still starts under its own id.
    let wire = Wire::default();
    let mut thread = a_thread();
    let mut run = carried_on(&wire, &mut thread, "/review only the retry logic");
    assert_eq!(wire.asked("review/start")["params"]["target"], json!({ "type": "custom", "instructions": "only the retry logic" }));
    run.turn = None;
    play(&mut run, &mut thread, &says("turn/started", json!({ "threadId": "th-1", "turn": { "id": "turn-9", "rootTurnId": "turn-9", "status": "inProgress" } })));
    assert_eq!(run.turn.as_deref(), Some("turn-9"));
}

#[test]
fn a_review_looks_at_what_is_not_committed_a_branch_a_commit_or_what_the_words_say() {
    let target = |text: &str| match own_command(text) {
        Some(Own::Review(about)) => review_target(about.as_deref(), |sha| (sha == "abc1234").then(|| "Fix the retry".to_string())),
        other => panic!("{text} is {other:?}"),
    };
    let custom = |words: &str| json!({ "type": "custom", "instructions": words });
    assert_eq!(target("/review"), json!({ "type": "uncommittedChanges" }));
    for text in ["/review branch main", "/review base main", "/review --base main", " /review   branch   main "] {
        assert_eq!(target(text), json!({ "type": "baseBranch", "branch": "main" }), "{text}");
    }
    assert_eq!(target("/review branch feature/new-box"), json!({ "type": "baseBranch", "branch": "feature/new-box" }));
    for text in ["/review commit abc1234", "/review --commit abc1234"] {
        assert_eq!(target(text), json!({ "type": "commit", "sha": "abc1234", "title": "Fix the retry" }), "{text}");
    }
    // A commit git cannot find is asked for all the same, without its first line.
    assert_eq!(target("/review commit 0123456789abcdef0123456789abcdef01234567")["title"], Value::Null);
    assert_eq!(target("/review commit HEAD~2"), json!({ "type": "commit", "sha": "HEAD~2", "title": null }));
    assert_eq!(target("/review --commit v1.2"), json!({ "type": "commit", "sha": "v1.2", "title": null }));

    // Words that only begin like one are the instruction they were before.
    for words in ["only the retry logic", "branch", "commit", "branch out the parser", "base it on the spec", "commit messages", "commit abc1234 and the one after", "--base", "--commit --all", "HEADER parsing"] {
        assert_eq!(target(&format!("/review {words}")), custom(words));
    }
}

#[test]
fn a_review_of_a_branch_or_a_commit_is_asked_for_as_one() {
    let asked_for = |text: &str| {
        let wire = Wire::default();
        carried_on(&wire, &mut a_thread(), text);
        wire.asked("review/start")["params"].clone()
    };
    assert_eq!(asked_for("/review branch main"), json!({ "threadId": "th-1", "target": { "type": "baseBranch", "branch": "main" } }));
    // The run's folder is not there, so git knows no first line, and the review starts anyway.
    assert_eq!(asked_for("/review commit abc1234"), json!({ "threadId": "th-1", "target": { "type": "commit", "sha": "abc1234", "title": null } }));
}

#[test]
fn a_commits_first_line_comes_from_git_and_a_flag_is_no_commit() {
    let root = std::env::temp_dir().join(format!("ruddy-subject-{}", new_id()));
    std::fs::create_dir_all(&root).unwrap();
    let dir = root.to_string_lossy().into_owned();
    let git = |args: &[&str]| crate::git::git(&dir, args).unwrap_or_else(|| panic!("git {args:?}"));
    git(&["init", "-q", "-b", "main"]);
    git(&["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false", "commit", "-q", "--allow-empty", "-m", "Fix the retry\n\nIt gave up too soon."]);
    let sha = git(&["rev-parse", "HEAD"]);
    assert_eq!(commit_subject(&dir, sha.trim()).as_deref(), Some("Fix the retry"));
    assert_eq!(commit_subject(&dir, &sha[..8]).as_deref(), Some("Fix the retry"));
    assert_eq!(commit_subject(&dir, "deadbeef"), None);
    assert_eq!(commit_subject(&dir, "--all"), None);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn codexs_mcp_servers_are_read_with_what_is_wrong_with_them() {
    // What Codex 0.179 answered `mcpServerStatus/list` with, cut short. Without an open thread
    // `runtimeStatus` is null.
    let server = |name: &str, more: Value| {
        let mut server = json!({ "name": name, "runtimeStatus": null, "tools": {}, "toolsError": null, "resources": [], "resourceTemplates": [], "authStatus": "unsupported" });
        server.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        server
    };
    let failed = "MCP startup failed: handshaking with MCP server failed";
    let listed = json!({ "nextCursor": null, "data": [
        server("node_repl", json!({ "tools": { "js": { "name": "js", "inputSchema": {} }, "js_reset": { "name": "js_reset", "inputSchema": {} } } })),
        server("telegram", json!({ "toolsError": failed })),
        server("figma", json!({ "authStatus": "notLoggedIn", "toolsError": "auth required" })),
        server("docs", json!({ "runtimeStatus": "connected", "authStatus": "oAuth" })),
        server("slow", json!({ "runtimeStatus": "starting" })),
        server("old", json!({ "runtimeStatus": "disabled" })),
        { "tools": {} },
    ] });
    let read = parse_mcp(&listed);
    let states: Vec<(&str, McpState, Option<usize>)> = read.iter().map(|server| (server.name.as_str(), server.state.clone(), server.tools)).collect();
    assert_eq!(states, [
        ("node_repl", McpState::On, Some(2)),
        ("telegram", McpState::Failed, Some(0)),
        ("figma", McpState::SignIn, Some(0)),
        ("docs", McpState::Connected, Some(0)),
        ("slow", McpState::Connecting, Some(0)),
        ("old", McpState::Off, Some(0)),
    ]);
    assert_eq!(read[1].why.as_deref(), Some(failed));
    assert!(parse_mcp(&json!({ "data": [] })).is_empty() && parse_mcp(&Value::Null).is_empty());
}

// Its stand-in is a shell script, or its paths are Unix paths.
#[cfg(unix)]
#[test]
fn a_command_of_codexs_own_sent_mid_turn_waits_and_is_asked_for_when_the_turn_ends() {
    let (app, root) = app_with_a_stand_in();
    // The stand-in's "wait" turn goes on until a follow-up reaches it, or Stop.
    let id = dispatch(&app, "p", "wait", Choice::New, on_codex(), Vec::new()).unwrap().thread_id;
    on_a_step(&app, &id);
    dispatch(&app, "p", "/compact", Choice::Resume { thread_id: id.clone() }, on_codex(), Vec::new()).unwrap();
    thread::sleep(Duration::from_millis(300));
    let waiting = current(&app, &id);
    assert_eq!(waiting.status, Status::Working, "the turn was not handed the command: {waiting:#?}");
    assert!(waiting.items.iter().any(|item| matches!(item, Item::User { text, follow_up: Some(FollowUp::Queued), .. } if text == "/compact")));
    // An ordinary follow-up ends the stand-in's turn. Then the command is asked for, and done.
    dispatch(&app, "p", "Carry on.", Choice::Resume { thread_id: id.clone() }, on_codex(), Vec::new()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    let thread = loop {
        let thread = current(&app, &id);
        let waiting = thread.items.iter().any(|item| matches!(item, Item::User { follow_up: Some(_), .. }));
        if !waiting && thread.status != Status::Working {
            break thread;
        }
        assert!(Instant::now() < deadline, "{thread:#?}");
        thread::sleep(Duration::from_millis(20));
    };
    gone(&id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    let said = told(&thread);
    assert!(said.last().unwrap().starts_with(&format!("note {COMPACTED}")), "{said:#?}");
    assert!(!said.iter().any(|line| line.contains("pineapple") && said.iter().position(|l| l == line) > said.iter().position(|l| l.starts_with("note "))), "{said:#?}");

    // Sent to an idle thread, it is the whole run: no turn of words is started for it.
    dispatch(&app, "p", "/compact", Choice::Resume { thread_id: id.clone() }, on_codex(), Vec::new()).unwrap();
    let again = settled(&app, &id);
    gone(&id);
    assert_eq!(again.status, Status::Idle, "{again:#?}");
    let said = told(&again);
    assert_eq!(said.iter().filter(|line| line.starts_with(&format!("note {COMPACTED}"))).count(), 2, "{said:#?}");
    assert!(said.last().unwrap().starts_with(&format!("note {COMPACTED}")), "{said:#?}");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_thread_renamed_in_ruddy_is_renamed_for_codex_too() {
    let (app, root) = app_with_a_stand_in();
    let id = dispatch(&app, "p", "Name a fruit.", Choice::New, on_codex(), Vec::new()).unwrap().thread_id;
    settled(&app, &id);
    gone(&id);
    assert_eq!(current(&app, &id).title, "Name a fruit.");
    // The stand-in answers a name with nothing, as Codex does; what is checked here is Ruddy's own title.
    crate::rename_thread(app.clone(), id.clone(), "  Fruit,\n named  ".into()).unwrap();
    assert_eq!(current(&app, &id).title, "Fruit, named");
    crate::rename_thread(app.clone(), id.clone(), "x".repeat(200)).unwrap();
    assert_eq!(current(&app, &id).title.chars().count(), 80);
    assert_eq!(crate::rename_thread(app.clone(), id.clone(), " \n ".into()).unwrap_err(), "Write the new title after /rename.");
    assert!(crate::rename_thread(app.clone(), "no-such-thread".into(), "A name".into()).is_err());
    // A thread no agent has opened yet has only Ruddy's title to change.
    let fresh = by_hand(&app, "claude", None);
    crate::rename_thread(app.clone(), fresh.clone(), "Plans".into()).unwrap();
    assert_eq!(current(&app, &fresh).title, "Plans");
    let _ = std::fs::remove_dir_all(root);
}

/// A run on Codex's server (`phone.rs`) that has said hello and opened thread `ct`, and asked for
/// its latest turns: the id that question went under.
fn a_served_run(wire: &Wire, thread: &mut Thread) -> (Run, u64) {
    let mut run = a_run(wire, Opening::Resume("ct".into()), RunOptions::default(), "m1");
    run.served = Some(phone::ws::Sender::nowhere());
    play(&mut run, thread, &json!({ "id": 1, "result": {} }));
    play(&mut run, thread, &json!({ "id": 2, "result": { "thread": { "id": "ct" }, "model": "gpt-6" } }));
    let asked = wire.last();
    assert_eq!(asked["method"], "thread/turns/list");
    assert_eq!(asked["params"]["threadId"], "ct");
    assert_eq!(asked["params"]["itemsView"], "full");
    (run, asked["id"].as_u64().unwrap())
}

fn said_by(thread: &Thread) -> Vec<(String, Option<String>, Option<String>)> {
    thread
        .items
        .iter()
        .filter_map(|item| match item {
            Item::User { text, by, device, .. } => Some((text.clone(), by.clone(), device.clone())),
            _ => None,
        })
        .collect()
}

#[test]
fn a_run_on_codexs_server_brings_in_the_phones_turns_before_it_starts_its_own() {
    let wire = Wire::default();
    let mut thread = a_thread();
    thread.status = Status::Working;
    thread.last_active_at = 1_000_000;
    thread.items.push(Item::User {
        id: "r1".into(),
        at: 0,
        text: "Ruddy's".into(),
        attachments: Vec::new(),
        follow_up: None,
        steered: false,
        after: None,
        turn_id: None,
        lead: None,
        by: None,
        device: None,
        about: Vec::new(),
        team_note: Vec::new(), team_shown: Vec::new(),
    });
    let (mut run, asked) = a_served_run(&wire, &mut thread);
    // Newest first: the phone's turn, one of Ruddy's (its message carries Ruddy's id), and one
    // from the phone before Ruddy last had the thread.
    let text = |text: &str| json!([{ "type": "text", "text": text, "text_elements": [] }]);
    let turns = json!({ "id": asked, "result": { "data": [
        { "id": "t3", "status": "completed", "startedAt": 2000, "items": [
            { "type": "userMessage", "id": "u3", "clientId": "406C3682", "content": text("Run ls in this folder") },
            { "type": "commandExecution", "id": "c3", "command": "/bin/zsh -lc ls", "cwd": "/work/project", "status": "completed", "exitCode": 0,
              "commandActions": [{ "type": "listFiles", "command": "ls", "path": null }] },
            { "type": "agentMessage", "id": "a3", "text": "Two files." },
        ] },
        { "id": "t2", "status": "completed", "startedAt": 1500, "items": [
            { "type": "userMessage", "id": "u2", "clientId": "r1", "content": text("Ruddy's") },
            { "type": "agentMessage", "id": "a2", "text": "Said in Ruddy" },
        ] },
        { "id": "t1", "status": "completed", "startedAt": 10, "items": [
            { "type": "userMessage", "id": "u1", "clientId": "1111", "content": text("long ago") },
        ] },
    ] } });
    play(&mut run, &mut thread, &turns);
    let told = told(&thread);
    assert_eq!(told[1..], ["note While Ruddy was away", "you u3", "Bash Ok: Ran ls", "says Two files."], "{told:#?}");
    assert_eq!(said_by(&thread)[1], ("Run ls in this folder".to_string(), Some("phone".into()), Some("your phone".into())));
    assert_eq!(thread.phone.as_ref().unwrap().turns, ["t3"]);
    // Then the run's own turn starts, as it would have.
    assert_eq!(wire.last()["method"], "turn/start");
    assert_eq!(wire.last()["params"]["clientUserMessageId"], "m1");

    // Brought in again, nothing comes twice.
    let mut again = Run::new(None, Box::new(Wire::default()), "/work/project", Settings::from(&RunOptions::default(), None).unwrap(), Opening::Resume("ct".into()), turn("m2", "…"), RunOptions::default());
    again.served = Some(phone::ws::Sender::nowhere());
    for effect in again.caught_up(&turns["result"]) {
        if let Effect::Change { apply, .. } = effect {
            apply(&mut thread);
        }
    }
    assert_eq!(super::tests::told(&thread).len(), told.len());
}

#[test]
fn a_turn_the_phone_has_just_begun_is_followed_without_the_away_line() {
    let wire = Wire::default();
    let mut thread = a_thread();
    thread.last_active_at = 1_000;
    // Attached as the phone began a turn: nothing of Ruddy's own runs.
    let mut run = a_run(&wire, Opening::Resume("ct".into()), RunOptions::default(), "m1");
    run.served = Some(phone::ws::Sender::nowhere());
    run.first = None;
    run.watching = true;
    play(&mut run, &mut thread, &json!({ "id": 1, "result": {} }));
    play(&mut run, &mut thread, &json!({ "id": 2, "result": { "thread": { "id": "ct" }, "model": "gpt-6" } }));
    let asked = wire.last()["id"].as_u64().unwrap();
    let text = |text: &str| json!([{ "type": "text", "text": text, "text_elements": [] }]);
    play(&mut run, &mut thread, &json!({ "id": asked, "result": { "data": [
        { "id": "t9", "status": "inProgress", "startedAt": 5, "items": [
            { "type": "userMessage", "id": "u9", "clientId": "406C3682", "content": text("Check the links") },
        ] },
    ] } }));
    let told = told(&thread);
    assert!(!told.iter().any(|line| line.starts_with("note ")), "{told:#?}");
    assert_eq!(said_by(&thread), [("Check the links".to_string(), Some("phone".into()), Some("your phone".into()))]);
    assert_eq!(thread.status, Status::Working);
    assert_eq!(run.turn.as_deref(), Some("t9"));
    // Ruddy starts no turn of its own.
    assert_ne!(wire.last()["method"], "turn/start");
}

#[test]
fn the_phones_turn_shows_as_it_goes_and_an_ask_it_answered_says_so() {
    let wire = Wire::default();
    let mut thread = a_thread();
    let (mut run, asked) = a_served_run(&wire, &mut thread);
    play(&mut run, &mut thread, &json!({ "id": asked, "result": { "data": [] } }));
    // Ruddy's own turn, which ends: the run waits on the server.
    play(&mut run, &mut thread, &json!({ "method": "turn/started", "params": { "threadId": "ct", "turn": { "id": "t1" } } }));
    let ended = play(&mut run, &mut thread, &json!({ "method": "turn/completed", "params": { "threadId": "ct", "turn": { "id": "t1", "status": "completed" } } }));
    assert_eq!(ended, Some(Outcome::Completed));
    thread.status = Status::Idle;
    assert!(run.idle_on_server());

    // The phone starts a turn in the thread.
    play(&mut run, &mut thread, &json!({ "method": "turn/started", "params": { "threadId": "ct", "turn": { "id": "t2" } } }));
    let phone = json!({ "type": "userMessage", "id": "u2", "clientId": "406C3682",
        "content": [{ "type": "text", "text": "Create hello.txt", "text_elements": [] }] });
    play(&mut run, &mut thread, &json!({ "method": "item/started", "params": { "threadId": "ct", "item": phone } }));
    play(&mut run, &mut thread, &json!({ "method": "item/completed", "params": { "threadId": "ct", "item": phone } }));
    assert_eq!(said_by(&thread), [("Create hello.txt".to_string(), Some("phone".into()), Some("your phone".into()))]);
    assert_eq!(thread.status, Status::Working);
    assert_eq!(thread.phone.as_ref().unwrap().turns, ["t2"]);

    // Asked about a command, which the phone answers first.
    let ask = json!({ "id": 0, "method": "item/commandExecution/requestApproval", "params": {
        "kind": "command", "threadId": "ct", "turnId": "t2", "itemId": "exec-1", "command": "/bin/zsh -lc 'touch hello.txt'",
        "cwd": "/work/project", "availableDecisions": ["accept", "cancel"] } });
    play(&mut run, &mut thread, &ask);
    assert!(told(&thread).iter().any(|line| line.starts_with("asks Pending")), "{:#?}", told(&thread));
    play(&mut run, &mut thread, &json!({ "method": "serverRequest/resolved", "params": { "threadId": "ct", "requestId": 0 } }));
    assert!(told(&thread).iter().any(|line| line.starts_with("asks Elsewhere")), "{:#?}", told(&thread));

    // What the agent says comes once, however often Codex reports it.
    let reply = json!({ "method": "item/completed", "params": { "threadId": "ct", "item": { "type": "agentMessage", "id": "a2", "text": "Made it." } } });
    play(&mut run, &mut thread, &reply);
    play(&mut run, &mut thread, &reply);
    assert_eq!(told(&thread).iter().filter(|line| *line == "says Made it.").count(), 1);
    let ended = play(&mut run, &mut thread, &json!({ "method": "turn/completed", "params": { "threadId": "ct", "turn": { "id": "t2", "status": "completed" } } }));
    assert_eq!(ended, Some(Outcome::Completed));
}

#[test]
fn the_next_message_goes_on_the_servers_connection_with_the_settings_picked_since() {
    let wire = Wire::default();
    let mut thread = a_thread();
    let (mut run, asked) = a_served_run(&wire, &mut thread);
    play(&mut run, &mut thread, &json!({ "id": asked, "result": { "data": [] } }));
    play(&mut run, &mut thread, &json!({ "method": "turn/started", "params": { "threadId": "ct", "turn": { "id": "t1" } } }));
    // The first turn names no settings: the thread was opened with them.
    let first = wire.asked("turn/start");
    assert!(first["params"]["approvalPolicy"].is_null() && first["params"]["sandboxPolicy"].is_null());
    play(&mut run, &mut thread, &json!({ "method": "turn/completed", "params": { "threadId": "ct", "turn": { "id": "t1", "status": "completed" } } }));

    let full = RunOptions { mode: Some("full-access".into()), ..Default::default() };
    run.take_up(Settings::from(&full, None).unwrap(), full, None, None, turn("m2", "next"));
    let next = wire.last();
    assert_eq!(next["method"], "turn/start");
    assert_eq!(next["params"]["clientUserMessageId"], "m2");
    assert_eq!(next["params"]["sandboxPolicy"], json!({ "type": "dangerFullAccess" }));
    assert!(next["params"]["approvalPolicy"]["granular"].is_object());
    assert!(!run.idle_on_server());
}

#[test]
fn a_long_command_or_search_is_shown_whole() {
    let mkdir = "mkdir -p /private/tmp/claude-501/-Users-rika-Desktop-project-ruddy-app/29dda503-5e1a-4bd6-9f0c-0d2f3b6a1c77/scratchpad/readme-art";
    let item = json!({ "command": format!("/bin/zsh -lc '{mkdir}'"), "commandActions": [{ "type": "unknown", "command": mkdir }] });
    assert_eq!(command_step(&item, "/work"), ("Bash", format!("Ran {mkdir}")));
    let query = "readme-art /private/tmp/claude-501/-Users-rika-Desktop-project-ruddy-app/29dda503-5e1a-4bd6-9f0c-0d2f3b6a1c77";
    let search = json!({ "command": format!("rg {query}"), "commandActions": [{ "type": "search", "command": format!("rg {query}"), "query": query }] });
    assert_eq!(command_step(&search, "/work"), ("Grep", format!("Searched for {query}")));
}

#[test]
fn a_powershell_command_line_is_read_for_its_script() {
    let line = r#""C:\Program Files\PowerShell\7\pwsh.exe" -NoProfile -Command "& 'C:\Users\a b\ruddy-cli.exe' swarm x list""#;
    assert_eq!(unwrap_shell(line), r"& 'C:\Users\a b\ruddy-cli.exe' swarm x list");
    let older = r#""C:\Program Files\PowerShell\7\pwsh.exe" -NoProfile -Command "& 'C:\Users\a b\ruddy-cli.exe' team x list""#;
    assert_eq!(unwrap_shell(older), r"& 'C:\Users\a b\ruddy-cli.exe' team x list");
    assert_eq!(unwrap_shell("powershell.exe -NoLogo -ExecutionPolicy Bypass -c Get-ChildItem"), "Get-ChildItem");
    assert_eq!(unwrap_shell("pwsh.exe -File run.ps1"), "pwsh.exe -File run.ps1");
    assert_eq!(unwrap_shell("/bin/zsh -lc 'ls -la'"), "ls -la");
}

#[test]
fn what_codex_says_shows_as_it_is_written_and_its_whole_message_takes_its_place() {
    let wire = Wire::default();
    let mut run = a_run(&wire, Opening::New, RunOptions::default(), "m");
    let mut thread = a_thread();
    let texts = |thread: &Thread| -> Vec<(String, String)> {
        thread.items.iter().filter_map(|item| match item {
            Item::Text { id, text, .. } => Some((id.clone(), text.clone())),
            _ => None,
        }).collect()
    };
    let delta = |words: &str| json!({ "method": "item/agentMessage/delta", "params": { "threadId": "x", "turnId": "t", "itemId": "msg-1", "delta": words } });
    play(&mut run, &mut thread, &delta("Rivers carry "));
    let shown = texts(&thread);
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].1, "Rivers carry");
    // More words soon after wait for the next telling, or for the whole message.
    play(&mut run, &mut thread, &delta("water to the sea."));
    assert_eq!(texts(&thread)[0].1, "Rivers carry");
    let whole = json!({ "type": "agentMessage", "id": "msg-1", "text": "Rivers carry water to the sea." });
    play(&mut run, &mut thread, &json!({ "method": "item/completed", "params": { "threadId": "x", "turnId": "t", "item": whole } }));
    assert_eq!(texts(&thread), [(shown[0].0.clone(), "Rivers carry water to the sea.".to_string())]);
}

// ---- Questions asked in passing (request_user_input_async) ----

/// A message Codex sent with `request_user_input_async`, as codex-cli 0.180.0 has it.
fn passing(id: &str, text: &str, questions: Value) -> Value {
    json!({ "type": "agentMessage", "moderation": null, "id": id, "text": text, "phase": null, "memoryCitation": null, "delivery": "async", "questions": questions })
}

/// What each message in the thread says, and what it asks: each question with its options.
fn asks(thread: &Thread) -> Vec<(String, Option<Vec<(String, Vec<String>)>>)> {
    let asked = |ask: &Ask| ask.questions.iter().map(|q| (q.question.clone(), q.options.iter().map(|o| o.label.clone()).collect())).collect();
    thread
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Text { text, ask, .. } => Some((text.clone(), ask.as_ref().map(asked))),
            _ => None,
        })
        .collect()
}

fn question(title: &str, options: &[&str]) -> (String, Vec<String>) {
    (title.to_string(), options.iter().map(|option| option.to_string()).collect())
}

#[test]
fn a_question_in_passing_keeps_its_options_and_the_turn_goes_on() {
    let (wire, mut thread) = (Wire::default(), a_thread());
    let mut run = a_run(&wire, Opening::New, RunOptions::default(), "m");
    opened(&mut run, &wire, &mut thread);
    let sent = wire.lines().len();
    let words = "Which database?\n- Postgres\n- SQLite";
    let item = passing("q-1", words, json!([{ "title": " Which database? ", "options": ["Postgres", " SQLite ", " "] }]));
    play(&mut run, &mut thread, &says("item/started", json!({ "threadId": "th-1", "item": item })));
    assert_eq!(play(&mut run, &mut thread, &says("item/completed", json!({ "threadId": "th-1", "item": item }))), None);
    assert_eq!(asks(&thread), [(words.to_string(), Some(vec![question("Which database?", &["Postgres", "SQLite"])]))]);
    // Nothing waits on it, and Codex is sent no answer: the user's next message is that.
    assert_eq!(thread.status, Status::Working);
    assert!(run.pending.is_empty());
    assert_eq!(wire.lines().len(), sent);
}

#[test]
fn a_question_in_passing_without_options_is_answered_in_words() {
    let (wire, mut thread) = (Wire::default(), a_thread());
    let mut run = a_run(&wire, Opening::New, RunOptions::default(), "m");
    opened(&mut run, &wire, &mut thread);
    let questions = [
        json!([{ "title": "What is it called?", "options": null }]),
        json!([{ "title": "What is it called?", "options": [] }]),
        json!([{ "title": "What is it called?" }]),
    ];
    for (at, questions) in questions.into_iter().enumerate() {
        let item = passing(&format!("q-{at}"), "What is it called?", questions);
        play(&mut run, &mut thread, &says("item/completed", json!({ "threadId": "th-1", "item": item })));
    }
    let one = ("What is it called?".to_string(), Some(vec![question("What is it called?", &[])]));
    assert_eq!(asks(&thread), [one.clone(), one.clone(), one]);
}

#[test]
fn several_questions_in_passing_stay_one_message() {
    let (wire, mut thread) = (Wire::default(), a_thread());
    let mut run = a_run(&wire, Opening::New, RunOptions::default(), "m");
    opened(&mut run, &wire, &mut thread);
    let questions = json!([{ "title": "Which database?", "options": ["Postgres", "SQLite"] }, { "title": "What is it called?", "options": null }]);
    // Without words of its own, the message says what it asks.
    let item = passing("q-1", "", questions);
    play(&mut run, &mut thread, &says("item/completed", json!({ "threadId": "th-1", "item": item })));
    let asked = vec![question("Which database?", &["Postgres", "SQLite"]), question("What is it called?", &[])];
    assert_eq!(asks(&thread), [("Which database?\n- Postgres\n- SQLite\n\nWhat is it called?".to_string(), Some(asked))]);
}

#[test]
fn a_message_that_asks_nothing_readable_is_only_words() {
    let (wire, mut thread) = (Wire::default(), a_thread());
    let mut run = a_run(&wire, Opening::New, RunOptions::default(), "m");
    opened(&mut run, &wire, &mut thread);
    let mut other = passing("m-5", "Hi", json!([{ "title": "Which?", "options": null }]));
    other["delivery"] = json!("later");
    let items = [
        json!({ "type": "agentMessage", "id": "m-1", "text": "Hi" }),
        passing("m-2", "Hi", Value::Null),
        passing("m-3", "Hi", json!([])),
        // One question of two has no words: the message's own text has them both.
        passing("m-4", "Hi", json!([{ "title": "Which?", "options": ["A"] }, { "title": " ", "options": ["B"] }])),
        other,
    ];
    for item in &items {
        play(&mut run, &mut thread, &says("item/completed", json!({ "threadId": "th-1", "item": item })));
    }
    assert_eq!(asks(&thread), vec![("Hi".to_string(), None); items.len()]);
}

#[test]
fn a_question_in_passing_that_streamed_in_is_the_same_message_with_its_options() {
    let (wire, mut thread) = (Wire::default(), a_thread());
    let mut run = a_run(&wire, Opening::New, RunOptions::default(), "m");
    opened(&mut run, &wire, &mut thread);
    play(&mut run, &mut thread, &says("item/agentMessage/delta", json!({ "threadId": "th-1", "turnId": "t", "itemId": "q-1", "delta": "Which data" })));
    assert_eq!(asks(&thread), [("Which data".to_string(), None)]);
    let item = passing("q-1", "Which database?\n- Postgres", json!([{ "title": "Which database?", "options": ["Postgres"] }]));
    play(&mut run, &mut thread, &says("item/completed", json!({ "threadId": "th-1", "item": item })));
    assert_eq!(asks(&thread), [("Which database?\n- Postgres".to_string(), Some(vec![question("Which database?", &["Postgres"])]))]);
}

#[test]
fn questions_in_passing_come_in_with_the_turns_brought_in_and_only_once() {
    let (wire, mut thread) = (Wire::default(), a_thread());
    thread.last_active_at = 1_000_000;
    let (mut run, asked) = a_served_run(&wire, &mut thread);
    let message = |id: &str, text: &str| json!({ "type": "userMessage", "id": id, "clientId": "406C3682", "content": [{ "type": "text", "text": text, "text_elements": [] }] });
    let ask = |id: &str| passing(id, "Which database?\n- Postgres", json!([{ "title": "Which database?", "options": ["Postgres"] }]));
    // Newest first. The question of the earlier turn was answered in that turn, on the phone.
    play(&mut run, &mut thread, &json!({ "id": asked, "result": { "data": [
        { "id": "t2", "status": "completed", "startedAt": 3000, "items": [message("u3", "Go on"), ask("q-2")] },
        { "id": "t1", "status": "completed", "startedAt": 2000, "items": [message("u1", "Set it up"), ask("q-1"), message("u2", "Postgres")] },
    ] } }));
    let words = "Which database?\n- Postgres".to_string();
    let open = Some(vec![question("Which database?", &["Postgres"])]);
    assert_eq!(asks(&thread), [(words.clone(), None), (words.clone(), open.clone())]);
    // The same message, told live as well, is not a second one.
    play(&mut run, &mut thread, &says("item/completed", json!({ "threadId": "ct", "item": ask("q-2") })));
    assert_eq!(asks(&thread), [(words.clone(), None), (words, open)]);
}

// ---- What the agent reasons ----

/// The thoughts in the thread: words, how long, and whether the words were kept from Ruddy.
fn thoughts(thread: &Thread) -> Vec<(String, Option<u64>, bool)> {
    thread
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Thought { text, ms, redacted, .. } => Some((text.clone(), *ms, *redacted)),
            _ => None,
        })
        .collect()
}

fn reasoning(id: &str, summary: Value, content: Value, started: u64, completed: Option<u64>) -> Value {
    json!({ "threadId": "th-1", "turnId": "turn-1", "item": {
        "type": "reasoning", "id": id, "summary": summary, "content": content, "startedAtMs": started, "completedAtMs": completed,
    } })
}

#[test]
fn a_reasoning_summary_shows_as_it_comes_and_whole_with_codexs_time_once_over() {
    let (wire, mut thread) = (Wire::default(), a_thread());
    let mut run = a_run(&wire, Opening::New, RunOptions::default(), "m");
    opened(&mut run, &wire, &mut thread);
    let delta = |index: u64, delta: &str| says("item/reasoning/summaryTextDelta", json!({ "threadId": "th-1", "itemId": "rs_1", "summaryIndex": index, "delta": delta }));
    let part = |index: u64| says("item/reasoning/summaryPartAdded", json!({ "threadId": "th-1", "itemId": "rs_1", "summaryIndex": index }));

    // Begun, it has no words yet, and shows nothing.
    play(&mut run, &mut thread, &says("item/started", reasoning("rs_1", json!([]), json!([]), 10_000, None)));
    assert!(thoughts(&thread).is_empty());
    play(&mut run, &mut thread, &part(0));
    play(&mut run, &mut thread, &delta(0, "  "));
    assert!(thoughts(&thread).is_empty(), "blanks are not a thought");
    play(&mut run, &mut thread, &delta(0, "**Looking** at "));
    assert_eq!(thoughts(&thread).len(), 1);
    assert_eq!(thoughts(&thread)[0].0, "**Looking** at");
    // Words that come a moment later wait for the next telling, or the end.
    play(&mut run, &mut thread, &delta(0, "the files"));
    play(&mut run, &mut thread, &part(1));
    play(&mut run, &mut thread, &delta(1, "Then a plan"));
    play(&mut run, &mut thread, &says("item/completed", reasoning("rs_1", json!(["**Looking** at the files", { "text": "Then a plan" }, " "]), json!([]), 10_000, Some(13_250))));
    assert_eq!(thoughts(&thread), [("**Looking** at the files\n\nThen a plan".to_string(), Some(3250), false)]);
    assert!(run.reasoning.is_empty());

    // Then what it said stands below the thought.
    play(&mut run, &mut thread, &says("item/completed", json!({ "threadId": "th-1", "item": { "type": "agentMessage", "id": "a1", "text": "Done." } })));
    assert_eq!(told(&thread), ["thought **Looking** at the files\n\nThen a plan", "says Done."]);
}

#[test]
fn reasoning_without_a_summary_shows_its_own_words_or_what_streamed_of_them() {
    let (wire, mut thread) = (Wire::default(), a_thread());
    let mut run = a_run(&wire, Opening::New, RunOptions::default(), "m");
    opened(&mut run, &wire, &mut thread);
    play(&mut run, &mut thread, &says("item/started", reasoning("rs_2", json!([]), json!([]), 5_000, None)));
    play(&mut run, &mut thread, &says("item/reasoning/textDelta", json!({ "threadId": "th-1", "itemId": "rs_2", "contentIndex": 0, "delta": "raw reasoning" })));
    assert_eq!(told(&thread), ["thought raw reasoning"]);
    // The finished item carries none of it: what streamed stays, in the same item.
    play(&mut run, &mut thread, &says("item/completed", reasoning("rs_2", json!([]), json!([]), 5_000, Some(5_000))));
    assert_eq!(told(&thread), ["thought raw reasoning"]);
    assert!(!thoughts(&thread)[0].2);

    // One that comes whole, with its reasoning and no summary, shows the reasoning.
    play(&mut run, &mut thread, &says("item/completed", reasoning("rs_3", json!([]), json!(["first", "second"]), 6_000, Some(6_400))));
    assert_eq!(thoughts(&thread)[1], ("first\n\nsecond".to_string(), Some(400), false));
}

#[test]
fn reasoning_kept_from_ruddy_shows_only_when_it_took_a_second_or_more() {
    let (wire, mut thread) = (Wire::default(), a_thread());
    let mut run = a_run(&wire, Opening::New, RunOptions::default(), "m");
    opened(&mut run, &wire, &mut thread);
    // The empty stubs Codex 0.171 ends most turns with, as recorded: no time at all, or 2ms.
    for (id, completed) in [("rs_a", 1_795_771_857_020_u64), ("rs_b", 1_795_771_857_022)] {
        play(&mut run, &mut thread, &says("item/started", reasoning(id, json!([]), json!([]), 1_795_771_857_020, None)));
        play(&mut run, &mut thread, &says("item/completed", reasoning(id, json!([]), json!([]), 1_795_771_857_020, Some(completed))));
    }
    play(&mut run, &mut thread, &says("item/completed", reasoning("rs_c", json!([]), json!([]), 1_000, Some(1_999))));
    assert!(thoughts(&thread).is_empty(), "{:#?}", thread.items);
    // Real reasoning whose words are encrypted: it thought, for that long.
    play(&mut run, &mut thread, &says("item/started", reasoning("rs_d", json!([]), json!([]), 1_000, None)));
    play(&mut run, &mut thread, &says("item/completed", reasoning("rs_d", json!([]), json!([]), 1_000, Some(9_000))));
    assert_eq!(thoughts(&thread), [(String::new(), Some(8000), true)]);
    play(&mut run, &mut thread, &says("item/completed", reasoning("rs_e", json!([]), json!([]), 1_000, Some(2_000))));
    assert_eq!(thoughts(&thread).len(), 2, "a second exactly shows");

    // The recorded turns, stubs and all, show no thought.
    let (wire, mut thread) = (Wire::default(), a_thread());
    let options = RunOptions { model: Some("gpt-6-luna".into()), effort: Some("low".into()), ..Default::default() };
    let mut run = a_run(&wire, Opening::Resume(RECORDED_THREAD.into()), options, "msg-1");
    let lines = recorded("file-change-and-follow-up");
    assert!(lines.iter().any(|line| line["params"]["item"]["type"] == "reasoning"));
    for line in &lines {
        play(&mut run, &mut thread, line);
    }
    assert!(thoughts(&thread).is_empty(), "{:#?}", told(&thread));
}

#[test]
fn reasoning_in_turns_brought_in_from_codexs_server_follows_the_same_rule_and_comes_once() {
    let wire = Wire::default();
    let mut thread = a_thread();
    thread.last_active_at = 1_000_000;
    let (mut run, asked) = a_served_run(&wire, &mut thread);
    let text = json!([{ "type": "text", "text": "Look around", "text_elements": [] }]);
    let item = |id: &str, summary: Value, started: u64, completed: u64| {
        json!({ "type": "reasoning", "id": id, "summary": summary, "content": [], "startedAtMs": started, "completedAtMs": completed })
    };
    let turns = json!({ "id": asked, "result": { "data": [
        { "id": "t1", "status": "completed", "startedAt": 2000, "items": [
            { "type": "userMessage", "id": "u1", "clientId": "406C3682", "content": text },
            item("rs_1", json!(["Checked the folder"]), 1_000, 3_000),
            item("rs_2", json!([]), 4_000, 4_000),
            item("rs_3", json!([{ "text": " " }]), 5_000, 7_500),
            { "type": "agentMessage", "id": "a1", "text": "Two files." },
        ] },
    ] } });
    play(&mut run, &mut thread, &turns);
    let said = told(&thread);
    assert_eq!(said, ["note While Ruddy was away", "you u1", "thought Checked the folder", "thought ", "says Two files."], "{said:#?}");
    assert_eq!(thoughts(&thread), [("Checked the folder".to_string(), Some(2000), false), (String::new(), Some(2500), true)]);

    // Brought in again, nothing comes twice.
    let mut again = Run::new(None, Box::new(Wire::default()), "/work/project", Settings::from(&RunOptions::default(), None).unwrap(), Opening::Resume("ct".into()), turn("m2", "…"), RunOptions::default());
    again.served = Some(phone::ws::Sender::nowhere());
    // As if Ruddy had never seen the turn: only the items' own ids keep them from coming twice.
    thread.phone = None;
    thread.last_active_at = 1_000_000;
    for effect in again.caught_up(&turns["result"]) {
        if let Effect::Change { apply, .. } = effect {
            apply(&mut thread);
        }
    }
    assert_eq!(thoughts(&thread).len(), 2);
}

// ---- Undo ----

fn turn_ids(thread: &Thread) -> Vec<(String, Option<String>)> {
    thread.items.iter().filter_map(|item| if let Item::User { id, turn_id, .. } = item { Some((id.clone(), turn_id.clone())) } else { None }).collect()
}

fn asked_in(id: &str, turn: Option<&str>, after: Option<&str>) -> Item {
    serde_json::from_value(json!({ "kind": "user", "id": id, "at": 1, "text": format!("text {id}"), "turnId": turn, "after": after })).unwrap()
}

fn replied(id: &str) -> Item {
    Item::Text { id: id.into(), at: 1, text: id.into(), ask: None }
}

#[test]
fn a_message_keeps_the_id_of_the_turn_it_is_in() {
    let (wire, mut thread) = (Wire::default(), a_thread());
    thread.items.push(asked_in("msg-1", None, None));
    let mut run = carried_on(&wire, &mut thread, "one");
    let started = wire.asked("turn/start");
    let turn = |id: &str| json!({ "threadId": "th-1", "turn": { "id": id, "status": "inProgress" } });
    play(&mut run, &mut thread, &says("turn/started", turn("turn-7")));
    play(&mut run, &mut thread, &json!({ "id": started["id"], "result": { "turn": { "id": "turn-7" } } }));
    let mine: Vec<Option<String>> = turn_ids(&thread).into_iter().map(|(_, turn)| turn).collect();
    assert_eq!(mine.last(), Some(&Some("turn-7".to_string())), "{:?}", turn_ids(&thread));

    // Saved under a name of its own, and left out where there is none, as in threads from before.
    let saved = serde_json::to_value(asked_in("u", Some("turn-7"), None)).unwrap();
    assert_eq!(saved["turnId"], "turn-7");
    let old: Item = serde_json::from_value(json!({ "kind": "user", "id": "u", "at": 1, "text": "t" })).unwrap();
    assert!(matches!(&old, Item::User { turn_id: None, .. }));
    assert!(serde_json::to_value(&old).unwrap().get("turnId").is_none());
}

/// Codex starts a goal's turns itself. The goal's message keeps the first of them, where undoing it goes back to.
#[test]
fn a_goals_message_keeps_the_first_of_its_turns() {
    let (wire, mut thread) = (Wire::default(), a_thread());
    let mut run = a_run(&wire, Opening::Resume("th-1".into()), RunOptions::default(), "msg-1");
    thread.items.push(asked_in("msg-1", None, None));
    run.codex_thread = Some("th-1".into());
    run.first = None;
    run.goal_op(GoalOp::Set("x".into()), vec!["msg-1".into()]);
    let set = wire.asked("thread/goal/set");
    play(&mut run, &mut thread, &json!({ "id": set["id"], "result": { "goal": { "objective": "x", "status": "active" } } }));
    let turn = |id: &str, status: &str| json!({ "threadId": "th-1", "turn": { "id": id, "status": status } });
    for id in ["turn-1", "turn-2"] {
        play(&mut run, &mut thread, &says("turn/started", turn(id, "inProgress")));
        play(&mut run, &mut thread, &says("turn/completed", turn(id, "completed")));
    }
    assert_eq!(turn_ids(&thread), [("msg-1".to_string(), Some("turn-1".to_string()))]);
}

#[test]
fn the_last_turn_is_cut_at_its_first_message_and_keeps_what_was_not_sent() {
    let mut thread = a_thread();
    let mut joined = asked_in("c", Some("t2"), Some("t1"));
    let mut waits = asked_in("d", None, None);
    if let (Item::User { steered, .. }, Item::User { follow_up, .. }) = (&mut joined, &mut waits) {
        *steered = true;
        *follow_up = Some(FollowUp::NotSent);
    }
    thread.items = vec![asked_in("a", Some("t1"), None), replied("r1"), asked_in("b", Some("t2"), Some("t1")), replied("r2"), joined, replied("r3"), waits];
    thread.leaf = Some("t2".into());
    let start = thread.last_turn().unwrap();
    assert_eq!(start, 2);
    let known = turn_ids(&thread).into_iter().map(|(id, _)| id).collect();
    // One sent while Codex was asked is not part of what is undone.
    thread.items.push(asked_in("new", None, None));
    thread.undo_turn("b", &known);
    assert_eq!(turn_ids(&thread).into_iter().map(|(id, _)| id).collect::<Vec<_>>(), ["a", "d", "new"]);
    assert_eq!(thread.items.len(), 4);
    assert_eq!(thread.leaf.as_deref(), Some("t1"));

    // From before turns were noted: messages with the same place before them are one turn. Two
    // that began a thread, with none, are not known to be.
    thread.items = vec![asked_in("a", None, None), asked_in("b", None, Some("t1")), asked_in("c", None, Some("t1"))];
    assert_eq!(thread.last_turn(), Some(1));
    thread.items.clear();
    assert_eq!(thread.last_turn(), None);
}

/// A Codex that has the turns in `turns` (newest first, one id a line, the message's id after a
/// space), and writes down what it is asked. As the real one (0.179), it takes a turn back only
/// in a thread that is open.
#[cfg(unix)]
fn app_with_an_undoing_stand_in(turns: &str) -> (AppHandle<MockRuntime>, PathBuf) {
    let (app, root) = app_with_a_stand_in();
    std::fs::write(root.join("turns"), turns).unwrap();
    std::fs::write(root.join("codex-stand-in.sh"), r#"#!/bin/sh
here=$(dirname "$0")
opened=
say() { printf '%s\n' "$1"; }
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\),.*/\1/p')
  [ -n "$id" ] && printf '%s\n' "$line" >> "$here/asked"
  case "$line" in
    *'"thread/resume"'*) opened=yes; say "{\"id\":$id,\"result\":{}}" ;;
    *'"thread/turns/list"'*)
      data=$(while read -r turn client; do printf '{"id":"%s","items":[{"type":"userMessage","clientId":"%s"}]},' "$turn" "$client"; done < "$here/turns")
      say "{\"id\":$id,\"result\":{\"data\":[${data%,}]}}" ;;
    *'"thread/revert"'*)
      turn=$(printf '%s' "$line" | sed -n 's/.*"beforeTurnId":"\([^"]*\)".*/\1/p')
      if [ -z "$opened" ]; then say "{\"id\":$id,\"error\":{\"message\":\"thread not found: x\"}}"
      elif grep -q "^$turn " "$here/turns"; then say "{\"id\":$id,\"result\":{\"thread\":{}}}"
      else say "{\"id\":$id,\"error\":{\"message\":\"turn not found: $turn\"}}"; fi ;;
    *) [ -n "$id" ] && say "{\"id\":$id,\"result\":{}}" ;;
  esac
done
"#).unwrap();
    (app, root)
}

#[cfg(unix)]
fn asked_of(root: &Path, method: &str) -> Vec<Value> {
    std::fs::read_to_string(root.join("asked"))
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|asked| asked["method"] == method)
        .map(|asked| asked["params"].clone())
        .collect()
}

#[cfg(unix)]
fn with_items(app: &AppHandle<MockRuntime>, items: Vec<Item>) -> String {
    let id = by_hand(app, "codex", Some("th-1"));
    crate::update_thread(app, &id, false, |thread| {
        thread.items = items;
        thread.leaf = Some("t2".into());
        thread.tokens = Some(crate::model::Tokens { context: 900, input: 5, window: Some(1000), ..Default::default() });
    });
    id
}

#[cfg(unix)]
#[test]
fn undo_takes_back_the_turn_the_message_was_in() {
    let (app, root) = app_with_an_undoing_stand_in("t2 b\nt1 a\n");
    let id = with_items(&app, vec![asked_in("a", Some("t1"), None), replied("r1"), asked_in("b", Some("t2"), Some("t1")), replied("r2")]);
    crate::thread_do(app.clone(), id.clone(), "undo".into(), None).unwrap();
    assert_eq!(asked_of(&root, "thread/revert"), [json!({ "threadId": "th-1", "beforeTurnId": "t2" })]);
    assert!(asked_of(&root, "thread/turns/list").is_empty(), "the saved id is enough");
    let thread = current(&app, &id);
    assert!(matches!(&thread.items[..], [Item::User { id: a, .. }, Item::Text { id: r1, .. }, Item::Notice { text, .. }] if a == "a" && r1 == "r1" && text == UNDID), "{:#?}", thread.items);
    // No count is left: one of nothing in a known window would read as a conversation just compacted.
    assert_eq!((thread.leaf.as_deref(), thread.tokens), (Some("t1"), None));

    // The first turn too, and the line about the last undo with it. Nothing is left to count, and nothing more to undo.
    undo(&app, &id).unwrap();
    let thread = current(&app, &id);
    assert_eq!((thread.items.len(), thread.leaf, thread.tokens, thread.session_id.as_deref()), (1, None, None, Some("th-1")));
    assert_eq!(undo(&app, &id), Err("There is no turn to undo.".into()));
    let _ = std::fs::remove_dir_all(root);
}

#[cfg(unix)]
#[test]
fn undo_asks_codex_for_the_turn_of_an_older_thread() {
    let (app, root) = app_with_an_undoing_stand_in("t2 b\nt1 a\n");
    let items = || vec![asked_in("a", None, None), replied("r1"), asked_in("b", None, Some("t1")), replied("r2")];
    let id = with_items(&app, items());
    undo(&app, &id).unwrap();
    assert_eq!(asked_of(&root, "thread/turns/list").len(), 1);
    assert_eq!(asked_of(&root, "thread/revert"), [json!({ "threadId": "th-1", "beforeTurnId": "t2" })]);
    assert_eq!(turn_ids(&current(&app, &id)).len(), 1);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_turn_is_found_by_its_message_then_by_the_turn_before_it() {
    let mut thread = a_thread();
    thread.items = vec![asked_in("a", None, None), asked_in("b", None, Some("t1"))];
    let listed = |turns: &[(&str, &str)]| json!({ "data": turns.iter().map(|(id, client)| json!({ "id": id, "items": [{ "type": "userMessage", "clientId": client }] })).collect::<Vec<_>>() });
    let found = |turns: &[(&str, &str)], guess| turn_in(&listed(turns), &thread, 1, guess);
    assert_eq!(found(&[("t3", ""), ("t2", "b"), ("t1", "a")], true), Ok(Some("t2".into())));
    // A goal's turns carry no message: the one after the turn before it is its first.
    assert_eq!(found(&[("t3", ""), ("t2", ""), ("t1", "a")], true), Ok(Some("t2".into())));
    // Codex never had it: there is nothing to take back there.
    assert_eq!(found(&[("t1", "a")], true), Ok(None));
    assert_eq!(found(&[("t9", ""), ("t8", "")], true), Ok(Some("t9".into())));
    assert!(found(&[("t9", ""), ("t8", "")], false).is_err());
    assert_eq!(found(&[], true), Ok(None));
}

#[cfg(unix)]
#[test]
fn undo_is_refused_at_work_on_other_agents_and_when_codex_does_not_do_it() {
    let (app, root) = app_with_an_undoing_stand_in("t1 a\n");
    let id = with_items(&app, vec![asked_in("a", Some("t1"), None), replied("r1")]);
    for status in [Status::Working, Status::Waiting] {
        crate::update_thread(&app, &id, false, |thread| thread.status = status);
        assert_eq!(undo(&app, &id), Err("The agent is at work in this thread. Stop it first, then undo.".into()));
    }
    assert!(!root.join("asked").exists(), "Codex is not asked");
    let claude = by_hand(&app, "claude", Some("s"));
    assert_eq!(crate::thread_do(app.clone(), claude, "undo".into(), None), Err("Only a Codex thread can undo its last turn.".into()));

    // Not the turn Ruddy knows: nothing is guessed at, and the thread stays whole.
    crate::update_thread(&app, &id, false, |thread| {
        thread.status = Status::Idle;
        thread.items = vec![asked_in("z", Some("t7"), Some("t6")), replied("r")];
    });
    assert!(undo(&app, &id).unwrap_err().contains("nothing was undone"));
    assert_eq!(current(&app, &id).items.len(), 2);
    let _ = std::fs::remove_dir_all(root);
}

/// Undoing the turn a goal was set in lets the goal go. One set before it stays, and is held
/// before the thread is opened, or Codex would carry it on.
#[cfg(unix)]
#[test]
fn undo_lets_go_of_a_goal_set_in_the_turn_and_keeps_an_earlier_one() {
    let (app, root) = app_with_an_undoing_stand_in("t2 b\nt1 a\n");
    let mut sets = asked_in("a", Some("t1"), None);
    if let Item::User { text, .. } = &mut sets {
        *text = "/goal ship it".into();
    }
    let id = with_items(&app, vec![sets, replied("r1"), asked_in("b", Some("t2"), Some("t1")), replied("r2")]);
    let goal = serde_json::from_value(json!({ "text": "ship it", "state": "paused", "since": 1 })).unwrap();
    crate::update_thread(&app, &id, false, |thread| thread.goal = Some(goal));
    undo(&app, &id).unwrap();
    assert!(current(&app, &id).goal.is_some());
    assert_eq!(asked_of(&root, "thread/goal/set")[0]["status"], "paused");
    assert!(asked_of(&root, "thread/goal/clear").is_empty());
    undo(&app, &id).unwrap();
    assert!(current(&app, &id).goal.is_none());
    assert_eq!(asked_of(&root, "thread/goal/clear").len(), 1);
    let _ = std::fs::remove_dir_all(root);
}
