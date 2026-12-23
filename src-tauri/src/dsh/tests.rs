//! Tests for the DeepSeek Harness runner.
//!
//! The first part needs no harness: it replays what DeepSeek Harness 0.2.2-rc.5 sent in a
//! real session (`recorded-0.2.2-rc.5.jsonl`, with the folders renamed), and checks what
//! Ruddy makes of it and what it writes back.
//!
//! The second part runs the harness that is on this machine, so it only runs when asked:
//!
//!     cargo test -- --ignored real_harness
//!
//! It spends nothing and touches nothing of the user's: the harness gets a home of its own
//! and a model that is no model, a few lines of this file that answer on this machine.

// Some tests need a Unix shell: on Windows a few helpers go unused.
#![cfg_attr(windows, allow(dead_code, unused_imports))]

use crate::sys::RealPath;
use super::record::tests::{dir_of, lines_of, session, write_session, Home};
use super::*;
use crate::e2e::{current, last_reply, settled};
use crate::model::{FollowUp, Project};
use crate::store::Store;
use crate::{dispatch, runner, Choice};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use tauri::test::MockRuntime;

const RECORDED_SESSION: &str = "9874f2e8-dc31-413b-a5f6-bfb877658899";
const FLASH: &str = "deepseek-account/deepseek-flash";
const PRO: &str = "deepseek-account/deepseek-v4-pro";

/// Keeps what a run writes to the harness.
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

    /// Every request or note made with this method.
    fn all(&self, method: &str) -> Vec<Value> {
        self.lines().into_iter().filter(|line| line["method"] == method).collect()
    }
}

fn message(id: &str, text: &str) -> Message {
    Message { id: id.into(), text: text.into(), attachments: Vec::new() }
}

fn on(model: &str) -> RunOptions {
    RunOptions { agent: Some(ID.into()), model: Some(model.into()), ..Default::default() }
}

/// A run in the project the recording was made in, which has said hello.
fn a_run(wire: &Wire, opening: Opening, options: RunOptions) -> Run {
    let settings = Settings::from(&options, None).unwrap();
    let mut run = Run::new("/work/project", settings, opening, vec![message("m1", "…")], options);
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

/// Everything the harness sent in the recorded session.
fn recorded() -> Vec<Value> {
    include_str!("recorded-0.2.2-rc.5.jsonl")
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap()["msg"].clone())
        .collect()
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
    static DETAILS: std::cell::RefCell<Vec<(String, details::Detail, Option<Marks>)>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn kept_details() -> Vec<(String, details::Detail, Option<Marks>)> {
    DETAILS.with(|all| all.take())
}

fn shown() -> Vec<(String, usize)> {
    SHOWN.with(|all| all.take())
}

/// Gives the run one message and does to the thread what the run says it means.
/// Returns how the turn ended, if this message ended it.
fn play(run: &mut Run, thread: &mut Thread, message: &Value) -> Option<Outcome> {
    let mut ended = None;
    for effect in run.on_message(message) {
        apply(thread, effect, &mut ended);
    }
    ended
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

/// Plays messages until the thread waits on the user, and returns what is left.
fn play_until_asked<'a>(run: &mut Run, thread: &mut Thread, mut left: &'a [Value]) -> &'a [Value] {
    while let [message, rest @ ..] = left {
        left = rest;
        assert_eq!(play(run, thread, message), None, "the turn ended before it asked");
        if thread.status == Status::Waiting {
            return left;
        }
    }
    panic!("the agent never asked: {thread:#?}");
}

/// Sends the next turn, as a message that waited would be.
fn next_turn(run: &mut Run, thread: &mut Thread, id: &str) {
    let mut ended = None;
    for effect in run.prompt(&[message(id, "…")]) {
        apply(thread, effect, &mut ended);
    }
    assert_eq!(ended, None);
}

/// The steps of a thread, each as the window shows it.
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

