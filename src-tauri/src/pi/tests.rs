//! Tests for the Pi runner.
//!
//! The first part needs no Pi: it replays what Pi 1.5.2 sent in real sessions
//! (`recorded-1.5.2.jsonl`, by scene, with the folders renamed and Pi's own long
//! instructions cut), and checks what Ruddy makes of it and what it writes back.
//!
//! The second part runs the Pi that is on this machine, so it only runs when asked:
//!
//!     cargo test -- --ignored real_pi
//!
//! It spends nothing and touches nothing of the user's: Pi gets a home of its own
//! and a model that is no model, a few lines of this file that answer on this machine.

use crate::sys::RealPath;
use super::*;
use crate::e2e::{current, last_reply, settled};
use crate::model::{FollowUp, Project};
use crate::store::Store;
use crate::{dispatch, Choice};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use tauri::test::MockRuntime;

const RECORDED_SESSION: &str = "11111111-2222-4333-8444-555555555555";
const FORKED_SESSION: &str = "01a22615-6a67-752b-becc-e4858e279a2d";

/// Keeps what a run writes to Pi.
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

    /// Everything written of one kind, oldest first.
    fn sent(&self, kind: &str) -> Vec<Value> {
        self.lines().into_iter().filter(|line| line["type"] == kind).collect()
    }

    /// The kinds of the last few lines written.
    fn last_kinds(&self, count: usize) -> Vec<String> {
        let lines = self.lines();
        lines[lines.len().saturating_sub(count)..].iter().map(|line| line["type"].as_str().unwrap_or_default().to_string()).collect()
    }
}

fn message(id: &str, text: &str) -> Message {
    Message { id: id.into(), text: text.into(), attachments: Vec::new() }
}

fn on(model: Option<&str>) -> RunOptions {
    RunOptions { agent: Some(ID.into()), model: model.map(str::to_string), ..Default::default() }
}

/// A run that has asked Pi what the session is set to.
fn a_run(wire: &Wire, opening: Opening, options: RunOptions) -> Run {
    let settings = Settings::from(&options, None).unwrap();
    let mut run = Run::new("/work/proj", settings, opening, vec![message("m1", "say hello")], options);
    run.begin(None, Box::new(wire.clone()));
    run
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

/// Everything Pi sent in one recorded scene.
fn recorded(scene: &str) -> Vec<Value> {
    let all = include_str!("recorded-1.5.2.jsonl").lines().map(|line| serde_json::from_str::<Value>(line).unwrap());
    let found: Vec<Value> = all.filter(|line| line["scene"] == scene).map(|line| line["msg"].clone()).collect();
    assert!(!found.is_empty(), "no scene called {scene}");
    found
}

thread_local! {
    /// The steps that returned pictures on this thread so far, each with how many.
    static SHOWN: std::cell::RefCell<Vec<(String, usize)>> = const { std::cell::RefCell::new(Vec::new()) };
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
    /// What the steps on this thread did, kept for when each is opened, with the marks on its line.
    static DETAILS: std::cell::RefCell<Vec<(String, details::Detail, Option<crate::model::Marks>)>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn kept_details() -> Vec<(String, details::Detail, Option<crate::model::Marks>)> {
    DETAILS.with(|all| all.take())
}

fn shown() -> Vec<(String, usize)> {
    SHOWN.with(|all| all.take())
}

fn apply(thread: &mut Thread, effect: Effect, ended: &mut Option<Outcome>) {
    match effect {
        Effect::Change { apply, .. } => apply(thread),
        Effect::Picture { step, images, .. } => SHOWN.with(|all| all.borrow_mut().push((step, images.len()))),
        Effect::Output { step, printed } => ran(thread, step, printed),
        Effect::Detail { step, detail, marks } => {
            if let Some(marks) = marks.clone() {
                crate::agy::set_marks(thread, &step, marks);
            }
            DETAILS.with(|all| all.borrow_mut().push((step, detail, marks)));
        }
        Effect::TurnEnded(outcome) => *ended = Some(outcome),
    }
}

fn apply_all(thread: &mut Thread, effects: Vec<Effect>) -> Option<Outcome> {
    let mut ended = None;
    for effect in effects {
        apply(thread, effect, &mut ended);
    }
    ended
}

/// Gives the run one line from Pi and does to the thread what the run says it means.
/// The recording's answers carry the ids of the script that made it: here each answers the
/// run's own question of that kind, the oldest still open. One the run never asked is passed over.
fn play(run: &mut Run, wire: &Wire, thread: &mut Thread, message: &Value) -> Option<Outcome> {
    let mut message = message.clone();
    if message["type"] == "response" {
        let open = wire.sent(message["command"].as_str().unwrap_or_default());
        let mine = open.iter().filter_map(|asked| asked["id"].as_str()).find(|id| run.asked.contains_key(*id))?;
        message["id"] = json!(mine);
    }
    apply_all(thread, run.on_message(&message))
}

/// Plays a scene, and returns how the turn ended if it did.
fn play_all(run: &mut Run, wire: &Wire, thread: &mut Thread, messages: &[Value]) -> Option<Outcome> {
    let mut ended = None;
    for message in messages {
        ended = play(run, wire, thread, message).or(ended);
    }
    ended
}

/// Plays a scene up to the first line of one kind, and returns the lines from there on.
fn play_until(run: &mut Run, wire: &Wire, thread: &mut Thread, messages: &[Value], kind: &str) -> Vec<Value> {
    let at = messages.iter().position(|message| message["type"] == kind).unwrap_or_else(|| panic!("the scene has no {kind}"));
    assert!(play_all(run, wire, thread, &messages[..at]).is_none());
    messages[at..].to_vec()
}

/// Answers the run's question about where the session's record stands.
fn the_record_ends_at(run: &mut Run, wire: &Wire, thread: &mut Thread, leaf: &str) -> Option<Outcome> {
    let answer = json!({ "type": "response", "command": "get_entries", "success": true, "data": { "entries": [], "leafId": leaf } });
    play(run, wire, thread, &answer)
}

/// A run on a new session that has been told what the session is set to, and has sent its first message.
fn an_open_run(wire: &Wire, thread: &mut Thread, options: RunOptions) -> Run {
    let mut run = a_run(wire, Opening::New("s-1".into()), options);
    assert!(play_all(&mut run, wire, thread, &recorded("open")).is_none());
    run
}

fn texts(thread: &Thread) -> Vec<&str> {
    thread
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Text { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

fn steps(thread: &Thread) -> Vec<String> {
    thread
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Tool { name, summary, state, .. } => Some(format!("{name}: {summary} [{state:?}]")),
            _ => None,
        })
        .collect()
}

fn approvals(thread: &Thread) -> Vec<(String, String, String, ApprovalState)> {
    thread
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Approval { id, title, detail, state, .. } => Some((id.clone(), title.clone(), detail.clone(), *state)),
            _ => None,
        })
        .collect()
}

fn notices(thread: &Thread) -> Vec<&str> {
    thread
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Notice { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

#[test]
fn a_turn_becomes_a_reply_and_ends_once_pi_says_where_its_record_stands() {
    let (wire, mut thread) = (Wire::default(), a_thread());
    let mut run = a_run(&wire, Opening::New("s-1".into()), on(None));
    assert_eq!(wire.lines().len(), 1);
    assert_eq!(wire.lines()[0]["type"], "get_state");

    // Pi says what the session is: Ruddy keeps its id and its model, and sends the message.
    assert!(play_all(&mut run, &wire, &mut thread, &recorded("open")).is_none());
    assert_eq!(thread.session_id.as_deref(), Some(RECORDED_SESSION));
    assert_eq!(thread.model.as_deref(), Some("standin/echo"));
    let prompts = wire.sent("prompt");
    assert_eq!(prompts.len(), 1);
    assert_eq!(prompts[0]["message"], "say hello");
    assert!(prompts[0].get("images").is_none());
    // No model or level was picked, so none was asked for.
    assert!(wire.sent("set_model").is_empty() && wire.sent("set_thinking_level").is_empty());

    // The reply comes a few words at a time, and is whole in the thread at the end.
    assert!(play_all(&mut run, &wire, &mut thread, &recorded("hello")).is_none(), "the turn waits for Pi's record");
    assert_eq!(texts(&thread), ["echo: hello there (2 messages)"]);
    assert!(!run.prompting);
    let asked = wire.sent("get_entries");
    assert_eq!(asked.len(), 1);
    assert!(asked[0].get("since").is_none(), "nothing is known of the record yet");
    assert_eq!(the_record_ends_at(&mut run, &wire, &mut thread, "leaf-1"), Some(Outcome::Completed));
    assert_eq!(thread.leaf.as_deref(), Some("leaf-1"));

    // The next turn runs in the same process, and its question names the place Ruddy knows.
    assert!(apply_all(&mut thread, run.prompt(&[message("m2", "run echo hi && false")])).is_none());
    assert!(play_all(&mut run, &wire, &mut thread, &recorded("bash-fails")).is_none());
    assert_eq!(steps(&thread), ["Bash: Ran echo hi && false [Error]"]);
    // What it printed shows as it runs, then comes again from the tool's own fields at its end,
    // with its code and how long it took. That is what stays.
    let [(_, running), (_, ran)] = &printed()[..] else { panic!("one command, shown as it ran and at its end") };
    assert_eq!((running.output.as_str(), running.code, running.ms), ("hi\n", None, None));
    assert_eq!((ran.output.as_str(), ran.code, ran.ms), ("hi\n", Some(1), Some(4)));
    let Some(Item::Tool { run: Some(command), .. }) = thread.items.iter().find(|item| matches!(item, Item::Tool { .. })) else { panic!("a command step") };
    assert_eq!((command.command.as_str(), command.code, command.bytes), ("echo hi && false", Some(1), 2));
    // Without those fields, the words say it.
    let words = super::printed(&json!({ "durationMs": 4 }), &["hi\n\n\nCommand exited with code 1"], ToolState::Error);
    assert_eq!((words.output.as_str(), words.code), ("hi", Some(1)));
    assert_eq!(texts(&thread).last().copied(), Some("done: hi\n\n\nCommand exited with code 1"));
    assert_eq!(wire.sent("get_entries")[1]["since"], "leaf-1");
    assert_eq!(the_record_ends_at(&mut run, &wire, &mut thread, "leaf-2"), Some(Outcome::Completed));
    assert_eq!(thread.leaf.as_deref(), Some("leaf-2"));
}

#[test]
fn a_place_pi_does_not_know_is_asked_for_again_without_it() {
    let (wire, mut thread) = (Wire::default(), a_thread());
    let mut run = an_open_run(&wire, &mut thread, on(None));
    run.leaf = Some("gone".into());
    assert!(play_all(&mut run, &wire, &mut thread, &recorded("hello")).is_none());
    assert_eq!(wire.sent("get_entries")[0]["since"], "gone");
    let refused = json!({ "type": "response", "command": "get_entries", "success": false, "error": "Entry not found: gone" });
    assert!(play(&mut run, &wire, &mut thread, &refused).is_none());
    let again = wire.sent("get_entries");
    assert_eq!(again.len(), 2);
    assert!(again[1].get("since").is_none());
    assert_eq!(the_record_ends_at(&mut run, &wire, &mut thread, "leaf-9"), Some(Outcome::Completed));
    assert_eq!(thread.leaf.as_deref(), Some("leaf-9"));
}

/// What the agent thought and said, in the thread's order.
fn thoughts_and_words(thread: &Thread) -> Vec<String> {
    thread
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Thought { text, redacted, .. } => Some(format!("thought{} {text}", if *redacted { " (kept)" } else { "" })),
            Item::Text { text, .. } => Some(format!("says {text}")),
            _ => None,
        })
        .collect()
}

/// A line of what the agent is writing.
fn writes(event: Value) -> Value {
    json!({ "type": "message_update", "assistantMessageEvent": event })
}

#[test]
fn what_the_agent_thinks_is_not_shown_as_what_it_says() {
    let (wire, mut thread) = (Wire::default(), a_thread());
    let mut run = an_open_run(&wire, &mut thread, on(None));
    play_all(&mut run, &wire, &mut thread, &recorded("thinks"));
    assert_eq!(texts(&thread), ["after thinking"]);
    // The thought stands above what came after it, once, and its signature is never kept.
    assert_eq!(thoughts_and_words(&thread), ["thought pondering it", "says after thinking"]);
    let kept = serde_json::to_string(&thread).unwrap();
    assert!(!kept.contains("thinkingSignature") && !kept.contains("reasoning_content"), "{kept}");
    assert!(run.thinking.is_empty() && run.thought.is_empty(), "nothing is carried into the next message");
}

#[test]
fn thinking_that_ends_after_the_words_began_stays_one_thought_above_them() {
    let (wire, mut thread) = (Wire::default(), a_thread());
    let mut run = an_open_run(&wire, &mut thread, on(None));
    let assistant = |content: Value| json!({ "role": "assistant", "content": content, "provider": "standin", "model": "echo", "stopReason": "stop" });
    let lines = [
        json!({ "type": "message_start", "message": assistant(json!([])) }),
        writes(json!({ "type": "thinking_start", "contentIndex": 0 })),
        writes(json!({ "type": "thinking_delta", "contentIndex": 0, "delta": "weigh " })),
        writes(json!({ "type": "thinking_delta", "contentIndex": 0, "delta": "it" })),
        writes(json!({ "type": "text_start", "contentIndex": 1 })),
        writes(json!({ "type": "text_delta", "contentIndex": 1, "delta": "the " })),
        writes(json!({ "type": "text_delta", "contentIndex": 1, "delta": "answer" })),
        // Pi says the thinking is over only now, with more words than streamed.
        writes(json!({ "type": "thinking_end", "contentIndex": 0, "content": "weigh it all" })),
        writes(json!({ "type": "text_end", "contentIndex": 1, "content": "the answer" })),
        json!({ "type": "message_end", "message": assistant(json!([
            { "type": "thinking", "thinking": "weigh it all, then answer", "thinkingSignature": "sig-secret" },
            { "type": "text", "text": "the answer" },
        ])) }),
    ];
    for line in &lines[..5] {
        play(&mut run, &wire, &mut thread, line);
    }
    // The words began: the thought so far is in the thread first.
    assert_eq!(thoughts_and_words(&thread), ["thought weigh it"]);
    for line in &lines[5..] {
        play(&mut run, &wire, &mut thread, line);
    }
    assert_eq!(thoughts_and_words(&thread), ["thought weigh it all, then answer", "says the answer"]);
    assert!(!serde_json::to_string(&thread).unwrap().contains("sig-secret"));

    // The next message thinks anew, in an item of its own.
    play(&mut run, &wire, &mut thread, &json!({ "type": "message_start", "message": assistant(json!([])) }));
    play(&mut run, &wire, &mut thread, &writes(json!({ "type": "thinking_start", "contentIndex": 0 })));
    play(&mut run, &wire, &mut thread, &writes(json!({ "type": "thinking_delta", "contentIndex": 0, "delta": "and again" })));
    // A step it goes on to stands below what it thought.
    play(&mut run, &wire, &mut thread, &json!({ "type": "tool_execution_start", "toolCallId": "call-1", "toolName": "bash", "args": { "command": "ls" } }));
    let said = thoughts_and_words(&thread);
    assert_eq!(said, ["thought weigh it all, then answer", "says the answer", "thought and again"]);
    let last_two: Vec<&str> = thread.items.iter().rev().take(2).map(|item| match item {
        Item::Tool { .. } => "step",
        Item::Thought { .. } => "thought",
        _ => "other",
    }).collect();
    assert_eq!(last_two, ["step", "thought"]);
    // Thinking whose only content is a signature is not shown.
    play(&mut run, &wire, &mut thread, &json!({ "type": "message_end", "message": assistant(json!([
        { "type": "thinking", "thinking": "and again" },
        { "type": "thinking", "thinking": "", "thinkingSignature": "only-a-signature" },
    ])) }));
    assert_eq!(thoughts_and_words(&thread).len(), 3);
}

