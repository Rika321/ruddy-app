//! Tests for the Antigravity runner.
//!
//! The first part needs no Antigravity: it replays what agy 1.5.31 sent in real sessions
//! (`recorded-1.5.31.jsonl`: seven turns; `recorded-fork-1.5.31.jsonl`: a fork of them),
//! with the folders renamed, and checks what Ruddy makes of it and what it writes back.
//!
//! The last test runs the `agy` on this machine, signed in as the user, so it only runs when asked:
//!
//!     cargo test -- --ignored real_antigravity
//!
//! It takes a few short turns on Gemini 4 Carbon at Low from the user's plan, and leaves its
//! conversations in `agy conversations list`.

use super::*;
use crate::e2e::{app_with_a_project, current, last_reply, settled};
use crate::{dispatch, Choice};
use std::sync::Arc;

/// Keeps what a run writes to Antigravity.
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

    /// Every request or note made with this method.
    fn all(&self, method: &str) -> Vec<Value> {
        self.lines().into_iter().filter(|line| line["method"] == method).collect()
    }

    fn last(&self) -> Value {
        self.lines().pop().expect("something was written")
    }
}

/// No test here runs `agy` in a project folder: the real one is found on the PATH.
pub(super) fn bin_for(_cwd: &str) -> Option<PathBuf> {
    None
}

/// Notes go to a folder of the tests' own, not the user's temporary folder.
fn notes_here() {
    let dir = std::env::temp_dir().join(format!("ruddy-agy-tests-{}", std::process::id()));
    settle(&dir);
}

fn message(id: &str, text: &str) -> Message {
    Message { id: id.into(), text: text.into(), attachments: Vec::new() }
}

fn on(model: &str, effort: &str, mode: &str) -> RunOptions {
    RunOptions {
        agent: Some(ID.into()),
        model: Some(model.into()),
        effort: Some(effort.into()),
        mode: Some(mode.into()),
        ..Default::default()
    }
}

fn a_run(wire: &Wire, opening: Opening, options: RunOptions) -> Run {
    let settings = Settings::from(&options).unwrap();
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

/// A line of a recording: which way it went, and the message. Notes of the recorder's own are left out.
fn recording(text: &str) -> Vec<(String, Value)> {
    text.lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .filter(|line| line["msg"].is_object())
        .map(|line| (line["dir"].as_str().unwrap_or_default().to_string(), line["msg"].clone()))
        .collect()
}

/// Does to the thread what the effects say. Returns how the turn ended, if one did.
fn apply(thread: &mut Thread, effects: Vec<Effect>) -> Option<Outcome> {
    let mut ended = None;
    for effect in effects {
        match effect {
            Effect::Change { apply, .. } => apply(thread),
            Effect::Picture { .. } => {}
            Effect::TurnEnded(outcome) => ended = Some(outcome),
        }
    }
    ended
}

/// The approval in the thread that waits on the user.
fn waiting(thread: &Thread) -> Option<(String, String, String, String)> {
    thread.items.iter().rev().find_map(|item| match item {
        Item::Approval { id, title, detail, tool, state: ApprovalState::Pending, .. } => {
            Some((id.clone(), title.clone(), detail.clone(), tool.clone()))
        }
        _ => None,
    })
}

fn steps(thread: &Thread) -> Vec<(String, String, ToolState)> {
    thread
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Tool { name, summary, state, .. } => Some((name.clone(), summary.clone(), *state)),
            _ => None,
        })
        .collect()
}

