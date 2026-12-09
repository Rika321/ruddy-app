//! End-to-end checks of the phone (`phone.rs`) against the real agents: Codex threads on Codex's
//! background server, where a second connection plays the phone, and Claude Code threads on
//! claude.ai's remote control. They turn the agents' remote control on for a while and spend a
//! little of their allowance, so they only run when asked:
//!
//!     RUDDY_CODEX_MODEL=gpt-6-luna cargo test -- --ignored phone_codex
//!     RUDDY_MODEL=haiku cargo test -- --ignored phone_claude
//!
//! The Codex test archives the thread it made; the Claude test turns the remote control off
//! before its process ends.

use crate::e2e::{app_with_a_project, current, last_reply, settled};
use crate::model::{new_id, ApprovalState, Item, RunOptions, Status, Thread};
use crate::{codex, dispatch, phone, runner, Choice};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Runtime};

fn on_codex(mode: &str) -> RunOptions {
    RunOptions { agent: Some("codex".into()), effort: Some("low".into()), mode: Some(mode.into()), ..Default::default() }
}

/// Waits for the thread to be as `ready` says.
fn until<R: Runtime>(app: &AppHandle<R>, thread_id: &str, what: &str, ready: impl Fn(&Thread) -> bool) -> Thread {
    let deadline = Instant::now() + Duration::from_secs(180);
    loop {
        let thread = current(app, thread_id);
        if ready(&thread) {
            return thread;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}: {thread:#?}");
        std::thread::sleep(Duration::from_millis(200));
    }
}

fn until_phone<R: Runtime>(app: &AppHandle<R>, what: &str, ready: impl Fn(&phone::View) -> bool) -> phone::View {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let view = phone::view(app);
        if ready(&view) {
            return view;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}: {view:#?}");
        std::thread::sleep(Duration::from_millis(200));
    }
}

fn said_by_phone(thread: &Thread, word: &str) -> bool {
    thread.items.iter().any(|item| matches!(item, Item::User { text, by: Some(by), .. } if by == "phone" && text.contains(word)))
}

fn replied(thread: &Thread, word: &str) -> bool {
    thread.items.iter().any(|item| matches!(item, Item::Text { text, .. } if text.to_lowercase().contains(word)))
}

fn notices(thread: &Thread) -> usize {
    thread.items.iter().filter(|item| matches!(item, Item::Notice { text, .. } if text == "While Ruddy was away")).count()
}

/// Waits for the thread's Codex run to have gone.
fn gone(thread_id: &str) {
    let deadline = Instant::now() + Duration::from_secs(15);
    while codex::has_run(thread_id) {
        assert!(Instant::now() < deadline, "the run of {thread_id} never ended");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A second client of Codex's server, as the ChatGPT app on the phone is.
struct Phone {
    to: phone::ws::Sender,
    from: mpsc::Receiver<Value>,
    next: u64,
}

impl Phone {
    fn new() -> Self {
        let socket = phone::socket().expect("Codex's server has a socket");
        let (to, from) = phone::ws::connect(&socket).expect("Codex's server takes a connection");
        let (heard, from_server) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(from).lines() {
                let Ok(line) = line else { break };
                let Ok(message) = serde_json::from_str::<Value>(&line) else { continue };
                if heard.send(message).is_err() {
                    break;
                }
            }
        });
        let mut phone = Phone { to, from: from_server, next: 1 };
        phone.call(
            "initialize",
            json!({ "clientInfo": { "name": "ruddy-phone-test", "title": "Ruddy phone test", "version": "0" }, "capabilities": { "experimentalApi": true } }),
        );
        phone.to.text(&json!({ "method": "initialized" }).to_string()).unwrap();
        phone
    }

    fn call(&mut self, method: &str, params: Value) -> Value {
        let id = self.next;
        self.next += 1;
        self.to.text(&json!({ "id": id, "method": method, "params": params }).to_string()).unwrap();
        let answer = self.heard(method, |message| message["id"] == id && message.get("method").is_none());
        assert!(answer.get("error").is_none(), "{method}: {answer}");
        answer["result"].clone()
    }

    fn heard(&mut self, what: &str, wanted: impl Fn(&Value) -> bool) -> Value {
        let deadline = Instant::now() + Duration::from_secs(180);
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let message = self.from.recv_timeout(left).unwrap_or_else(|_| panic!("Codex's server never said {what}"));
            if wanted(&message) {
                return message;
            }
        }
    }

    /// A message from the phone, which starts a turn: the turn's id.
    fn say(&mut self, thread: &str, text: &str) -> String {
        let started = self.call(
            "turn/start",
            json!({
                "threadId": thread,
                "clientUserMessageId": new_id(),
                "input": [{ "type": "text", "text": text, "text_elements": [] }],
            }),
        );
        started["turn"]["id"].as_str().expect("the turn's id").to_string()
    }

    fn turn_over(&mut self, turn: &str) {
        self.heard("the turn was over", |message| message["method"] == "turn/completed" && message["params"]["turn"]["id"] == turn);
    }
}