#[test]
fn ask_first_puts_a_question_in_the_thread_and_sends_the_answer_back() {
    for (scene, answer, sent, state, step) in [
        ("ask-allow", Answer::Once, "allow", ApprovalState::Pending, "Bash: Ran echo gated [Ok]"),
        ("ask-deny", Answer::Deny, "deny", ApprovalState::Pending, "Write: Wrote note.txt [Error]"),
    ] {
        let (wire, mut thread) = (Wire::default(), a_thread());
        let mut run = an_open_run(&wire, &mut thread, on(None));
        let scene = recorded(scene);
        let rest = play_until(&mut run, &wire, &mut thread, &scene, "extension_ui_request");
        assert!(play(&mut run, &wire, &mut thread, &rest[0]).is_none());

        // The step is held, and the thread waits on the user.
        assert_eq!(thread.status, Status::Waiting);
        let asked = approvals(&thread);
        assert_eq!(asked.len(), 1, "{thread:#?}");
        let (id, title, detail, now) = asked[0].clone();
        assert_eq!(now, state);
        if sent == "allow" {
            assert_eq!((title.as_str(), detail.as_str()), ("Pi wants to run a command", "echo gated"));
        } else {
            assert_eq!((title.as_str(), detail.as_str()), ("Pi wants to write a file", "note.txt"));
        }
        let Some(Item::Approval { can_always, note, tool, .. }) = thread.items.iter().find(|item| matches!(item, Item::Approval { .. })) else { unreachable!() };
        assert!(!can_always, "there is no always for a step of Pi's own");
        assert!(note.as_deref().is_some_and(|note| note.contains("Ruddy asks for it")));
        assert_eq!(tool, if sent == "allow" { "Bash" } else { "Write" });

        // The answer goes back under the id Pi's extension asked under.
        assert!(!run.answer(&id, answer).unwrap());
        let answers = wire.sent("extension_ui_response");
        assert_eq!(answers.len(), 1);
        assert_eq!(answers[0]["id"], rest[0]["id"]);
        assert_eq!(answers[0]["value"], sent);
        assert!(run.answer(&id, answer).is_err(), "an answer is given once");

        play_all(&mut run, &wire, &mut thread, &rest[1..]);
        assert_eq!(steps(&thread), [step]);
    }
}

#[test]
fn a_question_from_another_extension_is_let_go_and_a_note_is_passed_over() {
    let (wire, mut thread) = (Wire::default(), a_thread());
    let mut run = an_open_run(&wire, &mut thread, on(None));
    let before = thread.items.len();
    // An extension of the user's own asks something Ruddy has no place for.
    for (id, method) in [("q1", "confirm"), ("q2", "select"), ("q3", "input"), ("q4", "editor")] {
        let asked = json!({ "type": "extension_ui_request", "id": id, "method": method, "title": "Clear session?", "options": ["Yes", "No"] });
        assert!(play(&mut run, &wire, &mut thread, &asked).is_none());
    }
    let answers = wire.sent("extension_ui_response");
    assert_eq!(answers.len(), 4);
    assert!(answers.iter().all(|answer| answer["cancelled"] == true));
    // What needs no answer gets none.
    for method in ["notify", "setStatus", "setWidget", "setTitle", "set_editor_text"] {
        let told = json!({ "type": "extension_ui_request", "id": "n", "method": method, "message": "hello" });
        assert!(play(&mut run, &wire, &mut thread, &told).is_none());
    }
    assert_eq!(wire.sent("extension_ui_response").len(), 4);
    assert_eq!(thread.items.len(), before);
    assert_eq!(thread.status, Status::Working);
}

#[test]
fn the_browser_asks_until_always_and_shows_its_pictures() {
    let (wire, mut thread) = (Wire::default(), a_thread());
    let mut run = an_open_run(&wire, &mut thread, on(None));
    let scene = recorded("browse");
    let rest = play_until(&mut run, &wire, &mut thread, &scene, "extension_ui_request");
    play(&mut run, &wire, &mut thread, &rest[0]);

    // Pi names the tool with `_` where the server's name has `-`. The thread keeps the server's own name.
    let Some(Item::Approval { id, title, detail, tool, can_always, note, .. }) = thread.items.iter().find(|item| matches!(item, Item::Approval { .. })).cloned() else {
        panic!("{thread:#?}")
    };
    assert_eq!(title, "Pi wants to open a page");
    assert_eq!(detail, "https://example.com");
    assert_eq!(tool, "mcp__ruddy-browser__browser_navigate");
    assert!(can_always && note.is_none());

    // "Always" is for the caller to keep, and holds for the rest of this run at once.
    assert!(run.answer(&id, Answer::Always).unwrap());
    play_all(&mut run, &wire, &mut thread, &rest[1..]);
    assert_eq!(steps(&thread), ["mcp__ruddy-browser__browser_navigate: Opened example.com [Ok]"]);
    let click = json!({ "tool": "mcp__ruddy_browser__browser_click", "id": "c9", "input": { "element": "Buy" } });
    let asked = json!({ "type": "extension_ui_request", "id": "later", "method": "select", "title": format!("{MARK}{click}"), "options": ["allow", "deny"] });
    play(&mut run, &wire, &mut thread, &asked);
    let answers = wire.sent("extension_ui_response");
    assert_eq!(answers.last().unwrap()["id"], "later");
    assert_eq!(answers.last().unwrap()["value"], "allow");
    assert_eq!(approvals(&thread).len(), 1, "nothing more was asked");

    // A screenshot comes back with its picture, which goes on the step.
    the_record_ends_at(&mut run, &wire, &mut thread, "leaf-1");
    apply_all(&mut thread, run.prompt(&[message("m2", "shot")]));
    shown();
    play_all(&mut run, &wire, &mut thread, &recorded("screenshot"));
    let all = steps(&thread);
    assert_eq!(all.last().map(String::as_str), Some("mcp__ruddy-browser__browser_take_screenshot: Took a screenshot example.com [Ok]"), "{all:?}");
    let pictured = shown();
    assert_eq!(pictured.len(), 1);
    assert_eq!(pictured[0].1, 1);
}

#[test]
fn a_message_sent_mid_turn_is_steered_in_and_read_when_pi_hands_it_over() {
    let (wire, mut thread) = (Wire::default(), a_thread());
    let mut run = a_run(&wire, Opening::New("s-1".into()), on(None));
    // Before the turn is with Pi there is nothing to steer.
    assert!(!run.steer(&message("f0", "too early")));
    play_all(&mut run, &wire, &mut thread, &recorded("open"));

    let scene = recorded("steer");
    let rest = play_until(&mut run, &wire, &mut thread, &scene, "queue_update");
    thread.items.push(Item::User { id: "f1".into(), at: 0, text: "steered words".into(), attachments: Vec::new(), follow_up: Some(FollowUp::Queued), steered: false, after: None , turn_id: None, lead: None, by: None, device: None, about: Vec::new(), team_note: Vec::new(), team_shown: Vec::new() });
    assert!(run.steer(&message("f1", "steered words")));
    let steered = wire.sent("steer");
    assert_eq!(steered.len(), 1);
    assert_eq!(steered[0]["message"], "steered words");

    // Pi hands it to the agent after the reply it was on. From there it is read.
    play_all(&mut run, &wire, &mut thread, &rest);
    assert_eq!(texts(&thread), ["starting… slow reply", "echo: steered words (4 messages)"]);
    let place = thread.items.iter().position(|item| matches!(item, Item::User { id, follow_up: None, .. } if id == "f1"));
    let first_reply = thread.items.iter().position(|item| matches!(item, Item::Text { text, .. } if text.starts_with("starting")));
    assert!(place > first_reply, "{thread:#?}");
    // Pi holds nothing more, so nothing is cleared.
    assert!(wire.sent("clear_queue").is_empty());
    assert_eq!(the_record_ends_at(&mut run, &wire, &mut thread, "leaf-1"), Some(Outcome::Completed));
    // Between turns a message waits for the next one.
    assert!(!run.steer(&message("f2", "too late")));
}

#[test]
fn a_message_pi_took_and_never_handed_over_is_taken_back_before_the_next_turn() {
    let (wire, mut thread) = (Wire::default(), a_thread());
    let mut run = an_open_run(&wire, &mut thread, on(None));
    let scene = recorded("hello");
    let rest = play_until(&mut run, &wire, &mut thread, &scene, "agent_settled");
    assert!(run.steer(&message("f1", "one more thing")));
    play_all(&mut run, &wire, &mut thread, &rest);
    // Ruddy sends it with the next turn, so Pi must not hand it over as well. How full the
    // context is is asked as the turn ends.
    assert_eq!(wire.last_kinds(3), ["clear_queue", "get_session_stats", "get_entries"]);
    assert!(run.unread.is_empty());

    // A message Pi would not take stays out of what it is expected to hand over.
    let (wire, mut thread) = (Wire::default(), a_thread());
    let mut run = an_open_run(&wire, &mut thread, on(None));
    let rest = play_until(&mut run, &wire, &mut thread, &recorded("hello"), "message_start");
    assert!(run.steer(&message("f1", "one more thing")));
    assert_eq!(run.unread.len(), 2);
    let refused = json!({ "type": "response", "command": "steer", "success": false, "error": "Not streaming" });
    play(&mut run, &wire, &mut thread, &refused);
    assert_eq!(run.unread.len(), 1);
    play_all(&mut run, &wire, &mut thread, &rest);
    assert!(wire.sent("clear_queue").is_empty());
}

/// What Pi 1.7.0 says when a compaction is over: `reason` is `threshold` or `overflow` when it
/// compacted by itself, `manual` when it was asked.
fn compaction_end(reason: &str, tokens_before: Option<u64>, aborted: bool, error: Option<&str>) -> Value {
    let result = tokens_before.map(|before| json!({ "summary": "PRIOR", "firstKeptEntryId": "e9", "tokensBefore": before, "estimatedTokensAfter": 1200 }));
    let mut event = json!({ "type": "compaction_end", "reason": reason, "result": result, "aborted": aborted, "willRetry": false });
    if let Some(error) = error {
        event["errorMessage"] = json!(error);
    }
    event
}

/// Answers the run's question about how full the context is.
fn the_count_is(run: &mut Run, wire: &Wire, thread: &mut Thread, used: Option<u64>, window: u64) -> Option<Outcome> {
    let data = json!({ "contextUsage": { "tokens": used, "contextWindow": window }, "tokens": { "input": 10, "output": 5, "cacheRead": 0, "cacheWrite": 0 } });
    play(run, wire, thread, &json!({ "type": "response", "command": "get_session_stats", "success": true, "data": data }))
}

#[test]
fn pi_compacting_by_itself_is_said_in_the_thread_and_the_count_waits_for_the_next_reply() {
    let (wire, mut thread) = (Wire::default(), a_thread());
    thread.tokens = Some(Tokens { context: 250_000, window: Some(272_000), compacts_at: Some(255_616), ..Default::default() });
    let mut run = an_open_run(&wire, &mut thread, on(None));
    let rest = play_until(&mut run, &wire, &mut thread, &recorded("hello"), "agent_settled");
    // Pi compacts after the reply, before the turn is settled.
    play(&mut run, &wire, &mut thread, &json!({ "type": "compaction_start", "reason": "threshold" }));
    play(&mut run, &wire, &mut thread, &compaction_end("threshold", Some(245_013), false, None));
    assert_eq!(notices(&thread), ["Conversation compacted, down from 245k tokens."]);
    assert_eq!(thread.tokens.as_ref().map(|count| count.context), Some(0));
    play_all(&mut run, &wire, &mut thread, &rest);
    // Pi does not know how full it is until the next reply, and says none.
    assert!(the_count_is(&mut run, &wire, &mut thread, None, 272_000).is_none());
    let count = thread.tokens.clone().unwrap();
    assert_eq!((count.context, count.window), (0, Some(272_000)));
    assert_eq!(the_record_ends_at(&mut run, &wire, &mut thread, "leaf-1"), Some(Outcome::Completed));

    // One that failed says why; one that was stopped says nothing.
    play(&mut run, &wire, &mut thread, &compaction_end("overflow", None, false, Some("Compaction failed: the model said no")));
    play(&mut run, &wire, &mut thread, &compaction_end("threshold", None, true, None));
    assert_eq!(notices(&thread), ["Conversation compacted, down from 245k tokens.", "Pi could not compact the conversation: the model said no"]);
}