fn notices(thread: &Thread) -> Vec<String> {
    thread
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Notice { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

/// What the user did in the recording, done the way Ruddy does it.
#[derive(Default)]
struct User {
    /// The approvals asked for, as the thread showed each when it came.
    asked: Vec<(String, String, String)>,
    outcomes: Vec<Outcome>,
    /// How many messages the user had sent, for their ids.
    sent: usize,
}

/// Replays a recording: what Antigravity said goes to the run, and what the user did there is
/// done again. What Ruddy says to open the session and set it up it says by itself.
fn replay(run: &mut Run, thread: &mut Thread, recorded: &[(String, Value)], wire: &Wire) -> User {
    let mut user = User { sent: 1, ..Default::default() };
    for (dir, msg) in recorded {
        if dir == "<<" {
            let effects = run.on_message(msg);
            if let Some(outcome) = apply(thread, effects) {
                user.outcomes.push(outcome);
            }
            if msg["method"] == "session/request_permission" {
                let (_, title, detail, tool) = waiting(thread).expect("the request is an approval in the thread");
                user.asked.push((title, detail, tool));
            }
            continue;
        }
        match msg["method"].as_str() {
            // The first prompt is Ruddy's own, once the session is set up.
            Some("session/prompt") if msg["id"].as_u64() > run.last_prompt => {
                user.sent += 1;
                let next = message(&format!("m{}", user.sent), msg["params"]["prompt"][0]["text"].as_str().unwrap_or_default());
                if run.prompting {
                    assert!(run.steer(&next), "a turn under way takes a message");
                } else {
                    let effects = run.prompt(&[next]);
                    assert!(apply(thread, effects).is_none());
                }
                assert_eq!(wire.last()["id"], msg["id"], "Ruddy asks under the id the recording has");
            }
            Some("session/cancel") => {
                run.stopped = true;
                assert!(run.cancel());
                assert_eq!(wire.last(), json!({ "jsonrpc": "2.0", "method": "session/cancel", "params": { "sessionId": run.session.clone() } }));
            }
            // The user answered an approval.
            None if msg["result"]["outcome"].is_object() => {
                let (approval, ..) = waiting(thread).expect("an approval waits");
                let yes = msg["result"]["outcome"]["optionId"] == "allow";
                run.answer(&approval, if yes { Answer::Once } else { Answer::Deny }).unwrap();
                settle_approval(thread, &approval, if yes { ApprovalState::Allowed } else { ApprovalState::Denied });
                assert_eq!(wire.last(), *msg, "the answer goes back as Antigravity asked for it");
            }
            _ => {}
        }
    }
    user
}

#[test]
fn models_come_in_groups_with_their_levels() {
    let printed = "Fetching available models...\n\
        gemini-4-neon-high\tGemini 4 Neon (High)\ngemini-4-neon-xhigh\tGemini 4 Neon (XHigh)\n\
        gemini-4-neon-medium\tGemini 4 Neon (Medium)\ngemini-4-neon-low\tGemini 4 Neon (Low)\n\
        gemini-4-carbon-medium\tGemini 4 Carbon (Medium)\ngemini-4-carbon-high\tGemini 4 Carbon (High)\n\
        gemini-4-carbon-low\tGemini 4 Carbon (Low)\n\
        gemini-pro-orchestrator-neon\tOrchestrator (Neon)\ngemini-pro-orchestrator\tOrchestrator (Carbon)\n\
        claude-opus-5-5-low\tClaude Opus 5.5 (Low)\nclaude-opus-5-5-high\tClaude Opus 5.5 (High)\n\
        $(rm -rf ~)\tNot a model (High)\n";
    let models = parse_models(printed);
    let named: Vec<(&str, &str, &str, Vec<&str>)> =
        models.iter().map(|m| (m.value.as_str(), m.name.as_str(), m.group.as_str(), m.levels.iter().map(String::as_str).collect())).collect();
    assert_eq!(
        named,
        vec![
            ("gemini-4-neon", "Gemini 4 Neon", "Gemini", vec!["low", "medium", "high", "xhigh"]),
            ("gemini-4-carbon", "Gemini 4 Carbon", "Gemini", vec!["low", "medium", "high"]),
            ("claude-opus-5-5", "Claude Opus 5.5", "Claude", vec!["low", "high"]),
            // A name in brackets that is no level is part of the name, and an Orchestrator comes last.
            ("gemini-pro-orchestrator-neon", "Orchestrator (Neon)", "Orchestrator", vec![]),
            ("gemini-pro-orchestrator", "Orchestrator (Carbon)", "Orchestrator", vec![]),
        ]
    );
    let offered = offered(&models);
    assert_eq!(offered.models[0].group.as_deref(), Some("Gemini"));
    assert_eq!(offered.default_mode.as_deref(), Some("default"));
    let modes: Vec<&str> = offered.modes.iter().map(|mode| mode.name.as_str()).collect();
    assert_eq!(modes, ["Ask first", "Accept edits", "Auto", "Plan"]);
    assert!(offered.modes.iter().all(|mode| !mode.risky), "Auto still asks before what cannot be undone");
}

#[test]
fn usage_says_what_is_left_and_when_it_fills_again() {
    let printed = "Gemini Models\tWeekly Limit Remaining\t99%\t2026-12-22T07:21:38Z\n\
        Gemini Models\tFive Hour Limit Remaining\t87%\t2024-02-29T00:00:00Z\n\
        Claude and GPT models\tWeekly Limit Remaining\t100%\t\n\
        Claude and GPT models\tFive Hour Limit Remaining\t100%\t\n\
        nonsense\n";
    assert_eq!(
        parse_usage(printed),
        vec![
            Quota { name: "Gemini".into(), week: Some(99), hours: Some(87), week_resets_at: Some(1_797_924_098_000), hours_resets_at: Some(1_709_164_800_000) },
            Quota { name: "Claude and GPT".into(), week: Some(100), hours: Some(100), week_resets_at: None, hours_resets_at: None },
        ]
    );
    assert_eq!(ms_of("2026-13-01T00:00:00Z"), None);
    assert_eq!(ms_of("2026-12-22 07:21:38"), None);
}

#[test]
fn the_account_is_read_from_what_agy_login_says() {
    assert_eq!(signed_in_as("Signed in as someone@gmail.com (Google OAuth).\n").as_deref(), Some("someone@gmail.com"));
    assert_eq!(signed_in_as("Not signed in.\n"), None);
    assert_eq!(signed_in_as("Signed in as  (Google OAuth)."), None);
}

#[test]
fn a_run_takes_only_what_antigravity_has() {
    assert!(Settings::from(&on("gemini-4-neon", "xhigh", "auto")).is_ok());
    assert!(Settings::from(&on("gemini-4-neon; rm", "low", "default")).is_err());
    assert!(Settings::from(&on("gemini-4-neon", "turbo", "default")).is_err());
    assert!(Settings::from(&on("gemini-4-neon", "low", "bypassPermissions")).is_err());
    let none = Settings::from(&RunOptions::default()).unwrap();
    assert_eq!((none.model, none.effort, none.mode), (None, None, USUAL_MODE));
    let pdf = Attachment {
        kind: AttachmentKind::Pdf,
        name: "a.pdf".into(),
        media_type: "application/pdf".into(),
        data: String::new(),
        detail: String::new(),
        thumb: None,
    };
    assert!(check(&[pdf]).unwrap_err().contains("a.pdf"));
}

#[test]
fn seven_recorded_turns_read_as_they_happened() {
    notes_here();
    let wire = Wire::default();
    // Accept edits, so that the mode is set as the recording set one before the first prompt.
    let mut run = a_run(&wire, Opening::New, on("gemini-4-carbon", "low", "accept-edits"));
    let mut thread = a_thread();
    let recorded = recording(include_str!("recorded-1.5.31.jsonl"));
    let user = replay(&mut run, &mut thread, &recorded, &wire);

    // The session was opened, and set up one thing at a time: model, level, mode.
    let new = wire.all("session/new");
    assert_eq!(new[0]["params"], json!({ "cwd": "/work/project", "mcpServers": [] }));
    let set: Vec<(String, String)> = wire
        .all("session/set_config_option")
        .iter()
        .map(|asked| (asked["params"]["configId"].as_str().unwrap().into(), asked["params"]["value"].as_str().unwrap().into()))
        .collect();
    let set: Vec<(&str, &str)> = set.iter().map(|(what, to)| (what.as_str(), to.as_str())).collect();
    assert_eq!(set, [("model", "gemini-4-carbon"), ("thought_level", "low"), ("mode", "accept-edits")]);
    assert_eq!(thread.session_id.as_deref(), Some("fc1c0fea-d43a-408a-a069-f6b335b36a00"));
    assert_eq!(thread.model.as_deref(), Some("gemini-4-carbon"));
    assert_eq!(plan().as_deref(), Some("Google AI Ultra"));

    // Seven turns: a reply, an allowed command, a denied one, one stopped, one steered, a picture, a tool of a server.
    use Outcome::*;
    assert_eq!(user.outcomes, [Completed, Completed, Completed, Interrupted, Completed, Completed, Completed]);
    assert_eq!(
        user.asked,
        [
            ("Antigravity wants to run a command".into(), "echo ruddy-agy-cmd > out.txt".into(), "Bash".into()),
            ("Antigravity wants to run a command".into(), "echo second > out2.txt".into(), "Bash".into()),
            ("Antigravity wants to run a command".into(), "sleep 30".into(), "Bash".into()),
            ("Antigravity wants to use ping from probe-ping".into(), "{\"word\":\"ruddy\"}".into(), "mcp__probe-ping__ping".into()),
        ]
    );
    let steps = steps(&thread);
    let summaries: Vec<(&str, &str, ToolState)> = steps.iter().map(|(name, summary, state)| (name.as_str(), summary.as_str(), *state)).collect();
    assert_eq!(
        summaries,
        [
            ("Bash", "Ran echo ruddy-agy-cmd > out.txt", ToolState::Ok),
            // Denied, and stopped: each step failed.
            ("Bash", "Ran echo second > out2.txt", ToolState::Error),
            ("Bash", "Ran sleep 30", ToolState::Error),
            ("Read", "Looked up ping from probe-ping", ToolState::Ok),
            ("mcp__probe-ping__ping", "Used ping from probe-ping", ToolState::Ok),
        ]
    );
    // A denied step ends the turn, and the thread says so. The stopped turn says nothing of its own here:
    // the thread says "Stopped." when it settles.
    assert_eq!(notices(&thread), [ENDED_THERE]);
    // The reply to the first turn, and to the turn that was steered: the agent's two messages.
    let replies: Vec<&str> = thread.items.iter().filter_map(|item| match item {
        Item::Text { text, .. } => Some(text.as_str()),
        _ => None,
    }).collect();
    assert_eq!(replies[0], "ruddy-agy-check");
    assert!(replies.iter().any(|reply| reply.contains("10.")), "{replies:#?}");
    // Every message the user sent was read: the one that steered too.
    assert!(run.steering.is_empty());
    assert_eq!(thread.tokens.as_ref().and_then(|count| count.window), Some(1_048_576));
    // Ruddy asked for no more than the recording answered.
    assert!(run.asked.is_empty(), "{:?}", run.asked);
}

#[test]
fn a_fork_is_a_copy_set_up_as_picked() {
    let wire = Wire::default();
    let parent = "fc1c0fea-d43a-408a-a069-f6b335b36a00";
    let mut run = a_run(&wire, Opening::Fork(parent.into()), on("gemini-4-carbon", "low", "default"));
    let mut thread = a_thread();
    let recorded = recording(include_str!("recorded-fork-1.5.31.jsonl"));
    let user = replay(&mut run, &mut thread, &recorded, &wire);
    let fork = wire.all("session/fork");
    assert_eq!(fork[0]["params"], json!({ "sessionId": parent, "cwd": "/work/project", "mcpServers": [] }));
    assert_eq!(thread.session_id.as_deref(), Some("9a09fd76-f15f-409c-85f9-94449185c635"));
    // The copy came back on the user's own model in Antigravity; the thread's was set again. Its mode was the one picked.
    assert_eq!(wire.all("session/set_config_option").len(), 2);
    assert_eq!(user.outcomes, [Outcome::Completed]);
    assert_eq!(user.asked, [("Antigravity wants to change a file".into(), "fork.txt".into(), "Write".into())]);
    assert_eq!(steps(&thread), [("Write".to_string(), "Wrote fork.txt".to_string(), ToolState::Ok)]);
}

#[test]
fn a_message_steers_only_a_turn_under_way() {
    let wire = Wire::default();
    let mut run = a_run(&wire, Opening::Resume("s1".into()), on("gemini-4-neon", "high", "default"));
    // Not yet: the session is still being opened.
    assert!(!run.steer(&message("m2", "and this")));
    run.session = Some("s1".into());
    run.first = None;
    run.prompt(&[message("m1", "first")]);
    let first = run.last_prompt;
    assert!(run.steer(&message("m2", "and this")));
    assert_ne!(run.last_prompt, first);
    let steered = wire.last();
    assert_eq!(steered["params"], json!({ "sessionId": "s1", "prompt": [{ "type": "text", "text": "and this" }] }));
    // The prompt it took the place of is answered at once. The turn goes on, and the message is read.
    let mut thread = a_thread();
    thread.items.push(Item::User {
        id: "m2".into(),
        at: 0,
        text: "and this".into(),
        attachments: Vec::new(),
        follow_up: Some(crate::model::FollowUp::Queued),
        steered: false,
        after: None,
        lead: None,
        by: None,
        device: None,
        about: Vec::new(),
        team_note: Vec::new(),
        team_shown: Vec::new(),
    });
    let effects = run.on_message(&json!({ "jsonrpc": "2.0", "id": first, "result": { "stopReason": "end_turn" } }));
    assert!(apply(&mut thread, effects).is_none());
    assert!(run.prompting);
    assert!(matches!(&thread.items[0], Item::User { follow_up: None, steered: true, .. }), "{:?}", thread.items[0]);
    // The last prompt's answer ends the turn.
    let effects = run.on_message(&json!({ "jsonrpc": "2.0", "id": run.last_prompt, "result": { "stopReason": "end_turn" } }));
    assert_eq!(apply(&mut thread, effects), Some(Outcome::Completed));
    // After it, nothing is steered.
    assert!(!run.steer(&message("m3", "late")));
}

#[test]
fn a_session_that_cannot_be_carried_on_says_why() {
    let wire = Wire::default();
    let mut run = a_run(&wire, Opening::Resume("gone".into()), on("gemini-4-neon", "high", "default"));
    let mut thread = a_thread();
    let hello = json!({ "jsonrpc": "2.0", "id": 1, "result": { "protocolVersion": 1, "agentCapabilities": { "promptCapabilities": { "image": true } } } });
    apply(&mut thread, run.on_message(&hello));
    assert_eq!(wire.last()["method"], "session/resume");
    let refused = json!({ "jsonrpc": "2.0", "id": 2, "error": { "code": -32603, "message": "Failed to read session gone; retry, or load it with session/load" } });
    match apply(&mut thread, run.on_message(&refused)) {
        Some(Outcome::Failed(why)) => assert!(why.starts_with("Antigravity could not carry on this conversation: Failed to read session gone"), "{why}"),
        other => panic!("{other:?}"),
    }
    assert!(why("Internal error: user is not signed in").contains("Sign in under Settings › Antigravity"));
}

#[test]
fn steps_say_what_they_did() {
    let cwd = "/work/project";
    let said = |tool: &str, input: Value, kind: &str, title: &str| {
        let call = json!({ "kind": kind, "title": title });
        let step = step(tool, &input, &call, cwd, None);
        (step.name, step.summary)
    };
    assert_eq!(said("view_file", json!({ "AbsolutePath": "/work/project/src/a.rs" }), "read", ""), ("Read".into(), "Read src/a.rs".into()));
    assert_eq!(said("edit_file", json!({ "Path": "/work/project/b.md" }), "edit", ""), ("Edit".into(), "Edited b.md".into()));
    assert_eq!(said("grep_search", json!({ "Query": "TODO" }), "search", ""), ("Grep".into(), "Searched for TODO".into()));
    assert_eq!(said("list_dir", json!({ "DirectoryPath": "/work/project/src" }), "read", ""), ("Glob".into(), "Listed src".into()));
    // A tool Ruddy has no words for goes by its kind and the title Antigravity gave it.
    assert_eq!(said("frobnicate", json!({}), "fetch", "https://example.test"), ("WebFetch".into(), "Fetched https://example.test".into()));
    assert_eq!(said("frobnicate", json!({}), "other", ""), ("frobnicate".into(), "Used frobnicate".into()));
}

/// Runs the real Antigravity through Ruddy's own send path: a new thread, a command it asks
/// for, a message that steers a turn, a thread carried on, and a fork.
#[test]
#[ignore = "runs the real Antigravity, signed in as the user, on a few short turns"]
fn real_antigravity_runs_threads_end_to_end() {
    notes_here();
    let (app, root) = app_with_a_project();
    let options = || on("gemini-4-carbon", "low", "default");
    let gone = |thread_id: &str| {
        let deadline = Instant::now() + Duration::from_secs(15);
        while has_run(thread_id) {
            assert!(Instant::now() < deadline, "the run of {thread_id} never ended");
            thread::sleep(Duration::from_millis(50));
        }
    };

    // 1. A new thread: the reply lands in it, on the model picked.
    let first = dispatch(&app, "p", "Reply with exactly this text and nothing else: ruddy-agy-e2e", Choice::New, options(), Vec::new()).unwrap();
    let thread = settled(&app, &first.thread_id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert_eq!(last_reply(&thread), "ruddy-agy-e2e", "{thread:#?}");
    assert_eq!(thread.model.as_deref(), Some("gemini-4-carbon"));
    let session = thread.session_id.clone().expect("Antigravity's id of the session was kept");
    gone(&first.thread_id);

    // 2. Carried on: a command is asked for, allowed, and run in the project.
    let resume = || Choice::Resume { thread_id: first.thread_id.clone() };
    dispatch(&app, "p", "Run exactly this shell command in the project folder: echo e2e > e2e.txt  Then reply: done", resume(), options(), Vec::new()).unwrap();
    let thread = settled(&app, &first.thread_id);
    assert_eq!(thread.status, Status::Waiting, "{thread:#?}");
    let (approval, title, detail, _) = waiting(&thread).expect("the command is asked for");
    assert_eq!((title.as_str(), detail.as_str()), ("Antigravity wants to run a command", "echo e2e > e2e.txt"));
    crate::runner::answer(&app, &first.thread_id, &approval, Answer::Once).unwrap();
    let thread = settled(&app, &first.thread_id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert_eq!(thread.session_id.as_deref(), Some(session.as_str()));
    assert_eq!(std::fs::read_to_string(root.join("project/e2e.txt")).unwrap().trim(), "e2e");
    gone(&first.thread_id);

    // 3. A message sent while a turn runs steers it: here, while a command of 20 seconds runs.
    dispatch(&app, "p", "Run exactly this shell command: sleep 20  Then reply: slept", resume(), options(), Vec::new()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(90);
    loop {
        let thread = current(&app, &first.thread_id);
        if let Some((approval, ..)) = waiting(&thread) {
            crate::runner::answer(&app, &first.thread_id, &approval, Answer::Once).unwrap();
        }
        let running = thread.items.iter().any(|item| matches!(item, Item::Tool { summary, state: ToolState::Running, .. } if summary.contains("sleep")));
        if running && thread.status == Status::Working {
            break;
        }
        assert!(Instant::now() < deadline, "the command never ran: {thread:#?}");
        thread::sleep(Duration::from_millis(200));
    }
    dispatch(&app, "p", "Change of plan: reply only: steered", resume(), options(), Vec::new()).unwrap();
    let thread = settled(&app, &first.thread_id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert!(last_reply(&thread).contains("steered"), "{thread:#?}");
    let unread = thread.items.iter().any(|item| matches!(item, Item::User { follow_up: Some(_), .. }));
    assert!(!unread, "the message that steered was read: {thread:#?}");
    assert!(thread.items.iter().any(|item| matches!(item, Item::User { steered: true, .. })), "{thread:#?}");
    gone(&first.thread_id);

    // 4. A fork of the whole thread knows what the thread was told, in a session of its own.
    let fork = dispatch(
        &app,
        "p",
        "What exact text did I ask you to reply with in my first message? Reply with only that text.",
        Choice::Fork { thread_id: first.thread_id.clone(), at: None },
        options(),
        Vec::new(),
    )
    .unwrap();
    let forked = settled(&app, &fork.thread_id);
    assert_eq!(forked.status, Status::Idle, "{forked:#?}");
    assert!(last_reply(&forked).contains("ruddy-agy-e2e"), "{forked:#?}");
    assert_ne!(forked.session_id.as_deref(), Some(session.as_str()));
    gone(&fork.thread_id);

    let _ = std::fs::remove_dir_all(root);
}