fn replies(thread: &Thread) -> Vec<&str> {
    thread
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Text { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

fn thoughts(thread: &Thread) -> Vec<&str> {
    thread
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Thought { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

/// What the agent thought in the recorded session, as the harness sent it.
fn recorded_thoughts() -> Vec<String> {
    recorded()
        .iter()
        .map(|message| &message["params"]["update"])
        .filter(|update| update["sessionUpdate"] == "agent_thought_chunk")
        .map(|update| update["content"]["text"].as_str().unwrap().trim().to_string())
        .collect()
}

/// The approval the thread waits on: its id, title, detail and note.
fn the_approval(thread: &Thread) -> (String, String, String, String) {
    thread
        .items
        .iter()
        .rev()
        .find_map(|item| match item {
            Item::Approval { id, title, detail, note, can_always, state: ApprovalState::Pending, .. } => {
                assert!(!can_always, "the harness has no always");
                Some((id.clone(), title.clone(), detail.clone(), note.clone().unwrap_or_default()))
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("no approval waits in {thread:#?}"))
}

// Its stand-in is a shell script, or its paths are Unix paths.
#[cfg(unix)]
#[test]
fn a_recorded_session_becomes_a_thread_ruddy_can_carry_on() {
    let wire = Wire::default();
    let mut run = a_run(&wire, Opening::New, on(FLASH));
    let mut thread = a_thread();
    let all = recorded();

    // 1. Hello, a new session, and a turn that reads a file and replies.
    let (outcome, left) = play_a_turn(&mut run, &mut thread, &all);
    assert_eq!(outcome, Outcome::Completed);
    assert_eq!(thread.session_id.as_deref(), Some(RECORDED_SESSION));
    assert_eq!(thread.model.as_deref(), Some(FLASH));
    assert_eq!(steps(&thread), ["Read: Read note.txt [Ok]"]);
    assert_eq!(replies(&thread), ["The duck's name is Ruddy."]);
    // The session was already on the model that was picked, so nothing was set.
    let asked: Vec<String> = wire.lines().iter().map(|line| line["method"].as_str().unwrap_or_default().to_string()).collect();
    assert_eq!(asked, ["initialize", "session/new", "session/prompt"]);
    let opened = &wire.all("session/new")[0]["params"];
    assert_eq!((&opened["cwd"], &opened["mcpServers"]), (&json!("/work/project"), &json!([])));
    let prompt = &wire.all("session/prompt")[0]["params"];
    assert_eq!(prompt["sessionId"], RECORDED_SESSION);
    assert_eq!(prompt["prompt"], json!([{ "type": "text", "text": "…" }]));
    // A new session takes its mode from what the process was started with.
    assert_eq!(MODES_SET.lock().unwrap().get(RECORDED_SESSION).map(String::as_str), Some(USUAL_MODE));

    // 2. The agent looks at a picture the user sent: a step, and no picture of the step's own.
    next_turn(&mut run, &mut thread, "m2");
    let (outcome, left) = play_a_turn(&mut run, &mut thread, left);
    assert_eq!(outcome, Outcome::Completed);
    assert_eq!(steps(&thread).last().unwrap(), "Read: Looked at the picture you sent [Ok]");
    assert!(shown().is_empty());
    assert_eq!(*replies(&thread).last().unwrap(), "Red and blue.");

    // 3. A tool of another server returns words and a picture. The picture goes on the step.
    next_turn(&mut run, &mut thread, "m3");
    let (outcome, left) = play_a_turn(&mut run, &mut thread, left);
    assert_eq!(outcome, Outcome::Completed);
    assert_eq!(steps(&thread).last().unwrap(), "mcp__poc-echo__poc_echo: Used mcp__poc-echo__poc_echo [Ok]");
    let pictures = shown();
    assert_eq!(pictures.len(), 1);
    assert!(matches!(&thread.items[thread.items.len() - 2], Item::Tool { id, .. } if *id == pictures[0].0));

    // 4. A file outside the project. The harness refuses, the agent asks for that one step
    //    with a reason of its own, and the thread waits.
    next_turn(&mut run, &mut thread, "m4");
    let left = play_until_asked(&mut run, &mut thread, left);
    assert_eq!(
        steps(&thread)[3..],
        ["Bash: Ran ls -la /work/ [Ok]", "Write: Wrote /work/outside/hello.txt [Error]", "Write: Wrote /work/outside/hello.txt [Running]"]
    );
    let (approval, title, detail, note) = the_approval(&thread);
    assert_eq!(title, "DeepSeek Harness wants to change a file outside this project");
    assert!(detail.starts_with("/work/outside/hello.txt\n\nIts reason: You asked for the file at"), "{detail}");
    assert!(note.contains("no Always"), "{note}");
    run.answer(&approval, Answer::Once).unwrap();
    assert_eq!(wire.last(), json!({ "jsonrpc": "2.0", "id": 0, "result": { "outcome": { "outcome": "selected", "optionId": "allow-once" } } }));
    assert!(run.answer(&approval, Answer::Once).is_err(), "an answer is given once");
    let (outcome, left) = play_a_turn(&mut run, &mut thread, left);
    assert_eq!(outcome, Outcome::Completed);
    assert_eq!(steps(&thread)[5..], ["Write: Wrote /work/outside/hello.txt [Ok]", "Read: Read /work/outside/hello.txt [Ok]"]);

    // 5. Stop. The harness is asked to end the turn, and says it was cancelled.
    next_turn(&mut run, &mut thread, "m5");
    assert!(run.cancel());
    assert_eq!(wire.last(), json!({ "jsonrpc": "2.0", "method": "session/cancel", "params": { "sessionId": RECORDED_SESSION } }));
    let (outcome, left) = play_a_turn(&mut run, &mut thread, left);
    assert_eq!(outcome, Outcome::Interrupted);
    assert!(!run.cancel(), "there is no turn left to stop");
    // Every thought the agent had is in the thread, the stopped turn's too, each once.
    let had = recorded_thoughts();
    assert_eq!(had.len(), 4);
    assert_eq!(thoughts(&thread), had);

    // 6. The session takes the next turn as if nothing had happened.
    next_turn(&mut run, &mut thread, "m6");
    let (outcome, _) = play_a_turn(&mut run, &mut thread, left);
    assert_eq!(outcome, Outcome::Completed);
    assert_eq!(*replies(&thread).last().unwrap(), "OK");
    assert_eq!(wire.all("session/prompt").len(), 6);

    // With nothing waiting, Ruddy closes the session and its end of the pipe.
    run.close();
    assert_eq!(wire.last()["method"], "session/close");
    assert!(run.send(&json!({})).is_err());
}

/// What the harness answers when asked for a session: the model it is on, the models it has,
/// and the thinking levels of the model it is on.
fn options_on(model: (&str, &str), effort: &str, with_account: bool) -> Value {
    let value = |provider: &str, model: &str| json!([provider, model]).to_string();
    let mut routes = vec![json!({ "group": "deepseek-official", "name": "DeepSeek", "options": [
        { "value": value("deepseek-official", "deepseek-v4-flash"), "name": "deepseek-v4-flash" },
    ] })];
    if with_account {
        routes.push(json!({ "group": "deepseek-account", "name": "DeepSeek Account", "options": [
            { "value": value("deepseek-account", "deepseek-flash"), "name": "DeepSeek-V4.1-Flash" },
            { "value": value("deepseek-account", "deepseek-v4-pro"), "name": "DeepSeek-V4-Pro", "description": "Stronger." },
        ] }));
    }
    json!([
        { "id": "model", "name": "Model", "category": "model", "type": "select", "currentValue": value(model.0, model.1), "options": routes },
        { "id": "reasoning_effort", "name": "Reasoning effort", "category": "thought_level", "type": "select", "currentValue": effort,
          "options": [{ "value": "off", "name": "Off" }, { "value": "low", "name": "Low" }, { "value": "high", "name": "High" }, { "value": "max", "name": "Max" }] },
    ])
}

fn hello_answer(images: bool) -> Value {
    json!({ "jsonrpc": "2.0", "id": 1, "result": { "protocolVersion": 1,
        "agentCapabilities": { "promptCapabilities": { "image": images, "audio": false, "embeddedContext": false } }, "authMethods": [] } })
}

#[test]
fn the_model_and_the_thinking_level_are_set_before_the_first_turn() {
    let wire = Wire::default();
    let options = RunOptions { effort: Some("low".into()), ..on(PRO) };
    let mut run = a_run(&wire, Opening::New, options);
    let mut thread = a_thread();
    play(&mut run, &mut thread, &hello_answer(true));
    let opened = json!({ "id": 2, "result": { "sessionId": "s-1", "configOptions": options_on(("deepseek-account", "deepseek-flash"), "high", true) } });
    play(&mut run, &mut thread, &opened);
    assert_eq!(thread.model.as_deref(), Some(FLASH));
    assert_eq!(
        wire.last()["params"],
        json!({ "sessionId": "s-1", "configId": "model", "value": "[\"deepseek-account\",\"deepseek-v4-pro\"]" })
    );
    // The answer says what the session is set to now. The thinking level comes next.
    let on_pro = json!({ "id": 3, "result": { "configOptions": options_on(("deepseek-account", "deepseek-v4-pro"), "high", true) } });
    play(&mut run, &mut thread, &on_pro);
    assert_eq!(thread.model.as_deref(), Some(PRO));
    assert_eq!(wire.last()["params"], json!({ "sessionId": "s-1", "configId": "reasoning_effort", "value": "low" }));
    let at_low = json!({ "id": 4, "result": { "configOptions": options_on(("deepseek-account", "deepseek-v4-pro"), "low", true) } });
    play(&mut run, &mut thread, &at_low);
    assert_eq!(wire.last()["method"], "session/prompt");
    assert_eq!(wire.all("session/set_config_option").len(), 2);
}

#[test]
fn a_pick_the_harness_refuses_ends_the_run_with_its_reason() {
    let wire = Wire::default();
    let mut run = a_run(&wire, Opening::New, on(PRO));
    let mut thread = a_thread();
    play(&mut run, &mut thread, &hello_answer(true));
    play(&mut run, &mut thread, &json!({ "id": 2, "result": { "sessionId": "s-1", "configOptions": options_on(SHIPPED, "high", false) } }));
    let refused = json!({ "id": 3, "error": { "code": -32602, "message": "Invalid params: unknown model option" } });
    assert_eq!(
        play(&mut run, &mut thread, &refused),
        Some(Outcome::Failed("DeepSeek Harness would not take the model that was picked: unknown model option".into()))
    );
    assert!(wire.all("session/prompt").is_empty(), "nothing is sent on a model that was not picked");
}

#[test]
fn a_session_carried_on_is_asked_for_by_its_id_and_keeps_its_own_mode() {
    let wire = Wire::default();
    let mut run = a_run(&wire, Opening::Resume("kept-1".into()), on(FLASH));
    let mut thread = a_thread();
    play(&mut run, &mut thread, &hello_answer(false));
    let asked = &wire.all("session/resume")[0]["params"];
    assert_eq!(asked, &json!({ "sessionId": "kept-1", "cwd": "/work/project", "mcpServers": [] }));
    // The answer names no session: it is the one that was asked for.
    play(&mut run, &mut thread, &json!({ "id": 2, "result": { "configOptions": options_on(("deepseek-account", "deepseek-flash"), "high", true) } }));
    assert_eq!(thread.session_id.as_deref(), Some("kept-1"));
    assert_eq!(wire.last()["method"], "session/prompt");
    // What mode it is in is not learned from carrying it on.
    assert_eq!(MODES_SET.lock().unwrap().get("kept-1"), None);

    let gone = json!({ "id": 2, "error": { "code": -32602, "message": "Invalid params: session cwd does not match: /elsewhere" } });
    let mut other = a_run(&Wire::default(), Opening::Resume("kept-2".into()), on(FLASH));
    play(&mut other, &mut thread, &hello_answer(false));
    assert_eq!(
        play(&mut other, &mut thread, &gone),
        Some(Outcome::Failed("DeepSeek Harness could not carry on this conversation: session cwd does not match: /elsewhere".into()))
    );
}

/// Holds a file open in a process of its own, as the harness holds a session it has open.
struct HeldOpen(std::process::Child);

impl HeldOpen {
    fn new(file: &Path) -> Self {
        #[cfg(unix)]
        let child = crate::sys::command("/bin/sh").arg("-c").arg("exec 3>>\"$0\"; exec sleep 30").arg(file).spawn().unwrap();
        #[cfg(windows)]
        let child = {
            let path = file.to_string_lossy().replace('\'', "''");
            crate::sys::command(crate::sys::system32("WindowsPowerShell\\v1.0\\powershell.exe"))
                .args(["-NoProfile", "-NonInteractive", "-Command"])
                .arg(format!("$f = [IO.File]::Open('{path}', 'Append', 'Write', 'ReadWrite'); Start-Sleep 30"))
                .spawn()
                .unwrap()
        };
        let held = Self(child);
        // A PowerShell can take seconds to start on a busy machine.
        let deadline = Instant::now() + Duration::from_secs(20);
        while !holders(file).iter().any(|holder| holder.pid == held.0.id()) {
            assert!(Instant::now() < deadline, "the file was never held");
            thread::sleep(Duration::from_millis(20));
        }
        held
    }
}

impl Drop for HeldOpen {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

// Its stand-in is a shell script, or its paths are Unix paths.
#[cfg(unix)]
#[test]
fn a_conversation_another_process_has_open_says_who_has_it() {
    let home = Home::new();
    let (_app, cwd) = app_without_a_harness(&home);
    let dir = home.write("held-1", &session("held-1", 1));
    // As the harness answers over ACP: the message says nothing, the details say why.
    let answer = json!({ "id": 2, "error": { "code": -32603, "message": "Internal error", "data": { "details": "session \"held-1\" is already owned by an active write handle" } } });
    let refused = || {
        let wire = Wire::default();
        let settings = Settings::from(&on(FLASH), None).unwrap();
        let mut run = Run::new(&cwd, settings, Opening::Resume("held-1".into()), vec![message("m1", "…")], on(FLASH));
        run.begin(None, Box::new(wire.clone()));
        let mut thread = a_thread();
        play(&mut run, &mut thread, &hello_answer(false));
        play(&mut run, &mut thread, &answer)
    };

    // The process that has it is named, with its number, so it can be found and stopped.
    let sleeper = HeldOpen::new(&dir.join("session.lock"));
    let pid = sleeper.0.id();
    assert_eq!(
        refused(),
        Some(Outcome::Failed(format!("sleep (process {pid}) has this conversation open, so it can’t go on here. Stop it, then try again.")))
    );
    drop(sleeper);
    // Gone by the time it is looked for: someone had it, and may have it again.
    assert_eq!(
        refused(),
        Some(Outcome::Failed("Another DeepSeek Harness has this conversation open, so it can’t go on here. Close it, then try again.".into()))
    );

    // The harness's own app is told from the harness Ruddy runs: both are the same program.
    let app = "/Applications/DeepSeek Harness.app/Contents/MacOS/DeepSeek Harness --expose-internals /Applications/DeepSeek Harness.app/Contents/Resources/app.asar/dsh/node_modules/@deepseek-ai/dsh-desktop-host/lib/index.js /Applications/DeepSeek Harness.app/Contents/Resources/app.asar/dsh /Users/me/.dsh/profiles/desktop";
    let cli = "/Applications/DeepSeek Harness.app/Contents/MacOS/DeepSeek Harness --expose-internals /Applications/DeepSeek Harness.app/Contents/Resources/app.asar/dsh/node_modules/@deepseek-ai/dsh-desktop-host/lib/cli.js --profile acp";
    assert!(is_the_app(app) && !is_the_app(cli));
    let holder = |pid: u32, command: &str| Holder { pid, program: "DeepSeek Harness".into(), command: command.into() };
    assert_eq!(
        held_by(vec![holder(7, cli), holder(8, app)]),
        "The DeepSeek Harness app has this conversation open, so it can’t go on here. Quit the app, then try again."
    );
    assert_eq!(held_by(vec![holder(7, cli)]), "DeepSeek Harness (process 7) has this conversation open, so it can’t go on here. Stop it, then try again.");
    let unnamed = Holder { pid: 9, program: String::new(), command: String::new() };
    assert_eq!(held_by(vec![unnamed]), "Process 9 has this conversation open, so it can’t go on here. Stop it, then try again.");
    // Over its other interface the message says why itself.
    assert_eq!(error_text(&json!({ "code": -32603, "message": "session \"held-1\" is already owned by an active write handle" })), "session \"held-1\" is already owned by an active write handle");
    assert_eq!(error_text(&json!({ "code": -32603, "message": "Internal error" })), "Internal error");
    // Any other refusal is said as the harness said it.
    assert_eq!(held("session cwd does not match: /elsewhere", &cwd, "held-1", None), None);
}

#[cfg(windows)]
#[test]
fn a_process_that_has_a_file_open_is_named_on_windows() {
    let dir = std::env::temp_dir().join(format!("ruddy-held-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("session.lock");
    std::fs::write(&file, "").unwrap();
    let shell = HeldOpen::new(&file);
    let found = holders(&file);
    let holder = found.iter().find(|holder| holder.pid == shell.0.id()).expect("the shell is listed");
    assert_eq!(holder.program.to_lowercase(), "powershell.exe");
    assert!(holder.command.contains("Start-Sleep"), "{}", holder.command);
    drop(shell);
    assert!(holders(&file).is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_harness_app_is_told_by_its_path_on_windows_too() {
    let app = r"C:\Users\me\AppData\Local\Programs\DeepSeek Harness\DeepSeek Harness.exe --expose-internals C:\Users\me\AppData\Local\Programs\DeepSeek Harness\resources\app.asar\dsh\node_modules\@deepseek-ai\dsh-desktop-host\lib\index.js";
    let cli = r"C:\Users\me\AppData\Local\Programs\DeepSeek Harness\DeepSeek Harness.exe C:\Users\me\AppData\Local\Programs\DeepSeek Harness\resources\app.asar\dsh\node_modules\@deepseek-ai\dsh-desktop-host\lib\cli.js --profile acp";
    assert!(is_the_app(app) && !is_the_app(cli));
}

/// A run with a session and a turn under way.
fn a_run_on_a_turn(wire: &Wire, thread: &mut Thread, mode: &str) -> Run {
    let options = RunOptions { mode: Some(mode.into()), ..on(FLASH) };
    let mut run = a_run(wire, Opening::New, options);
    play(&mut run, thread, &hello_answer(true));
    play(&mut run, thread, &json!({ "id": 2, "result": { "sessionId": "s-1", "configOptions": options_on(("deepseek-account", "deepseek-flash"), "high", true) } }));
    assert_eq!(wire.last()["method"], "session/prompt");
    run
}

fn update(update: Value) -> Value {
    json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "sessionId": "s-1", "update": update } })
}

fn asks_leave(request: u64, call: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": request, "method": "session/request_permission", "params": {
        "sessionId": "s-1", "toolCall": { "toolCallId": call },
        "options": [
            { "optionId": "allow-once", "name": "Allow once", "kind": "allow_once" },
            { "optionId": "reject-once", "name": "Reject", "kind": "reject_once" },
        ] } })
}

#[test]
fn each_answer_reaches_the_harness_in_its_own_words_and_stop_answers_what_still_waits() {
    let wire = Wire::default();
    let mut thread = a_thread();
    let mut run = a_run_on_a_turn(&wire, &mut thread, "read-only");
    let command = json!({ "command": "npm install", "description": "Install", "sandbox_permissions": "danger-full-access", "justification": "It needs the network." });
    play(&mut run, &mut thread, &update(json!({ "sessionUpdate": "tool_call", "toolCallId": "c1", "title": "bash", "status": "in_progress", "rawInput": command })));
    play(&mut run, &mut thread, &asks_leave(0, "c1"));
    assert_eq!(thread.status, Status::Waiting);
    let (approval, title, detail, note) = the_approval(&thread);
    assert_eq!(title, "DeepSeek Harness wants to run a command with full access");
    assert_eq!(detail, "npm install\n\nIts reason: It needs the network.");
    assert!(note.starts_with("In Read only, each change is asked for on its own"), "{note}");

    // No: the harness is told so, and fails the step itself.
    run.answer(&approval, Answer::Deny).unwrap();
    assert_eq!(wire.last()["result"], json!({ "outcome": { "outcome": "selected", "optionId": "reject-once" } }));
    let refused = json!({ "sessionUpdate": "tool_call_update", "toolCallId": "c1", "status": "failed", "content": [
        { "type": "content", "content": { "type": "text", "text": "Error: the user rejected escalating this operation" } }] });
    play(&mut run, &mut thread, &update(refused));
    assert_eq!(steps(&thread), ["Bash: Ran npm install [Error]"]);

    // "Always", were the window to send it, is a yes for this one step.
    play(&mut run, &mut thread, &update(json!({ "sessionUpdate": "tool_call", "toolCallId": "c2", "title": "edit", "status": "in_progress",
        "rawInput": { "file_path": "/work/project/src/a.rs", "old_string": "a", "new_string": "b", "sandbox_permissions": "workspace-write", "justification": "You asked." } })));
    play(&mut run, &mut thread, &asks_leave(1, "c2"));
    let (approval, title, detail, _) = the_approval(&thread);
    assert_eq!((title.as_str(), detail.as_str()), ("DeepSeek Harness wants to change a file", "src/a.rs\n\nIts reason: You asked."));
    run.answer(&approval, Answer::Always).unwrap();
    assert_eq!(wire.last(), json!({ "jsonrpc": "2.0", "id": 1, "result": { "outcome": { "outcome": "selected", "optionId": "allow-once" } } }));

    // Stopped while it waits: the request is answered as cancelled, and the turn is asked to end.
    play(&mut run, &mut thread, &update(json!({ "sessionUpdate": "tool_call", "toolCallId": "c3", "title": "write", "status": "in_progress",
        "rawInput": { "file_path": "/elsewhere/b.txt", "content": "b", "sandbox_permissions": "danger-full-access" } })));
    play(&mut run, &mut thread, &asks_leave(2, "c3"));
    assert!(run.cancel());
    let written = wire.lines();
    assert_eq!(written[written.len() - 2]["method"], "session/cancel");
    assert_eq!(written[written.len() - 1], json!({ "jsonrpc": "2.0", "id": 2, "result": { "outcome": { "outcome": "cancelled" } } }));
    assert_eq!(play(&mut run, &mut thread, &json!({ "id": 3, "result": { "stopReason": "cancelled" } })), Some(Outcome::Interrupted));
}

#[test]
fn what_the_agent_says_is_shown_once_however_it_arrives() {
    let wire = Wire::default();
    let mut thread = a_thread();
    let mut run = a_run_on_a_turn(&wire, &mut thread, USUAL_MODE);
    let says = |id: &str, text: &str| update(json!({ "sessionUpdate": "agent_message_chunk", "messageId": id, "content": { "type": "text", "text": text } }));
    // Thinking is a thought of its own, though it carries the id of the message it leads to.
    let thinks = |id: &str, text: &str| update(json!({ "sessionUpdate": "agent_thought_chunk", "messageId": id, "content": { "type": "text", "text": text } }));
    play(&mut run, &mut thread, &thinks("a", "  "));
    play(&mut run, &mut thread, &thinks("a", "Hm."));
    play(&mut run, &mut thread, &says("a", "Hello "));
    play(&mut run, &mut thread, &says("a", "world.\n"));
    play(&mut run, &mut thread, &says("b", "  "));
    play(&mut run, &mut thread, &says("c", "Second."));
    assert_eq!(replies(&thread), ["Hello world.", "Second."]);
    assert_eq!(thoughts(&thread), ["Hm."]);
    assert!(matches!(thread.items[..], [Item::Thought { .. }, Item::Text { .. }, Item::Text { .. }]), "{:#?}", thread.items);
    // Another session's news is not this thread's.
    let theirs = json!({ "method": "session/update", "params": { "sessionId": "s-2",
        "update": { "sessionUpdate": "agent_message_chunk", "messageId": "z", "content": { "type": "text", "text": "Not here." } } } });
    play(&mut run, &mut thread, &theirs);
    assert_eq!(replies(&thread).len(), 2);

    // A command that ran and failed did not do what it set out to, though the harness calls it completed.
    let ran = |id: &str, printed: &str| {
        let begun = json!({ "sessionUpdate": "tool_call", "toolCallId": id, "title": "bash", "status": "in_progress", "rawInput": { "command": "make", "description": "Build" } });
        let over = json!({ "sessionUpdate": "tool_call_update", "toolCallId": id, "status": "completed", "content": [{ "type": "content", "content": { "type": "text", "text": printed } }] });
        [update(begun), update(over)]
    };
    for message in [ran("b1", "[stderr]\nmake: *** No targets.\n[exit code: 2]"), ran("b2", "built\n"), ran("b3", "[exit code: 0]")].iter().flatten() {
        play(&mut run, &mut thread, message);
    }
    assert_eq!(steps(&thread), ["Bash: Ran make [Error]", "Bash: Ran make [Ok]", "Bash: Ran make [Ok]"]);
    // What each printed is kept; the line with its code goes to the card's foot.
    let said: Vec<_> = printed().into_iter().map(|(_, ran)| (ran.output, ran.code)).collect();
    assert_eq!(said, [("[stderr]\nmake: *** No targets.".to_string(), Some(2)), ("built\n".to_string(), Some(0)), (String::new(), Some(0))]);
    let codes: Vec<_> = thread.items.iter().filter_map(|item| match item { Item::Tool { run: Some(run), .. } => Some((run.command.as_str(), run.code)), _ => None }).collect();
    assert_eq!(codes, [("make", Some(2)), ("make", Some(0)), ("make", Some(0))]);
    assert_eq!(super::printed(&["oops", "[exit code: 1]"], ToolState::Error).code, Some(1), "the code may come in a piece of its own");
    assert_eq!(super::printed(&["timed out"], ToolState::Error).code, None, "a failure without a code has none");
    thread.items.retain(|item| !matches!(item, Item::Tool { .. }));

    // A step told about only once it is over still gets its row, and an id used again is a new step.
    let done = |status: &str| json!({ "sessionUpdate": "tool_call", "toolCallId": "call_0", "title": "grep", "status": status, "rawInput": { "pattern": "TODO" } });
    play(&mut run, &mut thread, &update(done("completed")));
    play(&mut run, &mut thread, &update(done("failed")));
    assert_eq!(steps(&thread), ["Grep: Searched for TODO [Ok]", "Grep: Searched for TODO [Error]"]);
    assert!(printed().is_empty() && thread.items.iter().all(|item| !matches!(item, Item::Tool { run: Some(_), .. })), "a search is not a command");
}

#[test]
fn a_turn_that_fails_says_why_and_how_a_turn_ended_is_passed_on() {
    let wire = Wire::default();
    let mut thread = a_thread();
    let mut run = a_run_on_a_turn(&wire, &mut thread, USUAL_MODE);
    let no_key = "Internal error: turn failed: llm-deepseek: no API key for provider route \"deepseek-official\"; store DEEPSEEK_API_KEY";
    let Some(Outcome::Failed(said)) = play(&mut run, &mut thread, &json!({ "id": 3, "error": { "code": -32603, "message": no_key } })) else {
        panic!("the turn failed");
    };
    assert!(said.starts_with("DeepSeek Harness has no sign-in for this model. Open DeepSeek Harness and sign in"), "{said}");
    assert!(said.ends_with("It said: llm-deepseek: no API key for provider route \"deepseek-official\"; store DEEPSEEK_API_KEY"), "{said}");
    assert_eq!(why("Invalid params: a prompt is already in flight for this session"), "a prompt is already in flight for this session");

    // A reply cut short ends the turn all the same, and the thread says so.
    next_turn(&mut run, &mut thread, "m2");
    assert_eq!(play(&mut run, &mut thread, &json!({ "id": 4, "result": { "stopReason": "max_tokens" } })), Some(Outcome::Completed));
    assert!(matches!(thread.items.last(), Some(Item::Notice { text, .. }) if text.contains("cut short")), "{thread:#?}");
    // An answer to a turn that is already over changes nothing.
    assert_eq!(play(&mut run, &mut thread, &json!({ "id": 4, "result": { "stopReason": "end_turn" } })), None);
}

#[test]
fn what_ruddy_does_not_do_for_the_agent_is_refused_so_it_is_not_left_waiting() {
    let wire = Wire::default();
    let mut thread = a_thread();
    let mut run = a_run_on_a_turn(&wire, &mut thread, USUAL_MODE);
    play(&mut run, &mut thread, &json!({ "id": 7, "method": "fs/read_text_file", "params": { "path": "/etc/hosts" } }));
    assert_eq!(wire.last(), json!({ "jsonrpc": "2.0", "id": 7, "error": { "code": -32601, "message": "Not supported by Ruddy." } }));
    assert_eq!(thread.status, Status::Working);
    // A harness that speaks another version of the protocol is not talked to further.
    let mut newer = a_run(&Wire::default(), Opening::New, on(FLASH));
    let said = play(&mut newer, &mut thread, &json!({ "id": 1, "result": { "protocolVersion": 2 } }));
    assert!(matches!(said, Some(Outcome::Failed(why)) if why.contains("newer protocol")));
}

#[test]
fn the_models_offered_are_the_accounts_when_someone_is_signed_in() {
    let both = state(&options_on(SHIPPED, "high", true));
    assert_eq!(both.route, Route::of(SHIPPED.0, SHIPPED.1));
    assert_eq!(both.efforts, ["off", "low", "high", "max"]);
    assert_eq!(both.models.len(), 3);
    let levels = || both.efforts.clone();
    let listing = Listing { models: both.models.iter().map(|model| (model.clone(), levels())).collect(), account: true };
    let offered = offered(&listing);
    let names: Vec<(&str, Option<&str>)> = offered.models.iter().map(|model| (model.name.as_str(), model.value.as_deref())).collect();
    assert_eq!(names, [("DeepSeek-V4.1-Flash", Some(FLASH)), ("DeepSeek-V4-Pro", Some(PRO))]);
    assert_eq!(offered.models[1].description, "Stronger.");
    assert_eq!(offered.models[0].resolved.as_deref(), Some(FLASH));
    // Default is the account's first model, as a run with none picked goes on; its level is the harness's to pick.
    assert_eq!((offered.default_model.as_deref(), offered.default_effort.as_deref()), (Some(FLASH), None));
    assert_eq!(offered.default_source.as_deref(), Some(ACCOUNT_FIRST_FROM));
    assert!(offered.models.iter().all(|model| model.efforts == levels() && !model.fast));
    let modes: Vec<(&str, bool)> = offered.modes.iter().map(|mode| (mode.name.as_str(), mode.risky)).collect();
    assert_eq!(modes, [("Read only", false), ("This project", false), ("Plan", false), ("Full access", true)]);
    assert_eq!(offered.default_mode.as_deref(), Some("workspace-write"));
    // The two of its own commands a thread in Ruddy can use, which it lists to no client.
    let commands: Vec<&str> = offered.commands.iter().map(|command| command.typed.as_str()).collect();
    assert_eq!(commands, ["/goal", "/compact"]);

    // With no account, what the harness lists is all there is: the route that wants a key.
    let alone = state(&options_on(SHIPPED, "high", false));
    let listing = Listing { models: alone.models.into_iter().map(|model| (model, Vec::new())).collect(), account: false };
    let offered = super::offered(&listing);
    assert_eq!(offered.models.len(), 1);
    assert_eq!(offered.models[0].value.as_deref(), Some("deepseek-official/deepseek-v4-flash"));
    assert_eq!(offered.default_model.as_deref(), Some("deepseek-official/deepseek-v4-flash"));
    assert_eq!(offered.default_source.as_deref(), Some(LISTED_FIRST_FROM));

    // A list that is not grouped by route reads the same way, and a value that is no route is passed over.
    let flat = json!([{ "id": "model", "currentValue": "[\"a\",\"b\"]", "options": [
        { "value": "[\"a\",\"b\"]", "name": "" }, { "value": "plain", "name": "Plain" }, { "value": "[\"a b\",\"c\"]", "name": "Odd" }] }]);
    let flat = state(&flat);
    assert_eq!(flat.models.len(), 1);
    assert_eq!((flat.models[0].name.as_str(), flat.models[0].route.value().as_str()), ("b", "a/b"));
    assert!(flat.efforts.is_empty() && flat.effort.is_none());
}

#[test]
fn a_model_is_named_by_its_route_and_only_plain_names_are_passed_on() {
    let route = Route::picked(FLASH).unwrap();
    assert_eq!((route.provider.as_str(), route.model.as_str()), ("deepseek-account", "deepseek-flash"));
    assert_eq!(route.wire(), "[\"deepseek-account\",\"deepseek-flash\"]");
    assert_eq!(Route::listed(&route.wire()), Some(route.clone()));
    // A model may have a slash of its own, as the ones reached through another service do.
    assert_eq!(Route::picked("openrouter/deepseek/deepseek-chat").unwrap().model, "deepseek/deepseek-chat");
    for odd in ["deepseek-flash", "/model", "route/", "a b/c", "a/b c", "--flag/model", "a/\"b\"", "a/b\nc"] {
        assert_eq!(Route::picked(odd), None, "{odd}");
    }
    assert_eq!(Route::listed("[\"only\"]"), None);

    let file = route_patch(&route).unwrap();
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "- id: acp\n  config:\n    provider: \"deepseek-account\"\n    model: \"deepseek-flash\"\n"
    );
    assert!(file.ends_with("routes/deepseek-account_deepseek-flash.yml"), "{}", file.display());
}

#[test]
fn picks_that_are_not_the_harnesss_are_refused() {
    let with = |options: RunOptions| Settings::from(&options, None);
    assert_eq!(with(RunOptions::default()).unwrap(), Settings { route: None, effort: None, mode: "workspace-write" });
    let picked = with(RunOptions { effort: Some("off".into()), mode: Some("read-only".into()), speed: Some("standard".into()), ..on(PRO) }).unwrap();
    assert_eq!((picked.route.unwrap().value().as_str(), picked.effort.as_deref(), picked.mode), (PRO, Some("off"), "read-only"));
    // The model for a run that picked none.
    assert_eq!(Settings::from(&RunOptions::default(), Some(FLASH.into())).unwrap().route.unwrap().value(), FLASH);
    assert!(with(on("opus")).is_err());
    assert!(with(RunOptions { mode: Some("auto".into()), ..Default::default() }).is_err());
    // Plan is Ruddy's name for a way of working, not one of the harness's presets: while it plans it may read.
    let planning = with(RunOptions { mode: Some("plan".into()), ..Default::default() }).unwrap();
    assert_eq!((planning.mode, planning.preset()), ("plan", "read-only"));
    assert_eq!(with(RunOptions::default()).unwrap().preset(), "workspace-write");
    assert!(with(RunOptions { effort: Some("--max".into()), ..Default::default() }).is_err());
    assert!(with(RunOptions { speed: Some("fast".into()), ..Default::default() }).is_err());
}

fn file(kind: AttachmentKind, name: &str, media_type: &str, data: &str) -> Attachment {
    Attachment { kind, name: name.into(), media_type: media_type.into(), data: data.into(), detail: String::new(), thumb: None }
}

#[test]
fn pictures_and_text_go_with_the_message_and_a_pdf_is_refused() {
    let picture = file(AttachmentKind::Image, "shot.png", "image/png", "AAAA");
    let notes = file(AttachmentKind::Text, "notes \"v2\".txt", "text/plain", "line one");
    let sent = Message { id: "m".into(), text: "Look at these.".into(), attachments: vec![picture.clone(), notes] };
    assert_eq!(
        Value::Array(blocks(&[sent, message("n", "And this.")], true).unwrap()),
        json!([
            { "type": "image", "data": "AAAA", "mimeType": "image/png" },
            { "type": "text", "text": "<attachment name=\"notes 'v2'.txt\">\nline one\n</attachment>\n\n" },
            { "type": "text", "text": "Look at these.\n\n" },
            { "type": "text", "text": "And this." },
        ])
    );
    // A model that reads no pictures is not sent one.
    let only = Message { id: "m".into(), text: String::new(), attachments: vec![picture] };
    let refused = blocks(std::slice::from_ref(&only), false).unwrap_err();
    assert!(refused.contains("cannot read pictures") && refused.contains("shot.png"), "{refused}");
    assert_eq!(blocks(&[only], true).unwrap().len(), 1);

    let pdf = file(AttachmentKind::Pdf, "spec.pdf", "application/pdf", "JVBERi0=");
    let refused = check(std::slice::from_ref(&pdf)).unwrap_err();
    assert!(refused.contains("spec.pdf") && refused.contains("cannot read PDFs"), "{refused}");
    assert!(blocks(&[Message { id: "m".into(), text: "Read it.".into(), attachments: vec![pdf] }], true).is_err());
}

// Its stand-in is a shell script, or its paths are Unix paths.
#[cfg(unix)]
#[test]
fn steps_are_worded_as_claude_codes_are() {
    let said = |tool: &str, input: Value| {
        let step = step(tool, &input, "/work/project", Some("localhost:1420"));
        (step.name, step.summary)
    };
    let is = |tool: &str, input: Value, name: &str, summary: &str| assert_eq!(said(tool, input), (name.to_string(), summary.to_string()));
    is("read", json!({ "file_path": "/work/project/src/a.rs" }), "Read", "Read src/a.rs");
    is("read", json!({ "file_path": "note.txt" }), "Read", "Read note.txt");
    is("read_image", json!({ "file_path": "/work/project/shot.png" }), "Read", "Read shot.png");
    is("read_image", json!({ "file_path": "/home/me/.dsh/attachments/v1/objects/11/117491" }), "Read", "Looked at the picture you sent");
    is("write", json!({ "file_path": "/work/project/a.txt", "content": "a" }), "Write", "Wrote a.txt");
    is("edit", json!({ "file_path": "/elsewhere/a.txt" }), "Edit", "Edited /elsewhere/a.txt");
    is("bash", json!({ "command": "npm test -- gateway\necho done", "description": "Run the tests" }), "Bash", "Ran npm test -- gateway");
    is("glob", json!({ "pattern": "**/*.rs" }), "Grep", "Searched for **/*.rs");
    is("grep", json!({ "pattern": "TODO", "path": "src" }), "Grep", "Searched for TODO");
    is("web_fetch", json!({ "url": "https://example.test/a" }), "WebFetch", "Fetched https://example.test/a");
    is("todo_write", json!({ "todos": [] }), "TodoWrite", "Updated its task list");
    is("subagent", json!({ "description": "Look for the cause", "prompt": "…" }), "Agent", "Started a helper: Look for the cause");
    is("working_directory", json!({ "cd": "/work/project/src" }), "Bash", "Moved to src");
    is("working_directory", json!({}), "Bash", "Checked which folder it is in");
    is("job_kill", json!({ "job_id": "j1" }), "Bash", "Stopped a command it left running");
    // The browser Ruddy gave the run says what it did, as it does for the other agents.
    is("mcp__ruddy-browser__browser_navigate", json!({ "url": "http://localhost:1420/" }), "mcp__ruddy-browser__browser_navigate", "Opened localhost:1420");
    is("mcp__ruddy-browser__browser_take_screenshot", json!({}), "mcp__ruddy-browser__browser_take_screenshot", "Took a screenshot localhost:1420");
    is("mcp__other__grab_screenshot", json!({}), "mcp__other__grab_screenshot", "Took a screenshot");
    is("mcp__other__do", json!({}), "mcp__other__do", "Used mcp__other__do");

    // A page the agent writes can be opened in the Page tab.
    let page = step("write", &json!({ "file_path": "docs/page.html" }), "/work/project", None).page;
    assert_eq!(page, Some(Page::File { path: "/work/project/docs/page.html".into() }));
    assert_eq!(step("write", &json!({ "file_path": "src/main.rs" }), "/work/project", None).page, None);
}

// Its stand-in is a shell script, or its paths are Unix paths.
#[cfg(unix)]
#[test]
fn an_approval_says_what_is_wanted_where_and_why() {
    let asked = |tool: &str, input: Value, mode: &str| {
        let wanted = wanted(tool, &input, "/work/project", mode);
        (wanted.title, wanted.detail, wanted.tool)
    };
    let full = "danger-full-access";
    assert_eq!(
        asked("write", json!({ "file_path": "/work/infra/deploy.sh", "sandbox_permissions": full, "justification": " It is in another folder. " }), USUAL_MODE),
        ("DeepSeek Harness wants to change a file outside this project".into(), "/work/infra/deploy.sh\n\nIts reason: It is in another folder.".into(), "Write".into())
    );
    assert_eq!(
        asked("edit", json!({ "file_path": "src/a.rs", "sandbox_permissions": "workspace-write" }), "read-only"),
        ("DeepSeek Harness wants to change a file".into(), "src/a.rs".into(), "Edit".into())
    );
    assert_eq!(
        asked("bash", json!({ "command": "mkdir out", "sandbox_permissions": "workspace-write", "justification": "To build." }), "read-only").0,
        "DeepSeek Harness wants to run a command that changes this project"
    );
    assert_eq!(asked("bash", json!({ "command": "curl example.test", "sandbox_permissions": full }), USUAL_MODE).0, "DeepSeek Harness wants to run a command with full access");
    let other = asked("web_fetch", json!({ "url": "https://example.test", "sandbox_permissions": full }), USUAL_MODE);
    assert_eq!(other.0, "DeepSeek Harness wants to use web_fetch with more access");
    assert!(other.1.contains("example.test"), "{}", other.1);
}

/// The window and the backend name these the same way, or the picks never arrive.
#[test]
fn the_window_and_the_backend_agree_on_the_names() {
    let sent = r#"{"agent":"dsh","model":"deepseek-account/deepseek-flash","effort":"off","mode":"workspace-write","speed":null}"#;
    let options: RunOptions = serde_json::from_str(sent).unwrap();
    assert_eq!(options.agent.as_deref(), Some(ID));
    assert!(Settings::from(&options, None).is_ok());
    assert!(crate::runner::is_model_name(FLASH), "the model's value is one a thread can carry");

    // Settings reads `app` to know that this agent is signed in and out in an app of its own.
    let status = serde_json::to_value(AgentStatus { id: ID.into(), name: NAME.into(), app: Some(NAME.into()), ..Default::default() }).unwrap();
    assert_eq!((&status["id"], &status["app"]), (&json!("dsh"), &json!("DeepSeek Harness")));
    // The other agents say nothing of the kind.
    let other = serde_json::to_value(AgentStatus::default()).unwrap();
    assert!(other.get("app").is_none());

    // A message that waits for a turn to end is `held`, with a line of its own in the window.
    assert_eq!(serde_json::to_value(FollowUp::Held).unwrap(), "held");
}

// ---- The harness's own commands, which run on its other interface ----

/// A run that has said hello on the interface a message goes through: the usual one, or the
/// other for a command of the harness's and for a turn in plan mode.
fn a_run_for(wire: &Wire, opening: Opening, options: RunOptions, text: &str) -> Run {
    let settings = Settings::from(&options, None).unwrap();
    let messages = vec![message("m1", text)];
    let face = face_for(&messages, settings.mode);
    let mut run = Run::new("/work/project", settings, opening, messages, options);
    run.face = face;
    run.begin(None, Box::new(wire.clone()));
    run
}

/// The command a run said last.
fn said(wire: &Wire) -> String {
    let last = wire.last();
    assert_eq!(last["method"], "session/query", "{last}");
    last["params"]["contentBlocks"][0]["text"].as_str().unwrap_or_default().to_string()
}

/// The harness takes a command: under `id`, as `command`, with what it says of it.
fn taken(id: u64, command: &str, says: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": { "kind": "command", "execution": { "commandId": command, "result": { "kind": "success", "text": says } } } })
}

fn refused(id: u64, command: &str, says: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": { "kind": "command", "execution": { "commandId": command, "result": { "kind": "error", "text": says } } } })
}

/// A line of the session's record, as the other interface passes it on.
fn line(session: &str, seq: u64, kind: &str, data: Value) -> Value {
    json!({ "jsonrpc": "2.0", "method": "session.event", "params": { "sessionId": session, "event": { "type": kind, "seq": seq, "time": 0, "data": data } } })
}

fn in_a_turn(session: &str, running: bool) -> Value {
    json!({ "jsonrpc": "2.0", "method": "session.status", "params": { "sessionId": session, "status": if running { "running" } else { "idle" } } })
}

fn work_over(session: &str, command: &str, reason: &str, last: &str) -> Value {
    json!({ "jsonrpc": "2.0", "method": "session.query.completed", "params": { "sessionId": session, "commandId": command, "finishReason": reason, "finalResponse": last } })
}

fn goal_line(session: &str, seq: u64, operation: &str, phase: &str, objective: &str) -> Value {
    let goal = json!({ "id": "goal-1", "revision": seq, "objective": objective, "phase": phase, "maxGoalRounds": 256 });
    line(session, seq, "goal/change", json!({ "kind": "goal/change", "version": 1, "operation": operation, "goal": goal, "roundsStarted": 0 }))
}

fn spoken(session: &str, seq: u64, words: &str) -> Value {
    let message = json!({ "role": "assistant", "id": format!("a{seq}"), "content": [{ "type": "reasoning", "text": "…" }, { "type": "text", "text": words }] });
    line(session, seq, "assistant/message", json!({ "turn": 1, "step": 1, "message": message, "usage": { "inputTokens": 900, "outputTokens": 100, "totalTokens": 1000 } }))
}

/// A run that works towards a goal in the session `session`, the harness having taken the
/// goal as `cmd-1`. The session's mode is known, so nothing is said of it.
fn a_run_on_a_goal(wire: &Wire, thread: &mut Thread, session: &str) -> Run {
    MODES_SET.lock().unwrap().insert(session.to_string(), "workspace-write".to_string());
    let mut run = a_run_for(wire, Opening::Resume(session.into()), on(FLASH), "/goal all tests pass");
    play(&mut run, thread, &json!({ "id": 1, "result": { "serverInfo": {} } }));
    play(&mut run, thread, &json!({ "id": 2, "result": {} }));
    assert_eq!(said(wire), "/goal clear");
    play(&mut run, thread, &taken(3, "cmd-0", "No goal to clear."));
    assert_eq!(said(wire), "/goal all tests pass");
    play(&mut run, thread, &goal_line(session, 30, "create", "active", "all tests pass"));
    assert_eq!(play(&mut run, thread, &taken(4, "cmd-1", "Goal created")), None);
    play(&mut run, thread, &in_a_turn(session, true));
    play(&mut run, thread, &line(session, 31, "turn/start", json!({ "turn": 1 })));
    run
}

#[test]
fn thinking_in_a_message_of_the_other_interface_is_shown_where_it_was_written() {
    let wire = Wire::default();
    let mut thread = a_thread();
    let mut run = a_run_on_a_goal(&wire, &mut thread, "t-1");
    thread.items.clear();
    let blocks = json!([
        { "type": "reasoning", "text": "First, the tests.\n" },
        { "type": "text", "text": "Running them." },
        { "type": "reasoning", "text": "   " },
        { "type": "reasoning", "text": "Two failed." },
    ]);
    let message = json!({ "role": "assistant", "id": "a32", "content": blocks });
    let written = line("t-1", 32, "assistant/message", json!({ "turn": 1, "step": 1, "message": message }));
    play(&mut run, &mut thread, &written);
    assert_eq!(thoughts(&thread), ["First, the tests.", "Two failed."]);
    assert_eq!(replies(&thread), ["Running them."]);
    assert!(matches!(thread.items[..], [Item::Thought { .. }, Item::Text { .. }, Item::Thought { .. }]), "{:#?}", thread.items);
    // The same message told again changes nothing of its thoughts.
    play(&mut run, &mut thread, &written);
    assert_eq!(thoughts(&thread), ["First, the tests.", "Two failed."]);
    // What `spoken` sends: its thinking is shown, then its words.
    play(&mut run, &mut thread, &spoken("t-1", 33, "All pass."));
    assert_eq!(thoughts(&thread).last(), Some(&"…"));
    assert_eq!(replies(&thread).last(), Some(&"All pass."));
}

#[test]
fn a_message_is_a_command_of_the_harnesss_only_when_it_is_nothing_else() {
    let work = |text: &str| command(&[message("m", text)]);
    assert_eq!(work("/goal all tests pass"), Some(Work::Goal("all tests pass".into())));
    assert_eq!(work("  /goal   Keep the Build green\nand say so "), Some(Work::Goal("Keep the Build green\nand say so".into())));
    assert_eq!(work("/goal resume"), Some(Work::GoalOn));
    assert_eq!(work("/goal pause"), Some(Work::GoalWord("pause")));
    for word in ["clear", "stop", "off", "reset", "none", "cancel", "CLEAR"] {
        assert_eq!(work(&format!("/goal {word}")), Some(Work::GoalWord("clear")), "{word}");
    }
    assert_eq!(work("/compact"), Some(Work::Compact(None)));
    assert_eq!(work(" /compact  \n"), Some(Work::Compact(None)));
    assert_eq!(work("/compact now"), Some(Work::Compact(Some("now".into()))));
    assert_eq!(work("/compact\nkeep the API\nnames "), Some(Work::Compact(Some("keep the API\nnames".into()))));
    assert!(is_command("/compact now") && !is_command("/compactor now"));
    // Not one: nothing after it, another word, a path.
    for text in ["/goal", "/goalkeeper saves", "/compactor now", "/compact/now", "/status", "/goals/are/here", "the /goal is near"] {
        assert_eq!(work(text), None, "{text}");
    }
    // With a file, the words go to the agent as they are. Two messages are no command either.
    let mut with_file = message("m", "/goal read this");
    with_file.attachments.push(file(AttachmentKind::Text, "notes.txt", "text/plain", "notes"));
    assert_eq!(command(&[with_file]), None);
    assert_eq!(command(&[message("a", "/compact"), message("b", "and then this")]), None);

    // Which interface a turn goes through.
    assert_eq!(face_for(&[message("m", "hello")], "workspace-write"), Face::Acp);
    assert_eq!(face_for(&[message("m", "hello")], "plan"), Face::Sdk(Work::Plan));
    assert_eq!(face_for(&[message("m", "/compact")], "plan"), Face::Sdk(Work::Compact(None)));
    assert_eq!(face_for(&[message("m", "/goal x")], "read-only"), Face::Sdk(Work::Goal("x".into())));
}

#[test]
fn a_goal_is_kept_as_the_harness_tells_of_it() {
    let options = on(PRO);
    let told = |phase: &str| json!({ "id": "goal-1", "revision": 2, "objective": " all tests pass ", "phase": phase, "maxGoalRounds": 256 });
    let active = goal_from(&told("active"), None, &options, None).unwrap();
    assert_eq!((active.text.as_str(), &active.state, &active.note), ("all tests pass", &GoalState::Active, &None));
    assert_eq!(active.options, options, "carrying it on uses what it was set with");

    // What it has taken, when it began and what it was set with stay while its words do.
    let kept = Goal { tokens: 2_000, secs: 90, since: 5, note: Some("You pressed Stop.".into()), ..active.clone() };
    let paused = goal_from(&told("paused"), Some(&kept), &on(FLASH), None).unwrap();
    assert_eq!((paused.state, paused.tokens, paused.secs, paused.since), (GoalState::Paused, 2_000, 90, 5));
    assert_eq!(paused.note.as_deref(), Some("You pressed Stop."));
    assert_eq!(paused.options, options);
    assert_eq!(goal_from(&told("paused"), None, &options, Some("You pressed Stop.")).unwrap().note.as_deref(), Some("You pressed Stop."));
    assert_eq!(goal_from(&told("complete"), Some(&kept), &options, None).unwrap().state, GoalState::Met);

    // One the harness will not go on with says why.
    let mut blocked = told("blocked");
    blocked["blockedReason"] = json!({ "code": "round-limit", "message": "Goal round limit reached." });
    let stuck = goal_from(&blocked, None, &options, None).unwrap();
    assert_eq!((stuck.state, stuck.note.as_deref()), (GoalState::Stuck, Some("It has taken the 256 rounds it may.")));
    blocked["blockedReason"] = json!({ "code": "model-reported", "message": "The deploy key is missing.\nAsk for one." });
    assert_eq!(goal_from(&blocked, None, &options, None).unwrap().note.as_deref(), Some("The deploy key is missing."));
    // Another goal starts its own count.
    let other = json!({ "objective": "ship it", "phase": "active" });
    assert_eq!(goal_from(&other, Some(&kept), &options, None).unwrap().tokens, 0);
    assert_eq!(goal_from(&json!({ "phase": "active" }), None, &options, None), None);

    assert_eq!(compact_note("Compacted 7 history items (~539 tokens)."), "Conversation compacted: about 539 tokens of it are now a summary.");
    assert_eq!(compact_note("Compacted 120 history items (~84210 tokens)."), "Conversation compacted: about 84.2k tokens of it are now a summary.");
    assert_eq!(compact_note("No compactable history yet."), "There is nothing to shorten yet.");
    assert_eq!(compact_note("Something else."), "Something else.");
}

#[test]
fn a_goal_is_set_on_the_other_interface_and_worked_towards_until_the_harness_says_it_is_over() {
    let wire = Wire::default();
    let mut thread = a_thread();
    let options = RunOptions { effort: Some("high".into()), ..on(PRO) };
    let mut run = a_run_for(&wire, Opening::Resume("g-1".into()), options, "/goal all tests pass");
    // What it is told first: where, on which model, and that Ruddy answers for approvals and questions.
    assert_eq!(wire.last()["method"], "initialize");
    assert_eq!(
        wire.last()["params"],
        json!({ "cwd": "/work/project", "provider": "deepseek-account", "model": "deepseek-v4-pro", "approvalRequests": true,
            "capabilities": { "userQuestions": true }, "reasoningEffort": "high" })
    );
    play(&mut run, &mut thread, &json!({ "id": 1, "result": { "serverInfo": { "name": "deepseek-harness-sdk-runtime" } } }));
    assert_eq!((wire.last()["method"].as_str(), &wire.last()["params"]), (Some("session/resume"), &json!({ "sessionId": "g-1" })));
    play(&mut run, &mut thread, &json!({ "id": 2, "result": {} }));
    assert_eq!((thread.session_id.as_deref(), thread.model.as_deref()), (Some("g-1"), Some(PRO)));

    // A session whose mode Ruddy does not know is taken out of plan mode and put in the one picked.
    assert_eq!(said(&wire), "/plan off");
    play(&mut run, &mut thread, &taken(3, "cmd-a", "Plan mode off."));
    assert_eq!(said(&wire), "/permission workspace-write");
    play(&mut run, &mut thread, &taken(4, "cmd-b", "preset workspace-write"));
    assert_eq!(MODES_SET.lock().unwrap().get("g-1").map(String::as_str), Some("workspace-write"));
    // The harness keeps one goal: what it had is cleared, then this one is set.
    assert_eq!(said(&wire), "/goal clear");
    play(&mut run, &mut thread, &taken(5, "cmd-c", "No goal to clear."));
    assert_eq!(said(&wire), "/goal all tests pass");
    assert!(run.prompting);

    // The goal is in the session's record before the command is answered.
    play(&mut run, &mut thread, &goal_line("g-1", 30, "create", "active", "all tests pass"));
    let goal = thread.goal.clone().expect("the thread has the goal");
    assert_eq!((goal.text.as_str(), goal.state), ("all tests pass", GoalState::Active));
    assert_eq!(play(&mut run, &mut thread, &taken(6, "cmd-1", "Goal created\nStatus: active")), None);

    // A round: what the agent says and does is shown, and what it took is counted to the goal.
    play(&mut run, &mut thread, &in_a_turn("g-1", true));
    play(&mut run, &mut thread, &line("g-1", 31, "turn/start", json!({ "turn": 4 })));
    // Another session of the same process, a helper's, is not the thread's.
    play(&mut run, &mut thread, &spoken("helper", 2, "I am the helper."));
    play(&mut run, &mut thread, &spoken("g-1", 35, "Two tests still fail."));
    assert_eq!(replies(&thread), ["Two tests still fail."]);
    assert_eq!(thread.tokens.as_ref().map(|count| count.context), Some(1000));
    assert_eq!(thread.goal.as_ref().unwrap().tokens, 1000);
    play(&mut run, &mut thread, &line("g-1", 36, "tool/call", json!({ "turn": 4, "step": 2, "callId": "c1", "name": "bash", "arguments": "{\"command\":\"cargo test\"}" })));
    let printed = json!({ "role": "tool", "toolCallId": "c1", "content": [{ "type": "text", "text": "ok\n[exit code: 0]" }], "isError": false });
    play(&mut run, &mut thread, &line("g-1", 37, "tool/result", json!({ "turn": 4, "step": 2, "message": printed })));
    assert_eq!(steps(&thread), ["Bash: Ran cargo test [Ok]"]);
    play(&mut run, &mut thread, &line("g-1", 40, "turn/end", json!({ "turn": 4, "reason": { "kind": "completed" } })));
    assert_eq!(thread.leaf.as_deref(), Some("40"), "a later fork can be cut where the round ended");
    // Between rounds the agent is idle for a moment. The work is not over: the harness has not said so.
    assert_eq!(play(&mut run, &mut thread, &in_a_turn("g-1", false)), None);

    // The round in which the agent says the goal is met.
    play(&mut run, &mut thread, &in_a_turn("g-1", true));
    play(&mut run, &mut thread, &line("g-1", 41, "turn/start", json!({ "turn": 5 })));
    play(&mut run, &mut thread, &goal_line("g-1", 50, "complete", "complete", "all tests pass"));
    play(&mut run, &mut thread, &spoken("g-1", 52, "All tests pass now."));
    assert_eq!(play(&mut run, &mut thread, &line("g-1", 55, "turn/end", json!({ "turn": 5, "reason": { "kind": "completed" } }))), None);
    assert_eq!(play(&mut run, &mut thread, &in_a_turn("g-1", false)), None);
    assert_eq!(play(&mut run, &mut thread, &work_over("g-1", "cmd-a", "completed", "Plan mode off.")), None, "another command's end is not this one's");
    assert_eq!(play(&mut run, &mut thread, &work_over("g-1", "cmd-1", "completed", "All tests pass now.")), Some(Outcome::Completed));
    let goal = thread.goal.clone().unwrap();
    assert_eq!((goal.state, goal.tokens, thread.leaf.as_deref()), (GoalState::Met, 2000, Some("55")));
    // Once its work is over the process is asked to go.
    run.close();
    assert_eq!(wire.last(), json!({ "jsonrpc": "2.0", "id": 7, "method": "shutdown" }));
}

#[test]
fn stop_holds_a_goal_and_the_strip_clears_one_without_calling_it_a_stop() {
    // Stop: the other interface has no call that ends a turn, so the goal is held, which cuts the round.
    let wire = Wire::default();
    let mut thread = a_thread();
    let mut run = a_run_on_a_goal(&wire, &mut thread, "g-2");
    run.stopped = true;
    assert!(run.cancel());
    assert_eq!(said(&wire), "/goal pause");
    play(&mut run, &mut thread, &goal_line("g-2", 33, "pause", "paused", "all tests pass"));
    let goal = thread.goal.clone().unwrap();
    assert_eq!((goal.state, goal.note.as_deref()), (GoalState::Paused, Some("You pressed Stop.")));
    play(&mut run, &mut thread, &line("g-2", 34, "turn/end", json!({ "turn": 1, "reason": { "kind": "aborted", "reason": { "kind": "user" } } })));
    play(&mut run, &mut thread, &in_a_turn("g-2", false));
    assert_eq!(play(&mut run, &mut thread, &work_over("g-2", "cmd-1", "aborted", "")), Some(Outcome::Interrupted));

    // Clear, on the strip: the same end from the harness, and no Stop in the thread.
    let wire = Wire::default();
    let mut thread = a_thread();
    let mut run = a_run_on_a_goal(&wire, &mut thread, "g-3");
    assert!(run.goal_word("clear"));
    assert_eq!(said(&wire), "/goal clear");
    play(&mut run, &mut thread, &line("g-3", 33, "goal/change", json!({ "kind": "goal/change", "version": 1, "operation": "clear", "cleared": { "id": "goal-1", "revision": 2 } })));
    assert_eq!(thread.goal, None);
    play(&mut run, &mut thread, &line("g-3", 34, "turn/end", json!({ "turn": 1, "reason": { "kind": "aborted", "reason": { "kind": "user" } } })));
    play(&mut run, &mut thread, &in_a_turn("g-3", false));
    assert_eq!(play(&mut run, &mut thread, &work_over("g-3", "cmd-1", "aborted", "")), Some(Outcome::Completed));
    assert!(!run.goal_word("clear"), "a run whose work is over has no goal to say a word to");

    // A turn that fails: the run fails with the harness's reason, and the goal waits to be carried on.
    let wire = Wire::default();
    let mut thread = a_thread();
    let mut run = a_run_on_a_goal(&wire, &mut thread, "g-4");
    let failed = json!({ "kind": "error", "error": { "message": "llm-deepseek: no API key for provider route \"deepseek-official\"", "code": "MISSING_CREDENTIAL" } });
    play(&mut run, &mut thread, &line("g-4", 34, "turn/end", json!({ "turn": 1, "reason": failed })));
    play(&mut run, &mut thread, &in_a_turn("g-4", false));
    let ended = play(&mut run, &mut thread, &work_over("g-4", "cmd-1", "error", "Goal execution stopped before reaching a terminal state."));
    assert!(matches!(&ended, Some(Outcome::Failed(why)) if why.starts_with("DeepSeek Harness has no sign-in for this model.")), "{ended:?}");
    let goal = thread.goal.clone().unwrap();
    assert_eq!((goal.state, goal.note.as_deref()), (GoalState::Paused, Some("Its last turn did not finish.")));

    // A goal the harness will not go on with is no failure of the run: the strip says why.
    let wire = Wire::default();
    let mut thread = a_thread();
    let mut run = a_run_on_a_goal(&wire, &mut thread, "g-5");
    let mut blocked = goal_line("g-5", 33, "block", "blocked", "all tests pass");
    blocked["params"]["event"]["data"]["goal"]["blockedReason"] = json!({ "code": "model-reported", "message": "It needs your deploy key." });
    play(&mut run, &mut thread, &blocked);
    play(&mut run, &mut thread, &line("g-5", 34, "turn/end", json!({ "turn": 1, "reason": { "kind": "completed" } })));
    play(&mut run, &mut thread, &in_a_turn("g-5", false));
    assert_eq!(play(&mut run, &mut thread, &work_over("g-5", "cmd-1", "error", "I cannot go on.")), Some(Outcome::Completed));
    let goal = thread.goal.clone().unwrap();
    assert_eq!((goal.state, goal.note.as_deref()), (GoalState::Stuck, Some("It needs your deploy key.")));
}

#[test]
fn a_run_that_works_towards_a_goal_takes_a_message_and_a_word_for_the_goal() {
    let wire = Wire::default();
    let mut thread = a_thread();
    let mut run = a_run_on_a_goal(&wire, &mut thread, "g-6");
    let waits = |id: &str, text: &str| Item::User {
        id: id.into(),
        at: 0,
        text: text.into(),
        attachments: Vec::new(),
        follow_up: Some(FollowUp::Held),
        steered: false,
        after: None,
        turn_id: None,
        lead: None,
        by: None,
        device: None,
        about: Vec::new(),
        team_note: Vec::new(), team_shown: Vec::new(),
    };
    let held = |thread: &Thread| -> Vec<String> {
        let waiting = thread.items.iter().filter_map(|item| match item {
            Item::User { id, follow_up: Some(_), .. } => Some(id.clone()),
            _ => None,
        });
        waiting.collect()
    };

    // A message goes to the harness now, which reads it when the round is over.
    thread.items.push(waits("m2", "also fix the lint"));
    assert!(run.hand(&message("m2", "also fix the lint")));
    let sent = wire.last();
    assert_eq!(sent["method"], "session/prompt");
    assert_eq!(sent["params"], json!({ "sessionId": "g-6", "contentBlocks": [{ "type": "text", "text": "also fix the lint" }] }));
    assert_eq!(held(&thread), ["m2"]);
    play(&mut run, &mut thread, &json!({ "id": 5, "result": { "messageId": "x" } }));
    assert!(held(&thread).is_empty(), "the agent has it from here on");

    // A goal set anew is the same goal with other words. Clear and pause are passed on as they are.
    thread.items.push(waits("m3", "/goal all tests and lints pass"));
    assert!(run.hand(&message("m3", "/goal all tests and lints pass")));
    assert_eq!(said(&wire), "/goal edit all tests and lints pass");
    play(&mut run, &mut thread, &goal_line("g-6", 38, "edit", "active", "all tests and lints pass"));
    play(&mut run, &mut thread, &taken(6, "cmd-2", "Goal updated"));
    assert!(held(&thread).is_empty());
    assert_eq!(thread.goal.as_ref().unwrap().text, "all tests and lints pass");
    assert!(run.hand(&message("m4", "/goal pause")));
    assert_eq!(said(&wire), "/goal pause");
    // What the harness refuses is said in the thread.
    play(&mut run, &mut thread, &refused(7, "cmd-3", "The goal command is not valid for the current state. Run /goal to view available commands."));
    assert_eq!(notices(&thread).last().copied(), Some("The goal command is not valid for the current state. Run /goal to view available commands."));

    // What the run cannot do now waits in the thread for it to end: a compaction, a file the harness does not read.
    let before = wire.lines().len();
    assert!(!run.hand(&message("m5", "/compact")));
    let mut with_pdf = message("m6", "read this");
    with_pdf.attachments.push(file(AttachmentKind::Pdf, "a.pdf", "application/pdf", "JVBERi0="));
    assert!(!run.hand(&with_pdf));
    assert_eq!(wire.lines().len(), before);

    // A run on the usual interface hands nothing over: the harness takes nothing mid-turn there.
    let usual = Wire::default();
    let mut other = a_thread();
    let mut run = a_run_on_a_turn(&usual, &mut other, "workspace-write");
    let before = usual.lines().len();
    assert!(!run.hand(&message("m2", "hello")));
    assert_eq!(usual.lines().len(), before);
}

/// What the harness asks when the agent puts a plan up for review.
fn review(request: &str, session: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": request, "method": "user-question/ask", "params": { "requestId": format!("q-{request}"), "sessionId": session, "questions": [{
        "id": "plan-review", "header": "Plan review", "question": "Approve this plan and leave plan mode?", "detail": "# Plan\n\n1. Move it.\n",
        "options": [{ "label": "Approve", "description": "Leave plan mode." }, { "label": "Keep planning", "description": "Stay in plan mode." }],
        "intent": { "kind": "plan-review", "approve": "Approve", "callId": "c1" } }] } })
}