#[test]
fn compact_asks_pi_with_the_words_after_it_and_ends_as_a_turn_does() {
    let (wire, mut thread) = (Wire::default(), a_thread());
    let mut run = an_open_run(&wire, &mut thread, on(None));
    play_all(&mut run, &wire, &mut thread, &recorded("hello"));
    assert_eq!(the_record_ends_at(&mut run, &wire, &mut thread, "leaf-1"), Some(Outcome::Completed));

    // What follows the command says what to keep. Nothing goes to the agent as a prompt.
    assert!(apply_all(&mut thread, run.prompt(&[message("m2", "/compact keep the file names")])).is_none());
    let asked = wire.sent("compact");
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0]["customInstructions"], "keep the file names");
    assert_eq!(wire.sent("prompt").len(), 1);
    // Nothing is handed over while Pi compacts: it waits for the next turn.
    assert!(!run.steer(&message("m3", "and then?")));
    play(&mut run, &wire, &mut thread, &json!({ "type": "compaction_start", "reason": "manual" }));
    play(&mut run, &wire, &mut thread, &compaction_end("manual", Some(3_180), false, None));
    let done = json!({ "type": "response", "command": "compact", "success": true, "data": { "summary": "PRIOR", "tokensBefore": 3_180 } });
    assert!(play(&mut run, &wire, &mut thread, &done).is_none());
    assert_eq!(wire.last_kinds(2), ["get_session_stats", "get_entries"]);
    assert_eq!(the_record_ends_at(&mut run, &wire, &mut thread, "leaf-2"), Some(Outcome::Completed));
    assert_eq!(notices(&thread), ["Conversation compacted, down from 3.2k tokens."]);

    // On its own it sends no words. Nothing new to shorten is said, and the turn ends well.
    assert!(apply_all(&mut thread, run.prompt(&[message("m4", " /compact ")])).is_none());
    assert!(wire.sent("compact")[1].get("customInstructions").is_none());
    play(&mut run, &wire, &mut thread, &compaction_end("manual", None, false, Some("Compaction failed: Already compacted")));
    let refused = json!({ "type": "response", "command": "compact", "success": false, "error": "Already compacted" });
    assert!(play(&mut run, &wire, &mut thread, &refused).is_none());
    assert_eq!(the_record_ends_at(&mut run, &wire, &mut thread, "leaf-2"), Some(Outcome::Completed));
    assert_eq!(notices(&thread), ["Conversation compacted, down from 3.2k tokens.", "Nothing new to shorten since the last compaction."]);

    // Stopped while Pi compacts: Pi's abort ends it, and the turn ends as stopped.
    assert!(apply_all(&mut thread, run.prompt(&[message("m5", "/compact")])).is_none());
    run.stopped = true;
    assert!(run.cancel());
    assert_eq!(wire.last_kinds(2), ["clear_queue", "abort"]);
    play(&mut run, &wire, &mut thread, &compaction_end("manual", None, true, None));
    let cancelled = json!({ "type": "response", "command": "compact", "success": false, "error": "Compaction cancelled" });
    assert!(play(&mut run, &wire, &mut thread, &cancelled).is_none());
    assert_eq!(the_record_ends_at(&mut run, &wire, &mut thread, "leaf-2"), Some(Outcome::Interrupted));
    assert!(!run.compacting);
    assert_eq!(notices(&thread).len(), 2);
}

#[test]
fn compact_mid_turn_waits_for_the_turn_and_other_words_are_a_prompt() {
    let (wire, mut thread) = (Wire::default(), a_thread());
    let mut run = an_open_run(&wire, &mut thread, on(None));
    let rest = play_until(&mut run, &wire, &mut thread, &recorded("hello"), "agent_settled");
    assert!(!run.steer(&message("f1", "/compact")), "it waits for the turn to end");
    assert!(run.steer(&message("f2", "/compactly, please")));
    assert_eq!(wire.sent("steer")[0]["message"], "/compactly, please");
    play_all(&mut run, &wire, &mut thread, &rest);
    assert_eq!(the_record_ends_at(&mut run, &wire, &mut thread, "leaf-1"), Some(Outcome::Completed));

    // Too little to compact is said.
    apply_all(&mut thread, run.prompt(&[message("m3", "/compact")]));
    let refused = json!({ "type": "response", "command": "compact", "success": false, "error": "Nothing to compact (session too small)" });
    assert!(play(&mut run, &wire, &mut thread, &refused).is_none());
    assert_eq!(the_record_ends_at(&mut run, &wire, &mut thread, "leaf-1"), Some(Outcome::Completed));
    assert_eq!(notices(&thread), ["There is nothing to shorten yet."]);
    // Anything else Pi says ends the run with its words.
    apply_all(&mut thread, run.prompt(&[message("m4", "/compact")]));
    let refused = json!({ "type": "response", "command": "compact", "success": false, "error": "Compaction cancelled" });
    assert_eq!(
        play(&mut run, &wire, &mut thread, &refused),
        Some(Outcome::Failed("Pi could not compact the conversation: Compaction cancelled".into()))
    );
}

#[test]
fn stop_answers_what_waits_takes_back_what_pi_holds_and_aborts() {
    // Mid-reply.
    let (wire, mut thread) = (Wire::default(), a_thread());
    let mut run = an_open_run(&wire, &mut thread, on(None));
    let scene = recorded("stop");
    let rest = play_until(&mut run, &wire, &mut thread, &scene, "queue_update");
    run.stopped = true;
    assert!(run.cancel());
    assert_eq!(wire.last_kinds(2), ["clear_queue", "abort"]);
    assert!(play_all(&mut run, &wire, &mut thread, &rest).is_none());
    assert_eq!(the_record_ends_at(&mut run, &wire, &mut thread, "leaf-1"), Some(Outcome::Interrupted));
    assert_eq!(texts(&thread), ["starting…"]);
    assert!(!run.cancel(), "there is no turn left to stop");

    // While a step waits on the user: the question is let go first, or the turn would never end.
    let (wire, mut thread) = (Wire::default(), a_thread());
    let mut run = an_open_run(&wire, &mut thread, on(None));
    let scene = recorded("stop-while-asked");
    let rest = play_until(&mut run, &wire, &mut thread, &scene, "extension_ui_request");
    play(&mut run, &wire, &mut thread, &rest[0]);
    assert_eq!(thread.status, Status::Waiting);
    run.stopped = true;
    assert!(run.cancel());
    assert_eq!(wire.last_kinds(3), ["extension_ui_response", "clear_queue", "abort"]);
    let let_go = wire.sent("extension_ui_response");
    assert_eq!(let_go[0]["id"], rest[0]["id"]);
    assert_eq!(let_go[0]["cancelled"], true);
    play_all(&mut run, &wire, &mut thread, &rest[1..]);
    assert_eq!(the_record_ends_at(&mut run, &wire, &mut thread, "leaf-1"), Some(Outcome::Interrupted));
}

#[test]
fn a_model_that_does_not_answer_ends_the_turn_with_its_words() {
    let (wire, mut thread) = (Wire::default(), a_thread());
    let mut run = an_open_run(&wire, &mut thread, on(None));
    play_all(&mut run, &wire, &mut thread, &recorded("fails"));
    let Some(Outcome::Failed(said)) = the_record_ends_at(&mut run, &wire, &mut thread, "leaf-1") else { panic!("the turn did not fail") };
    assert!(said.contains("the stand-in was told to fail"), "{said}");
    assert!(texts(&thread).is_empty());

    // Where the sign-in is the trouble, the thread says where to mend it.
    assert!(why("401: {\"error\":\"invalid x-api-key\"}").contains("Settings"));
    assert!(why("No API key for provider: anthropic").contains("Settings"));
    assert_eq!(why("  529 overloaded "), "529 overloaded");
}

#[test]
fn pi_refusing_the_prompt_ends_the_run() {
    let (wire, mut thread) = (Wire::default(), a_thread());
    let mut run = an_open_run(&wire, &mut thread, on(None));
    let refused = json!({ "type": "response", "command": "prompt", "success": false, "error": "No model selected" });
    assert_eq!(play(&mut run, &wire, &mut thread, &refused), Some(Outcome::Failed("No model selected".into())));
    assert!(run.closing && run.input.is_none());

    // A session with no model at all never gets a prompt.
    let (wire, mut thread) = (Wire::default(), a_thread());
    let mut run = a_run(&wire, Opening::New("s-1".into()), on(None));
    let bare = json!({ "type": "response", "command": "get_state", "success": true, "data": { "sessionId": "s-1", "thinkingLevel": "medium" } });
    let Some(Outcome::Failed(said)) = play(&mut run, &wire, &mut thread, &bare) else { panic!("it went on") };
    assert!(said.contains("Add a provider"), "{said}");
    assert!(wire.sent("prompt").is_empty());
}

#[test]
fn an_extension_that_takes_the_message_for_itself_ends_the_turn_at_once() {
    let (wire, mut thread) = (Wire::default(), a_thread());
    let mut run = an_open_run(&wire, &mut thread, on(None));
    let handled = json!({ "type": "response", "command": "prompt", "success": true, "data": { "disposition": "handled" } });
    assert!(play(&mut run, &wire, &mut thread, &handled).is_none());
    assert!(!run.prompting);
    assert_eq!(the_record_ends_at(&mut run, &wire, &mut thread, "leaf-1"), Some(Outcome::Completed));
}

#[test]
fn the_model_and_the_level_that_were_picked_are_set_before_the_message_goes() {
    let (wire, mut thread) = (Wire::default(), a_thread());
    let options = RunOptions { effort: Some("high".into()), ..on(Some("standin/plain")) };
    let mut run = an_open_run(&wire, &mut thread, options);
    // The session is on another model: that is changed first, and nothing else is sent meanwhile.
    let asked = wire.sent("set_model");
    assert_eq!(asked.len(), 1);
    assert_eq!((asked[0]["provider"].as_str(), asked[0]["modelId"].as_str()), (Some("standin"), Some("plain")));
    assert!(wire.sent("prompt").is_empty() && wire.sent("set_thinking_level").is_empty());

    play(&mut run, &wire, &mut thread, &recorded("set-model")[0]);
    assert_eq!(thread.model.as_deref(), Some("standin/plain"));
    assert!(!run.images, "this model reads no pictures");
    assert_eq!(wire.sent("set_thinking_level")[0]["level"], "high");
    assert!(wire.sent("prompt").is_empty());
    play(&mut run, &wire, &mut thread, &json!({ "type": "response", "command": "set_thinking_level", "success": true }));
    assert_eq!(wire.sent("prompt").len(), 1);

    // What the session is on already is not asked for again.
    let (wire, mut thread) = (Wire::default(), a_thread());
    let options = RunOptions { effort: Some("medium".into()), ..on(Some("standin/echo")) };
    an_open_run(&wire, &mut thread, options);
    assert!(wire.sent("set_model").is_empty() && wire.sent("set_thinking_level").is_empty());
    assert_eq!(wire.sent("prompt").len(), 1);

    // A model Pi no longer has ends the run, with where to look.
    let (wire, mut thread) = (Wire::default(), a_thread());
    let mut run = an_open_run(&wire, &mut thread, on(Some("standin/nope")));
    let Some(Outcome::Failed(said)) = play(&mut run, &wire, &mut thread, &recorded("set-model")[1]) else { panic!("it went on") };
    assert!(said.contains("Model not found: standin/nope") && said.contains("Settings"), "{said}");
}

#[test]
fn a_fork_has_pi_copy_the_parent_and_carries_the_copy_on() {
    let parent = "33333333-2222-4333-8444-555555555555";
    let fork_at = |at: Option<&str>| Opening::Fork { parent: parent.into(), at: at.map(str::to_string) };

    // Cut after the first turn: Pi cuts before a message of the user's, the first one after that place.
    let (wire, mut thread) = (Wire::default(), a_thread());
    let mut run = a_run(&wire, fork_at(Some("2a7f2c02")), on(None));
    play_all(&mut run, &wire, &mut thread, &recorded("open"));
    assert!(thread.session_id.is_none(), "the parent's session is not the thread's");
    assert_eq!(wire.last_kinds(1), ["get_entries"]);
    play_all(&mut run, &wire, &mut thread, &recorded("record"));
    assert_eq!(wire.sent("fork")[0]["entryId"], "e9311f3e");
    assert!(wire.sent("prompt").is_empty());
    // Pi makes the copy and moves to it. Ruddy asks what it is, and only then sends the message.
    play_all(&mut run, &wire, &mut thread, &recorded("fork"));
    assert_eq!(thread.session_id.as_deref(), Some(FORKED_SESSION));
    assert_eq!(wire.sent("get_state").len(), 2);
    assert_eq!(wire.sent("prompt").len(), 1);

    // Cut at the record's end, or not cut at all: the whole of it is copied.
    for at in [Some("e912d02f"), None] {
        let (wire, mut thread) = (Wire::default(), a_thread());
        let mut run = a_run(&wire, fork_at(at), on(None));
        play_all(&mut run, &wire, &mut thread, &recorded("open"));
        if at.is_some() {
            play_all(&mut run, &wire, &mut thread, &recorded("record"));
        }
        assert!(wire.sent("fork").is_empty());
        assert_eq!(wire.sent("clone").len(), 1);
        play_all(&mut run, &wire, &mut thread, &recorded("clone"));
        assert_eq!(thread.session_id.as_deref(), Some("01a22615-6a88-752b-becc-e487b2b8dd35"));
        assert_eq!(wire.sent("prompt").len(), 1);
    }

    // A place the record does not have, and a copy an extension held back, end the run.
    let (wire, mut thread) = (Wire::default(), a_thread());
    let mut run = a_run(&wire, fork_at(Some("nowhere")), on(None));
    play_all(&mut run, &wire, &mut thread, &recorded("open"));
    let Some(Outcome::Failed(said)) = play_all(&mut run, &wire, &mut thread, &recorded("record")) else { panic!("it went on") };
    assert!(said.contains("Fork the whole thread"), "{said}");
    let (wire, mut thread) = (Wire::default(), a_thread());
    let mut run = a_run(&wire, fork_at(None), on(None));
    play_all(&mut run, &wire, &mut thread, &recorded("open"));
    let held = json!({ "type": "response", "command": "clone", "success": true, "data": { "cancelled": true } });
    assert!(matches!(play(&mut run, &wire, &mut thread, &held), Some(Outcome::Failed(_))));
}

#[test]
fn the_first_message_after_a_place_is_looked_for_along_the_conversation_as_it_stands() {
    let record = recorded("record")[0]["data"].clone();
    assert_eq!(message_after(&record, "2a7f2c02"), Ok(Some("e9311f3e".to_string())));
    // A turn that was stopped is on the way too.
    assert_eq!(message_after(&record, "a1f521b5"), Ok(Some("47eaac8d".to_string())));
    assert_eq!(message_after(&record, "e912d02f"), Ok(None));
    assert!(message_after(&record, "nowhere").is_err());
    // Another branch of the same record is not the conversation.
    let branched = json!({ "leafId": "c", "entries": [
        { "id": "a", "parentId": null, "type": "message", "message": { "role": "assistant" } },
        { "id": "b", "parentId": "a", "type": "message", "message": { "role": "user" } },
        { "id": "x", "parentId": "a", "type": "thinking_level_change" },
        { "id": "c", "parentId": "x", "type": "message", "message": { "role": "user" } },
    ] });
    assert_eq!(message_after(&branched, "a"), Ok(Some("c".to_string())));
    assert!(message_after(&branched, "b").is_err());
}