#[test]
#[ignore = "runs the real Codex CLI on its background server, and turns its remote control on"]
fn phone_codex_threads_run_on_codexs_server_and_take_in_what_the_phone_does() {
    let (app, root) = app_with_a_project();
    let folder = root.join("project");
    // The link to the real phone is not what this tests, and another Codex may have it.
    phone::HOLD_FOR_TESTS.store(true, std::sync::atomic::Ordering::Relaxed);
    phone::start(app.clone(), &root);
    phone::set(&app, "codex", true).unwrap();
    let view = until_phone(&app, "the watcher", |view| view.codex_state == "unlinked" || view.codex_error.is_some());
    println!("phone: {view:#?}");
    assert_eq!(view.codex_state, "unlinked", "{view:#?}");

    // 1. Ruddy's own turn runs on Codex's server, and the run stays there once it is over.
    let id = dispatch(&app, "p", "Reply with exactly this word and nothing else: pineapple", Choice::New, on_codex("read-only"), Vec::new())
        .unwrap()
        .thread_id;
    let thread = settled(&app, &id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert!(last_reply(&thread).contains("pineapple"), "{thread:#?}");
    assert!(codex::on_server(&id), "the run waits on Codex's server");
    let codex_thread = thread.session_id.clone().expect("Codex's id of the thread");
    let mut phone = Phone::new();
    let loaded = phone.call("thread/loaded/list", json!({}));
    assert!(loaded["data"].as_array().unwrap().iter().any(|loaded| loaded == codex_thread.as_str()), "{loaded}");
    phone.call("thread/resume", json!({ "threadId": codex_thread, "excludeTurns": true }));

    // 2. The phone's turn shows in Ruddy as it goes: its message, marked as the phone's, and the reply.
    let turn = phone.say(&codex_thread, "Reply with exactly this word and nothing else: lighthouse");
    phone.turn_over(&turn);
    let thread = until(&app, &id, "the phone's turn", |thread| {
        said_by_phone(thread, "lighthouse") && replied(thread, "lighthouse") && thread.status == Status::Idle
    });
    assert_eq!(notices(&thread), 0, "Ruddy saw it live: {thread:#?}");

    // 3. A request the phone answers first: Ruddy's card says so, and the command ran.
    let sent = dispatch(
        &app,
        "p",
        "Use the shell to run exactly this command: mkdir made-on-the-phone",
        Choice::Resume { thread_id: id.clone() },
        on_codex("read-only"),
        Vec::new(),
    )
    .unwrap();
    assert_eq!(sent.thread_id, id);
    let mut answered = 0;
    loop {
        let message = phone.heard("a request, or the end of the turn", |message| {
            let method = message["method"].as_str().unwrap_or_default();
            (method.ends_with("requestApproval") && message.get("id").is_some()) || method == "turn/completed"
        });
        if message["method"] == "turn/completed" {
            break;
        }
        until(&app, &id, "Ruddy's card", |thread| thread.status == Status::Waiting);
        phone.to.text(&json!({ "id": message["id"], "result": { "decision": "accept" } }).to_string()).unwrap();
        answered += 1;
    }
    assert!(answered > 0, "Read only asked before the command");
    let thread = until(&app, &id, "the command's turn", |thread| thread.status == Status::Idle);
    let cards: Vec<ApprovalState> =
        thread.items.iter().filter_map(|item| if let Item::Approval { state, .. } = item { Some(*state) } else { None }).collect();
    assert!(!cards.is_empty() && cards.iter().all(|state| *state == ApprovalState::Elsewhere), "{cards:?} {thread:#?}");
    assert!(folder.join("made-on-the-phone").is_dir(), "{thread:#?}");

    // 4. Ruddy away (its phone side off): a turn from the phone is brought in when it comes back.
    phone::set(&app, "codex", false).unwrap();
    gone(&id);
    std::thread::sleep(Duration::from_secs(4));
    let turn = phone.say(&codex_thread, "Reply with exactly this word and nothing else: harbour");
    phone.turn_over(&turn);
    std::thread::sleep(Duration::from_secs(1));
    assert!(!said_by_phone(&current(&app, &id), "harbour"), "Ruddy was away");
    phone::set(&app, "codex", true).unwrap();
    let thread = until(&app, &id, "the turn done away", |thread| {
        said_by_phone(thread, "harbour") && replied(thread, "harbour") && thread.status == Status::Idle
    });
    assert_eq!(notices(&thread), 1, "{thread:#?}");

    // 5. With no run on the thread, the phone begins a turn: Ruddy hears of it and follows it.
    until_phone(&app, "the watcher again", |view| view.codex_state == "unlinked");
    codex::leave_server();
    gone(&id);
    let turn = phone.say(&codex_thread, "Reply with exactly this word and nothing else: meadow");
    let thread = until(&app, &id, "Ruddy following the phone's turn", |thread| said_by_phone(thread, "meadow"));
    println!("followed while {:?}", thread.status);
    phone.turn_over(&turn);
    let thread = until(&app, &id, "the phone's turn, followed", |thread| replied(thread, "meadow") && thread.status == Status::Idle);
    assert_eq!(notices(&thread), 1, "a turn followed live has no line of its own: {thread:#?}");

    // 6. Ruddy's next message carries on after all of them, on the server's connection.
    let sent = dispatch(
        &app,
        "p",
        "List every single word I asked you to reply with in this conversation, separated by spaces, and nothing else.",
        Choice::Resume { thread_id: id.clone() },
        on_codex("read-only"),
        Vec::new(),
    )
    .unwrap();
    assert_eq!(sent.thread_id, id);
    let thread = settled(&app, &id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    let reply = last_reply(&thread).to_lowercase();
    for word in ["pineapple", "lighthouse", "harbour", "meadow"] {
        assert!(reply.contains(word), "{word} in {reply}");
    }
    println!("{:#?}", thread.items);

    phone.call("thread/archive", json!({ "threadId": codex_thread }));
    phone::set(&app, "codex", false).unwrap();
    gone(&id);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
#[ignore = "runs the real Claude Code CLI and turns its remote control on"]
fn phone_claude_threads_reach_the_claude_app_and_wait_there_between_turns() {
    let (app, root) = app_with_a_project();
    phone::start(app.clone(), &root);
    phone::set(&app, "claude", true).unwrap();
    let options = || RunOptions { effort: Some("low".into()), ..Default::default() };
    let open = |thread_id: &str| {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            if let Some((pid, true, true)) = runner::phone_run(&app, thread_id) {
                return pid;
            }
            assert!(Instant::now() < deadline, "the process waits for the phone: {:?}", runner::phone_run(&app, thread_id));
            std::thread::sleep(Duration::from_millis(200));
        }
    };

    // 1. The thread's Claude Code opens a remote session for it, and waits after its turn.
    let id = dispatch(&app, "p", "Ruddy phone test. Reply with exactly this word and nothing else: pineapple", Choice::New, options(), Vec::new())
        .unwrap()
        .thread_id;
    let thread = settled(&app, &id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert!(last_reply(&thread).contains("pineapple"), "{thread:#?}");
    let pid = open(&id);
    let session = thread.phone.as_ref().and_then(|kept| kept.session.clone()).expect("the remote session's id");
    assert!(session.starts_with("cse_"), "{session}");
    assert_eq!(phone::view(&app).claude_threads, 1);

    // 2. The next message goes to the same process.
    dispatch(&app, "p", "Which fruit did you just name? One word.", Choice::Resume { thread_id: id.clone() }, options(), Vec::new()).unwrap();
    let thread = settled(&app, &id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert!(last_reply(&thread).to_lowercase().contains("pineapple"), "{thread:#?}");
    assert_eq!(open(&id), pid);

    // 3. Turned off: the process goes.
    phone::set(&app, "claude", false).unwrap();
    let deadline = Instant::now() + Duration::from_secs(15);
    while runner::phone_run(&app, &id).is_some() {
        assert!(Instant::now() < deadline, "the process never ended");
        std::thread::sleep(Duration::from_millis(100));
    }

    // 4. On again: a new process takes back the same remote session.
    phone::set(&app, "claude", true).unwrap();
    dispatch(&app, "p", "Name that fruit once more, in one word.", Choice::Resume { thread_id: id.clone() }, options(), Vec::new()).unwrap();
    let thread = settled(&app, &id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert!(last_reply(&thread).to_lowercase().contains("pineapple"), "{thread:#?}");
    assert_ne!(open(&id), pid);
    assert_eq!(thread.phone.as_ref().and_then(|kept| kept.session.clone()).as_deref(), Some(session.as_str()));

    phone::set(&app, "claude", false).unwrap();
    let deadline = Instant::now() + Duration::from_secs(15);
    while runner::phone_run(&app, &id).is_some() {
        assert!(Instant::now() < deadline, "the process never ended");
        std::thread::sleep(Duration::from_millis(100));
    }
    let _ = std::fs::remove_dir_all(root);
}

#[test]
#[ignore = "asks Codex's background server for the phone link while the ChatGPT app has it"]
fn phone_codex_stands_down_when_the_chatgpt_app_has_the_link() {
    let (app, root) = app_with_a_project();
    phone::start(app.clone(), &root);
    phone::set(&app, "codex", true).unwrap();
    let view = until_phone(&app, "the link refused", |view| view.codex_state == "elsewhere" || view.codex_state == "connected");
    println!("phone: {view:#?}");
    assert_eq!(view.codex_state, "elsewhere", "{view:#?}");
    assert_eq!(view.codex_error.as_deref(), Some("The ChatGPT app has the phone link"));
    assert!(!phone::serving(), "runs keep to their own process");
    // Ruddy's request for the link is off, so it does not take it when the ChatGPT app reconnects.
    let mut phone = Phone::new();
    let status = phone.call("remoteControl/status/read", json!({}));
    assert_eq!(status["status"], "disabled", "{status}");
    // A new message runs as before, in a process of its own.
    let id = dispatch(&app, "p", "Reply with exactly this word and nothing else: pineapple", Choice::New, on_codex("read-only"), Vec::new())
        .unwrap()
        .thread_id;
    let thread = settled(&app, &id);
    assert!(last_reply(&thread).contains("pineapple"), "{thread:#?}");
    assert!(!codex::on_server(&id));
    gone(&id);
    crate::e2e_codex::archive(&app);
    phone::set(&app, "codex", false).unwrap();
    let _ = std::fs::remove_dir_all(root);
}