/// A run in plan mode on a new session, the harness having taken the turn as `cmd-1`. Returns the session.
fn a_run_that_plans(wire: &Wire, thread: &mut Thread) -> (Run, String) {
    let options = RunOptions { mode: Some("plan".into()), ..on(FLASH) };
    let mut run = a_run_for(wire, Opening::New, options, "Plan the move");
    play(&mut run, thread, &json!({ "id": 1, "result": { "serverInfo": {} } }));
    // A new session is made under an id Ruddy picks, at the first thing the harness is told.
    let session = thread.session_id.clone().expect("the session has an id before the harness is asked for one");
    assert!(wire.all("session/resume").is_empty() && wire.all("session/new").is_empty());
    // While it plans it may read: each change is asked for.
    assert_eq!(said(wire), "/permission read-only");
    assert_eq!(wire.last()["params"]["sessionId"], json!(session));
    play(&mut run, thread, &taken(2, "cmd-0", "preset read-only"));
    assert_eq!(MODES_SET.lock().unwrap().get(&session).map(String::as_str), Some("plan"));
    assert_eq!(said(wire), "/plan Plan the move");
    assert_eq!(play(&mut run, thread, &taken(3, "cmd-1", "Plan mode on. Use /plan off to leave.")), None);
    play(&mut run, thread, &in_a_turn(&session, true));
    play(&mut run, thread, &line(&session, 5, "turn/start", json!({ "turn": 1 })));
    play(&mut run, thread, &line(&session, 8, "tool/call", json!({ "turn": 1, "step": 1, "callId": "c1", "name": "exit_plan_mode", "arguments": "{\"plan\":\"# Plan\"}" })));
    (run, session)
}