#[test]
fn pictures_go_beside_the_words_and_a_model_without_eyes_says_so() {
    let file = |kind, name: &str, data: &str| Attachment { kind, name: name.into(), media_type: "image/png".into(), data: data.into(), detail: String::new(), thumb: None };
    let sent = [
        Message { id: "a".into(), text: "look".into(), attachments: vec![file(AttachmentKind::Image, "a.png", "AAAA"), file(AttachmentKind::Text, "n\"otes.txt", "line")] },
        Message { id: "b".into(), text: "and this".into(), attachments: Vec::new() },
    ];
    let (text, pictures) = prompt_of(&sent, true).unwrap();
    assert_eq!(text, "<attachment name=\"n'otes.txt\">\nline\n</attachment>\n\nlook\n\nand this");
    assert_eq!(pictures, [json!({ "type": "image", "data": "AAAA", "mimeType": "image/png" })]);
    assert!(prompt_of(&sent, false).unwrap_err().contains("cannot read pictures"));
    let pdf = [Message { id: "c".into(), text: String::new(), attachments: vec![file(AttachmentKind::Pdf, "paper.pdf", "JVBE")] }];
    assert!(prompt_of(&pdf, true).unwrap_err().contains("paper.pdf"));
    assert!(check(&pdf[0].attachments).is_err());

    // The run sends them with the prompt.
    let (wire, mut thread) = (Wire::default(), a_thread());
    let mut run = an_open_run(&wire, &mut thread, on(None));
    the_record_ends_at(&mut run, &wire, &mut thread, "x");
    run.prompting = false;
    apply_all(&mut thread, run.prompt(&sent));
    assert_eq!(wire.sent("prompt")[1]["images"][0]["data"], "AAAA");
}

#[test]
fn what_was_picked_is_checked_before_anything_starts() {
    let picked = |model: Option<&str>, effort: Option<&str>, mode: Option<&str>| RunOptions {
        model: model.map(str::to_string),
        effort: effort.map(str::to_string),
        mode: mode.map(str::to_string),
        ..Default::default()
    };
    let settings = Settings::from(&picked(Some("openrouter/anthropic/claude-sonnet-5:beta"), Some("xhigh"), Some("read")), None).unwrap();
    assert_eq!(settings.route, Route::of("openrouter", "anthropic/claude-sonnet-5:beta"));
    assert_eq!((settings.effort.as_deref(), settings.mode), (Some("xhigh"), "read"));
    // With nothing picked: the model the caller falls back on, and Ask first.
    let settings = Settings::from(&picked(None, None, None), Some("ollama/qwen2.5-coder:7b".into())).unwrap();
    assert_eq!(settings.route.map(|route| route.value()).as_deref(), Some("ollama/qwen2.5-coder:7b"));
    assert_eq!(settings.mode, USUAL_MODE);
    assert!(Settings::from(&picked(None, None, None), None).unwrap().route.is_none());
    for bad in [picked(Some("no-provider"), None, None), picked(None, Some("ultra"), None), picked(None, None, Some("bypassPermissions"))] {
        assert!(Settings::from(&bad, None).is_err(), "{bad:?}");
    }
    assert!(Settings::from(&RunOptions { speed: Some("fast".into()), ..Default::default() }, None).is_err());
}

#[test]
fn thinking_levels_are_read_as_pi_reads_them() {
    let levels = |model: Value| levels_of(&model);
    assert!(levels(json!({ "reasoning": false })).is_empty());
    assert_eq!(levels(json!({ "reasoning": true })), ["off", "minimal", "low", "medium", "high"]);
    // As Pi lists GPT-6 Astra: no off, and the two highest named.
    let astra = json!({ "reasoning": true, "thinkingLevelMap": { "off": null, "minimal": "low", "low": "low", "medium": "medium", "high": "high", "xhigh": "xhigh", "max": "max" } });
    assert_eq!(levels(astra), ["minimal", "low", "medium", "high", "xhigh", "max"]);
    let luna = json!({ "reasoning": true, "thinkingLevelMap": { "xhigh": "xhigh", "max": "max", "minimal": "low" } });
    assert_eq!(levels(luna).len(), 7);
}

#[test]
fn the_models_are_offered_by_provider_with_pis_own_first() {
    let models = json!({ "models": [
        { "id": "zeta", "name": "Zeta", "provider": "openrouter", "reasoning": false, "input": ["text"] },
        { "id": "echo", "name": "Echo", "provider": "standin", "reasoning": true, "input": ["text", "image"] },
        { "id": "anthropic/claude-x:beta", "provider": "openrouter", "reasoning": true },
        { "id": "plain", "name": "Plain", "provider": "standin" },
        { "id": "", "provider": "standin" },
    ] });
    let listing = read_listing(&models, &recorded("open")[0]["data"]);
    assert_eq!(listing.models.len(), 4, "a model without a name of its own is passed over");
    assert_eq!(listing.usual, Route::of("standin", "echo"));
    assert_eq!(listing.providers(), ["openrouter", "standin"]);

    let offered = offered(&listing);
    let rows: Vec<(&str, &str, Option<&str>)> = offered.models.iter().map(|m| (m.value.as_deref().unwrap(), m.name.as_str(), m.group.as_deref())).collect();
    assert_eq!(
        rows,
        [
            ("standin/echo", "Echo", Some("Standin")),
            ("standin/plain", "Plain", Some("Standin")),
            ("openrouter/zeta", "Zeta", Some("OpenRouter")),
            ("openrouter/anthropic/claude-x:beta", "anthropic/claude-x:beta", Some("OpenRouter")),
        ]
    );
    assert_eq!(offered.models[0].efforts, ["off", "minimal", "low", "medium", "high"]);
    assert!(offered.models[1].efforts.is_empty());
    // Default names the model and level Pi starts on, and where Pi keeps them.
    assert_eq!(listing.usual_level.as_deref(), Some("medium"));
    assert_eq!((offered.default_model.as_deref(), offered.default_effort.as_deref()), (Some("standin/echo"), Some("medium")));
    assert_eq!(offered.default_source.as_deref(), Some(SETTINGS_FROM));
    // A level the model does not take is not named; with no model of Pi's own, nothing is.
    let plain = Listing { usual: Route::of("standin", "plain"), ..listing.clone() };
    assert_eq!((super::offered(&plain).default_model.as_deref(), super::offered(&plain).default_effort), (Some("standin/plain"), None));
    let none = Listing { usual: None, ..listing.clone() };
    assert_eq!((super::offered(&none).default_model, super::offered(&none).default_source), (None, None));
    assert_eq!(offered.default_mode.as_deref(), Some("ask"));
    assert_eq!(offered.modes.iter().map(|mode| mode.value.as_str()).collect::<Vec<_>>(), ["read", "ask", "full"]);
    assert!(offered.modes[2].risky && !offered.modes[1].risky);
    // Pi's own Compact leads its commands, once.
    assert_eq!(offered.commands.iter().map(|command| command.typed.as_str()).collect::<Vec<_>>(), ["/compact"]);
    let mut own = listing.clone();
    own.commands = vec![agents::CommandOption::new("compact", "/compact".into(), "An extension's", "")];
    assert_eq!(super::offered(&own).commands.len(), 1);

    // What really came back when the recording was made reads the same way.
    let real = read_listing(&recorded("models")[0]["data"], &Value::Null);
    assert_eq!(real.models.iter().map(|model| model.route.value()).collect::<Vec<_>>(), ["standin/echo", "standin/plain"]);
    assert!(real.usual.is_none());
}

// Its stand-in is a shell script, or its paths are Unix paths.
#[cfg(unix)]
#[test]
fn steps_and_questions_are_worded_as_the_other_agents_are() {
    let said = |tool: &str, input: Value| {
        let step = step(tool, &input, "/work/proj", Some("example.com"));
        format!("{}: {}", step.name, step.summary)
    };
    assert_eq!(said("read", json!({ "path": "/work/proj/src/a.rs" })), "Read: Read src/a.rs");
    assert_eq!(said("write", json!({ "path": "notes.md", "content": "x" })), "Write: Wrote notes.md");
    assert_eq!(said("edit", json!({ "path": "/elsewhere/b.rs" })), "Edit: Edited /elsewhere/b.rs");
    assert_eq!(said("bash", json!({ "command": "cargo test\n# more" })), "Bash: Ran cargo test");
    assert_eq!(said("grep", json!({ "pattern": "TODO" })), "Grep: Searched for TODO");
    assert_eq!(said("find", json!({ "pattern": "*.rs" })), "Grep: Searched for *.rs");
    assert_eq!(said("ls", json!({})), "Grep: Listed the project folder");
    assert_eq!(said("ls", json!({ "path": "src" })), "Grep: Listed src");
    assert_eq!(said("tool_search", json!({ "query": "x" })), "ToolSearch: Looked up tools");
    assert_eq!(said("mcp__notes__add", json!({})), "mcp__notes__add: Used mcp__notes__add");
    assert_eq!(said(&known_as("mcp__ruddy_browser__browser_snapshot"), json!({})), "mcp__ruddy-browser__browser_snapshot: Read the page example.com");
    // A page the agent writes can be opened in the Page tab.
    assert!(step("write", &json!({ "path": "out/chart.html" }), "/work/proj", None).page.is_some());
    assert!(step("write", &json!({ "path": "out/chart.rs" }), "/work/proj", None).page.is_none());

    let asks = |tool: &str, input: Value| {
        let wanted = wanted(tool, &input, "/work/proj", None);
        (wanted.title, wanted.detail, wanted.tool)
    };
    assert_eq!(asks("bash", json!({ "command": " rm -rf build " })), ("Pi wants to run a command".into(), "rm -rf build".into(), "Bash".into()));
    assert_eq!(asks("edit", json!({ "path": "/work/proj/src/a.rs" })), ("Pi wants to change a file".into(), "src/a.rs".into(), "Edit".into()));
    assert_eq!(asks("write", json!({ "path": "/etc/hosts" })).0, "Pi wants to write a file outside this project");
    assert_eq!(asks("mcp__notes__add", json!({ "text": "hi" })), ("Pi wants to use mcp__notes__add".into(), "{\"text\":\"hi\"}".into(), "mcp__notes__add".into()));
    // Only the browser Ruddy gave is renamed.
    assert_eq!(known_as("mcp__my_browser__browser_click"), "mcp__my_browser__browser_click");
}

// ---- Runs of the real Pi, on a model that is no model ----

/// Project folders whose runs go to a Pi set up for a test, away from the user's own.
static RIGS: LazyLock<Mutex<HashMap<String, Launch>>> = LazyLock::new(Default::default);

pub(super) fn launch_for(cwd: &str) -> Option<Launch> {
    RIGS.lock().unwrap().get(cwd).cloned()
}

/// What the stand-in model does is chosen by a word in the prompt:
///
///   "WRITE <file>"       writes the file
///   "TOUCH <file>"       runs a command that makes the file
///   "SLOW"               replies a word at a time, for about three seconds
///   "RECALL"             says whether an earlier message had "REMEMBER" in it, and with
///                        "TOOLS" the tools Pi gave it
///   "PICTURE"            says whether Pi handed it a picture
///   "BROWSE <address>"   opens the address in the browser Ruddy gave the run, then takes a screenshot
///   "CHROME <address>"   opens the address in the user's own Chrome, then closes the tabs it opened
///   otherwise            replies "pineapple"
///
/// After a step's result it replies "Done.", as a model would carry on.
fn stand_in_model() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            thread::spawn(move || {
                let _ = answer_as_a_model(stream);
            });
        }
    });
    port
}

fn answer_as_a_model(stream: TcpStream) -> std::io::Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut stream = stream;
    let mut first = String::new();
    reader.read_line(&mut first)?;
    let mut length = 0;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 || line.trim_end().is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            if name.eq_ignore_ascii_case("content-length") {
                length = value.trim().parse().unwrap_or(0);
            }
        }
    }
    let mut body = vec![0u8; length];
    reader.read_exact(&mut body)?;
    let asked: Value = serde_json::from_slice(&body).unwrap_or_default();
    if !first.contains("/chat/completions") {
        return stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    }

    let said = |message: &Value| -> String {
        match message["content"].as_str() {
            Some(text) => text.to_string(),
            None => message["content"].as_array().into_iter().flatten().filter_map(|part| part["text"].as_str()).collect::<Vec<_>>().join(""),
        }
    };
    let none = Vec::new();
    let messages = asked["messages"].as_array().unwrap_or(&none);
    fn from<'a>(role: &'a str) -> impl Fn(&&Value) -> bool + 'a {
        move |message| message["role"] == role
    }
    // The turn under way starts after the model's last reply that was not a step.
    let replied = |message: &Value| message["role"] == "assistant" && message["tool_calls"].as_array().is_none_or(Vec::is_empty);
    let turn = messages.iter().rposition(replied).map_or(0, |at| at + 1);
    let pending: String = messages[turn..].iter().filter(from("user")).map(&said).collect::<Vec<_>>().join("\n");
    let earlier: String = messages[..turn].iter().filter(from("user")).map(&said).collect();
    // The steps the model has taken in this turn.
    let steps = messages[turn..].iter().filter(from("tool")).count();
    let tools: Vec<&str> = asked["tools"].as_array().into_iter().flatten().filter_map(|tool| tool["function"]["name"].as_str()).collect();
    let pictured = messages[turn..].iter().filter(from("user")).any(|message| {
        let parts = message["content"].as_array().into_iter().flatten();
        parts.filter(|part| part["type"] != "text").count() > 0
    });
    let after = |word: &str| pending.split_once(word).and_then(|(_, rest)| rest.split_whitespace().next()).map(str::to_string);
    let browser = |step: &str| tools.iter().find(|tool| tool.ends_with(&format!("__browser_{step}"))).map(|tool| tool.to_string());

    // Pi checks a step against what its tool says it needs, so the stand-in gives each thing
    // a tool requires the first value the tool allows for it, as a model reading the tool would.
    let needed = |tool: &str| -> Value {
        let offered = asked["tools"].as_array().into_iter().flatten().find(|offered| offered["function"]["name"] == tool);
        let takes = offered.map(|offered| offered["function"]["parameters"].clone()).unwrap_or_default();
        let mut arguments = serde_json::Map::new();
        for name in takes["required"].as_array().into_iter().flatten().filter_map(Value::as_str) {
            let about = &takes["properties"][name];
            let value = about["enum"].as_array().and_then(|allowed| allowed.first().cloned()).or_else(|| about.get("default").cloned());
            arguments.insert(name.to_string(), value.unwrap_or_else(|| json!("")));
        }
        Value::Object(arguments)
    };

    let call = if let Some(file) = after("WRITE ").filter(|_| steps == 0) {
        Some(("write".to_string(), json!({ "path": file, "content": "written by the stand-in\n" })))
    } else if let Some(file) = after("TOUCH ").filter(|_| steps == 0) {
        Some(("bash".to_string(), json!({ "command": format!("touch {file}") })))
    } else if let Some(address) = after("BROWSE ") {
        match steps {
            0 => browser("navigate").map(|tool| (tool, json!({ "url": address }))),
            1 => browser("take_screenshot").map(|tool| {
                let arguments = needed(&tool);
                (tool, arguments)
            }),
            _ => None,
        }
    } else if let Some(address) = after("CHROME ") {
        let results: Vec<String> = messages[turn..].iter().filter(from("tool")).map(&said).collect();
        crate::chrome::stand_in_step(&tools, &results, &address)
    } else {
        None
    };

    stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n")?;
    let model = asked["model"].clone();
    let mut send = |delta: Value, finish: Value| -> std::io::Result<()> {
        let chunk = json!({ "id": "chatcmpl-stand-in", "object": "chat.completion.chunk", "created": 1795900000, "model": model,
            "choices": [{ "index": 0, "delta": delta, "finish_reason": finish }] });
        stream.write_all(format!("data: {chunk}\n\n").as_bytes())?;
        stream.flush()
    };
    match call {
        Some((tool, arguments)) => {
            let begun = json!({ "index": 0, "id": format!("call_{}", new_id().replace('-', "")), "type": "function", "function": { "name": tool, "arguments": "" } });
            send(json!({ "role": "assistant", "content": null, "tool_calls": [begun] }), Value::Null)?;
            send(json!({ "tool_calls": [{ "index": 0, "function": { "arguments": arguments.to_string() } }] }), Value::Null)?;
            send(json!({}), json!("tool_calls"))?;
        }
        None => {
            send(json!({ "role": "assistant", "content": "" }), Value::Null)?;
            if steps > 0 {
                send(json!({ "content": "Done." }), Value::Null)?;
            } else if pending.contains("RECALL") {
                // With TOOLS, the tools it was given as well. A copy made mid-turn has the turn's
                // message unanswered before the question, so this comes first.
                let given = if pending.contains("TOOLS") { format!(" with {}", tools.join(",")) } else { String::new() };
                send(json!({ "content": format!("recalled {}{given}", if earlier.contains("REMEMBER") { "yes" } else { "no" }) }), Value::Null)?;
            } else if pending.contains("SLOW") {
                for word in 1..=12 {
                    send(json!({ "content": format!("word{word} ") }), Value::Null)?;
                    thread::sleep(Duration::from_millis(250));
                }
            } else if pending.contains("PICTURE") {
                send(json!({ "content": if pictured { "saw a picture" } else { "saw none" } }), Value::Null)?;
            } else {
                send(json!({ "content": "pineapple" }), Value::Null)?;
            }
            send(json!({}), json!("stop"))?;
        }
    }
    // A request that carries LOREM counts as long as it is, about four letters to a token, so
    // Pi has something to compact.
    let read = if String::from_utf8_lossy(&body).contains("LOREM-") { body.len() as u64 / 4 } else { 11 };
    let usage = json!({ "id": "chatcmpl-stand-in", "object": "chat.completion.chunk", "created": 1795900000, "model": model, "choices": [],
        "usage": { "prompt_tokens": read, "completion_tokens": 7, "total_tokens": read + 7 } });
    stream.write_all(format!("data: {usage}\n\ndata: [DONE]\n\n").as_bytes())
}