// Its stand-in is a shell script, or its paths are Unix paths.
#[cfg(unix)]
#[test]
fn a_plan_is_put_to_the_user_and_carried_out_once_it_is_approved() {
    let wire = Wire::default();
    let mut thread = a_thread();
    let (mut run, session) = a_run_that_plans(&wire, &mut thread);
    assert_eq!(steps(&thread), ["TodoWrite: Put its plan up for review [Running]"]);
    play(&mut run, &mut thread, &review("req_1", &session));
    assert_eq!(thread.status, Status::Waiting);
    let card = thread.items.iter().find_map(|item| match item {
        Item::Approval { id, title, detail, plan: true, note, tool, state: ApprovalState::Pending, .. } => Some((id.clone(), title.clone(), detail.clone(), note.clone(), tool.clone())),
        _ => None,
    });
    let (approval, title, plan, note, tool) = card.expect("the plan has a card");
    assert_eq!((title.as_str(), plan.as_str(), tool.as_str()), ("DeepSeek Harness has a plan", "# Plan\n\n1. Move it.", "Plan"));
    assert!(note.unwrap().starts_with("Approved, DeepSeek Harness carries the plan out in This project"));

    // Approved: the preset it is carried out in comes first, and the approval once that is answered.
    run.answer(&approval, Answer::Once).unwrap();
    assert_eq!(said(&wire), "/permission workspace-write");
    assert!(wire.lines().iter().all(|line| line["id"] != "req_1"), "the plan is not approved before the preset is set");
    play(&mut run, &mut thread, &taken(4, "cmd-2", "preset workspace-write"));
    assert_eq!(wire.last(), json!({ "jsonrpc": "2.0", "id": "req_1", "result": { "answers": [{ "id": "plan-review", "selected": ["Approve"] }] } }));
    assert_eq!(MODES_SET.lock().unwrap().get(&session).map(String::as_str), Some("workspace-write"));

    // Carrying it out, a step outside the project is asked for in the other interface's own words.
    let outside = json!({ "file_path": "/elsewhere/b.txt", "content": "b", "sandbox_permissions": "danger-full-access", "justification": "The plan says so." });
    play(&mut run, &mut thread, &line(&session, 12, "tool/call", json!({ "turn": 1, "step": 2, "callId": "c2", "name": "write", "arguments": outside.to_string() })));
    let asks = |request: &str, call: &str| json!({ "jsonrpc": "2.0", "id": request, "method": "approval/request",
        "params": { "sessionId": session, "toolName": "write", "callId": call, "reason": "escalate sandbox to danger-full-access: The plan says so." } });
    play(&mut run, &mut thread, &asks("req_2", "c2"));
    let (approval, title, detail, note) = the_approval(&thread);
    assert_eq!(title, "DeepSeek Harness wants to change a file outside this project");
    assert_eq!(detail, "/elsewhere/b.txt\n\nIts reason: The plan says so.");
    assert!(note.starts_with("Inside this project it works without asking."), "the plan is being carried out: {note}");
    run.answer(&approval, Answer::Once).unwrap();
    assert_eq!(wire.last(), json!({ "jsonrpc": "2.0", "id": "req_2", "result": { "outcome": "allowed-once" } }));
    play(&mut run, &mut thread, &asks("req_3", "c2"));
    let (approval, ..) = the_approval(&thread);
    run.answer(&approval, Answer::Deny).unwrap();
    assert_eq!(wire.last(), json!({ "jsonrpc": "2.0", "id": "req_3", "result": { "outcome": "rejected" } }));
    // A helper's step is not among this run's: the harness's own reason says what it is.
    play(&mut run, &mut thread, &asks("req_4", "c-of-a-helper"));
    let (_, title, detail, _) = the_approval(&thread);
    assert_eq!((title.as_str(), detail.as_str()), ("DeepSeek Harness wants to change a file", "escalate sandbox to danger-full-access: The plan says so."));

    // A question that does not read as one has no card: the agent is told nobody saw it, and the thread says so.
    let other = json!({ "jsonrpc": "2.0", "id": "req_5", "method": "user-question/ask", "params": { "requestId": "q-5", "sessionId": session, "questions": [{ "id": "q", "question": " " }] } });
    let before = thread.items.len();
    play(&mut run, &mut thread, &other);
    assert_eq!(wire.last(), json!({ "jsonrpc": "2.0", "id": "req_5", "result": { "cancelled": true } }));
    assert_eq!(thread.items.len(), before + 1);
    assert!(matches!(thread.items.last(), Some(Item::Notice { text, .. }) if text.contains("went unanswered")));
    // And what Ruddy does not do at all is refused, so the harness is not left waiting.
    play(&mut run, &mut thread, &json!({ "jsonrpc": "2.0", "id": "req_6", "method": "session/request_permission", "params": {} }));
    assert_eq!(wire.last()["error"]["code"], json!(-32601));

    // The turn ends, the agent is idle, and the harness says the command's work is over.
    play(&mut run, &mut thread, &line(&session, 20, "turn/end", json!({ "turn": 1, "reason": { "kind": "completed" } })));
    play(&mut run, &mut thread, &in_a_turn(&session, false));
    assert_eq!(play(&mut run, &mut thread, &work_over(&session, "cmd-1", "completed", "Moved.")), Some(Outcome::Completed));
    assert!(!run.hand_over, "no goal was set");
}

#[test]
fn a_plan_that_is_not_approved_yet_ends_the_turn_and_a_message_sets_one_aside() {
    // Not yet: the review is closed, which ends the turn. The harness stays in plan mode.
    let wire = Wire::default();
    let mut thread = a_thread();
    let (mut run, session) = a_run_that_plans(&wire, &mut thread);
    play(&mut run, &mut thread, &review("req_1", &session));
    let (approval, ..) = the_approval(&thread);
    run.answer(&approval, Answer::Deny).unwrap();
    assert_eq!(wire.last(), json!({ "jsonrpc": "2.0", "id": "req_1", "result": { "cancelled": true } }));
    assert_eq!(MODES_SET.lock().unwrap().get(&session).map(String::as_str), Some("plan"));
    assert!(run.answer(&approval, Answer::Once).is_err(), "it was answered");

    // A message while the plan waits is its answer: not yet. It goes to the agent, which is still planning.
    let wire = Wire::default();
    let mut thread = a_thread();
    let (mut run, session) = a_run_that_plans(&wire, &mut thread);
    play(&mut run, &mut thread, &review("req_1", &session));
    assert!(run.hand(&message("m2", "Smaller steps please")));
    let written = wire.lines();
    assert_eq!(written[written.len() - 2], json!({ "jsonrpc": "2.0", "id": "req_1", "result": { "cancelled": true } }));
    // Closing the review ends the turn, so the message is the next turn in plan mode, and what the run is there for now.
    assert_eq!(said(&wire), "/plan Smaller steps please");
    // The card is settled with the next thing the harness says.
    assert_eq!(thread.status, Status::Waiting);
    play(&mut run, &mut thread, &line(&session, 10, "turn/end", json!({ "turn": 1, "reason": { "kind": "completed" } })));
    assert!(thread.items.iter().any(|item| matches!(item, Item::Approval { plan: true, state: ApprovalState::Denied, .. })), "{thread:#?}");
    assert_eq!(thread.status, Status::Working);
    // The turn the review ended is over, and the harness says so of the first command. The run is not over.
    play(&mut run, &mut thread, &in_a_turn(&session, false));
    assert_eq!(play(&mut run, &mut thread, &work_over(&session, "cmd-1", "completed", "")), None);
    assert_eq!(play(&mut run, &mut thread, &taken(4, "cmd-2", "Entering plan mode (applies from the next step). Use /plan off to leave.")), None);
    assert_eq!(run.main.as_deref(), Some("cmd-2"));
    play(&mut run, &mut thread, &in_a_turn(&session, true));
    play(&mut run, &mut thread, &line(&session, 12, "turn/start", json!({ "turn": 2 })));

    // A plan the harness takes back can no longer be answered.
    play(&mut run, &mut thread, &review("req_2", &session));
    let (approval, ..) = the_approval(&thread);
    play(&mut run, &mut thread, &json!({ "jsonrpc": "2.0", "method": "user-question.cancelled", "params": { "requestId": "q-req_2", "sessionId": session } }));
    assert!(thread.items.iter().any(|item| matches!(item, Item::Approval { id, state: ApprovalState::Expired, .. } if *id == approval)));
    assert!(run.answer(&approval, Answer::Once).is_err());

    // Stop: there is no call that ends a turn, so the process is asked to go, in good order.
    play(&mut run, &mut thread, &review("req_3", &session));
    run.stopped = true;
    assert!(run.cancel());
    let written = wire.lines();
    assert_eq!(written[written.len() - 2], json!({ "jsonrpc": "2.0", "id": "req_3", "result": { "cancelled": true } }));
    assert_eq!(written[written.len() - 1]["method"], "shutdown");
    assert!(written[written.len() - 1].get("params").is_none());
    assert!(run.closing);

    // What was attached goes with the command: text after the words, pictures beside them.
    let options = RunOptions { mode: Some("plan".into()), ..on(FLASH) };
    let settings = Settings::from(&options, None).unwrap();
    let mut first = message("m1", "Plan from these");
    first.attachments.push(file(AttachmentKind::Image, "shot.png", "image/png", "aGk="));
    first.attachments.push(file(AttachmentKind::Text, "notes.txt", "text/plain", "line one"));
    let wire = Wire::default();
    let mut run = Run::new("/work/project", settings, Opening::Resume("p-9".into()), vec![first], options);
    run.face = Face::Sdk(Work::Plan);
    MODES_SET.lock().unwrap().insert("p-9".into(), "plan".into());
    run.begin(None, Box::new(wire.clone()));
    let mut thread = a_thread();
    play(&mut run, &mut thread, &json!({ "id": 1, "result": {} }));
    play(&mut run, &mut thread, &json!({ "id": 2, "result": {} }));
    assert_eq!(
        wire.last()["params"]["contentBlocks"],
        json!([
            { "type": "text", "text": "/plan Plan from these\n\n<attachment name=\"notes.txt\">\nline one\n</attachment>" },
            { "type": "image", "data": "aGk=", "mimeType": "image/png", "name": "shot.png" },
        ])
    );
}

#[test]
fn a_compaction_the_harness_does_by_itself_on_a_goal_is_said_at_once_with_where_it_compacts() {
    let wire = Wire::default();
    let mut thread = a_thread();
    let mut run = a_run_on_a_goal(&wire, &mut thread, "s-squeeze");
    let before = notices(&thread).len();
    let compaction = |id: &str| json!({ "compactionId": id, "turn": 1 });
    // What the harness measures by comes before its first request.
    play(&mut run, &mut thread, &line("s-squeeze", 32, "request/context", json!({ "provider": "deepseek", "model": "deepseek-v4-flash", "contextWindow": 1_048_576 })));
    play(&mut run, &mut thread, &line("s-squeeze", 33, "request/header", json!({ "header": { "config": { "maxTokens": 256_000 } }, "reason": "resume" })));
    play(&mut run, &mut thread, &line("s-squeeze", 34, "compaction/start", compaction("c1")));
    play(&mut run, &mut thread, &line("s-squeeze", 35, "compaction/summary", json!({ "compactionId": "c1", "summary": "PRIOR", "shadowedTokenCount": 120_000 })));
    play(&mut run, &mut thread, &line("s-squeeze", 36, "compaction/end", compaction("c1")));
    // One that failed is not said.
    play(&mut run, &mut thread, &line("s-squeeze", 37, "compaction/start", compaction("c2")));
    play(&mut run, &mut thread, &line("s-squeeze", 38, "compaction/summary", json!({ "compactionId": "c2", "summary": "PRIOR", "shadowedTokenCount": 5 })));
    play(&mut run, &mut thread, &line("s-squeeze", 39, "compaction/end", json!({ "compactionId": "c2", "turn": 1, "error": { "message": "no" } })));
    play(&mut run, &mut thread, &spoken("s-squeeze", 40, "Done."));
    assert_eq!(notices(&thread)[before..], ["Conversation compacted: about 120k tokens of it are now a summary."]);
    let count = thread.tokens.clone().unwrap();
    assert_eq!((count.context, count.window, count.compacts_at), (1000, Some(1_048_576), Some(727_040)));
}

#[test]
fn a_conversation_is_shortened_by_the_harnesss_own_command() {
    let wire = Wire::default();
    let mut thread = a_thread();
    let mut run = a_run_for(&wire, Opening::Resume("c-1".into()), on(FLASH), "/compact");
    play(&mut run, &mut thread, &json!({ "id": 1, "result": {} }));
    play(&mut run, &mut thread, &json!({ "id": 2, "result": {} }));
    // Nothing the agent does: the session's mode is left as it is.
    assert_eq!(said(&wire), "/compact");
    // The record passes the compaction on as well. The thread says it once, from the answer.
    play(&mut run, &mut thread, &line("c-1", 40, "compaction/summary", json!({ "compactionId": "k1", "summary": "PRIOR", "shadowedTokenCount": 539 })));
    play(&mut run, &mut thread, &line("c-1", 41, "compaction/end", json!({ "compactionId": "k1", "turn": null })));
    let ended = play(&mut run, &mut thread, &taken(3, "cmd-1", "Compacted 7 history items (~539 tokens)."));
    assert_eq!(ended, Some(Outcome::Completed));
    assert_eq!(notices(&thread), ["Conversation compacted: about 539 tokens of it are now a summary."]);
    assert_eq!(MODES_SET.lock().unwrap().get("c-1"), None);

    // Words after it do not go along: the harness would take them for a message. The thread says so.
    let wire = Wire::default();
    let mut thread = a_thread();
    let mut run = a_run_for(&wire, Opening::Resume("c-4".into()), on(FLASH), "/compact keep the API names");
    play(&mut run, &mut thread, &json!({ "id": 1, "result": {} }));
    play(&mut run, &mut thread, &json!({ "id": 2, "result": {} }));
    assert_eq!(said(&wire), "/compact");
    let ended = play(&mut run, &mut thread, &taken(3, "cmd-1", "Compacted 7 history items (~539 tokens)."));
    assert_eq!(ended, Some(Outcome::Completed));
    assert_eq!(notices(&thread), ["Conversation compacted: about 539 tokens of it are now a summary.", NO_WORDS]);

    // What the harness could not do, it says, and the thread is as it was.
    let wire = Wire::default();
    let mut thread = a_thread();
    let mut run = a_run_for(&wire, Opening::Resume("c-2".into()), on(FLASH), "/compact");
    play(&mut run, &mut thread, &json!({ "id": 1, "result": {} }));
    play(&mut run, &mut thread, &json!({ "id": 2, "result": {} }));
    let said_no = "Compaction could not produce a useful summary. The attempt is recorded in the session log.";
    assert_eq!(play(&mut run, &mut thread, &refused(3, "cmd-1", said_no)), Some(Outcome::Completed));
    assert_eq!(notices(&thread), [said_no]);

    // A session that is gone, or held by another process, ends the run with the harness's reason.
    let wire = Wire::default();
    let mut thread = a_thread();
    let mut run = a_run_for(&wire, Opening::Resume("c-3".into()), on(FLASH), "/compact");
    play(&mut run, &mut thread, &json!({ "id": 1, "result": {} }));
    let gone = json!({ "id": 2, "error": { "code": -32603, "message": "session \"c-3\" not found" } });
    assert_eq!(
        play(&mut run, &mut thread, &gone),
        Some(Outcome::Failed("DeepSeek Harness could not carry on this conversation: session \"c-3\" not found".into()))
    );

    // A goal that is carried on where the harness has none: Ruddy has none either.
    let wire = Wire::default();
    let mut thread = a_thread();
    thread.goal = goal_from(&json!({ "objective": "x", "phase": "paused" }), None, &on(FLASH), None);
    MODES_SET.lock().unwrap().insert("c-4".into(), "workspace-write".into());
    let settings = Settings::from(&on(FLASH), None).unwrap();
    let mut run = Run::new("/work/project", settings, Opening::Resume("c-4".into()), Vec::new(), on(FLASH));
    run.face = Face::Sdk(Work::GoalOn);
    run.begin(None, Box::new(wire.clone()));
    play(&mut run, &mut thread, &json!({ "id": 1, "result": {} }));
    play(&mut run, &mut thread, &json!({ "id": 2, "result": {} }));
    assert_eq!(said(&wire), "/goal resume");
    let none = "No goal is currently set; /goal resume requires one. Usage: /goal [<objective>|clear|edit <objective>|pause|resume]";
    assert_eq!(play(&mut run, &mut thread, &refused(3, "cmd-1", none)), Some(Outcome::Completed));
    assert_eq!(thread.goal, None);
    assert_eq!(notices(&thread), ["DeepSeek Harness has no goal for this conversation any more."]);
}

#[test]
fn a_goal_the_agent_sets_itself_in_an_ordinary_turn_is_noticed_and_handed_on() {
    let goal = |phase: &str, activation: &str| {
        let told = json!({ "goal": { "id": "goal-1", "revision": 1, "objective": "finish the pineapple", "phase": phase, "roundsStarted": 0, "maxGoalRounds": 256 }, "activation": activation });
        json!([{ "type": "content", "content": { "type": "text", "text": told.to_string() } }])
    };
    let step = |call: &str, tool: &str, input: Value| update(json!({ "sessionUpdate": "tool_call", "toolCallId": call, "title": tool, "status": "in_progress", "rawInput": input }));
    let result = |call: &str, content: Value| update(json!({ "sessionUpdate": "tool_call_update", "toolCallId": call, "status": "completed", "content": content }));

    // The agent sets a goal: the thread has it, and when the turn is over a run that works towards it is to follow.
    let wire = Wire::default();
    let mut thread = a_thread();
    let mut run = a_run_on_a_turn(&wire, &mut thread, "workspace-write");
    play(&mut run, &mut thread, &step("c1", "create_goal", json!({ "objective": "finish the pineapple" })));
    play(&mut run, &mut thread, &result("c1", goal("active", "armed")));
    assert_eq!(steps(&thread), ["TodoWrite: Set itself a goal: finish the pineapple [Ok]"]);
    let kept = thread.goal.clone().expect("the thread has the goal");
    assert_eq!((kept.text.as_str(), kept.state), ("finish the pineapple", GoalState::Active));
    assert!(!run.hand_over);
    assert_eq!(play(&mut run, &mut thread, &json!({ "id": 3, "result": { "stopReason": "end_turn" } })), Some(Outcome::Completed));
    assert!(run.hand_over);

    // Stopped in that turn, the goal is held and nothing follows.
    let wire = Wire::default();
    let mut thread = a_thread();
    let mut run = a_run_on_a_turn(&wire, &mut thread, "workspace-write");
    play(&mut run, &mut thread, &step("c1", "create_goal", json!({ "objective": "finish the pineapple" })));
    play(&mut run, &mut thread, &result("c1", goal("active", "armed")));
    run.stopped = true;
    assert_eq!(play(&mut run, &mut thread, &json!({ "id": 3, "result": { "stopReason": "cancelled" } })), Some(Outcome::Interrupted));
    assert!(!run.hand_over);
    let held = thread.goal.clone().unwrap();
    assert_eq!((held.state, held.note.as_deref()), (GoalState::Paused, Some("You pressed Stop.")));

    // A goal the agent only looks at, which nothing works towards, stays held with its reason.
    let wire = Wire::default();
    let mut run = a_run_on_a_turn(&wire, &mut thread, "workspace-write");
    play(&mut run, &mut thread, &step("c2", "get_goal", json!({})));
    play(&mut run, &mut thread, &result("c2", goal("active", "disarmed")));
    let seen = thread.goal.clone().unwrap();
    assert_eq!((seen.state, seen.note.as_deref()), (GoalState::Paused, Some("You pressed Stop.")));
    assert_eq!(play(&mut run, &mut thread, &json!({ "id": 3, "result": { "stopReason": "end_turn" } })), Some(Outcome::Completed));
    assert!(!run.hand_over);
    // And one it finds gone is gone here too.
    let mut run = a_run_on_a_turn(&Wire::default(), &mut thread, "workspace-write");
    play(&mut run, &mut thread, &step("c3", "get_goal", json!({})));
    play(&mut run, &mut thread, &result("c3", json!([{ "type": "content", "content": { "type": "text", "text": "{\"goal\":null}" } }])));
    assert_eq!(thread.goal, None);

    // How full the context is comes after every reply, and is kept for Status.
    play(&mut run, &mut thread, &update(json!({ "sessionUpdate": "usage_update", "used": 6125, "size": 1_000_000 })));
    assert_eq!(thread.tokens, Some(Tokens { context: 6125, window: Some(1_000_000), ..Default::default() }));
}

// ---- Forks: what Ruddy reads from the harness's record, and the copy a fork's run makes ----

/// An app with one project, "p", whose runs would go to a harness that is not there, with
/// `home` as its home. Returns the project's folder.
fn app_without_a_harness(home: &Home) -> (AppHandle<MockRuntime>, String) {
    let project = home.0.join("project");
    std::fs::create_dir_all(&project).unwrap();
    let cwd = project.to_string_lossy().into_owned();
    let launch = Launch {
        bin: home.0.join("no-harness-here"),
        env: vec![("DSH_HOME".to_string(), home.0.to_string_lossy().into_owned())],
        patches: Vec::new(),
        model: Some("ruddy-test/stand-in".into()),
    };
    RIGS.lock().unwrap().insert(cwd.clone(), launch);
    let app = tauri::test::mock_app();
    let mut store = Store::load(home.0.join("state.json"));
    store.data.projects.push(Project { id: "p".into(), name: "project".into(), path: cwd.clone(), added_at: now_ms() });
    app.manage(AppState {
        store: Mutex::new(store),
        runs: Default::default(),
        dictation: Default::default(),
        attachments: home.0.join("attachments"),
        pictures: home.0.join("pictures"),
        outputs: home.0.join("outputs"),
        pane: Default::default(),
        browser: Default::default(),
    });
    (app.handle().clone(), cwd)
}

/// A thread of two finished turns as Ruddy keeps one, for the record `session(id, 2)`: there
/// the first turn ends at event 9 and the second at 16.
fn a_thread_of_two_turns(session_id: &str) -> Thread {
    let said = |id: &str, after: Option<&str>| Item::User {
        id: id.into(),
        at: 1,
        text: id.into(),
        attachments: Vec::new(),
        follow_up: None,
        steered: false,
        after: after.map(str::to_string),
        turn_id: None,
        lead: None,
        by: None,
        device: None,
        about: Vec::new(),
        team_note: Vec::new(), team_shown: Vec::new(),
    };
    let replied = |id: &str| Item::Text { id: id.into(), at: 1, text: "pineapple".into() };
    let mut thread = a_thread();
    thread.session_id = Some(session_id.into());
    thread.status = Status::Idle;
    thread.items = vec![said("m1", None), replied("r1"), said("m2", Some("9")), replied("r2")];
    thread.leaf = Some("16".into());
    thread
}

#[test]
fn the_harnesss_record_says_where_a_thread_stands_and_where_a_fork_is_cut() {
    let home = Home::new();
    let (_app, cwd) = app_without_a_harness(&home);
    home.write("two", &session("two", 2));
    assert_eq!(leaf(&cwd, "two").as_deref(), Some("16"));
    assert_eq!(fork_point(&cwd, "two", None).as_deref(), Ok("16"));
    assert_eq!(fork_point(&cwd, "two", Some("9")).as_deref(), Ok("9"));
    // Only where a turn ended, and only a number.
    assert!(fork_point(&cwd, "two", Some("10")).unwrap_err().contains("does not match"));
    assert!(fork_point(&cwd, "two", Some("an-entry-id")).unwrap_err().contains("not one DeepSeek Harness would know"));
    assert!(fork_point(&cwd, "gone", None).unwrap_err().contains("no record"));
    assert_eq!(leaf(&cwd, "gone"), None);
    home.write("none", &session("none", 0));
    assert_eq!(leaf(&cwd, "none"), None);
    assert!(fork_point(&cwd, "none", None).unwrap_err().contains("no finished turn"));
}

#[test]
fn a_fork_is_cut_where_the_record_says_and_a_copy_no_harness_opened_is_taken_away() {
    let home = Home::new();
    let (app, _cwd) = app_without_a_harness(&home);
    let project = home.write("parent", &session("parent", 2)).parent().unwrap().to_path_buf();
    let sessions = || {
        let mut names: Vec<String> = std::fs::read_dir(&project).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        names
    };
    let parent = a_thread_of_two_turns("parent");
    let parent_id = parent.id.clone();
    app.state::<AppState>().store.lock().unwrap().data.threads.push(parent);
    let threads = || app.state::<AppState>().store.lock().unwrap().data.threads.len();
    let fork = |at: Option<&str>| {
        let to = Choice::Fork { thread_id: parent_id.clone(), at: at.map(str::to_string) };
        dispatch(&app, "p", "and then?", to, on_the_harness(None), Vec::new()).map(|sent| sent.thread_id)
    };

    // From the second message: what came before it, cut where its turn began in the record.
    let from = fork(Some("m2")).unwrap();
    gone(&from);
    let thread = current(&app, &from);
    assert_eq!((thread.carried, thread.leaf.as_deref(), thread.forked_at.as_deref()), (2, Some("9"), Some("m2")));
    // There is no harness here to open the copy: the run says so, and the copy does not stay.
    assert_eq!(thread.status, Status::Failed, "{thread:#?}");
    assert!(notices(&thread).iter().any(|notice| notice.contains("Could not start DeepSeek Harness")), "{thread:#?}");
    assert_eq!(thread.session_id, None);
    assert_eq!(sessions(), ["parent"]);

    // Of the whole thread: everything, cut at the end of the last turn the record has.
    let whole = fork(None).unwrap();
    gone(&whole);
    let thread = current(&app, &whole);
    assert_eq!((thread.carried, thread.leaf.as_deref(), thread.forked_at.as_deref()), (4, Some("16"), None));
    assert_eq!(sessions(), ["parent"]);

    // A turn whose process was ended in the middle has no end in the record. A fork of
    // everything stops before it, in what the thread shows as in what the agent is given.
    {
        let state = app.state::<AppState>();
        let mut store = state.store.lock().unwrap();
        let parent = store.data.threads.iter_mut().find(|t| t.id == parent_id).unwrap();
        let cut_off = Item::User { id: "m3".into(), at: 2, text: "m3".into(), attachments: Vec::new(), follow_up: None, steered: false, after: Some("16".into()) , turn_id: None, lead: None, by: None, device: None, about: Vec::new(), team_note: Vec::new(), team_shown: Vec::new() };
        parent.items.extend([cut_off, Item::Notice { id: "n".into(), at: 2, text: "Stopped.".into() }]);
    }
    let short = fork(None).unwrap();
    gone(&short);
    let thread = current(&app, &short);
    assert_eq!((thread.carried, thread.leaf.as_deref(), thread.forked_at.as_deref()), (4, Some("16"), Some("m3")));

    // A note that is not where a turn ended in the record is refused before a thread is made.
    {
        let state = app.state::<AppState>();
        let mut store = state.store.lock().unwrap();
        let parent = store.data.threads.iter_mut().find(|t| t.id == parent_id).unwrap();
        if let Item::User { after, .. } = &mut parent.items[2] {
            *after = Some("12".into());
        }
    }
    let before = threads();
    assert!(fork(Some("m2")).unwrap_err().contains("does not match DeepSeek Harness’s record"));
    // And so is a record in a form Ruddy does not know, with the reason.
    std::fs::rename(project.join("parent/session.v4.jsonl.zstd"), project.join("parent/session.v5.jsonl.zstd")).unwrap();
    assert!(fork(None).unwrap_err().contains("in a form Ruddy cannot copy yet"));
    assert_eq!(threads(), before);
}

#[test]
fn a_thread_from_before_ruddy_noted_turn_ends_reads_where_it_stands_from_the_record() {
    let home = Home::new();
    let (app, _cwd) = app_without_a_harness(&home);
    home.write("old", &session("old", 2));
    let mut thread = a_thread_of_two_turns("old");
    thread.leaf = None;
    for item in &mut thread.items {
        if let Item::User { after, .. } = item {
            *after = None;
        }
    }
    let id = thread.id.clone();
    app.state::<AppState>().store.lock().unwrap().data.threads.push(thread);

    // Its next message notes the end of the last turn the record has, so a fork can be cut before it.
    say(&app, &id, "and then?", None);
    gone(&id);
    let thread = current(&app, &id);
    let last = thread.items.iter().rev().find_map(|item| match item {
        Item::User { text, after, .. } => Some((text.as_str(), after.as_deref())),
        _ => None,
    });
    assert_eq!(last, Some(("and then?", Some("16"))), "{thread:#?}");
    assert_eq!(thread.leaf.as_deref(), Some("16"));
}

#[test]
fn where_a_turn_ended_is_read_from_the_record_once_the_harness_has_written_it() {
    let home = Home::new();
    let (app, cwd) = app_without_a_harness(&home);
    home.write("live", &session("live", 2));
    // The thread knows where its first turn ended. Its second has just been answered.
    let mut thread = a_thread_of_two_turns("live");
    thread.leaf = Some("9".into());
    thread.status = Status::Working;
    let id = thread.id.clone();
    app.state::<AppState>().store.lock().unwrap().data.threads.push(thread);
    let mut run = a_run(&Wire::default(), Opening::Resume("live".into()), on(FLASH));
    run.session = Some("live".into());
    run.home = Some(home.0.clone());
    let serial = run.serial;
    RUNS.lock().unwrap().insert(id.clone(), run);

    turn_ended(&app, &id, serial, &cwd, Outcome::Completed);
    assert_eq!(current(&app, &id).leaf.as_deref(), Some("16"));

    // The harness writes a turn's end a moment after it answers: it is waited for.
    let writer = {
        let home = home.0.clone();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(120));
            write_session(&home, "live", &session("live", 3));
        })
    };
    let started = Instant::now();
    turn_ended(&app, &id, serial, &cwd, Outcome::Completed);
    assert!(started.elapsed() >= Duration::from_millis(100));
    writer.join().unwrap();
    assert_eq!(current(&app, &id).leaf.as_deref(), Some("23"));

    // A turn that failed is looked for and not waited for. With no later end in the record,
    // the thread keeps the one it knows.
    let started = Instant::now();
    turn_ended(&app, &id, serial, &cwd, Outcome::Failed("no".into()));
    assert!(started.elapsed() < NOTED_WITHIN);
    assert_eq!(current(&app, &id).leaf.as_deref(), Some("23"));
    turn_ended(&app, &id, serial, &cwd, Outcome::Completed);
    assert_eq!(current(&app, &id).leaf.as_deref(), Some("23"));
    RUNS.lock().unwrap().remove(&id);
}