/// Removes a test's folder when the test is over, however it ended. A run that is still
/// going there is ended first, or it would write into the folder again.
struct Tidy(PathBuf);

impl Drop for Tidy {
    fn drop(&mut self) {
        let folder = self.0.to_string_lossy().into_owned();
        let mut children: Vec<Child> = Vec::new();
        for run in RUNS.lock().unwrap().values_mut().filter(|run| run.cwd.starts_with(&folder)) {
            run.stopped = true;
            run.kill();
            children.extend(run.child.take());
        }
        for mut child in children {
            let _ = child.wait();
        }
        RIGS.lock().unwrap().retain(|project, _| !project.starts_with(&folder));
        thread::sleep(Duration::from_millis(150));
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// An app with one project, "p", whose runs go to the Pi on this machine, on the stand-in
/// model, with a home of its own. Returns the project's folder and what removes it all.
fn app_with_pi() -> (AppHandle<MockRuntime>, PathBuf, Tidy) {
    app_with_pi_on(json!({}))
}

/// As `app_with_pi`, with more said of the stand-in model, as Pi's list of models says it.
fn app_with_pi_on(more: Value) -> (AppHandle<MockRuntime>, PathBuf, Tidy) {
    let bin = find().expect("Pi is on this machine");
    let root = std::env::temp_dir().join(format!("ruddy-pi-test-{}", new_id()));
    for folder in ["project", "pi-home"] {
        std::fs::create_dir_all(root.join(folder)).unwrap();
    }
    let root = root.real_path().unwrap();
    let tidy = Tidy(root.clone());
    let project = root.join("project");

    // A provider of the test's own: the stand-in, reached the way Pi reaches any endpoint
    // that speaks like OpenAI's. One of its models reads pictures, the other does not.
    let port = stand_in_model();
    let mut stand_in = json!({ "id": "stand-in", "name": "Stand-in", "reasoning": true, "input": ["text", "image"] });
    if let (Some(model), Some(more)) = (stand_in.as_object_mut(), more.as_object()) {
        model.extend(more.clone());
    }
    let models = json!({ "providers": { "ruddy-test": {
        "name": "Ruddy test",
        "baseUrl": format!("http://127.0.0.1:{port}/v1"),
        "api": "openai-completions",
        "apiKey": "not-a-key",
        "models": [
            stand_in,
            { "id": "blind", "name": "Blind" },
        ],
    } } });
    std::fs::write(root.join("pi-home").join("models.json"), models.to_string()).unwrap();
    let env = [("PI_CODING_AGENT_DIR", root.join("pi-home").to_string_lossy().into_owned()), ("PI_OFFLINE", "1".into()), ("PI_TELEMETRY", "0".into())];
    let launch = Launch { bin, env: env.into_iter().map(|(name, value)| (name.to_string(), value)).collect(), model: Some("ruddy-test/stand-in".into()) };
    RIGS.lock().unwrap().insert(project.to_string_lossy().into_owned(), launch);

    let app = tauri::test::mock_app();
    let mut store = Store::load(root.join("state.json"));
    store.data.projects.push(Project { id: "p".into(), name: "project".into(), path: project.to_string_lossy().into_owned(), added_at: now_ms() });
    app.manage(AppState {
        store: Mutex::new(store),
        runs: Default::default(),
        dictation: Default::default(),
        attachments: root.join("attachments"),
        pictures: root.join("pictures"),
        outputs: root.join("outputs"),
        pane: Default::default(),
        browser: Default::default(),
    });
    (app.handle().clone(), project, tidy)
}

/// A project whose Pi is a script: it writes down how it was started and what it was asked, and
/// gives `data` for an answer to its one question.
#[cfg(unix)]
fn a_project_with_a_script_for_pi(data: &str) -> (PathBuf, Tidy) {
    use std::os::unix::fs::PermissionsExt;
    let root = std::env::temp_dir().join(format!("ruddy-pi-script-{}", new_id()));
    std::fs::create_dir_all(root.join("project/.git")).unwrap();
    let root = root.real_path().unwrap();
    let script = root.join("pi");
    let text = format!(
        "#!/bin/sh\ncd \"$(dirname \"$0\")\"\necho \"$*\" >> asked\nread -r line\necho \"$line\" >> asked\necho '{{\"type\":\"response\",\"id\":\"q1\",\"success\":true,\"data\":{data}}}'\n"
    );
    std::fs::write(&script, text).unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let project = root.join("project");
    let env = vec![("PI_CODING_AGENT_DIR".to_string(), root.join("pi-home").to_string_lossy().into_owned())];
    RIGS.lock().unwrap().insert(project.to_string_lossy().into_owned(), Launch { bin: script, env, model: None });
    (project, Tidy(root))
}

/// What the script for Pi wrote down: how it was started, then what it was asked, for each time.
#[cfg(unix)]
fn asked_of(project: &Path) -> Vec<String> {
    let asked = std::fs::read_to_string(project.parent().unwrap().join("asked")).unwrap_or_default();
    asked.lines().map(str::to_string).collect()
}

#[cfg(unix)]
#[test]
fn a_name_goes_to_the_run_that_is_on_or_to_a_process_of_its_own() {
    let (project, _tidy) = a_project_with_a_script_for_pi("{}");
    let cwd = project.to_string_lossy().into_owned();
    let id = new_id();
    rename(&id, &cwd, "s-1", "Fruit, named").unwrap();
    let asked = asked_of(&project);
    assert_eq!(asked[0], "--mode rpc --session s-1 --offline --no-mcp --no-context-files --no-themes");
    let question: Value = serde_json::from_str(&asked[1]).unwrap();
    assert_eq!((question["type"].as_str(), question["name"].as_str()), (Some("set_session_name"), Some("Fruit, named")));

    // A run that is on the session is told, and nothing else is started, also before Pi has said it opened it.
    let wire = Wire::default();
    let mut run = a_run(&wire, Opening::Resume("s-1".into()), on(None));
    assert!(run.is_on("s-1") && !run.is_on("s-2"));
    run.session = Some("s-1".into());
    RUNS.lock().unwrap().insert(id.clone(), run);
    rename(&id, &cwd, "s-1", "Again").unwrap();
    let told = wire.lines().last().cloned().unwrap();
    assert_eq!((told["type"].as_str(), told["name"].as_str()), (Some("set_session_name"), Some("Again")));
    assert_eq!(asked_of(&project).len(), 2);
    // One that is on its way out takes no more.
    RUNS.lock().unwrap().get_mut(&id).unwrap().closing = true;
    rename(&id, &cwd, "s-1", "Late").unwrap();
    assert_eq!(asked_of(&project).len(), 4);
    RUNS.lock().unwrap().remove(&id);
    // A fork is not on its parent's session.
    let fork = a_run(&wire, Opening::Fork { parent: "s-1".into(), at: None }, on(None));
    assert!(!fork.is_on("s-1"));
}

#[cfg(unix)]
#[test]
fn a_projects_own_commands_come_from_pi_once_there_are_any() {
    let data = r#"{"commands":[{"name":"review","description":"Review it"},{"name":"skill:ship","description":"Ship it"}]}"#;
    let (project, _tidy) = a_project_with_a_script_for_pi(data);
    let cwd = project.to_string_lossy().into_owned();
    let typed = || project_commands(&cwd).unwrap().into_iter().map(|command| command.typed).collect::<Vec<_>>();
    // Nothing of its own: Pi is not started.
    assert!(typed().is_empty());
    assert!(asked_of(&project).is_empty());
    // A prompt of its own: Pi says what there is, and the answer is kept until something is added.
    std::fs::create_dir_all(project.join(".pi/prompts")).unwrap();
    assert_eq!(typed(), ["/review", "/skill:ship"]);
    assert_eq!(typed(), ["/review", "/skill:ship"]);
    let asked = asked_of(&project);
    assert_eq!(asked.len(), 2);
    assert_eq!(asked[0], "--mode rpc --no-session --offline --no-mcp --no-context-files --no-themes");
    assert!(asked[1].contains("get_commands"));
    std::fs::create_dir_all(project.join(".agents/skills/new")).unwrap();
    assert_eq!(typed().len(), 2);
    assert_eq!(asked_of(&project).len(), 4);
}

fn on_pi(mode: Option<&str>) -> RunOptions {
    RunOptions { agent: Some(ID.into()), mode: mode.map(str::to_string), ..Default::default() }
}

fn send(app: &AppHandle<MockRuntime>, text: &str, to: Choice, mode: Option<&str>) -> String {
    dispatch(app, "p", text, to, on_pi(mode), Vec::new()).unwrap().thread_id
}

fn say(app: &AppHandle<MockRuntime>, thread_id: &str, text: &str, mode: Option<&str>) {
    let sent = send(app, text, Choice::Resume { thread_id: thread_id.into() }, mode);
    assert_eq!(sent, thread_id);
}

/// Waits for the thread's process to have gone.
fn gone(thread_id: &str) {
    let deadline = Instant::now() + Duration::from_secs(15);
    while has_run(thread_id) {
        assert!(Instant::now() < deadline, "the run of {thread_id} never ended");
        thread::sleep(Duration::from_millis(20));
    }
}

/// Waits until Pi has the thread's prompt and the agent has begun to answer.
fn on_a_turn(thread_id: &str) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !RUNS.lock().unwrap().get(thread_id).is_some_and(|run| run.prompting && run.saying.is_some()) {
        assert!(Instant::now() < deadline, "the turn of {thread_id} never started");
        thread::sleep(Duration::from_millis(20));
    }
}

/// Waits until the thread waits on the user, and returns it.
fn waiting(app: &AppHandle<MockRuntime>, thread_id: &str) -> Thread {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let thread = current(app, thread_id);
        if thread.status != Status::Working {
            return thread;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {thread:#?}");
        thread::sleep(Duration::from_millis(30));
    }
}

fn pending(thread: &Thread) -> String {
    let asked = approvals(thread);
    let open: Vec<_> = asked.iter().filter(|(.., state)| *state == ApprovalState::Pending).collect();
    assert_eq!(open.len(), 1, "{thread:#?}");
    open[0].0.clone()
}

#[test]
#[ignore = "runs the real Pi, on a stand-in model"]
fn real_pi_runs_a_prompt_and_carries_a_thread_on() {
    let (app, _project, _tidy) = app_with_pi();

    // 1. The first prompt starts a thread on Pi, and the reply lands in it.
    let first = send(&app, "REMEMBER this. Say the word.", Choice::New, None);
    let thread = settled(&app, &first);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert_eq!(thread.agent, ID);
    assert_eq!(thread.model.as_deref(), Some("ruddy-test/stand-in"));
    assert_eq!(last_reply(&thread), "pineapple", "{thread:#?}");
    let session = thread.session_id.clone().expect("Pi's id of the session was recorded");
    let leaf = thread.leaf.clone().expect("where the turn ended in Pi's record was noted");
    // At the end of the turn Pi says how full the context is, as its own footer would.
    let count = thread.tokens.clone().expect("Pi said how full the context is");
    assert!(count.context > 0 && count.window.is_some_and(|window| window > count.context), "{count:?}");
    assert_eq!(count.compacts_at, count.window.map(|window| window - crate::context::PI_RESERVE), "{count:?}");
    gone(&first);

    // 2. A reply in the thread carries it on, in a new process, and the session remembers.
    say(&app, &first, "RECALL", None);
    let thread = settled(&app, &first);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert_eq!(last_reply(&thread), "recalled yes", "{thread:#?}");
    assert_eq!(thread.session_id.as_deref(), Some(session.as_str()));
    assert_ne!(thread.leaf, Some(leaf.clone()), "the record has grown");
    // The second message knows where the first turn ended: a fork from it is cut there.
    let after: Vec<Option<String>> = thread.items.iter().filter_map(|item| match item { Item::User { after, .. } => Some(after.clone()), _ => None }).collect();
    assert_eq!(after, [None, Some(leaf)]);
    gone(&first);

    // 3. A picture sent along reaches the model. A model that reads none says so before anything is sent.
    let picture = || Attachment { kind: AttachmentKind::Image, name: "square.png".into(), media_type: "image/png".into(), data: crate::e2e::RED_PNG.into(), detail: String::new(), thumb: None };
    let resume = || Choice::Resume { thread_id: first.clone() };
    dispatch(&app, "p", "PICTURE", resume(), on_pi(None), vec![picture()]).unwrap();
    let thread = settled(&app, &first);
    assert_eq!((thread.status, last_reply(&thread).as_str()), (Status::Idle, "saw a picture"), "{thread:#?}");
    gone(&first);
    let blind = RunOptions { model: Some("ruddy-test/blind".into()), ..on_pi(None) };
    dispatch(&app, "p", "PICTURE", resume(), blind, vec![picture()]).unwrap();
    let thread = settled(&app, &first);
    assert_eq!(thread.status, Status::Failed, "{thread:#?}");
    assert!(notices(&thread).last().is_some_and(|said| said.contains("cannot read pictures")), "{thread:#?}");
    assert_eq!(thread.model.as_deref(), Some("ruddy-test/blind"));
    gone(&first);
}

#[test]
#[ignore = "runs the real Pi, on a stand-in model"]
fn real_pi_asks_first_and_goes_by_the_answer() {
    let (app, project, _tidy) = app_with_pi();

    // Ask first is the mode when none is picked. Allowed, the step happens.
    let id = send(&app, "WRITE allowed.txt", Choice::New, None);
    let thread = waiting(&app, &id);
    assert_eq!(thread.status, Status::Waiting, "{thread:#?}");
    assert_eq!(approvals(&thread)[0].1, "Pi wants to write a file");
    assert!(!project.join("allowed.txt").exists(), "the step waits for the answer");
    crate::runner::answer(&app, &id, &pending(&thread), Answer::Once).unwrap();
    let thread = settled(&app, &id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert_eq!(std::fs::read_to_string(project.join("allowed.txt")).unwrap(), "written by the stand-in\n");
    assert_eq!(steps(&thread), ["Write: Wrote allowed.txt [Ok]"]);
    assert_eq!(approvals(&thread)[0].3, ApprovalState::Allowed);
    gone(&id);

    // Denied, it does not, and the agent is told and carries on.
    say(&app, &id, "TOUCH denied.txt", Some("ask"));
    let thread = waiting(&app, &id);
    assert_eq!(thread.status, Status::Waiting, "{thread:#?}");
    let asked = approvals(&thread);
    assert_eq!((asked[1].1.as_str(), asked[1].2.as_str()), ("Pi wants to run a command", "touch denied.txt"));
    crate::runner::answer(&app, &id, &pending(&thread), Answer::Deny).unwrap();
    let thread = settled(&app, &id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert!(!project.join("denied.txt").exists());
    assert_eq!(steps(&thread).last().map(String::as_str), Some("Bash: Ran touch denied.txt [Error]"));
    assert_eq!(last_reply(&thread), "done.");
    gone(&id);

    // In Full access nothing is asked.
    say(&app, &id, "TOUCH free.txt", Some("full"));
    let thread = settled(&app, &id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert!(project.join("free.txt").exists());
    assert_eq!(approvals(&thread).len(), 2);
    gone(&id);

    // In Read only Pi has no tool that changes anything.
    say(&app, &id, "WRITE never.txt", Some("read"));
    let thread = settled(&app, &id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert!(!project.join("never.txt").exists());
    assert_eq!(steps(&thread).last().map(String::as_str), Some("Write: Wrote never.txt [Error]"));
    assert_eq!(approvals(&thread).len(), 2);
    gone(&id);
}

#[test]
#[ignore = "runs the real Pi, on a stand-in model"]
fn real_pi_answers_on_the_side_in_a_copy_that_only_reads() {
    let (app, project, _tidy) = app_with_pi();
    let records = || -> Vec<PathBuf> {
        let mut found = Vec::new();
        let mut folders = vec![project.parent().unwrap().join("pi-home").join("sessions")];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
                let path = entry.path();
                if path.is_dir() { folders.push(path) } else { found.push(path) }
            }
        }
        found.sort();
        found
    };
    let id = send(&app, "REMEMBER the first turn.", Choice::New, Some("full"));
    let thread = settled(&app, &id);
    gone(&id);
    let session = thread.session_id.clone().unwrap();
    let before = records();
    assert_eq!(before.len(), 1, "{before:?}");

    // Asked while nothing runs: the copy knows the thread, has Pi's reading tools alone, and goes.
    let answer = crate::side::side_question(app.clone(), id.clone(), "RECALL TOOLS".into());
    assert_eq!(answer.as_deref(), Ok("recalled yes with read,grep,find,ls"));
    assert_eq!(records(), before, "the copy was deleted");

    // Asked while a turn runs: the turn goes on, in the thread's own session.
    say(&app, &id, "SLOW", Some("full"));
    on_a_turn(&id);
    let answer = crate::side::side_question(app.clone(), id.clone(), "RECALL".into());
    assert_eq!(answer.as_deref(), Ok("recalled yes"));
    let thread = settled(&app, &id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert!(last_reply(&thread).starts_with("word1"), "{thread:#?}");
    assert_eq!(thread.session_id.as_deref(), Some(session.as_str()));
    // Neither the question nor its answer is in the thread.
    assert!(!thread.items.iter().any(|item| matches!(item, Item::User { text, .. } if text.contains("RECALL"))), "{thread:#?}");
    gone(&id);
    assert_eq!(records(), before);
}

#[test]
#[ignore = "runs the real Pi, on a stand-in model"]
fn real_pi_forks_a_thread_whole_and_before_a_message() {
    let (app, _project, _tidy) = app_with_pi();
    let parent = send(&app, "REMEMBER the first turn.", Choice::New, Some("full"));
    settled(&app, &parent);
    gone(&parent);
    say(&app, &parent, "Second turn.", Some("full"));
    let thread = settled(&app, &parent);
    gone(&parent);
    let second = thread.items.iter().filter_map(|item| match item { Item::User { id, .. } => Some(id.clone()), _ => None }).nth(1).unwrap();
    let parents_session = thread.session_id.clone().unwrap();

    // A fork of everything remembers both turns, in a session of its own.
    let whole = send(&app, "RECALL", Choice::Fork { thread_id: parent.clone(), at: None }, Some("full"));
    let fork = settled(&app, &whole);
    assert_eq!(fork.status, Status::Idle, "{fork:#?}");
    assert_eq!(last_reply(&fork), "recalled yes");
    assert_ne!(fork.session_id.as_deref(), Some(parents_session.as_str()));
    assert_eq!(fork.parent_id.as_deref(), Some(parent.as_str()));
    assert_eq!(fork.carried, 4);
    gone(&whole);

    // A fork from the second message has what came before it, and not that message.
    let cut = send(&app, "RECALL", Choice::Fork { thread_id: parent.clone(), at: Some(second) }, Some("full"));
    let fork = settled(&app, &cut);
    assert_eq!(fork.status, Status::Idle, "{fork:#?}");
    assert_eq!(last_reply(&fork), "recalled yes");
    assert_eq!(fork.carried, 2);
    let users: Vec<&str> = fork.items.iter().filter_map(|item| match item { Item::User { text, .. } => Some(text.as_str()), _ => None }).collect();
    assert_eq!(users, ["REMEMBER the first turn.", "RECALL"]);
    gone(&cut);

    // The parent is as it was, and carries on by itself.
    say(&app, &parent, "RECALL", Some("full"));
    let thread = settled(&app, &parent);
    assert_eq!(thread.session_id.as_deref(), Some(parents_session.as_str()));
    assert_eq!(last_reply(&thread), "recalled yes");
    gone(&parent);
}

#[test]
#[ignore = "runs the real Pi, on a stand-in model"]
fn real_pi_takes_a_message_mid_turn_and_stop_ends_a_turn() {
    let (app, _project, _tidy) = app_with_pi();

    // A message sent while the agent replies is handed to it after that reply, in the same run.
    let id = send(&app, "SLOW", Choice::New, Some("full"));
    on_a_turn(&id);
    say(&app, &id, "And then?", Some("full"));
    let queued = current(&app, &id);
    assert!(queued.items.iter().any(|item| matches!(item, Item::User { follow_up: Some(FollowUp::Queued), .. })), "{queued:#?}");
    let thread = settled(&app, &id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert!(thread.items.iter().all(|item| !matches!(item, Item::User { follow_up: Some(_), .. })), "{thread:#?}");
    let replies = texts(&thread);
    assert_eq!(replies.len(), 2, "{thread:#?}");
    assert!(replies[0].starts_with("word1 word2") && replies[0].ends_with("word12"), "{replies:?}");
    assert_eq!(replies[1], "pineapple");
    gone(&id);

    // Stop ends the turn where it is.
    say(&app, &id, "SLOW", Some("full"));
    on_a_turn(&id);
    crate::runner::stop(&app, &id);
    let thread = settled(&app, &id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert_eq!(notices(&thread).last().copied(), Some("Stopped."));
    assert!(!texts(&thread).last().unwrap().ends_with("word12"));
    gone(&id);

    // And the thread carries on after it. The stand-in still finds the stopped turn's word
    // in what it is given, so it replies the slow way again, this time to the end.
    let before = texts(&thread).len();
    say(&app, &id, "Still there?", Some("full"));
    let thread = settled(&app, &id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert_eq!(texts(&thread).len(), before + 1);
    assert!(last_reply(&thread).ends_with("word12"), "{thread:#?}");
    gone(&id);
}

#[test]
#[ignore = "runs the real Pi, on a stand-in model"]
fn real_pi_compacts_when_asked_and_by_itself() {
    // A window of 8,192. The project has Pi keep 4,000 of it free on this model, 100 on others.
    let (app, project, _tidy) = app_with_pi_on(json!({ "contextWindow": 8192, "maxTokens": 1024 }));
    let settings = json!({ "compaction": { "reserveTokens": 100, "keepRecentTokens": 50, "modelOverrides": { "ruddy-test/stand-in": { "reserveTokens": 4000 } } } });
    std::fs::create_dir_all(project.join(".pi")).unwrap();
    std::fs::write(project.join(".pi").join("settings.json"), settings.to_string()).unwrap();
    // Pi reads them only in a project it trusts, as Ruddy does.
    let home = project.parent().unwrap().join("pi-home");
    std::fs::write(home.join("trust.json"), json!({ project.to_string_lossy(): true }).to_string()).unwrap();
    let words = |n: usize| format!("Note {n}: {} Say the word.", "the quick brown fox jumps over the lazy dog ".repeat(40));
    let id = send(&app, &words(1), Choice::New, Some("full"));
    let thread = settled(&app, &id);
    assert_eq!((thread.status, last_reply(&thread).as_str()), (Status::Idle, "pineapple"), "{thread:#?}");
    let count = thread.tokens.clone().expect("Pi said how full the context is");
    assert_eq!((count.window, count.compacts_at), (Some(8192), Some(4192)), "{count:?}");
    say(&app, &id, &words(2), Some("full"));
    assert_eq!(settled(&app, &id).status, Status::Idle);

    // Asked for: Pi's own compact, with what to keep. No reply comes of it.
    say(&app, &id, "/compact keep the word", Some("full"));
    let thread = settled(&app, &id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    let said = notices(&thread).last().copied().unwrap_or_default().to_string();
    assert!(said.starts_with("Conversation compacted, down from ") && said.ends_with(" tokens."), "{thread:#?}");
    assert_eq!(texts(&thread).len(), 2, "the summary is no reply: {thread:#?}");
    let asked = thread.items.iter().rev().find(|item| matches!(item, Item::User { .. }));
    assert!(matches!(asked, Some(Item::User { text, follow_up: None, .. }) if text == "/compact keep the word"), "{thread:#?}");
    assert!(thread.tokens.as_ref().is_some_and(|count| count.context == 0 && count.window == Some(8192)), "{:?}", thread.tokens);
    // At once again, there is nothing new to shorten.
    say(&app, &id, "/compact", Some("full"));
    let thread = settled(&app, &id);
    assert_eq!((thread.status, notices(&thread).last().copied()), (Status::Idle, Some("Nothing new to shorten since the last compaction.")), "{thread:#?}");

    // By itself, once a reply says the context is past 4,192.
    let compacted = |thread: &Thread| notices(thread).iter().filter(|said| said.starts_with("Conversation compacted")).count();
    let mut turns = 0;
    loop {
        turns += 1;
        assert!(turns <= 6, "Pi never compacted: {:#?}", current(&app, &id));
        say(&app, &id, &format!("LOREM-{turns} {}", words(turns)), Some("full"));
        let thread = settled(&app, &id);
        assert_eq!(thread.status, Status::Idle, "{thread:#?}");
        if compacted(&thread) > 1 {
            assert_eq!(compacted(&thread), 2, "said once: {thread:#?}");
            break;
        }
    }
    let thread = current(&app, &id);
    eprintln!("compacted by itself on turn {turns}: {:?} {:?}", notices(&thread), thread.tokens);
    assert_eq!(thread.tokens.as_ref().map(|count| (count.context, count.compacts_at)), Some((0, Some(4192))), "{:?}", thread.tokens);
    say(&app, &id, "Say the word.", Some("full"));
    let thread = settled(&app, &id);
    assert_eq!((thread.status, last_reply(&thread).as_str()), (Status::Idle, "pineapple"), "{thread:#?}");
    gone(&id);
}

#[test]
#[ignore = "runs the real Pi, on a stand-in model"]
fn real_pi_lists_its_models_and_a_session_that_is_gone_says_so() {
    let (app, project, _tidy) = app_with_pi();
    let launch = launch_for(&project.to_string_lossy()).unwrap();
    let listing = list(&launch).unwrap();
    assert_eq!(listing.models.iter().map(|model| model.route.value()).collect::<Vec<_>>(), ["ruddy-test/stand-in", "ruddy-test/blind"]);
    assert_eq!(listing.models[0].levels, ["off", "minimal", "low", "medium", "high"]);
    assert!(listing.models[1].levels.is_empty());

    // A thread whose session Pi no longer has cannot be carried on, and says so in plain words.
    let id = send(&app, "Hello.", Choice::New, Some("full"));
    settled(&app, &id);
    gone(&id);
    std::fs::remove_dir_all(project.parent().unwrap().join("pi-home").join("sessions")).unwrap();
    say(&app, &id, "Hello again.", Some("full"));
    let thread = settled(&app, &id);
    assert_eq!(thread.status, Status::Failed, "{thread:#?}");
    assert!(notices(&thread).last().is_some_and(|said| said.contains("no longer has this conversation")), "{thread:#?}");
    gone(&id);
}

#[test]
#[ignore = "runs the real Pi, on a stand-in model"]
fn real_pi_takes_a_threads_name_and_lists_a_trusted_projects_commands() {
    let (app, project, _tidy) = app_with_pi();
    let cwd = project.to_string_lossy().into_owned();
    let id = send(&app, "Hello.", Choice::New, Some("full"));
    let first = settled(&app, &id);
    gone(&id);
    crate::rename_thread(app.clone(), id.clone(), "Fruit, named".into()).unwrap();
    let session = current(&app, &id).session_id.unwrap();
    let state = |session: &str| {
        let mut command = launch_for(&cwd).unwrap().command(&project);
        command.arg("--session").arg(session).args(["--offline", "--no-mcp"]);
        let mut talk = Talk::start(command).unwrap();
        let state = talk.ask(json!({ "type": "get_state" })).unwrap();
        talk.end();
        state
    };
    assert_eq!(state(&session)["sessionName"], "Fruit, named");
    // The conversation goes on from where it was, and is told of a name in the middle of a turn too.
    say(&app, &id, "REMEMBER this. SLOW", Some("full"));
    on_a_turn(&id);
    crate::rename_thread(app.clone(), id.clone(), "At work".into()).unwrap();
    let after = settled(&app, &id);
    gone(&id);
    assert_eq!((after.status, after.session_id.as_deref()), (Status::Idle, Some(session.as_str())), "{after:#?}");
    assert!(after.items.len() > first.items.len());
    assert_eq!(state(&session)["sessionName"], "At work");

    // A project Pi was not told to trust has none of its own; a trusted one has them.
    std::fs::create_dir_all(project.join(".pi/prompts")).unwrap();
    std::fs::write(project.join(".pi/prompts/ship.md"), "---\ndescription: Ship it\n---\nShip.\n").unwrap();
    let has = || project_commands(&cwd).unwrap().iter().any(|command| command.typed == "/ship");
    assert!(!has());
    let trust = json!({ cwd.clone(): true }).to_string();
    std::fs::write(project.parent().unwrap().join("pi-home/trust.json"), trust).unwrap();
    assert!(has());
}

fn nowhere(_: &str) {}

#[test]
#[ignore = "runs Pi's own code with Node, in a home of the test's own"]
fn real_pi_lists_its_providers_and_keeps_and_drops_a_key() {
    let (_app, project, _tidy) = app_with_pi();
    let launch = launch_for(&project.to_string_lossy()).unwrap();
    let listed = |launch: &Launch| serde_json::to_value(providers::list(launch).unwrap()).unwrap();
    let one = |all: &Value, id: &str| all["providers"].as_array().unwrap().iter().find(|provider| provider["id"] == id).cloned().unwrap_or_else(|| panic!("no {id}"));

    let all = listed(&launch);
    assert!(all["providers"].as_array().unwrap().len() > 30);
    assert!(all["home"].as_str().unwrap().ends_with("pi-home"));
    assert_eq!(all["modelsFileThere"], true);
    let own = one(&all, "ruddy-test");
    assert_eq!((own["name"].as_str(), own["connected"].as_bool(), own["custom"].as_bool()), (Some("Ruddy test"), Some(true), Some(true)));
    assert!(own["address"].as_str().unwrap().starts_with("http://127.0.0.1:"));
    assert_eq!(own["models"].as_array().unwrap().len(), 2);
    let deepseek = one(&all, "deepseek");
    assert_eq!((deepseek["connected"].as_bool(), deepseek["key"].as_str(), deepseek["account"].as_str()), (Some(false), Some("DeepSeek API key"), None));
    assert!(one(&all, "anthropic")["account"].is_string() && one(&all, "anthropic")["key"].is_string());
    assert_eq!(providers::name_of("github-copilot").as_deref(), Some("GitHub Copilot"));

    // A key: Pi asks for it, Ruddy passes the answer on, and Pi keeps it.
    let heard: Arc<Mutex<Vec<Value>>> = Default::default();
    let sink = { let heard = heard.clone(); Arc::new(move |event: Value| heard.lock().unwrap().push(event)) };
    let wait_for = |kind: &str| -> Value {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            if let Some(found) = heard.lock().unwrap().iter().find(|event| event["type"] == kind) {
                return found.clone();
            }
            assert!(Instant::now() < deadline, "no {kind} among {:?}", heard.lock().unwrap());
            thread::sleep(Duration::from_millis(20));
        }
    };
    let session = providers::sign_in(&launch, "deepseek", "api_key", sink.clone(), nowhere).unwrap();
    let asked = wait_for("prompt");
    assert_eq!((asked["kind"].as_str(), asked["message"].as_str()), (Some("secret"), Some("Enter DeepSeek API key")));
    assert_eq!((asked["provider"].as_str(), asked["session"].as_u64()), (Some("deepseek"), Some(session)));
    providers::reply("deepseek", asked["id"].as_u64().unwrap(), Some("sk-not-a-real-key")).unwrap();
    let ended = wait_for("ended");
    assert_eq!(ended["ok"], true, "{ended}");
    assert!(!format!("{:?}", heard.lock().unwrap()).contains("sk-not-a-real-key"), "the key is not echoed back");
    let deepseek = one(&listed(&launch), "deepseek");
    assert_eq!((deepseek["connected"].as_bool(), deepseek["how"].as_str(), deepseek["stored"].as_bool()), (Some(true), Some("api_key"), Some(true)));
    assert!(providers::reply("deepseek", 1, Some("late")).is_err(), "the sign-in is over");

    // Signing out takes it out of Pi's file again.
    providers::sign_out(&launch, "deepseek").unwrap();
    assert_eq!(one(&listed(&launch), "deepseek")["connected"], false);

    // A sign-in that is given up says so, and keeps nothing.
    heard.lock().unwrap().clear();
    providers::sign_in(&launch, "deepseek", "api_key", sink, nowhere).unwrap();
    wait_for("prompt");
    providers::cancel("deepseek");
    thread::sleep(Duration::from_millis(900));
    assert_eq!(one(&listed(&launch), "deepseek")["connected"], false);
    assert!(providers::sign_in(&launch, "../etc", "api_key", Arc::new(|_| {}), nowhere).is_err());
    assert!(providers::sign_in(&launch, "deepseek", "password", Arc::new(|_| {}), nowhere).is_err());
}

#[test]
#[ignore = "runs the real Pi, on a stand-in model, and a real browser"]
fn real_pi_opens_a_page_in_the_browser_ruddy_gives_the_run() {
    let (app, project, _tidy) = app_with_pi();
    let state = app.state::<AppState>();
    let dir = project.parent().unwrap().join("browser");
    state.browser.settle(&dir, browser::prepare(&dir));
    assert!(state.browser.status().ready, "{:?}", state.browser.status());
    let address = crate::e2e::serve_a_page();
    let shown = browser::address(&address);

    // In Ask first, opening a page asks, with an Always that covers the browser in this project.
    let id = send(&app, &format!("BROWSE {address}"), Choice::New, None);
    let thread = waiting(&app, &id);
    assert_eq!(thread.status, Status::Waiting, "{thread:#?}");
    let Some(Item::Approval { title, can_always, .. }) = thread.items.iter().find(|item| matches!(item, Item::Approval { .. })) else { panic!("{thread:#?}") };
    assert_eq!((title.as_str(), *can_always), ("Pi wants to open a page", true));
    crate::runner::answer(&app, &id, &pending(&thread), Answer::Always).unwrap();
    // Looking at the page it opened never asks.
    let thread = settled(&app, &id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert_eq!(
        steps(&thread),
        [
            format!("mcp__ruddy-browser__browser_navigate: Opened {shown} [Ok]"),
            format!("mcp__ruddy-browser__browser_take_screenshot: Took a screenshot {shown} [Ok]"),
        ]
    );
    let shots: Vec<usize> = thread.items.iter().filter_map(|item| match item { Item::Tool { pictures, .. } => Some(pictures.len()), _ => None }).collect();
    assert_eq!(shots, [0, 1], "{thread:#?}");
    assert_eq!(approvals(&thread)[0].3, ApprovalState::AlwaysAllowed);
    assert_eq!(crate::e2e::left_in(&project), Vec::<String>::new());
    gone(&id);

    // The next run in this project opens pages without asking.
    say(&app, &id, &format!("BROWSE {address}"), None);
    let thread = settled(&app, &id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert_eq!(approvals(&thread).len(), 1);
    assert_eq!(steps(&thread).len(), 4);
    gone(&id);
}

/// Opens a page in the user's own Chrome and closes the tabs it opened there, so it runs only
/// when asked: `RUDDY_CHROME_TEST=1 cargo test -- --ignored real_pi_works_in`. Needs Claude Code,
/// signed in to claude.ai, and the Claude extension in Chrome.
#[test]
#[ignore = "runs the real Pi, on a stand-in model, in the user's own Chrome"]
fn real_pi_works_in_the_users_own_chrome() {
    if !crate::chrome::tests_allowed() {
        return;
    }
    let (app, _project, _tidy) = app_with_pi();
    // In Ask first, looking at its tabs goes unasked, and opening a page there asks, with no
    // Always: it is the user's own Chrome.
    let id = send(&app, "CHROME https://example.com", Choice::New, None);
    let thread = waiting(&app, &id);
    assert_eq!(thread.status, Status::Waiting, "{thread:#?}");
    let Some(Item::Approval { title, detail, can_always, .. }) = thread.items.iter().find(|item| matches!(item, Item::Approval { .. })) else { panic!("{thread:#?}") };
    assert_eq!((title.as_str(), detail.as_str(), *can_always), ("Pi wants to open a page in your Chrome", "https://example.com", false));
    crate::runner::answer(&app, &id, &pending(&thread), Answer::Once).unwrap();
    // Looking at its tabs and closing them never asks.
    let thread = settled(&app, &id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    let steps = steps(&thread);
    assert_eq!(steps[..2], ["mcp__claude-in-chrome__tabs_context_mcp: Looked at the tabs in your Chrome [Ok]", "mcp__claude-in-chrome__navigate: Opened example.com in your Chrome [Ok]"], "{thread:#?}");
    assert!(steps.len() >= 3 && steps[2..].iter().all(|step| step == "mcp__claude-in-chrome__tabs_close_mcp: Closed a tab in your Chrome [Ok]"), "{steps:#?}");
    assert_eq!(approvals(&thread).len(), 1);
    gone(&id);
}

/// Asks the Pi on this machine what it has. It reads only: no prompt is sent, nothing is
/// signed in or out, and nothing is written but Ruddy's own two files in a temporary folder.
#[test]
#[ignore = "asks the user's own Pi what it has: reads only, sends no prompt"]
fn pi_on_this_machine_says_what_it_has() {
    let launch = Launch::found().expect("Pi is on this machine");
    let listing = list(&launch).expect("Pi lists its models");
    println!("{} models from {:?}; Pi's own: {:?}", listing.models.len(), listing.providers(), listing.usual.as_ref().map(Route::value));
    let status = status();
    println!("{status:?}");
    assert!(status.installed && status.supported && status.providers);
    assert_eq!(status.signed_in, Some(!listing.models.is_empty()));
    let offered = offered(&listing);
    for model in offered.models.iter().take(3) {
        println!("  {} [{}] {:?} under {:?}", model.name, model.value.as_deref().unwrap_or_default(), model.efforts, model.group);
    }
    let listed = serde_json::to_value(providers::list(&launch).expect("Pi's providers can be read")).unwrap();
    let all = listed["providers"].as_array().unwrap();
    let ready: Vec<String> = all.iter().filter(|p| p["connected"] == true).map(|p| format!("{} ({}, {})", p["id"], p["how"], p["source"])).collect();
    println!("{} providers, ready: {ready:?}; kept in {}", all.len(), listed["home"]);
}

/// One short turn on the user's own Pi, with a sign-in Pi already has. It spends a little of
/// that provider's allowance, so it runs only when asked, with the model named:
///
///     RUDDY_PI_MODEL=openai-codex/gpt-6-luna cargo test -- --ignored pi_account --nocapture
///
/// Pi's own settings and sign-ins are used as they are. The session goes to a folder of the
/// test's own, so Pi's own list of sessions stays as it was.
#[test]
#[ignore = "runs one short turn on the user's own Pi sign-in, which spends a little of their allowance"]
fn pi_account_runs_a_turn_and_asks_before_its_command() {
    let bin = find().expect("Pi is on this machine");
    let model = std::env::var("RUDDY_PI_MODEL").ok().filter(|model| !model.is_empty()).expect("name the model to spend on: RUDDY_PI_MODEL=<provider>/<model>");
    let root = std::env::temp_dir().join(format!("ruddy-pi-account-{}", new_id()));
    for folder in ["project", "sessions"] {
        std::fs::create_dir_all(root.join(folder)).unwrap();
    }
    let root = root.real_path().unwrap();
    let _tidy = Tidy(root.clone());
    let project = root.join("project");
    let env = vec![("PI_CODING_AGENT_SESSION_DIR".to_string(), root.join("sessions").to_string_lossy().into_owned())];
    RIGS.lock().unwrap().insert(project.to_string_lossy().into_owned(), Launch { bin, env, model: Some(model.clone()) });
    let app = tauri::test::mock_app();
    let mut store = Store::load(root.join("state.json"));
    store.data.projects.push(Project { id: "p".into(), name: "project".into(), path: project.to_string_lossy().into_owned(), added_at: now_ms() });
    app.manage(AppState {
        store: Mutex::new(store),
        runs: Default::default(),
        dictation: Default::default(),
        attachments: root.join("attachments"),
        pictures: root.join("pictures"),
        outputs: root.join("outputs"),
        pane: Default::default(),
        browser: Default::default(),
    });
    let app = app.handle().clone();

    // Ask first, at a low thinking level: the agent is held at its command until it is allowed.
    let options = RunOptions { agent: Some(ID.into()), mode: Some("ask".into()), effort: Some("low".into()), ..Default::default() };
    let asked = "Use your bash tool to run exactly this command: echo ruddy-pi-check\nThen reply with what it printed and nothing else.";
    let started = Instant::now();
    let id = dispatch(&app, "p", asked, Choice::New, options, Vec::new()).unwrap().thread_id;
    let mut allowed = Vec::new();
    let thread = loop {
        let thread = settled(&app, &id);
        if thread.status != Status::Waiting {
            break thread;
        }
        assert!(allowed.len() < 4, "it kept asking: {thread:#?}");
        let asked = approvals(&thread);
        let open = asked.iter().find(|(.., state)| *state == ApprovalState::Pending).expect("it waits on something");
        allowed.push(format!("{}: {}", open.1, open.2));
        crate::runner::answer(&app, &id, &open.0, Answer::Once).unwrap();
    };
    println!("took {:.1}s on {:?}; session {:?}; record ends at {:?}", started.elapsed().as_secs_f32(), thread.model, thread.session_id, thread.leaf);
    println!("asked and allowed: {allowed:?}");
    println!("steps: {:?}", steps(&thread));
    println!("replies: {:?}", texts(&thread));
    println!("notices: {:?}", notices(&thread));

    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert_eq!(thread.model.as_deref(), Some(model.as_str()));
    assert_eq!(allowed, ["Pi wants to run a command: echo ruddy-pi-check"]);
    assert_eq!(steps(&thread), ["Bash: Ran echo ruddy-pi-check [Ok]"]);
    assert!(last_reply(&thread).contains("ruddy-pi-check"), "{thread:#?}");
    assert!(thread.session_id.is_some() && thread.leaf.is_some());
    gone(&id);
    // The session was written where the test said, not among Pi's own.
    let kept = std::fs::read_dir(root.join("sessions")).map(|all| all.count()).unwrap_or(0);
    assert!(kept > 0, "Pi kept the session somewhere else");
}

#[test]
fn a_long_command_is_shown_whole() {
    let mkdir = "mkdir -p /private/tmp/claude-501/-Users-rika-Desktop-project-ruddy-app/29dda503-5e1a-4bd6-9f0c-0d2f3b6a1c77/scratchpad/readme-art";
    assert_eq!(step("bash", &json!({ "command": mkdir }), "/work", None).summary, format!("Ran {mkdir}"));
    let pattern = "/private/tmp/claude-501/-Users-rika-Desktop-project-ruddy-app/**/scratchpad/*.png";
    assert_eq!(step("find", &json!({ "pattern": pattern }), "/work", None).summary, format!("Searched for {pattern}"));
}

#[test]
fn a_running_command_shows_what_it_printed_so_far_and_its_end_has_the_last_word() {
    let wire = Wire::default();
    let mut thread = a_thread();
    let mut run = an_open_run(&wire, &mut thread, on(None));
    printed();
    let start = |id: &str, tool: &str| json!({ "type": "tool_execution_start", "toolCallId": id, "toolName": tool, "args": { "command": "cargo build", "path": "a.txt" } });
    let update = |id: &str, text: &str| json!({ "type": "tool_execution_update", "toolCallId": id, "toolName": "bash",
        "partialResult": { "content": [{ "type": "text", "text": text }], "details": {} } });
    play(&mut run, &wire, &mut thread, &start("call-1", "bash"));
    // Nothing printed yet shows nothing.
    play(&mut run, &wire, &mut thread, &update("call-1", "  "));
    assert!(printed().is_empty());
    play(&mut run, &wire, &mut thread, &update("call-1", "Compiling ruddy"));
    let so_far = printed();
    assert_eq!(so_far.len(), 1);
    assert_eq!((so_far[0].1.output.as_str(), so_far[0].1.code), ("Compiling ruddy", None));
    let step = so_far[0].0.clone();
    assert!(thread.items.iter().any(|item| matches!(item, Item::Tool { id, state: ToolState::Running, .. } if *id == step)));

    // The end says it all again, with how it exited; a late update after it changes nothing.
    let end = json!({ "type": "tool_execution_end", "toolCallId": "call-1", "toolName": "bash", "isError": false,
        "result": { "content": [{ "type": "text", "text": "Compiling ruddy\nFinished" }] } });
    play(&mut run, &wire, &mut thread, &end);
    run.calls.get_mut("call-1").unwrap().printed_at = None;
    play(&mut run, &wire, &mut thread, &update("call-1", "Compiling"));
    let last = printed();
    assert_eq!(last.len(), 1);
    assert_eq!((last[0].1.output.as_str(), last[0].1.code), ("Compiling ruddy\nFinished", Some(0)));

    // Another tool's progress is not a command's output.
    play(&mut run, &wire, &mut thread, &start("call-2", "read"));
    play(&mut run, &wire, &mut thread, &update("call-2", "line 1"));
    assert!(printed().is_empty());
}

/// Starts a step and ends it with `result`: the detail kept for it, if any, and the marks on its line.
fn a_step_detail(tool: &str, args: Value, result: Value, failed: bool) -> (Option<details::Detail>, Option<crate::model::Marks>) {
    let wire = Wire::default();
    let mut thread = a_thread();
    let mut run = an_open_run(&wire, &mut thread, on(None));
    kept_details();
    play(&mut run, &wire, &mut thread, &json!({ "type": "tool_execution_start", "toolCallId": "call-1", "toolName": tool, "args": args }));
    let end = json!({ "type": "tool_execution_end", "toolCallId": "call-1", "toolName": tool, "isError": failed, "result": result });
    play(&mut run, &wire, &mut thread, &end);
    let mut kept = kept_details();
    assert!(kept.len() <= 1, "{kept:?}");
    let marks = thread.items.iter().find_map(|item| match item {
        Item::Tool { marks, .. } => Some(marks.clone()),
        _ => None,
    });
    (kept.pop().map(|(_, detail, _)| detail), marks.flatten())
}

fn said(text: &str) -> Value {
    json!({ "content": [{ "type": "text", "text": text }] })
}

#[test]
fn a_file_pi_read_opens_on_its_lines_where_they_start() {
    use crate::model::Marks;
    // The whole file.
    let (detail, marks) = a_step_detail("read", json!({ "path": "/work/proj/src/a.rs" }), said("fn a() {}\nfn b() {}\n"), false);
    assert_eq!(
        detail,
        Some(details::Detail::Read { path: "src/a.rs".into(), from: 1, lines: vec!["fn a() {}".into(), "fn b() {}".into()], total: None, cut: false })
    );
    assert_eq!(marks, Some(Marks { lines: Some(2), ..Marks::default() }));
    // Part of it, with the note Pi ends such a read with: the note is no line of the file.
    let text = "line 10\nline 11\n\n[Showing lines 10-11 of 80. Use offset=12 to continue.]";
    let (detail, marks) = a_step_detail("read", json!({ "path": "src/a.rs", "offset": 10, "limit": 2 }), said(text), false);
    assert_eq!(
        detail,
        Some(details::Detail::Read { path: "src/a.rs".into(), from: 10, lines: vec!["line 10".into(), "line 11".into()], total: Some(80), cut: false })
    );
    assert_eq!(marks, Some(Marks { lines: Some(2), ..Marks::default() }));
    let text = "line 5\nline 6\n\n[3 more lines in file. Use offset=7 to continue.]";
    let (detail, _) = a_step_detail("read", json!({ "path": "src/a.rs", "offset": 5, "limit": 2 }), said(text), false);
    assert!(matches!(detail, Some(details::Detail::Read { from: 5, total: Some(9), ref lines, .. }) if lines.len() == 2), "{detail:?}");
    // A read that failed shows what went wrong.
    let (detail, marks) = a_step_detail("read", json!({ "path": "gone.rs" }), said("ENOENT: no such file"), true);
    assert_eq!(detail, Some(details::Detail::Text { text: "ENOENT: no such file".into(), cut: false }));
    assert_eq!(marks, None);
}

#[test]
fn an_edit_pi_made_opens_as_its_diff() {
    use crate::model::Marks;
    // Pi's unified patch comes first.
    let patch = "--- src/a.rs\n+++ src/a.rs\n@@ -3,3 +3,3 @@\n one\n-two\n+2\n three\n";
    let result = json!({ "content": [{ "type": "text", "text": "Successfully replaced 1 block(s) in src/a.rs." }],
        "details": { "diff": "ignored", "patch": patch, "firstChangedLine": 4 } });
    let (detail, marks) = a_step_detail("edit", json!({ "path": "src/a.rs" }), result, false);
    let Some(details::Detail::Diff { path, added, removed, hunks, .. }) = detail else { panic!("{detail:?}") };
    assert_eq!((path.as_str(), added, removed, hunks[0].old_start), ("src/a.rs", 1, 1, 3));
    assert_eq!(hunks[0].lines, [" one", "-two", "+2", " three"]);
    assert_eq!(marks, Some(Marks { added: Some(1), removed: Some(1), ..Marks::default() }));

    // Without one, its own diff, each line numbered, with "..." where lines are skipped.
    let diff = "  2 a\n- 3 b\n+ 3 B\n+ 4 B2\n  4 c\n    ...\n 11 x\n-12 y\n 13 z";
    let result = json!({ "content": [], "details": { "diff": diff, "firstChangedLine": 3 } });
    let (detail, marks) = a_step_detail("edit", json!({ "path": "/work/proj/b.txt" }), result, false);
    let Some(details::Detail::Diff { path, added, removed, hunks, .. }) = detail else { panic!("{detail:?}") };
    assert_eq!((path.as_str(), added, removed), ("b.txt", 2, 2));
    assert_eq!(hunks.len(), 2);
    assert_eq!((hunks[0].old_start, hunks[0].new_start), (2, 2));
    assert_eq!(hunks[0].lines, [" a", "-b", "+B", "+B2", " c"]);
    assert_eq!((hunks[1].old_start, hunks[1].new_start), (11, 12));
    assert_eq!(hunks[1].lines, [" x", "-y", " z"]);
    assert_eq!(marks, Some(Marks { added: Some(2), removed: Some(2), ..Marks::default() }));

    // Neither: its words.
    let (detail, marks) = a_step_detail("edit", json!({ "path": "c.txt" }), said("Successfully replaced 1 block(s) in c.txt."), false);
    assert_eq!(detail, Some(details::Detail::Text { text: "Successfully replaced 1 block(s) in c.txt.".into(), cut: false }));
    assert_eq!(marks, None);
}

#[test]
fn a_file_pi_wrote_opens_as_all_new() {
    use crate::model::Marks;
    let args = json!({ "path": "/work/proj/notes.md", "content": "# Notes\n\nhi\n" });
    let (detail, marks) = a_step_detail("write", args, said("Successfully wrote 12 bytes to /work/proj/notes.md"), false);
    let Some(details::Detail::Diff { path, added, removed, hunks, .. }) = detail else { panic!("{detail:?}") };
    assert_eq!((path.as_str(), added, removed), ("notes.md", 3, 0));
    assert_eq!((hunks[0].old_start, hunks[0].new_start), (0, 1));
    assert_eq!(hunks[0].lines, ["+# Notes", "+", "+hi"]);
    assert_eq!(marks, Some(Marks { added: Some(3), removed: Some(0), ..Marks::default() }));
}

#[test]
fn any_other_step_of_pi_s_opens_on_its_words_and_a_command_keeps_none() {
    let (detail, marks) = a_step_detail("grep", json!({ "pattern": "TODO" }), said("src/a.rs:3: // TODO"), false);
    assert_eq!(detail, Some(details::Detail::Text { text: "src/a.rs:3: // TODO".into(), cut: false }));
    assert_eq!(marks, None);
    let (detail, _) = a_step_detail("ls", json!({ "path": "." }), json!({ "content": [] }), false);
    assert_eq!(detail, None);
    let (detail, _) = a_step_detail("bash", json!({ "command": "ls" }), said("a\nb"), false);
    assert_eq!(detail, None);
}

#[test]
fn pis_mcp_servers_are_read_with_what_it_says_of_its_settings() {
    // What Pi 1.11.0 printed for `pi mcp list --json`, with the paths cut short.
    let listed = json!({
        "servers": [
            { "name": "probe", "scope": "global", "source": "/home/.pi/agent/mcp.json", "enabled": true, "exposure": "codemode", "transport": "python3 srv.py", "state": "connected", "tools": ["a", "b"] },
            { "name": "broken", "scope": "global", "source": "/home/.pi/agent/mcp.json", "enabled": true, "exposure": "codemode", "transport": "/nonexistent/x", "state": "failed", "tools": [], "error": "spawn /nonexistent/x ENOENT" },
            { "name": "notion", "scope": "project", "enabled": true, "state": "needs-auth", "tools": [] },
            { "name": "off", "scope": "global", "enabled": false, "state": "disabled", "tools": [] },
        ],
        "errors": ["/work/.pi/mcp.json: Unexpected end of JSON input"],
    });
    let (servers, said) = parse_mcp(&listed);
    let server = |name: &str, state: McpState, tools: Option<usize>, why: Option<&str>| McpServer { name: name.into(), state, tools, why: why.map(str::to_string) };
    assert_eq!(servers, [
        server("probe", McpState::Connected, Some(2), None),
        server("broken", McpState::Failed, None, Some("spawn /nonexistent/x ENOENT")),
        server("notion", McpState::SignIn, None, None),
        server("off", McpState::Off, None, None),
    ]);
    assert_eq!(said, ["/work/.pi/mcp.json: Unexpected end of JSON input"]);
    assert_eq!(parse_mcp(&json!({ "servers": [], "errors": [] })), (vec![], vec![]));
    // In a project it does not trust, Pi says that it leaves the project's own file out.
    assert_eq!(parse_mcp(&json!({ "servers": [], "errors": [], "note": "Not trusted." })).1, ["Not trusted."]);
}

// Its stand-in is a shell script.
#[cfg(unix)]
#[test]
fn pis_servers_are_listed_though_it_ends_with_a_failure() {
    use std::os::unix::fs::PermissionsExt;
    let root = std::env::temp_dir().join(format!("ruddy-pi-mcp-{}", new_id()));
    std::fs::create_dir_all(&root).unwrap();
    let cwd = root.to_string_lossy().into_owned();
    let bin = root.join("pi");
    let list = |script: &str| {
        std::fs::write(&bin, script).unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        mcp_servers(&cwd)
    };
    RIGS.lock().unwrap().insert(cwd.clone(), Launch { bin: bin.clone(), env: Vec::new(), model: None });
    let listed = list("#!/bin/sh\n[ \"$*\" = \"mcp list --json\" ] && echo '{\"servers\":[{\"name\":\"x\",\"state\":\"failed\",\"error\":\"gone\",\"tools\":[]}],\"errors\":[]}'\nexit 1\n").unwrap();
    assert_eq!(listed.0, [McpServer { name: "x".into(), state: McpState::Failed, tools: None, why: Some("gone".into()) }]);
    // An older Pi that has no such command says something else.
    assert_eq!(list("#!/bin/sh\necho 'Unknown command: mcp'\nexit 1\n"), Err("Pi did not list its MCP servers.".to_string()));
    RIGS.lock().unwrap().remove(&cwd);
    let _ = std::fs::remove_dir_all(root);
}