// ---- Runs of the real harness, on a model that is no model ----

/// Project folders whose runs go to a harness set up for a test, away from the user's own.
static RIGS: LazyLock<Mutex<HashMap<String, Launch>>> = LazyLock::new(Default::default);

pub(super) fn launch_for(cwd: &str) -> Option<Launch> {
    RIGS.lock().unwrap().get(cwd).cloned()
}

/// What the stand-in model does is chosen by a word in the prompt:
///
///   "WRITE <file>"            writes the file
///   "ESCALATE-WRITE <file>"   writes it asking for full access, with a reason
///   "SLOW"                    replies a word at a time, for about three seconds
///   "RECALL"                  says whether an earlier message had "REMEMBER" in it
///   "PICTURE"                 says whether the harness handed it a picture, or told it where one is kept
///   "BROWSE <address>"        opens the address in the browser Ruddy gave the run, then takes a screenshot
///   "CHROME <address>"        opens the address in the user's own Chrome, then closes the tabs it opened
///   "MAKE-GOAL <words>"       sets itself a goal with those words
///   "MAKE-PLAN <file>"        puts a plan up for review, and once it is approved writes the file
///   "PLANNING?"               says whether the harness has it in plan mode
///   otherwise                 replies "pineapple"
///
/// In a round the harness starts by itself towards a goal, it calls the goal met once the
/// round's number has reached the one after "FINISH-AT-" in the goal's words. Asked for a
/// summary of the conversation, it gives one.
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
    // The turn under way starts after the model's last reply that was not a step. The harness
    // puts lines of its own among the user's, so the turn's words are all of them together.
    let replied = |message: &Value| message["role"] == "assistant" && message["tool_calls"].as_array().is_none_or(Vec::is_empty);
    let turn = messages.iter().rposition(replied).map_or(0, |at| at + 1);
    let pending: String = messages[turn..].iter().filter(from("user")).map(&said).collect::<Vec<_>>().join("\n");
    let earlier: String = messages[..turn].iter().filter(from("user")).map(&said).collect();
    // The steps the model has taken in this turn.
    let steps = messages[turn..].iter().filter(from("tool")).count();
    let tools: Vec<&str> = asked["tools"].as_array().into_iter().flatten().filter_map(|tool| tool["function"]["name"].as_str()).collect();
    // A picture reaches a model as a part of the message, or as a line naming the file the harness kept it in.
    let pictured = messages[turn..].iter().filter(from("user")).any(|message| {
        let parts = message["content"].as_array().into_iter().flatten();
        parts.filter(|part| part["type"] != "text").count() > 0
    }) || pending.contains("/attachments/");
    let after = |word: &str| pending.split_once(word).and_then(|(_, rest)| rest.split_whitespace().next()).map(str::to_string);
    let browser = |step: &str| tools.iter().find(|tool| tool.ends_with(&format!("__browser_{step}"))).map(|tool| tool.to_string());
    // What the steps taken since the last thing the model was told returned. The harness tells
    // it things of its own in the middle of a turn: that a plan was approved, that a goal is met.
    let told_at = messages.iter().rposition(|message| message["role"] == "user");
    let since: Vec<String> =
        told_at.map_or_else(Vec::new, |at| messages[at + 1..].iter().filter(|message| message["role"] == "tool").map(&said).collect());
    // A round the harness starts by itself names the goal and counts the rounds.
    let number_after = |mark: &str| -> Option<u64> {
        let rest = pending.rsplit_once(mark)?.1;
        rest.chars().take_while(char::is_ascii_digit).collect::<String>().parse().ok()
    };
    let finishing = pending.contains("<goal_round>")
        && !pending.contains("<goal_complete>")
        && matches!((number_after("Round: "), number_after("FINISH-AT-")), (Some(round), Some(at)) if round >= at);
    let goal_words = pending.split_once("MAKE-GOAL ").map(|(_, rest)| rest.lines().next().unwrap_or_default().trim().to_string());
    // A plan was approved, and nothing has been done since. The harness says so in the step's
    // result, and then tells the model, as the user would, that it left plan mode.
    let results: Vec<String> = messages[turn..].iter().filter(from("tool")).map(&said).collect();
    let approved = results.last().is_some_and(|last| last.contains("Plan approved"));
    // While the harness has the session in plan mode, its instructions to the model say so.
    // The tool that ends planning says nothing: it is offered once a session has ever planned.
    let planning = messages.iter().filter(from("system")).any(|message| said(message).to_lowercase().contains("plan mode"));

    let call = if finishing && since.is_empty() {
        Some(("get_goal".to_string(), json!({})))
    } else if finishing && since.len() == 1 {
        let told: Value = serde_json::from_str(&since[0]).unwrap_or_default();
        Some(("update_goal".to_string(), json!({ "goal_id": told["goal"]["id"], "revision": told["goal"]["revision"], "action": "complete" })))
    } else if let Some(objective) = goal_words.filter(|_| steps == 0) {
        Some(("create_goal".to_string(), json!({ "objective": objective })))
    } else if approved {
        after("MAKE-PLAN ").map(|file| ("write".to_string(), json!({ "file_path": file, "content": "written as planned\n" })))
    } else if pending.contains("MAKE-PLAN ") && !pending.contains("PLANNING?") && since.is_empty() && planning && tools.contains(&"exit_plan_mode") {
        Some(("exit_plan_mode".to_string(), json!({ "plan": "# Plan\n\n1. Write the file.\n2. Stop." })))
    } else if let Some(file) = after("ESCALATE-WRITE ").filter(|_| steps == 0) {
        let reason = "The file is outside what this mode lets me change.";
        Some(("write".to_string(), json!({ "file_path": file, "content": "written with leave\n", "sandbox_permissions": "danger-full-access", "justification": reason })))
    } else if let Some(file) = after("WRITE ").filter(|_| steps == 0 && !pending.contains("ESCALATE-WRITE ")) {
        Some(("write".to_string(), json!({ "file_path": file, "content": "written by the stand-in\n" })))
    } else if let Some(address) = after("BROWSE ") {
        match steps {
            0 => browser("navigate").map(|tool| (tool, json!({ "url": address }))),
            1 => browser("take_screenshot").map(|tool| (tool, json!({}))),
            _ => None,
        }
    } else if let Some(address) = after("CHROME ") {
        crate::chrome::stand_in_step(&tools, &results, &address)
    } else {
        None
    };

    stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n")?;
    let model = asked["model"].clone();
    let mut send = |delta: Value, finish: Value| -> std::io::Result<()> {
        let chunk = json!({ "id": "chatcmpl-stand-in", "object": "chat.completion.chunk", "created": 1792022400, "model": model,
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
            if pending.contains("PRIOR checkpoint") {
                send(json!({ "content": "Summary: the user asked for a word and was told pineapple. Nothing else happened." }), Value::Null)?;
            } else if pending.contains("PLANNING?") && since.is_empty() {
                send(json!({ "content": if planning { "planning yes" } else { "planning no" } }), Value::Null)?;
            } else if steps > 0 {
                send(json!({ "content": "Done." }), Value::Null)?;
            } else if pending.contains("SLOW") {
                for word in 1..=12 {
                    send(json!({ "content": format!("word{word} ") }), Value::Null)?;
                    thread::sleep(Duration::from_millis(250));
                }
            } else if pending.contains("PICTURE") {
                send(json!({ "content": if pictured { "saw a picture" } else { "saw none" } }), Value::Null)?;
            } else if pending.contains("RECALL") {
                send(json!({ "content": format!("recalled {}", if earlier.contains("REMEMBER") { "yes" } else { "no" }) }), Value::Null)?;
            } else {
                send(json!({ "content": "pineapple" }), Value::Null)?;
            }
            send(json!({}), json!("stop"))?;
        }
    }
    // A request that carries LOREM counts as long as it is, about four letters to a token, so
    // the harness has something to compact.
    let read = if String::from_utf8_lossy(&body).contains("LOREM-") { body.len() as u64 / 4 } else { 11 };
    let usage = json!({ "id": "chatcmpl-stand-in", "object": "chat.completion.chunk", "created": 1792022400, "model": model, "choices": [],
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

/// An app with one project, "p", whose runs go to the harness on this machine, on the stand-in
/// model, with a home of its own. The folder is under the home folder and not among the
/// temporary ones: the harness lets every mode write to those. Returns the project, a
/// folder beside it, and what removes it all.
fn app_with_the_harness() -> (AppHandle<MockRuntime>, PathBuf, PathBuf, Tidy) {
    app_with_the_harness_on("")
}

/// As `app_with_the_harness`, with more said of the stand-in model: lines of YAML under its id.
fn app_with_the_harness_on(model: &str) -> (AppHandle<MockRuntime>, PathBuf, PathBuf, Tidy) {
    let bin = find().expect("DeepSeek Harness is on this machine");
    let home = PathBuf::from(crate::sys::home_var().expect("tests run with a home folder"));
    let root = home.join(format!(".ruddy-dsh-test-{}", new_id()));
    std::fs::create_dir_all(&root).unwrap();
    let root = root.real_path().unwrap();
    let tidy = Tidy(root.clone());
    for folder in ["project", "outside", "dsh-home"] {
        std::fs::create_dir_all(root.join(folder)).unwrap();
    }
    let (project, outside) = (root.join("project"), root.join("outside"));

    // A provider of the test's own: the stand-in, reached the way the harness reaches any
    // service that speaks like OpenAI's.
    let port = stand_in_model();
    let patch = root.join("stand-in.patch.yml");
    let settings = format!(
        "- id: llm-pi-ai\n  config:\n    providers:\n      ruddy-test:\n        apiKeyEnv: RUDDY_TEST_KEY\n        api: openai-completions\n        \
         baseURL: http://127.0.0.1:{port}/v1\n        compat:\n          supportsDeveloperRole: false\n          maxTokensField: max_tokens\n        \
         models:\n          - id: stand-in\n            input: [text, image]\n{model}- id: agent-default-model\n  config:\n    provider: ruddy-test\n    model: stand-in\n"
    );
    std::fs::write(&patch, settings).unwrap();
    let env = [("DSH_HOME", root.join("dsh-home").to_string_lossy().into_owned()), ("RUDDY_TEST_KEY", "not-a-key".into()), ("DSH_TELEMETRY_MODE", "DISABLED".into())];
    let launch = Launch {
        bin,
        env: env.into_iter().map(|(name, value)| (name.to_string(), value)).collect(),
        patches: vec![patch],
        model: Some("ruddy-test/stand-in".into()),
    };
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
    (app.handle().clone(), project, outside, tidy)
}

fn on_the_harness(mode: Option<&str>) -> RunOptions {
    RunOptions { agent: Some(ID.into()), mode: mode.map(str::to_string), ..Default::default() }
}

fn send(app: &AppHandle<MockRuntime>, text: &str, to: Choice, mode: Option<&str>) -> String {
    dispatch(app, "p", text, to, on_the_harness(mode), Vec::new()).unwrap().thread_id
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

/// Waits until the harness has the thread's prompt, so a turn is under way.
fn on_a_turn(thread_id: &str) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !RUNS.lock().unwrap().get(thread_id).is_some_and(|run| run.prompting) {
        assert!(Instant::now() < deadline, "the turn of {thread_id} never started");
        thread::sleep(Duration::from_millis(20));
    }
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
#[ignore = "runs the real DeepSeek Harness, on a stand-in model"]
fn real_harness_runs_a_prompt_and_carries_a_thread_on() {
    let (app, _project, _outside, _tidy) = app_with_the_harness();

    // 1. The first prompt starts a thread on the harness, and the reply lands in it.
    let first = dispatch(&app, "p", "REMEMBER this. Say the word.", Choice::New, on_the_harness(None), Vec::new()).unwrap();
    let thread = settled(&app, &first.thread_id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert_eq!(thread.agent, ID);
    assert_eq!(thread.model.as_deref(), Some("ruddy-test/stand-in"));
    assert!(last_reply(&thread).contains("pineapple"), "{thread:#?}");
    let session = thread.session_id.clone().expect("the harness's id of the session was recorded");
    gone(&first.thread_id);

    // 2. A reply in the thread carries it on, in a new process, and the session remembers.
    let resume = || Choice::Resume { thread_id: first.thread_id.clone() };
    let second = dispatch(&app, "p", "RECALL", resume(), on_the_harness(None), Vec::new()).unwrap();
    assert_eq!(second.thread_id, first.thread_id);
    let thread = settled(&app, &second.thread_id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert_eq!(last_reply(&thread), "recalled yes", "{thread:#?}");
    assert_eq!(thread.session_id.as_deref(), Some(session.as_str()));
    gone(&second.thread_id);

    // A picture sent along reaches the harness, which keeps it and hands it to the model.
    let picture = Attachment {
        kind: AttachmentKind::Image,
        name: "square.png".into(),
        media_type: "image/png".into(),
        data: crate::e2e::RED_PNG.into(),
        detail: String::new(),
        thumb: None,
    };
    dispatch(&app, "p", "PICTURE", resume(), on_the_harness(None), vec![picture]).unwrap();
    let thread = settled(&app, &first.thread_id);
    assert_eq!((thread.status, last_reply(&thread).as_str()), (Status::Idle, "saw a picture"), "{thread:#?}");
    gone(&first.thread_id);
    dispatch(&app, "p", "PICTURE", resume(), on_the_harness(None), Vec::new()).unwrap();
    let thread = settled(&app, &first.thread_id);
    assert_eq!((thread.status, last_reply(&thread).as_str()), (Status::Idle, "saw none"), "{thread:#?}");
    gone(&first.thread_id);

}

#[test]
#[ignore = "runs the real DeepSeek Harness, on a stand-in model"]
fn real_harness_carries_on_a_fork_from_a_copy_of_its_record() {
    let (app, project, _outside, _tidy) = app_with_the_harness();
    let home = project.parent().unwrap().join("dsh-home");
    let fork = |thread_id: &str, at: Option<&str>| {
        send(&app, "RECALL", Choice::Fork { thread_id: thread_id.into(), at: at.map(str::to_string) }, None)
    };
    // The messages of a thread, each with its note of where the turn before it ended.
    let asked = |thread: &Thread| -> Vec<(String, Option<u64>)> {
        let noted = |item: &Item| match item {
            Item::User { id, after, .. } => Some((id.clone(), after.as_deref().and_then(|at| at.parse().ok()))),
            _ => None,
        };
        thread.items.iter().filter_map(noted).collect()
    };
    let stands = |thread: &Thread| thread.leaf.as_deref().and_then(|at| at.parse::<u64>().ok());

    // A thread of three turns. The model is told something in the second.
    let parent = send(&app, "Say the word.", Choice::New, None);
    assert_eq!(last_reply(&settled(&app, &parent)), "pineapple");
    say(&app, &parent, "REMEMBER this.", None);
    settled(&app, &parent);
    say(&app, &parent, "RECALL", None);
    let thread = settled(&app, &parent);
    assert_eq!((thread.status, last_reply(&thread).as_str()), (Status::Idle, "recalled yes"), "{thread:#?}");
    gone(&parent);
    let session = thread.session_id.clone().expect("the harness's id of the session was recorded");

    // Each message that began a turn notes where the turn before it ended in the harness's record.
    let messages = asked(&thread);
    let ends: Vec<Option<u64>> = messages.iter().map(|(_, after)| *after).collect();
    assert!(ends[0].is_none() && ends[1].is_some() && ends[1] < ends[2] && ends[2] < stands(&thread), "{ends:?} {:?}", thread.leaf);

    // 1. A fork of the whole thread knows what the thread was told, in a session of its own.
    let whole = fork(&parent, None);
    let forked = settled(&app, &whole);
    assert_eq!((forked.status, last_reply(&forked).as_str()), (Status::Idle, "recalled yes"), "{forked:#?}");
    assert_eq!(forked.carried, thread.items.len());
    assert!(notices(&forked).is_empty(), "{forked:#?}");
    let copy = forked.session_id.clone().expect("the fork has a session");
    assert_ne!(copy, session);
    assert!(stands(&forked) > stands(&thread), "{:?} {:?}", forked.leaf, thread.leaf);
    gone(&whole);
    // In the harness's record it is a fork: what came from the parent is marked as inherited.
    let lines = lines_of(&dir_of(&home, &copy));
    assert_eq!(lines[0]["isSeeded"], json!(true));
    let mark = lines.iter().find(|line| line["type"] == "session/end-seed" && line["data"]["inherited"] == true);
    assert_eq!(mark.and_then(|mark| mark["seq"].as_u64()), stands(&thread).map(|seq| seq + 1));

    // 2. A fork from the message that told it takes what came before that message: it was never told.
    let before = fork(&parent, Some(&messages[1].0));
    let thread_before = settled(&app, &before);
    assert_eq!((thread_before.status, last_reply(&thread_before).as_str()), (Status::Idle, "recalled no"), "{thread_before:#?}");
    assert_eq!(thread_before.forked_at.as_deref(), Some(messages[1].0.as_str()));
    gone(&before);
    // From the message after it, it was.
    let after = fork(&parent, Some(&messages[2].0));
    let thread_after = settled(&app, &after);
    assert_eq!((thread_after.status, last_reply(&thread_after).as_str()), (Status::Idle, "recalled yes"), "{thread_after:#?}");
    gone(&after);

    // 3. A fork can be forked: from a message it was given, and whole, after a turn of its own.
    let given = asked(&forked);
    let early = fork(&whole, Some(&given[1].0));
    let thread_early = settled(&app, &early);
    assert_eq!((thread_early.status, last_reply(&thread_early).as_str()), (Status::Idle, "recalled no"), "{thread_early:#?}");
    gone(&early);
    // Once Ruddy has been restarted it no longer knows which mode a session is in. The copy
    // is then put into the mode that was picked, through the harness's other interface,
    // before it is carried on.
    MODES_SET.lock().unwrap().remove(&copy);
    let late = fork(&whole, None);
    let thread_late = settled(&app, &late);
    assert_eq!((thread_late.status, last_reply(&thread_late).as_str()), (Status::Idle, "recalled yes"), "{thread_late:#?}");
    gone(&late);

    // 4. The parent is as it was, and goes on by itself.
    say(&app, &parent, "RECALL", None);
    let thread = settled(&app, &parent);
    assert_eq!((thread.status, last_reply(&thread).as_str()), (Status::Idle, "recalled yes"), "{thread:#?}");
    assert_eq!(thread.session_id.as_deref(), Some(session.as_str()));
    gone(&parent);

    // 5. While the parent works, a fork takes what came before the turn under way, and
    //    answers beside it.
    say(&app, &parent, "SLOW", None);
    on_a_turn(&parent);
    let beside = fork(&parent, None);
    let thread_beside = settled(&app, &beside);
    assert_eq!((thread_beside.status, last_reply(&thread_beside).as_str()), (Status::Idle, "recalled yes"), "{thread_beside:#?}");
    assert_eq!(current(&app, &parent).status, Status::Working, "the fork answered while its parent was still working");
    let given = &thread_beside.items[..thread_beside.carried];
    assert!(!given.iter().any(|item| matches!(item, Item::User { text, .. } if text == "SLOW")), "{thread_beside:#?}");
    gone(&beside);
    let thread = settled(&app, &parent);
    assert!(last_reply(&thread).contains("word12"), "{thread:#?}");
    gone(&parent);
}

#[test]
#[ignore = "runs the real DeepSeek Harness, on a stand-in model"]
fn real_harness_asks_before_a_step_outside_the_project_and_goes_by_the_answer() {
    let (app, project, outside, _tidy) = app_with_the_harness();
    let at = |folder: &Path, name: &str| folder.join(name).to_string_lossy().into_owned();

    // Inside the project it works without asking.
    let id = send(&app, &format!("WRITE {}", at(&project, "inside.txt")), Choice::New, None);
    let thread = settled(&app, &id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert_eq!(steps(&thread), ["Write: Wrote inside.txt [Ok]"]);
    assert!(project.join("inside.txt").is_file());
    gone(&id);

    // Outside it, the harness refuses the step, and nothing is written.
    say(&app, &id, &format!("WRITE {}", at(&outside, "plain.txt")), None);
    let thread = settled(&app, &id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert_eq!(steps(&thread).last().unwrap(), &format!("Write: Wrote {} [Error]", at(&outside, "plain.txt")));
    assert!(!outside.join("plain.txt").exists());
    gone(&id);

    // Asked for with a reason, the step waits for the user. Allowed, it is done.
    say(&app, &id, &format!("ESCALATE-WRITE {}", at(&outside, "allowed.txt")), None);
    let thread = settled(&app, &id);
    assert_eq!(thread.status, Status::Waiting, "{thread:#?}");
    let (approval, title, detail, note) = the_approval(&thread);
    assert_eq!(title, "DeepSeek Harness wants to change a file outside this project");
    assert_eq!(detail, format!("{}\n\nIts reason: The file is outside what this mode lets me change.", at(&outside, "allowed.txt")));
    assert!(note.starts_with("Inside this project it works without asking."), "{note}");
    assert!(!outside.join("allowed.txt").exists(), "nothing is written before the answer");
    runner::answer(&app, &id, &approval, Answer::Once).unwrap();
    let thread = settled(&app, &id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert_eq!(std::fs::read_to_string(outside.join("allowed.txt")).unwrap(), "written with leave\n");
    assert!(steps(&thread).last().unwrap().ends_with("[Ok]"), "{thread:#?}");
    gone(&id);

    // Denied, it is not, and the agent is told.
    say(&app, &id, &format!("ESCALATE-WRITE {}", at(&outside, "denied.txt")), None);
    let thread = settled(&app, &id);
    assert_eq!(thread.status, Status::Waiting, "{thread:#?}");
    let (approval, ..) = the_approval(&thread);
    runner::answer(&app, &id, &approval, Answer::Deny).unwrap();
    let thread = settled(&app, &id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert!(!outside.join("denied.txt").exists());
    assert!(steps(&thread).last().unwrap().ends_with("[Error]"), "{thread:#?}");
    assert!(thread.items.iter().any(|item| matches!(item, Item::Approval { state: ApprovalState::Denied, .. })));
    assert!(runner::answer(&app, &id, &approval, Answer::Once).is_err(), "the run is over");
    gone(&id);
}

#[test]
#[ignore = "runs the real DeepSeek Harness, on a stand-in model"]
fn real_harness_holds_a_follow_up_until_the_turn_ends_and_stop_ends_a_turn() {
    let (app, _project, _outside, _tidy) = app_with_the_harness();

    // A message sent while the agent works waits in the thread, and starts the next turn.
    let id = send(&app, "REMEMBER this. SLOW", Choice::New, None);
    on_a_turn(&id);
    say(&app, &id, "RECALL", None);
    let waiting = current(&app, &id);
    assert!(matches!(waiting.items.last(), Some(Item::User { follow_up: Some(FollowUp::Held), .. })), "{waiting:#?}");
    assert_eq!(waiting.status, Status::Working);
    let deadline = Instant::now() + Duration::from_secs(60);
    let thread = loop {
        let thread = current(&app, &id);
        let held = thread.items.iter().any(|item| matches!(item, Item::User { follow_up: Some(_), .. }));
        if !held && thread.status != Status::Working {
            break thread;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {thread:#?}");
        thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    // The slow reply came first, whole, then the message, then its answer.
    let told: Vec<String> = thread
        .items
        .iter()
        .filter_map(|item| match item {
            Item::User { text, .. } => Some(format!("you: {text}")),
            Item::Text { text, .. } => Some(text.split_whitespace().last().unwrap_or_default().to_string()),
            _ => None,
        })
        .collect();
    assert_eq!(told, ["you: REMEMBER this. SLOW", "word12", "you: RECALL", "yes"]);
    gone(&id);

    // Stop ends the turn the agent is on. A message that was waiting for it is kept, not sent.
    say(&app, &id, "SLOW", None);
    on_a_turn(&id);
    say(&app, &id, "RECALL", None);
    thread::sleep(Duration::from_millis(600));
    let asked = Instant::now();
    runner::stop(&app, &id);
    let thread = settled(&app, &id);
    assert!(asked.elapsed() < Duration::from_secs(2), "stopping took {:?}", asked.elapsed());
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert_eq!(notices(&thread).last(), Some(&"Stopped."));
    assert!(matches!(thread.items.last(), Some(Item::User { follow_up: Some(FollowUp::NotSent), .. })), "{thread:#?}");
    gone(&id);

    // The session is whole: the next turn runs as usual.
    say(&app, &id, "RECALL", None);
    let thread = settled(&app, &id);
    assert_eq!((thread.status, last_reply(&thread).as_str()), (Status::Idle, "recalled yes"), "{thread:#?}");
    gone(&id);
}

#[test]
#[ignore = "runs the real DeepSeek Harness, on a stand-in model"]
fn real_harness_puts_a_thread_carried_on_into_the_mode_that_was_picked() {
    let (app, project, outside, _tidy) = app_with_the_harness();
    let at = |folder: &Path, name: &str| folder.join(name).to_string_lossy().into_owned();
    let wrote = |thread: &Thread| steps(thread).last().is_some_and(|step| step.ends_with("[Ok]"));

    // A new thread in Read only changes nothing, in the project either.
    let id = send(&app, &format!("WRITE {}", at(&project, "a.txt")), Choice::New, Some("read-only"));
    let thread = settled(&app, &id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert!(!wrote(&thread) && !project.join("a.txt").exists(), "{thread:#?}");
    gone(&id);

    // There, a change that is asked for says so in the words for that mode.
    say(&app, &id, &format!("ESCALATE-WRITE {}", at(&project, "asked.txt")), Some("read-only"));
    let thread = settled(&app, &id);
    assert_eq!(thread.status, Status::Waiting, "{thread:#?}");
    let (approval, title, detail, note) = the_approval(&thread);
    assert_eq!(title, "DeepSeek Harness wants to change a file");
    assert!(detail.starts_with("asked.txt\n\nIts reason: "), "{detail}");
    assert!(note.starts_with("In Read only"), "{note}");
    runner::answer(&app, &id, &approval, Answer::Once).unwrap();
    assert_eq!(settled(&app, &id).status, Status::Idle);
    assert!(project.join("asked.txt").is_file());
    gone(&id);

    // The same thread, sent on with This project picked: the session is put into that mode first.
    say(&app, &id, &format!("WRITE {}", at(&project, "b.txt")), Some("workspace-write"));
    let thread = settled(&app, &id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert!(wrote(&thread) && project.join("b.txt").is_file(), "{thread:#?}");
    assert!(MODES_SET.lock().unwrap().get(thread.session_id.as_deref().unwrap()).is_some_and(|mode| mode == "workspace-write"));
    gone(&id);

    // With Full access it writes outside the project without asking.
    say(&app, &id, &format!("WRITE {}", at(&outside, "c.txt")), Some("danger-full-access"));
    let thread = settled(&app, &id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert!(wrote(&thread) && outside.join("c.txt").is_file(), "{thread:#?}");
    gone(&id);

    // And back: with nothing picked it is the harness's usual mode again, and outside is refused.
    say(&app, &id, &format!("WRITE {}", at(&outside, "d.txt")), None);
    let thread = settled(&app, &id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert!(!wrote(&thread) && !outside.join("d.txt").exists(), "{thread:#?}");
    gone(&id);
}

/// Needs Node 20 or later and Chrome, and fetches the browser's tools from npm into a
/// folder of the test's own the first time.
#[test]
#[ignore = "runs the real DeepSeek Harness, on a stand-in model, and a real browser"]
fn real_harness_opens_a_page_in_the_browser_ruddy_gives_the_run() {
    let (app, project, _outside, _tidy) = app_with_the_harness();
    let state = app.state::<AppState>();
    let dir = project.parent().unwrap().join("browser");
    state.browser.settle(&dir, browser::prepare(&dir));
    assert!(state.browser.status().ready, "{:?}", state.browser.status());
    let address = crate::e2e::serve_a_page();

    let id = send(&app, &format!("BROWSE {address}"), Choice::New, None);
    let thread = settled(&app, &id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    let shown = browser::address(&address);
    assert_eq!(
        steps(&thread),
        [
            format!("mcp__ruddy-browser__browser_navigate: Opened {shown} [Ok]"),
            format!("mcp__ruddy-browser__browser_take_screenshot: Took a screenshot {shown} [Ok]"),
        ]
    );
    // The screenshot is on its step, and nothing of the browser's is left in the project.
    let shots: Vec<usize> = thread
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Tool { pictures, .. } => Some(pictures.len()),
            _ => None,
        })
        .collect();
    assert_eq!(shots, [0, 1], "{thread:#?}");
    assert_eq!(crate::e2e::left_in(&project), Vec::<String>::new());
    gone(&id);
}

/// Opens a page in the user's own Chrome and closes the tabs it opened there, once in each mode
/// a turn on the usual interface runs in, so it runs only when asked:
/// `RUDDY_CHROME_TEST=1 cargo test -- --ignored real_harness_works_in`. Needs Claude Code,
/// signed in to claude.ai, and the Claude extension in Chrome.
#[test]
#[ignore = "runs the real DeepSeek Harness, on a stand-in model, in the user's own Chrome"]
fn real_harness_works_in_the_users_own_chrome_in_every_mode() {
    if !crate::chrome::tests_allowed() {
        return;
    }
    let (app, _project, _outside, _tidy) = app_with_the_harness();
    // The harness cannot ask before a server's step, so it is given the user's Chrome in every
    // mode and nothing it does there is asked about, in a mode that asks too.
    for mode in [None, Some("read-only"), Some("danger-full-access")] {
        let id = send(&app, "CHROME https://example.com", Choice::New, mode);
        let thread = settled(&app, &id);
        assert_eq!(thread.status, Status::Idle, "{mode:?}: {thread:#?}");
        let steps = steps(&thread);
        assert_eq!(steps[..2], ["mcp__claude-in-chrome__tabs_context_mcp: Looked at the tabs in your Chrome [Ok]", "mcp__claude-in-chrome__navigate: Opened example.com in your Chrome [Ok]"], "{mode:?}: {thread:#?}");
        assert!(steps.len() >= 3 && steps[2..].iter().all(|step| step == "mcp__claude-in-chrome__tabs_close_mcp: Closed a tab in your Chrome [Ok]"), "{mode:?}: {steps:#?}");
        assert!(!thread.items.iter().any(|item| matches!(item, Item::Approval { .. })), "{mode:?}: {thread:#?}");
        gone(&id);
    }
}

// ---- The real harness: its own commands, on its other interface ----

/// Waits until the thread is at rest: no run, and nothing it works on or waits for.
fn at_rest(app: &AppHandle<MockRuntime>, thread_id: &str) -> Thread {
    let deadline = Instant::now() + Duration::from_secs(90);
    loop {
        let thread = current(app, thread_id);
        if !has_run(thread_id) && !matches!(thread.status, Status::Working | Status::Waiting) {
            return thread;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {thread:#?}");
        thread::sleep(Duration::from_millis(50));
    }
}

/// Waits until the thread is as `test` wants it, and returns it.
fn until(app: &AppHandle<MockRuntime>, thread_id: &str, what: &str, test: impl Fn(&Thread) -> bool) -> Thread {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let thread = current(app, thread_id);
        if test(&thread) {
            return thread;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}: {thread:#?}");
        thread::sleep(Duration::from_millis(50));
    }
}

/// Waits until the harness's agent is in a turn of a run on its other interface.
fn in_a_round(thread_id: &str) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !RUNS.lock().unwrap().get(thread_id).is_some_and(|run| run.sdk().is_some() && run.turning) {
        assert!(Instant::now() < deadline, "no round of {thread_id} ever began");
        thread::sleep(Duration::from_millis(20));
    }
}

fn goal_of(thread: &Thread) -> (GoalState, Option<&str>) {
    let goal = thread.goal.as_ref().unwrap_or_else(|| panic!("the thread has no goal: {thread:#?}"));
    (goal.state, goal.note.as_deref())
}

/// The plan the thread waits on: its card's id, title and words.
fn the_plan(thread: &Thread) -> (String, String, String) {
    let card = thread.items.iter().rev().find_map(|item| match item {
        Item::Approval { id, title, detail, plan: true, state: ApprovalState::Pending, .. } => Some((id.clone(), title.clone(), detail.clone())),
        _ => None,
    });
    card.unwrap_or_else(|| panic!("no plan waits in {thread:#?}"))
}

#[test]
#[ignore = "runs the real DeepSeek Harness, on a stand-in model"]
fn real_harness_compacts_by_itself_and_the_thread_says_so() {
    // A window of 100k, of which a reply may write 1k: it compacts at 33,464.
    let (app, project, _outside, _tidy) = app_with_the_harness_on("            contextWindow: 100000\n            maxTokens: 1000\n");
    let lorem = |n: usize| format!("LOREM-{n} {}", "lorem ipsum dolor sit amet ".repeat(1500));
    let id = send(&app, &lorem(1), Choice::New, None);
    let thread = at_rest(&app, &id);
    assert_eq!((thread.status, last_reply(&thread).as_str()), (Status::Idle, "pineapple"), "{thread:#?}");
    let count = thread.tokens.clone().expect("the harness said how full the context is");
    assert_eq!((count.window, count.compacts_at), (Some(100_000), Some(33_464)), "{count:?}");
    let compacted = |thread: &Thread| notices(thread).iter().filter(|said| said.starts_with("Conversation compacted")).count();
    let mut turns = 1;
    while compacted(&current(&app, &id)) == 0 {
        turns += 1;
        assert!(turns <= 8, "the harness never compacted: {:#?}", current(&app, &id));
        say(&app, &id, &lorem(turns), None);
        let thread = at_rest(&app, &id);
        assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    }
    let thread = current(&app, &id);
    let said = notices(&thread).into_iter().find(|said| said.starts_with("Conversation compacted")).unwrap().to_string();
    assert!(said.starts_with("Conversation compacted: about ") && said.ends_with(" tokens of it are now a summary."), "{said}");
    eprintln!("compacted on turn {turns}: {said} {:?}", thread.tokens);

    // The next turn runs on the summary. The thread says each compaction once: as many as the
    // harness's record has (the stand-in's rough count may have it compact again).
    say(&app, &id, "Say the word.", None);
    let thread = at_rest(&app, &id);
    assert_eq!((thread.status, last_reply(&thread).as_str()), (Status::Idle, "pineapple"), "{thread:#?}");
    let session = thread.session_id.clone().expect("the thread has the harness's session");
    let record = record::tests::lines_of(&record::tests::dir_of(&project.parent().unwrap().join("dsh-home"), &session));
    let done = record.iter().filter(|line| line["type"] == "compaction/end" && line["data"].get("error").is_none()).count();
    eprintln!("the record has {done} compactions: {:?}", notices(&thread));
    assert!(done >= 1);
    assert_eq!(compacted(&thread), done, "{thread:#?}");
    assert_eq!(thread.tokens.as_ref().and_then(|count| count.compacts_at), Some(33_464));
}

#[test]
#[ignore = "runs the real DeepSeek Harness, on a stand-in model"]
fn real_harness_shortens_a_conversation_and_says_how_full_it_is() {
    let (app, _project, _outside, _tidy) = app_with_the_harness();

    // After a reply the harness says how full the context is, and the thread keeps it.
    let id = send(&app, "REMEMBER this. Say the word.", Choice::New, None);
    let thread = at_rest(&app, &id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    let count = thread.tokens.clone().expect("the harness said how full the context is");
    assert!(count.context > 0 && count.window.is_some_and(|window| window > count.context), "{count:?}");
    say(&app, &id, "Say it again.", None);
    assert_eq!(at_rest(&app, &id).status, Status::Idle);

    // Its own command, on its other interface. The agent is asked for nothing but the summary.
    say(&app, &id, "/compact", None);
    let thread = at_rest(&app, &id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    let said = notices(&thread).last().copied().unwrap_or_default().to_string();
    assert!(said.starts_with("Conversation compacted: about ") && said.ends_with(" tokens of it are now a summary."), "{said}");
    assert!(matches!(thread.items.iter().rev().find(|item| matches!(item, Item::User { .. })), Some(Item::User { text, follow_up: None, .. }) if text == "/compact"));
    assert_eq!(replies(&thread).len(), 2, "the summary is no reply: {thread:#?}");
    // How full it is now comes with the next reply.
    assert!(thread.tokens.as_ref().is_some_and(|count| count.context == 0 && count.window.is_some()), "{:?}", thread.tokens);

    // The session is whole: the next turn runs as usual, on the usual interface.
    say(&app, &id, "Say the word.", None);
    let thread = at_rest(&app, &id);
    assert_eq!((thread.status, last_reply(&thread).as_str()), (Status::Idle, "pineapple"), "{thread:#?}");
    assert!(thread.tokens.as_ref().is_some_and(|count| count.context > 0), "{:?}", thread.tokens);

    // Sent while the agent works, it waits for the turn to end and then runs as itself.
    say(&app, &id, "SLOW", None);
    on_a_turn(&id);
    say(&app, &id, "/compact", None);
    let thread = at_rest(&app, &id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert_eq!(notices(&thread).iter().filter(|said| said.starts_with("Conversation compacted")).count(), 2, "{thread:#?}");
    assert!(last_reply(&thread).ends_with("word12"), "the command was not put to the model: {thread:#?}");

    // Where there is no conversation there is nothing to shorten.
    let empty = send(&app, "/compact", Choice::New, None);
    let thread = at_rest(&app, &empty);
    assert_eq!((thread.status, notices(&thread).last().copied()), (Status::Failed, Some("There is no conversation to shorten yet.")));
}

#[test]
#[ignore = "runs the real DeepSeek Harness, on a stand-in model"]
fn real_harness_says_who_has_a_conversation_open_and_carries_it_on_once_it_is_let_go() {
    let (app, project, _outside, _tidy) = app_with_the_harness();
    let id = send(&app, "REMEMBER this. Say the word.", Choice::New, None);
    let thread = at_rest(&app, &id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    let session = thread.session_id.clone().unwrap();

    // Another harness carries the session on, as the harness's own app does with every
    // conversation it shows, and keeps it.
    let cwd = project.to_string_lossy().into_owned();
    let mut other = Talk::start(launch_for(&cwd).unwrap().command("acp", &project, &[])).unwrap();
    other.ask("initialize", hello()).unwrap();
    other.ask("session/resume", json!({ "sessionId": session, "cwd": cwd, "mcpServers": [] })).unwrap();
    let said = format!("DeepSeek Harness (process {}) has this conversation open, so it can’t go on here. Stop it, then try again.", other.child.id());

    // Its own command, a turn, and a turn in another mode are each refused, in those words.
    for (text, mode) in [("/compact", None), ("Say the word.", None), ("Say the word.", Some("read-only"))] {
        say(&app, &id, text, mode);
        let thread = at_rest(&app, &id);
        assert_eq!((thread.status, notices(&thread).last().copied()), (Status::Failed, Some(said.as_str())), "{text} {mode:?}: {thread:#?}");
        assert_eq!(thread.session_id.as_deref(), Some(session.as_str()));
    }

    // Once the other has let it go, the same thread carries on.
    other.end();
    say(&app, &id, "/compact", None);
    let thread = at_rest(&app, &id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert!(notices(&thread).last().is_some_and(|said| said.starts_with("Conversation compacted")), "{thread:#?}");
    say(&app, &id, "Say the word.", None);
    let thread = at_rest(&app, &id);
    assert_eq!((thread.status, last_reply(&thread).as_str()), (Status::Idle, "pineapple"), "{thread:#?}");
}

#[test]
#[ignore = "runs the real DeepSeek Harness, on a stand-in model"]
fn real_harness_works_towards_a_goal_round_after_round() {
    let (app, _project, _outside, _tidy) = app_with_the_harness();

    // Set where there was no thread: the harness makes the session, and starts round after
    // round by itself until the agent calls the goal met. The stand-in does in the second.
    let id = send(&app, "/goal FINISH-AT-2 tidy the shed", Choice::New, None);
    until(&app, &id, "the goal to be met", |thread| thread.goal.as_ref().is_some_and(|goal| goal.state == GoalState::Met));
    let thread = at_rest(&app, &id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    let goal = thread.goal.clone().unwrap();
    assert_eq!(goal.text, "FINISH-AT-2 tidy the shed");
    assert!(goal.tokens > 0, "what the rounds took is counted: {goal:?}");
    assert_eq!(thread.model.as_deref(), Some("ruddy-test/stand-in"));
    assert!(thread.session_id.is_some() && thread.leaf.is_some(), "{thread:#?}");
    assert_eq!(steps(&thread), ["TodoWrite: Looked at its goal [Ok]", "TodoWrite: Updated its goal [Ok]"]);
    assert_eq!(replies(&thread), ["pineapple", "Done."], "one reply a round: {thread:#?}");
    assert!(notices(&thread).is_empty(), "{thread:#?}");
    // A session the other interface made is one the usual interface carries on.
    say(&app, &id, "Say the word.", None);
    let thread = at_rest(&app, &id);
    assert_eq!((thread.status, last_reply(&thread).as_str()), (Status::Idle, "pineapple"), "{thread:#?}");
    assert_eq!(goal_of(&thread).0, GoalState::Met);
    goal_do(&app, &id, "goal-dismiss").unwrap();
    assert_eq!(current(&app, &id).goal, None);

    // Stop holds the goal, which cuts the round the agent is on.
    say(&app, &id, "/goal SLOW FINISH-AT-9 walk the whole way", None);
    in_a_round(&id);
    thread::sleep(Duration::from_millis(600));
    let asked = Instant::now();
    runner::stop(&app, &id);
    let thread = at_rest(&app, &id);
    assert!(asked.elapsed() < Duration::from_secs(3), "stopping took {:?}", asked.elapsed());
    assert_eq!((thread.status, notices(&thread).last().copied()), (Status::Idle, Some("Stopped.")), "{thread:#?}");
    assert_eq!(goal_of(&thread), (GoalState::Paused, Some("You pressed Stop.")));

    // A plain message does not wake it: one turn, and nothing follows.
    say(&app, &id, "Say the word.", None);
    let thread = at_rest(&app, &id);
    assert_eq!((thread.status, last_reply(&thread).as_str()), (Status::Idle, "pineapple"), "{thread:#?}");
    thread::sleep(Duration::from_millis(1500));
    let thread = current(&app, &id);
    assert!(!has_run(&id) && thread.status == Status::Idle, "{thread:#?}");
    assert_eq!(goal_of(&thread), (GoalState::Paused, Some("You pressed Stop.")));

    // Carried on from the strip, it is worked towards again. A message sent meanwhile is
    // handed to the harness, which reads it when the round is over.
    goal_do(&app, &id, "goal-resume").unwrap();
    assert_eq!(goal_of(&current(&app, &id)), (GoalState::Active, None));
    assert!(goal_do(&app, &id, "goal-resume").is_err(), "it is being worked towards");
    in_a_round(&id);
    say(&app, &id, "RECALL", None);
    until(&app, &id, "the message to be handed over", |thread| !thread.items.iter().any(|item| matches!(item, Item::User { follow_up: Some(_), .. })));
    let thread = until(&app, &id, "the message to be answered", |thread| last_reply(thread).starts_with("recalled"));
    assert_eq!(thread.status, Status::Working, "the goal is still worked towards: {thread:#?}");

    // Cleared from the strip: the round is cut, the run is over, and nothing calls it a stop.
    in_a_round(&id);
    goal_do(&app, &id, "goal-clear").unwrap();
    let thread = at_rest(&app, &id);
    assert_eq!((thread.status, &thread.goal), (Status::Idle, &None), "{thread:#?}");
    assert_eq!(notices(&thread).iter().filter(|said| **said == "Stopped.").count(), 1, "{thread:#?}");

    // Words for a goal the thread does not have are answered by the harness, in the thread.
    say(&app, &id, "/goal resume", None);
    let thread = at_rest(&app, &id);
    assert_eq!((thread.status, notices(&thread).last().copied()), (Status::Idle, Some("DeepSeek Harness has no goal for this conversation any more.")));
}

#[test]
#[ignore = "runs the real DeepSeek Harness, on a stand-in model"]
fn real_harness_carries_on_a_goal_the_agent_set_itself() {
    let (app, _project, _outside, _tidy) = app_with_the_harness();

    // In an ordinary turn the agent sets itself a goal. The harness begins the next round by
    // itself once the turn is over; Ruddy carries the goal on in a run that shows its rounds.
    let id = send(&app, "MAKE-GOAL SLOW FINISH-AT-3 polish the brass", Choice::New, None);
    let set = until(&app, &id, "the goal to be set", |thread| thread.goal.is_some());
    assert_eq!(set.goal.as_ref().unwrap().text, "SLOW FINISH-AT-3 polish the brass");
    in_a_round(&id);
    assert_eq!(goal_of(&current(&app, &id)).0, GoalState::Active);
    until(&app, &id, "the goal to be met", |thread| thread.goal.as_ref().is_some_and(|goal| goal.state == GoalState::Met));
    let thread = at_rest(&app, &id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    let did = steps(&thread);
    assert_eq!(did.first().map(String::as_str), Some("TodoWrite: Set itself a goal: SLOW FINISH-AT-3 polish the brass [Ok]"), "{did:?}");
    assert_eq!(did.last().map(String::as_str), Some("TodoWrite: Updated its goal [Ok]"), "{did:?}");
    assert!(notices(&thread).is_empty(), "{thread:#?}");
}

#[test]
#[ignore = "runs the real DeepSeek Harness, on a stand-in model"]
fn real_harness_plans_first_and_carries_a_plan_out_once_it_is_approved() {
    let (app, project, _outside, _tidy) = app_with_the_harness();
    let file = project.join("planned.txt");
    let ask = format!("MAKE-PLAN {}", file.display());
    let plan = Some("plan");
    let mode_of = |session: &str| MODES_SET.lock().unwrap().get(session).cloned();
    let cards = |thread: &Thread, state: ApprovalState| thread.items.iter().filter(|item| matches!(item, Item::Approval { plan: true, state: was, .. } if *was == state)).count();

    // In Plan the agent puts its plan up for review, and nothing is done before the answer.
    let id = send(&app, &ask, Choice::New, plan);
    let thread = until(&app, &id, "the plan", |thread| thread.status == Status::Waiting);
    let (approval, title, words) = the_plan(&thread);
    assert_eq!(title, "DeepSeek Harness has a plan");
    assert!(words.starts_with("# Plan"), "{words}");
    assert!(!file.exists());
    let session = thread.session_id.clone().expect("the session has an id");
    assert_eq!(mode_of(&session).as_deref(), Some("plan"));

    // Not yet: the turn ends, and the session stays in plan mode.
    runner::answer(&app, &id, &approval, Answer::Deny).unwrap();
    let thread = at_rest(&app, &id);
    assert_eq!((thread.status, cards(&thread, ApprovalState::Denied)), (Status::Idle, 1), "{thread:#?}");
    assert!(!file.exists());

    // The next message in Plan is planned for again. Approved, the plan is carried out in This project.
    say(&app, &id, &ask, plan);
    let thread = until(&app, &id, "the second plan", |thread| thread.status == Status::Waiting);
    let (approval, ..) = the_plan(&thread);
    runner::answer(&app, &id, &approval, Answer::Once).unwrap();
    let thread = at_rest(&app, &id);
    assert_eq!((thread.status, cards(&thread, ApprovalState::Allowed)), (Status::Idle, 1), "{thread:#?}");
    assert_eq!(std::fs::read_to_string(&file).unwrap_or_else(|err| panic!("{err}: {thread:#?}")), "written as planned\n");
    assert!(steps(&thread).contains(&"Write: Wrote planned.txt [Ok]".to_string()), "{thread:#?}");
    assert_eq!(mode_of(&session).as_deref(), Some("workspace-write"));

    // Approving took the session out of plan mode: an ordinary turn is not planned.
    say(&app, &id, "PLANNING?", None);
    let thread = at_rest(&app, &id);
    assert_eq!((thread.status, last_reply(&thread).as_str()), (Status::Idle, "planning no"), "{thread:#?}");

    // A message sent while a plan waits is its answer, not yet, and reaches the agent while it still plans.
    say(&app, &id, &ask, plan);
    until(&app, &id, "the third plan", |thread| thread.status == Status::Waiting);
    say(&app, &id, "PLANNING?", plan);
    let thread = at_rest(&app, &id);
    assert_eq!((thread.status, cards(&thread, ApprovalState::Denied)), (Status::Idle, 2), "{thread:#?}");
    assert_eq!(last_reply(&thread), "planning yes", "{thread:#?}");
    assert_eq!(mode_of(&session).as_deref(), Some("plan"));

    // Another mode picked for the next message takes the session out of plan mode again.
    say(&app, &id, "PLANNING?", Some("read-only"));
    let thread = at_rest(&app, &id);
    assert_eq!((thread.status, last_reply(&thread).as_str()), (Status::Idle, "planning no"), "{thread:#?}");

    // Stop while it plans ends the turn, and the session is whole afterwards.
    say(&app, &id, "SLOW", plan);
    in_a_round(&id);
    thread::sleep(Duration::from_millis(500));
    let asked = Instant::now();
    runner::stop(&app, &id);
    let thread = at_rest(&app, &id);
    assert!(asked.elapsed() < Duration::from_secs(3), "stopping took {:?}", asked.elapsed());
    assert_eq!((thread.status, notices(&thread).last().copied()), (Status::Idle, Some("Stopped.")), "{thread:#?}");
    say(&app, &id, "Say the word.", None);
    let thread = at_rest(&app, &id);
    assert_eq!((thread.status, last_reply(&thread).as_str()), (Status::Idle, "pineapple"), "{thread:#?}");

    // A goal is worked towards, not planned.
    say(&app, &id, "/goal FINISH-AT-1 x", plan);
    let thread = at_rest(&app, &id);
    assert_eq!(thread.status, Status::Failed);
    assert!(notices(&thread).last().unwrap().starts_with("A goal is worked towards, not planned."), "{thread:#?}");
}

#[test]
fn a_long_command_is_shown_whole() {
    let mkdir = "mkdir -p /private/tmp/claude-501/-Users-rika-Desktop-project-ruddy-app/29dda503-5e1a-4bd6-9f0c-0d2f3b6a1c77/scratchpad/readme-art";
    assert_eq!(super::step("bash", &json!({ "command": mkdir }), "/work", None).summary, format!("Ran {mkdir}"));
    let pattern = "/private/tmp/claude-501/-Users-rika-Desktop-project-ruddy-app/**/scratchpad/*.png";
    assert_eq!(super::step("glob", &json!({ "pattern": pattern }), "/work", None).summary, format!("Searched for {pattern}"));
    // Only the first line: the rest of a script is in the approval, not on the step.
    let script = format!("{mkdir}\necho done");
    assert_eq!(super::step("bash", &json!({ "command": script }), "/work", None).summary, format!("Ran {mkdir}"));
}

/// The harness asking the user questions, on the other interface.
fn questions(request: &str, session: &str, questions: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": request, "method": "user-question/ask", "params": { "requestId": format!("q-{request}"), "sessionId": session, "questions": questions } })
}

/// The question card that waits, and what it asks.
fn the_questions(thread: &Thread) -> (String, crate::model::Ask) {
    thread
        .items
        .iter()
        .rev()
        .find_map(|item| match item {
            Item::Approval { id, title, tool, ask: Some(ask), state: ApprovalState::Pending, plan: false, .. } => {
                assert_eq!((title.as_str(), tool.as_str()), ("DeepSeek Harness asks", "AskUserQuestion"));
                Some((id.clone(), ask.clone()))
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("no questions wait in {thread:#?}"))
}

#[test]
fn the_harnesss_questions_are_a_card_and_go_back_in_its_own_form() {
    let wire = Wire::default();
    let mut thread = a_thread();
    let (mut run, session) = a_run_that_plans(&wire, &mut thread);
    let asked = json!([
        { "id": "indent", "header": "Indent", "question": "Tabs or spaces?", "options": [
            { "label": "Tabs", "description": "One tab a level." }, { "label": "Spaces" }] },
        { "id": "checks", "question": "Which checks?", "multiSelect": true, "options": [{ "label": "Lint" }, { "label": "Tests" }] },
        { "id": "name", "question": "What is it called?" },
    ]);
    play(&mut run, &mut thread, &questions("req_1", &session, asked.clone()));
    assert_eq!(thread.status, Status::Waiting);
    assert!(wire.lines().iter().all(|line| line["id"] != "req_1"), "nothing is answered before the user");
    let (approval, ask) = the_questions(&thread);
    assert_eq!(ask.questions.len(), 3);
    assert_eq!((ask.questions[0].header.as_str(), ask.questions[0].options[0].description.as_str()), ("Indent", "One tab a level."));
    assert!(ask.questions[1].multi_select && ask.questions[2].options.is_empty());

    // Picked labels go back as picked, several at once for a question that takes several,
    // and the user's own words as their own.
    let answers = ["Spaces".to_string(), "Lint, Tests".to_string(), "Ruddy".to_string()];
    assert_eq!(run.answer_questions(&approval, &ask, &answers[..2]), Err("Answer every question first.".to_string()));
    run.answer_questions(&approval, &ask, &answers).unwrap();
    assert_eq!(wire.last(), json!({ "jsonrpc": "2.0", "id": "req_1", "result": { "answers": [
        { "id": "indent", "selected": ["Spaces"] },
        { "id": "checks", "selected": ["Lint", "Tests"] },
        { "id": "name", "selected": [], "custom": "Ruddy" },
    ] } }));
    assert_eq!(run.answer_questions(&approval, &ask, &answers), Err("These questions were already answered.".to_string()));

    // Words of the user's own in place of an option go as their own too.
    play(&mut run, &mut thread, &questions("req_2", &session, asked.clone()));
    let (approval, ask) = the_questions(&thread);
    run.answer_questions(&approval, &ask, &["Two spaces".to_string(), "Lint, and more".to_string(), "x".to_string()]).unwrap();
    assert_eq!(wire.last()["result"]["answers"][0], json!({ "id": "indent", "selected": [], "custom": "Two spaces" }));
    assert_eq!(wire.last()["result"]["answers"][1], json!({ "id": "checks", "selected": [], "custom": "Lint, and more" }));

    // Skipped: the harness is told the user dismissed them.
    play(&mut run, &mut thread, &questions("req_3", &session, asked.clone()));
    let (approval, _) = the_questions(&thread);
    run.answer(&approval, Answer::Deny).unwrap();
    assert_eq!(wire.last(), json!({ "jsonrpc": "2.0", "id": "req_3", "result": { "cancelled": true } }));

    // Taken back by the harness: the card can no longer be answered.
    play(&mut run, &mut thread, &questions("req_4", &session, asked));
    let (approval, ask) = the_questions(&thread);
    play(&mut run, &mut thread, &json!({ "jsonrpc": "2.0", "method": "user-question.cancelled", "params": { "requestId": "q-req_4", "sessionId": session } }));
    assert!(run.answer_questions(&approval, &ask, &answers).is_err());

    // Options that do not read as options leave the question unshown, and the thread says so.
    let before = thread.items.len();
    play(&mut run, &mut thread, &questions("req_5", &session, json!([{ "id": "q", "question": "Which?", "options": [{ "label": "" }] }])));
    assert_eq!(wire.last(), json!({ "jsonrpc": "2.0", "id": "req_5", "result": { "cancelled": true } }));
    assert_eq!(thread.items.len(), before + 1);
}

/// Starts a step and ends it with `ended` (the rest of its `tool_call_update`): the detail kept
/// for it, if any, and the marks on its line.
fn a_step_detail(tool: &str, input: Value, ended: Value) -> (Option<details::Detail>, Option<Marks>) {
    let wire = Wire::default();
    let mut thread = a_thread();
    let mut run = a_run_on_a_turn(&wire, &mut thread, "workspace-write");
    kept_details();
    play(&mut run, &mut thread, &update(json!({ "sessionUpdate": "tool_call", "toolCallId": "c1", "title": tool, "status": "in_progress", "rawInput": input })));
    let mut over = json!({ "sessionUpdate": "tool_call_update", "toolCallId": "c1", "status": "completed" });
    over.as_object_mut().unwrap().extend(ended.as_object().unwrap().clone());
    play(&mut run, &mut thread, &update(over));
    let mut kept = kept_details();
    assert!(kept.len() <= 1, "{kept:?}");
    let marks = thread.items.iter().find_map(|item| match item {
        Item::Tool { marks, .. } => Some(marks.clone()),
        _ => None,
    });
    (kept.pop().map(|(_, detail, _)| detail), marks.flatten())
}

fn words(text: &str) -> Value {
    json!([{ "type": "content", "content": { "type": "text", "text": text } }])
}

#[test]
fn a_file_the_harness_read_opens_on_its_lines() {
    let said = "     3\tfn main() {\n     4\t    go();\n     5\t}\n";
    let (detail, marks) = a_step_detail("read", json!({ "file_path": "/work/project/src/main.rs", "offset": 3 }), json!({ "content": words(said) }));
    assert_eq!(
        detail,
        Some(details::Detail::Read {
            path: "src/main.rs".into(),
            from: 3,
            lines: vec!["fn main() {".into(), "    go();".into(), "}".into()],
            total: None,
            cut: false
        })
    );
    assert_eq!(marks, Some(Marks { lines: Some(3), ..Marks::default() }));
    // A read that failed shows what went wrong, as words.
    let over = json!({ "status": "failed", "content": words("Error: no such file") });
    let (detail, marks) = a_step_detail("read", json!({ "file_path": "/work/project/gone.rs" }), over);
    assert_eq!(detail, Some(details::Detail::Text { text: "Error: no such file".into(), cut: false }));
    assert_eq!(marks, None);
}

#[test]
fn a_change_the_harness_made_opens_as_a_diff() {
    // From ACP's diff blocks.
    let content = json!([
        { "type": "diff", "path": "/work/project/src/a.rs", "oldText": "let a = 1;\nlet b = 2;\n", "newText": "let a = 1;\nlet b = 3;\nlet c = 4;\n" },
        { "type": "content", "content": { "type": "text", "text": "Edited src/a.rs" } }
    ]);
    let input = json!({ "file_path": "/work/project/src/a.rs", "old_string": "let b = 2;", "new_string": "let b = 3;\nlet c = 4;" });
    let (detail, marks) = a_step_detail("edit", input, json!({ "content": content }));
    let Some(details::Detail::Diff { path, added, removed, hunks, .. }) = detail else { panic!("{detail:?}") };
    assert_eq!((path.as_str(), added, removed), ("src/a.rs", 2, 1));
    assert_eq!(hunks[0].lines, [" let a = 1;", "-let b = 2;", "+let b = 3;", "+let c = 4;"]);
    assert_eq!(marks, Some(Marks { added: Some(2), removed: Some(1), ..Marks::default() }));

    // From a diff in what it said.
    let said = "--- a/src/b.rs\n+++ b/src/b.rs\n@@ -4,2 +4,2 @@\n keep\n-old\n+new\n";
    let (detail, marks) = a_step_detail("patch", json!({ "path": "/work/project/src/b.rs" }), json!({ "content": words(said) }));
    let Some(details::Detail::Diff { path, hunks, .. }) = detail else { panic!("{detail:?}") };
    assert_eq!((path.as_str(), hunks[0].old_start), ("src/b.rs", 4));
    assert_eq!(marks, Some(Marks { added: Some(1), removed: Some(1), ..Marks::default() }));

    // Neither: its words.
    let (detail, marks) = a_step_detail("write", json!({ "file_path": "/work/project/c.txt", "content": "c" }), json!({ "content": words("Wrote c.txt") }));
    assert_eq!(detail, Some(details::Detail::Text { text: "Wrote c.txt".into(), cut: false }));
    assert_eq!(marks, None);
}

#[test]
fn any_other_step_of_the_harness_opens_on_its_words_and_a_command_keeps_none() {
    let said = "src/a.rs:3: TODO tidy";
    let (detail, marks) = a_step_detail("grep", json!({ "pattern": "TODO" }), json!({ "content": words(said) }));
    assert_eq!(detail, Some(details::Detail::Text { text: said.into(), cut: false }));
    assert_eq!(marks, None);
    let (detail, _) = a_step_detail("web_fetch", json!({ "url": "https://example.com" }), json!({ "content": [] }));
    assert_eq!(detail, None);
    let (detail, _) = a_step_detail("bash", json!({ "command": "ls" }), json!({ "content": words("a\nb") }));
    assert_eq!(detail, None);
}
