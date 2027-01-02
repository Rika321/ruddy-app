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
//! It takes a few short turns on Gemini 4 Carbon at Low from the user's plan, a goal, a
//! compaction and two questions on the side, and leaves its conversations in
//! `agy conversations list`. The copies the side questions are asked in are deleted.

use super::*;
use crate::e2e::{app_with_a_project, current, last_reply, settled};
use crate::{dispatch, Choice};
use std::sync::{mpsc, Arc};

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

/// The stand-ins some tests run in place of `agy`, by the project folder they run in. Elsewhere
/// the real one is found on the PATH.
pub(super) static STAND_INS: LazyLock<Mutex<HashMap<String, PathBuf>>> = LazyLock::new(Default::default);

pub(super) fn bin_for(cwd: &str) -> Option<PathBuf> {
    STAND_INS.lock().unwrap().get(cwd).cloned()
}

/// Notes go to a folder of the tests' own, not the user's temporary folder.
fn notes_here() {
    let dir = std::env::temp_dir().join(format!("ruddy-agy-tests-{}", std::process::id()));
    settle(&dir);
}

/// Held by a test while it reads or writes the list every project has (`commands_file`), which all
/// the tests share: a recorded session brings its own list, and is played beside the test of that file.
fn the_shared_list() -> std::sync::MutexGuard<'static, ()> {
    static ALONE: Mutex<()> = Mutex::new(());
    // A test that failed while it held this has said so itself.
    ALONE.lock().unwrap_or_else(|err| err.into_inner())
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
            Effect::Output { step, printed } => {
                let kept = (printed.output.len() as u64, false);
                crate::outputs::ended(&mut thread.items, &step, &printed, kept);
            }
            Effect::Detail { step, marks, .. } => {
                if let Some(marks) = marks {
                    set_marks(thread, &step, marks);
                }
            }
            Effect::CommandsKept => {}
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
    let _alone = the_shared_list();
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

fn offered_after(models: &[Listed], model: &str, level: Option<&str>) -> Options {
    offered(models, Some(&(model.to_string(), level.map(str::to_string))))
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
    let offered = offered(&models, None);
    assert_eq!(offered.models[0].group.as_deref(), Some("Gemini"));
    // Before a session has said what Antigravity runs on, the first model stands in, its level unknown.
    assert_eq!((offered.default_model.as_deref(), offered.default_effort.as_deref()), (Some("gemini-4-neon"), None));
    assert_eq!(offered.default_source.as_deref(), Some(FIRST_LISTED_FROM));
    // What a new session opened on is Default, with its level where the model takes it.
    let seen = offered_after(&models, "gemini-4-carbon", Some("high"));
    assert_eq!((seen.default_model.as_deref(), seen.default_effort.as_deref(), seen.default_source.as_deref()), (Some("gemini-4-carbon"), Some("high"), Some(OWN_DEFAULT_FROM)));
    let no_level = offered_after(&models, "gemini-pro-orchestrator", Some("high"));
    assert_eq!((no_level.default_model.as_deref(), no_level.default_effort), (Some("gemini-pro-orchestrator"), None));
    // A model no longer listed is not named.
    assert_eq!(offered_after(&models, "gemini-0-gone", None).default_source.as_deref(), Some(FIRST_LISTED_FROM));
    assert!(offered_after(&[], "gemini-0-gone", None).default_model.is_none());
    assert_eq!(offered.default_mode.as_deref(), Some("default"));
    let modes: Vec<&str> = offered.modes.iter().map(|mode| mode.name.as_str()).collect();
    assert_eq!(modes, ["Ask first", "Accept edits", "Auto", "Plan", "Full access"]);
    // Auto still asks before what cannot be undone: only Full access is risky.
    assert!(offered.modes.iter().all(|mode| mode.risky == (mode.value == FULL_ACCESS)));
}

#[cfg(unix)]
#[test]
fn check_again_replaces_what_agy_listed() {
    use std::os::unix::fs::PermissionsExt;
    let bin = std::env::temp_dir().join(format!("ruddy-agy-{}", new_id()));
    let prints = |models: &str| std::fs::write(&bin, format!("#!/bin/sh\n[ \"$1\" = models ] && echo '{models}'\n")).unwrap();
    prints("gemini-4-hydrogen\tGemini 4 Hydrogen");
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o700)).unwrap();
    let first = listing(&bin, false).unwrap();
    assert_eq!(first[0].value, "gemini-4-hydrogen");

    prints("gemini-4-neon\tGemini 4 Neon\ngemini-4-carbon\tGemini 4 Carbon");
    assert_eq!(listing(&bin, false).unwrap(), first);
    let next = listing(&bin, true).unwrap();
    std::fs::remove_file(&bin).unwrap();
    assert_eq!(next.iter().map(|model| model.value.as_str()).collect::<Vec<_>>(), ["gemini-4-neon", "gemini-4-carbon"]);
    assert_eq!(listing(&bin, false).unwrap(), next);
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
fn what_a_command_printed_is_told_apart_from_antigravity_s_words() {
    let said = |output: &str, code: i64| printed(&json!({ "output": output, "exit_code": code }));
    let none = said("Command exited with code 0.\n\nNo output from the command.", 0);
    assert_eq!((none.output.as_str(), none.code, none.stopped), ("", Some(0), false));
    // As agy 1.5.31 says it.
    let some = said("Command exited with code 2.\n\nCommand output:\nls: nope: No such file\n", 2);
    assert_eq!((some.output.as_str(), some.code), ("ls: nope: No such file\n", Some(2)));
    let bare = said("Command exited with code 0.\n\nhello\n", 0);
    assert_eq!(bare.output, "hello\n");
    let stopped = said("Command was terminated by signal or canceled.\n\nNo output from the command.", -1);
    assert_eq!((stopped.output.as_str(), stopped.code, stopped.stopped), ("", None, true));
    // Denied: the command never ran, and Antigravity's words are not its output.
    assert_eq!(printed(&json!("permission check failed for unsandboxed \"rm -rf x\": user denied")), outputs::Printed::default());
}

#[test]
fn a_stopped_command_keeps_output_that_follows_the_stop_notification() {
    let mut run = a_ready_run(&Wire::default());
    let mut thread = a_thread();
    apply(&mut thread, run.prompt(&[message("m1", "Go")]));
    let input = json!({ "CommandLine": "ruddy wait" });
    apply(&mut thread, run.on_message(&a_call("tool_call", "c", "run_command", input.clone())));
    run.stopped = true;
    let mut ended = a_call_ended("c", "run_command", input, json!([]), Value::Null);
    ended["params"]["update"]["status"] = json!("failed");
    apply(&mut thread, run.on_message(&ended));
    assert!(matches!(&thread.items[0], Item::Tool { run: Some(ran), .. } if ran.stopped && ran.bytes == 0));
    apply(&mut thread, run.on_message(&json!({ "id": run.last_prompt, "result": { "stopReason": "cancelled" } })));
    ended["params"]["update"]["rawOutput"] = json!({
        "output": "Command was terminated by signal or canceled.\n\nCommand output:\nprogress", "exit_code": -1
    });
    let effects = run.on_message(&ended);
    assert!(matches!(&effects[..], [Effect::Output { printed, .. }] if printed.output == "progress" && printed.stopped));
    apply(&mut thread, effects);
    assert!(matches!(&thread.items[0], Item::Tool { run: Some(ran), .. } if ran.stopped && ran.bytes == 8));
    assert!(run.on_message(&ended).is_empty());
}

#[test]
fn late_exit_code_does_not_erase_the_commands_stopped_mark() {
    let mut run = a_ready_run(&Wire::default());
    let mut thread = a_thread();
    let input = json!({ "CommandLine": "ruddy wait" });
    apply(&mut thread, run.on_message(&a_call("tool_call", "c", "run_command", input.clone())));
    run.stopped = true;
    let mut ended = a_call_ended("c", "run_command", input, json!([]), Value::Null);
    ended["params"]["update"]["status"] = json!("failed");
    apply(&mut thread, run.on_message(&ended));
    // The command's own stop survives even if the run is no longer marked stopped.
    run.stopped = false;
    ended["params"]["update"]["rawOutput"] = json!({
        "output": "Command exited with code 130.\n\nCommand output:\nprogress", "exit_code": 130
    });
    apply(&mut thread, run.on_message(&ended));
    assert!(matches!(&thread.items[0], Item::Tool { run: Some(ran), .. }
        if ran.stopped && ran.code == Some(130) && ran.bytes == 8));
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
    assert_eq!(none.args(), ["acp"]);
    assert_eq!((none.model, none.effort, none.mode, none.skips_asking), (None, None, USUAL_MODE, false));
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

/// Antigravity's sessions have no Full access: its process is started to let every step through,
/// and the session is put in its Auto. Every other mode starts it as it was.
#[test]
fn full_access_starts_antigravity_to_ask_nothing() {
    let full = Settings::from(&on("gemini-4-carbon", "low", FULL_ACCESS)).unwrap();
    assert_eq!(full.args(), ["acp", "--dangerously-skip-permissions"]);
    assert_eq!((full.mode, full.skips_asking), ("auto", true));
    for (mode, ..) in MODES.iter().filter(|(mode, ..)| *mode != FULL_ACCESS) {
        let settings = Settings::from(&on("gemini-4-carbon", "low", mode)).unwrap();
        assert_eq!((settings.args(), settings.mode), (vec!["acp"], *mode), "{mode}");
    }

    // The session is set to Auto before the first prompt.
    let wire = Wire::default();
    let mut run = a_run(&wire, Opening::Resume("s1".into()), on("gemini-4-carbon", "low", FULL_ACCESS));
    run.session = Some("s1".into());
    let now = State { model: Some("gemini-4-carbon".into()), level: Some("low".into()), levels: vec!["low".into()], mode: Some("default".into()) };
    run.ready(&now);
    assert_eq!(wire.last()["params"], json!({ "sessionId": "s1", "configId": "mode", "value": "auto" }));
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
    // Each command says how it ended: it ran, it was denied and never ran, it was stopped.
    let ran: Vec<(String, Option<i32>, bool)> = thread
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Tool { run: Some(run), .. } => Some((run.command.clone(), run.code, run.stopped)),
            _ => None,
        })
        .collect();
    assert_eq!(
        ran,
        [("echo ruddy-agy-cmd > out.txt".to_string(), Some(0), false), ("echo second > out2.txt".to_string(), None, false), ("sleep 30".to_string(), None, true)]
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
    // Antigravity said its whole window, 1,048,576: the thread is measured against where it compacts in it.
    assert_eq!(thread.tokens.as_ref().map(|count| (count.window, count.compacts_at)), Some((Some(512_000), Some(512_000))));
    assert_eq!(run.raw_window, Some(1_048_576));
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
        turn_id: None,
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

/// A run whose session is open, with nothing sent yet.
fn a_ready_run(wire: &Wire) -> Run {
    let mut run = a_run(wire, Opening::Resume("s1".into()), on("gemini-4-carbon", "low", "default"));
    run.session = Some("s1".into());
    run.first = None;
    run
}

fn chunk(text: &str) -> Value {
    json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "sessionId": "s1", "update": {
        "sessionUpdate": "agent_message_chunk", "messageId": "r1", "content": { "type": "text", "text": text } } } })
}

fn replies(thread: &Thread) -> Vec<String> {
    thread.items.iter().filter_map(|item| match item { Item::Text { text, .. } => Some(text.clone()), _ => None }).collect()
}

fn thoughts(thread: &Thread) -> Vec<String> {
    thread.items.iter().filter_map(|item| match item { Item::Thought { text, .. } => Some(text.clone()), _ => None }).collect()
}

/// A piece of what the agent thinks or says, under `id` if it has one.
fn piece(kind: &str, id: Option<&str>, text: &str) -> Value {
    let mut update = json!({ "sessionUpdate": kind, "content": { "type": "text", "text": text } });
    if let Some(id) = id {
        update["messageId"] = json!(id);
    }
    json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "sessionId": "s1", "update": update } })
}

#[test]
fn a_checkpoint_keeps_streamed_items_while_antigravity_waits() {
    let (app, root) = app_with_a_project();
    let state = app.state::<AppState>();
    let mut thread = a_thread();
    let id = thread.id.clone();
    thread.session_id = Some("s1".into());
    state.store.lock().unwrap().data.threads.push(thread);
    let mut run = a_ready_run(&Wire::default());
    let (serial, cwd) = (run.serial, run.cwd.clone());
    let carry = |effects| {
        for effect in effects {
            carry_out(&app, &id, serial, &cwd, effect);
        }
    };
    carry(run.prompt(&[message("m1", "Check on the team")]));
    let reload = || crate::store::Store::load(root.join("state.json")).data.threads.remove(0);
    let writer = crate::start_thread_flusher(app.clone(), Duration::from_millis(20));
    let checkpoint = |reply: &str| {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let back = reload();
            if !steps(&back).is_empty() && replies(&back).last().is_some_and(|last| last == reply) {
                return back;
            }
            assert!(Instant::now() < deadline, "missing checkpoint: {back:#?}");
            thread::sleep(Duration::from_millis(5));
        }
    };
    carry(run.on_message(&piece("agent_thought_chunk", Some("r1"), "Check progress.")));
    carry(run.on_message(&chunk("I'll ")));
    carry(run.on_message(&chunk("wait.")));
    carry(run.on_message(&a_call("tool_call", "wait", "run_command", json!({ "CommandLine": "ruddy wait" }))));
    // No prompt answer or further output to trigger a save. Read only what a restart would see.
    let back = checkpoint("I'll wait.");
    assert_eq!(back.session_id.as_deref(), Some("s1"));
    assert_eq!(back.status, Status::Idle);
    assert_eq!(notices(&back), [crate::store::CLOSED]);
    assert_eq!(thoughts(&back), ["Check progress."]);
    assert_eq!(steps(&back)[0].2, ToolState::Error);
    assert_eq!(steps(&current(&app, &id))[0].2, ToolState::Running);

    carry(run.on_message(&a_call("tool_call_update", "wait", "run_command", json!({}))));
    carry(run.on_message(&piece("agent_message_chunk", Some("r2"), "Still working.")));
    let back = checkpoint("Still working.");
    assert_eq!(replies(&back), ["I'll wait.", "Still working."]);
    assert_eq!(steps(&back)[0].2, ToolState::Ok);
    assert!(run.prompting);
    state.save_on_exit();
    writer.join().unwrap();
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_cancel_reply_during_shutdown_keeps_the_worker_busy_without_owing_a_report() {
    let (app, root) = app_with_a_project();
    let state = app.state::<AppState>();
    let mut lead = a_thread();
    lead.status = Status::Idle;
    lead.team = Some(crate::team::Lead::new());
    let manager = lead.id.clone();
    let mut worker = a_thread();
    worker.asked = Some(crate::team::Asked { by: manager.clone(), name: "worker".into(), ..Default::default() });
    let id = worker.id.clone();
    state.store.lock().unwrap().data.threads.extend([lead, worker]);

    let mut run = a_ready_run(&Wire::default());
    let (serial, cwd) = (run.serial, run.cwd.clone());
    let carry = |effects| {
        for effect in effects {
            carry_out(&app, &id, serial, &cwd, effect);
        }
    };
    carry(run.prompt(&[message("m1", "Check progress")]));
    carry(run.on_message(&chunk("Checking ")));
    state.begin_exit();
    // Cancel just this test's run, as stop_all does before it releases RUNS.
    run.stopped = true;
    assert!(run.cancel());
    carry(run.on_message(&chunk("now.")));
    let effects = run.on_message(&json!({ "id": run.last_prompt, "result": { "stopReason": "cancelled" } }));
    assert!(matches!(effects.last(), Some(Effect::TurnEnded(Outcome::Interrupted))));
    RUNS.lock().unwrap().insert(id.clone(), run);
    carry(effects);
    ended(&app, &id, serial, &cwd, String::new());
    assert!(!has_run(&id));
    let worker = current(&app, &id);
    assert_eq!(worker.status, Status::Working);
    assert!(notices(&worker).is_empty());
    assert!(!worker.asked.unwrap().owes);

    state.save_on_exit();
    *state.store.lock().unwrap() = crate::store::Store::load(root.join("state.json"));
    let worker = current(&app, &id);
    assert_eq!(worker.status, Status::Idle);
    assert_eq!(replies(&worker), ["Checking now."]);
    assert_eq!(notices(&worker), [crate::store::CLOSED]);
    assert!(!worker.asked.unwrap().owes);
    assert_eq!(crate::team::tick(&app), 0);
    assert_eq!(current(&app, &manager).status, Status::Idle);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn shutdown_without_a_cancel_reply_leaves_a_waiting_worker_for_reload() {
    let (app, root) = app_with_a_project();
    let state = app.state::<AppState>();
    let mut worker = a_thread();
    worker.status = Status::Waiting;
    worker.asked = Some(crate::team::Asked::default());
    let id = worker.id.clone();
    state.store.lock().unwrap().data.threads.push(worker);
    let mut run = a_ready_run(&Wire::default());
    let serial = run.serial;
    state.begin_exit();
    run.stopped = true;
    RUNS.lock().unwrap().insert(id.clone(), run);
    ended(&app, &id, serial, "/work/project", String::new());
    assert!(!has_run(&id));
    let worker = current(&app, &id);
    assert_eq!(worker.status, Status::Waiting);
    assert!(notices(&worker).is_empty());
    assert!(!worker.asked.unwrap().owes);
    state.save_on_exit();
    let back = crate::store::Store::load(root.join("state.json"));
    assert_eq!(notices(&back.data.threads[0]), [crate::store::CLOSED]);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_reused_reply_id_cannot_move_a_new_message_back_before_a_step_or_turn() {
    let mut run = a_ready_run(&Wire::default());
    let mut thread = a_thread();
    apply(&mut thread, run.prompt(&[message("m1", "Look at this")]));
    apply(&mut thread, run.on_message(&chunk("Before.")));
    apply(&mut thread, run.on_message(&a_call("tool_call", "c", "view_file", json!({}))));
    apply(&mut thread, run.on_message(&chunk("After.")));
    assert!(matches!(thread.items[..], [Item::Text { .. }, Item::Tool { .. }, Item::Text { .. }]));
    apply(&mut thread, run.on_message(&json!({ "id": run.last_prompt, "result": { "stopReason": "end_turn" } })));
    apply(&mut thread, run.prompt(&[message("m2", "And again")]));
    apply(&mut thread, run.on_message(&chunk("Another turn.")));
    for (id, text) in [(None, "Without "), (Some(""), "an id.")] {
        apply(&mut thread, run.on_message(&piece("agent_message_chunk", id, text)));
    }
    assert_eq!(replies(&thread), ["Before.", "After.", "Another turn.", "Without an id."]);
}

#[test]
fn blank_thought_chunks_do_not_split_a_streaming_reply() {
    let mut run = a_ready_run(&Wire::default());
    let mut thread = a_thread();
    apply(&mut thread, run.on_message(&chunk("Still ")));
    for blank in ["", " \n\t"] {
        apply(&mut thread, run.on_message(&piece("agent_thought_chunk", Some("r1"), blank)));
    }
    apply(&mut thread, run.on_message(&chunk("here.")));
    assert_eq!(replies(&thread), ["Still here."]);
    assert!(thoughts(&thread).is_empty());
}

#[test]
fn thinking_is_a_thought_of_its_own_though_it_shares_the_reply_s_id() {
    let wire = Wire::default();
    let mut run = a_ready_run(&wire);
    let mut thread = a_thread();
    apply(&mut thread, run.prompt(&[message("m1", "Is the file fine?")]));
    // Blanks alone show nothing; the pieces after them are joined into one thought.
    apply(&mut thread, run.on_message(&piece("agent_thought_chunk", Some("step-1"), " \n ")));
    assert!(thoughts(&thread).is_empty());
    for words in ["Let me ", "look at ", "the file.\n"] {
        apply(&mut thread, run.on_message(&piece("agent_thought_chunk", Some("step-1"), words)));
    }
    assert_eq!(thoughts(&thread), ["Let me look at the file."]);
    // The reply, under the same id, is words of its own and leaves the thought as it was.
    for words in ["It is ", "fine."] {
        apply(&mut thread, run.on_message(&piece("agent_message_chunk", Some("step-1"), words)));
    }
    assert_eq!(thoughts(&thread), ["Let me look at the file."]);
    assert_eq!(replies(&thread), ["It is fine."]);
    assert!(matches!(thread.items[..], [Item::Thought { .. }, Item::Text { .. }]), "{:#?}", thread.items);

    // Thinking without an id is one thought until the agent does something; then a new one.
    for words in ["Now ", "check it."] {
        apply(&mut thread, run.on_message(&piece("agent_thought_chunk", None, words)));
    }
    apply(&mut thread, run.on_message(&a_call("tool_call", "t1", "view_file", json!({ "AbsolutePath": "/work/project/a.rs" }))));
    apply(&mut thread, run.on_message(&piece("agent_thought_chunk", None, "Done.")));
    apply(&mut thread, run.on_message(&piece("agent_thought_chunk", None, "  ")));
    let effects = run.on_message(&json!({ "jsonrpc": "2.0", "id": run.last_prompt, "result": { "stopReason": "end_turn" } }));
    assert_eq!(apply(&mut thread, effects), Some(Outcome::Completed));
    assert_eq!(thoughts(&thread), ["Let me look at the file.", "Now check it.", "Done."]);
    assert!(run.thoughts.is_empty() && run.unnamed_thought.is_none(), "the turn's thinking is over with it");
    // The reply is still one item, and the step sits between the thoughts.
    assert_eq!(replies(&thread), ["It is fine."]);
    assert!(matches!(thread.items[2..], [Item::Thought { .. }, Item::Tool { .. }, Item::Thought { .. }]), "{:#?}", thread.items);
}

#[test]
fn a_message_that_is_one_of_antigravity_s_commands_is_known() {
    let only = |text: &str| command_of(&[message("m1", text)]);
    assert_eq!(only("/goal make the tests pass"), Some(Own::Goal("make the tests pass".into())));
    assert_eq!(only("  /goal   Clear "), Some(Own::GoalEnds));
    assert_eq!(only("/compact"), Some(Own::Compact));
    assert_eq!(only("/compact keep the file names"), Some(Own::Compact));
    for words in ["/goal", "/goals are good", "/compacting", "say /goal", "/browser open it"] {
        assert_eq!(only(words), None, "{words}");
    }
    // Two messages, or one with a file, are words for the agent.
    assert_eq!(command_of(&[message("m1", "/compact"), message("m2", "and this")]), None);
}

#[test]
fn the_mark_a_goal_s_turn_ends_with_is_not_shown() {
    assert_eq!(unmarked("Done.\n\n<!-- GOAL_COMPLETE -->", true), ("Done.\n\n".into(), Some(GoalEnd::Met)));
    assert_eq!(unmarked("I can't.\n<!-- GOAL_CANCELLED -->\n", true), ("I can't.\n\n".into(), Some(GoalEnd::GivenUp)));
    // A mark still coming is held back, and words that only look alike are not.
    assert_eq!(unmarked("Done.\n<!-- GOAL_COMP", true), ("Done.\n".into(), None));
    assert_eq!(unmarked("See <!-- a note -->", true), ("See <!-- a note -->".into(), None));
    // Outside a goal's turn the words are as they came.
    assert_eq!(unmarked("Done. <!-- GOAL_COMPLETE -->", false), ("Done. <!-- GOAL_COMPLETE -->".into(), None));
}

#[test]
fn a_goal_is_worked_on_for_its_turn_and_its_strip_says_how_it_went() {
    let wire = Wire::default();
    let mut run = a_ready_run(&wire);
    let mut thread = a_thread();
    let effects = run.prompt(&[message("m1", "/goal write hello.txt")]);
    assert!(apply(&mut thread, effects).is_none());
    // Antigravity is told the command as it was typed, and the thread has the goal.
    assert_eq!(wire.last()["params"]["prompt"], json!([{ "type": "text", "text": "/goal write hello.txt" }]));
    let goal = thread.goal.clone().expect("the goal is the thread's");
    assert_eq!((goal.text.as_str(), goal.state), ("write hello.txt", GoalState::Active));
    assert_eq!(goal.options.model.as_deref(), Some("gemini-4-carbon"), "carrying it on uses what it was set with");
    for piece in ["Wrote hello.txt.\n\n<!-- GOAL_", "COMPLETE -->"] {
        apply(&mut thread, run.on_message(&chunk(piece)));
        assert_eq!(replies(&thread), ["Wrote hello.txt."]);
    }
    let effects = run.on_message(&json!({ "jsonrpc": "2.0", "id": run.last_prompt, "result": { "stopReason": "end_turn" } }));
    assert_eq!(apply(&mut thread, effects), Some(Outcome::Completed));
    // What `turn_ended` does with it.
    assert_eq!((run.turn, run.goal_end), (Turn::Goal, Some(GoalEnd::Met)));
    goal_settled(&mut thread, run.goal_end, true, false);
    assert_eq!(thread.goal.as_ref().map(|goal| goal.state), Some(GoalState::Met));

    // A turn that ends with no mark leaves the goal to be carried on, and Stop does the same.
    for (went_well, failed, note) in [(true, false, "The turn ended before it was met."), (false, false, "Stopped."), (false, true, "The turn failed.")] {
        thread.goal.as_mut().unwrap().state = GoalState::Active;
        goal_settled(&mut thread, None, went_well, failed);
        let goal = thread.goal.as_ref().unwrap();
        assert_eq!((goal.state, goal.note.as_deref()), (GoalState::Paused, Some(note)));
    }
    goal_settled(&mut thread, Some(GoalEnd::GivenUp), true, false);
    assert_eq!(thread.goal.as_ref().map(|goal| goal.state), Some(GoalState::Stuck));

    // `/goal clear` is Ruddy's: Antigravity keeps no goal past its turn, and is told nothing.
    let wire = Wire::default();
    let mut run = a_ready_run(&wire);
    let before = wire.lines().len();
    let effects = run.prompt(&[message("m2", "/goal clear")]);
    assert_eq!(apply(&mut thread, effects), Some(Outcome::Completed));
    assert_eq!(thread.goal, None);
    assert_eq!(wire.lines().len(), before);
}

#[test]
fn compact_is_sent_as_typed_and_the_count_waits_for_the_next_reply() {
    let wire = Wire::default();
    let mut run = a_ready_run(&wire);
    let mut thread = a_thread();
    thread.tokens = Some(Tokens { context: 11_504, ..Default::default() });
    apply(&mut thread, run.prompt(&[message("m1", "/compact")]));
    assert_eq!(wire.last()["params"]["prompt"], json!([{ "type": "text", "text": "/compact" }]));
    assert!(thread.compacting.is_some());
    assert_eq!(run.turn, Turn::Compact);
    // Antigravity says how full it was before it compacted: that is not kept.
    let usage = json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "sessionId": "s1", "update": {
        "sessionUpdate": "usage_update", "used": 12_000, "size": 1_048_576 } } });
    apply(&mut thread, run.on_message(&usage));
    assert_eq!(thread.tokens.as_ref().map(|count| count.context), Some(11_504));
    // Any other turn keeps it.
    run.turn = Turn::Words;
    apply(&mut thread, run.on_message(&usage));
    assert_eq!(thread.tokens.as_ref().map(|count| count.context), Some(12_000));
}

fn usage(used: u64, size: Option<u64>) -> Value {
    let mut update = json!({ "sessionUpdate": "usage_update", "used": used });
    if let Some(size) = size {
        update["size"] = json!(size);
    }
    json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "sessionId": "s1", "update": update } })
}

fn window_of(thread: &Thread) -> Option<(u64, Option<u64>, Option<u64>)> {
    thread.tokens.as_ref().map(|count| (count.context, count.window, count.compacts_at))
}

#[test]
fn the_count_is_measured_against_where_antigravity_compacts_not_its_whole_window() {
    // agy 1.6.1 names the whole window in every count; its own /context says where it compacts.
    let wire = Wire::default();
    let mut run = a_ready_run(&wire);
    let mut thread = a_thread();
    thread.model = Some("gemini-4-carbon".into());
    apply(&mut thread, run.on_message(&usage(12_000, Some(1_048_576))));
    assert_eq!(window_of(&thread), Some((12_000, Some(512_000), Some(512_000))));
    assert_eq!(run.raw_window, Some(1_048_576));
    // A count without the window keeps the one known.
    apply(&mut thread, run.on_message(&usage(13_000, None)));
    assert_eq!(window_of(&thread), Some((13_000, Some(512_000), Some(512_000))));

    // Claude inside Antigravity compacts at 400k of its million, as Claude Code's auto.
    let mut claude = a_thread();
    claude.model = Some("claude-opus-5-5".into());
    let mut run = a_ready_run(&wire);
    apply(&mut claude, run.on_message(&usage(5_000, Some(1_000_000))));
    assert_eq!(window_of(&claude), Some((5_000, Some(400_000), Some(400_000))));

    // A model Ruddy does not know: its whole window, and no point named.
    let mut other = a_thread();
    other.model = Some("gpt-oss-120b".into());
    let mut run = a_ready_run(&wire);
    apply(&mut other, run.on_message(&usage(5_000, Some(131_072))));
    assert_eq!(window_of(&other), Some((5_000, Some(131_072), None)));
}

#[test]
fn a_window_the_user_picked_or_ruddy_s_setting_is_the_one_measured() {
    let wire = Wire::default();
    let mut thread = a_thread();
    thread.model = Some("gemini-4-carbon".into());
    let mut run = a_ready_run(&wire);
    run.saved_compact = Some(400_000);
    run.env_compact = Some("600k".into());
    apply(&mut thread, run.on_message(&usage(12_000, Some(1_048_576))));
    assert_eq!(window_of(&thread), Some((12_000, Some(400_000), Some(400_000))), "the user's pick comes first");
    let mut run = a_ready_run(&wire);
    run.env_compact = Some("600k".into());
    apply(&mut thread, run.on_message(&usage(12_000, Some(1_048_576))));
    assert_eq!(window_of(&thread), Some((12_000, Some(600_000), Some(600_000))));
    // Back on the model's own from a smaller window: the whole window is known still.
    let mut run = a_ready_run(&wire);
    apply(&mut thread, run.on_message(&usage(12_000, None)));
    assert_eq!(window_of(&thread), Some((12_000, Some(512_000), Some(512_000))));
}

#[test]
fn a_change_of_model_brings_where_that_model_compacts() {
    let wire = Wire::default();
    let mut run = a_ready_run(&wire);
    let mut thread = a_thread();
    thread.model = Some("gemini-4-carbon".into());
    apply(&mut thread, run.on_message(&usage(20_000, Some(1_048_576))));
    let moved = json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "sessionId": "s1", "update": {
        "sessionUpdate": "config_option_update", "configOptions": [{ "id": "model", "currentValue": "claude-sonnet-5-5" }] } } });
    apply(&mut thread, run.on_message(&moved));
    assert_eq!(thread.model.as_deref(), Some("claude-sonnet-5-5"));
    assert_eq!(run.raw_window, None);
    assert_eq!(window_of(&thread), Some((20_000, Some(400_000), Some(400_000))));
    apply(&mut thread, run.on_message(&usage(21_000, Some(1_000_000))));
    assert_eq!(window_of(&thread), Some((21_000, Some(400_000), Some(400_000))));
    // A thread with no count yet gets none from a change of model.
    let mut fresh = a_thread();
    fresh.model = Some("gemini-4-carbon".into());
    apply(&mut fresh, run.on_message(&moved));
    assert_eq!(fresh.tokens, None);
}

#[test]
fn antigravity_is_started_with_where_the_user_had_it_compact() {
    let envs = |command: &Command| -> Vec<(String, Option<String>)> {
        command.get_envs().map(|(key, value)| (key.to_string_lossy().into_owned(), value.map(|value| value.to_string_lossy().into_owned()))).collect()
    };
    let picked = agy_command(Path::new("/bin/agy"), &["acp"], "/work/project", Some(400_000));
    assert!(envs(&picked).contains(&("AGY_CLI_AUTO_COMPACT_OVERRIDE".to_string(), Some("400000".to_string()))), "{:?}", envs(&picked));
    assert_eq!(picked.get_args().collect::<Vec<_>>(), ["acp"]);
    assert_eq!(picked.get_current_dir(), Some(Path::new("/work/project")));
    // None picked: the process has what Ruddy has, if anything.
    let auto = agy_command(Path::new("/bin/agy"), &["acp"], "/work/project", None);
    assert!(envs(&auto).iter().all(|(key, _)| key != "AGY_CLI_AUTO_COMPACT_OVERRIDE"), "{:?}", envs(&auto));
    // On Auto, as `start` works it out: Claude gets 400k, Gemini nothing, and a setting of the user's own stands.
    let started = |model: &str, env: Option<&str>| {
        let command = agy_command(Path::new("/bin/agy"), &["acp"], "/work/project", crate::context::agy_spawn_override(Some(model), None, env));
        envs(&command).into_iter().find(|(key, _)| key == "AGY_CLI_AUTO_COMPACT_OVERRIDE").and_then(|(_, value)| value)
    };
    assert_eq!(started("claude-opus-5-5", None), Some("400000".to_string()));
    assert_eq!(started("claude-sonnet-5-5", None), Some("400000".to_string()));
    assert_eq!(started("gemini-4-neon", None), None);
    assert_eq!(started("gemini-pro-orchestrator-neon", None), None);
    assert_eq!(started("claude-opus-5-5", Some("700k")), None);
}

#[test]
fn a_command_waits_for_the_turn_to_end() {
    let wire = Wire::default();
    let mut run = a_ready_run(&wire);
    run.prompt(&[message("m1", "first")]);
    assert!(!run.steer(&message("m2", "/compact")));
    assert!(!run.steer(&message("m3", "/goal finish")));
    assert!(run.steer(&message("m4", "and this")));
}

#[test]
fn the_slash_list_has_antigravity_s_own_commands_and_skills() {
    let _alone = the_shared_list();
    notes_here();
    let _ = std::fs::remove_file(commands_file());
    let names = || own_commands().into_iter().map(|command| command.name).collect::<Vec<_>>();
    // Before any run: what 1.5.31 lists, without what Ruddy has elsewhere or cannot keep going.
    assert_eq!(names(), ["goal", "compact", "browser", "grill-me", "teamwork", "learn", "boost", "swarm"]);
    let goal = own_commands().into_iter().find(|command| command.name == "goal").unwrap();
    assert_eq!((goal.typed.as_str(), goal.hint.as_str()), ("/goal", "<what must be true>"));
    // What a run is told is kept, skills and all. A name that could not follow a slash is left out.
    keep_commands(&json!([
        { "name": "goal", "description": "Run until the specified goal is completely finished." },
        { "name": "plan", "description": "Plan carefully before executing a task." },
        { "name": "antigravity-guide", "description": "Guide and live docs workflow for Google Antigravity." },
        { "name": "rm -rf", "description": "no" },
    ]));
    assert_eq!(names(), ["goal", "antigravity-guide"]);
    let _ = std::fs::remove_file(commands_file());
}

#[test]
fn each_project_has_its_own_slash_list() {
    let _alone = the_shared_list();
    notes_here();
    let root = std::env::temp_dir().join(format!("ruddy-agy-commands-{}", new_id()));
    let project = |name: &str| root.join(name).to_string_lossy().into_owned();
    let (one, two) = (project("one"), project("two"));
    for skill in [".agents/skills/deploy", ".agents/skills/folder"] {
        std::fs::create_dir_all(root.join("one").join(skill)).unwrap();
        std::fs::create_dir_all(root.join("one/.git")).unwrap();
    }
    std::fs::write(root.join("one/.agents/skills/folder/SKILL.md"), "---\nname: named\n---\nx\n").unwrap();
    let names = |cwd: &str| project_commands(cwd).into_iter().map(|command| command.name).collect::<Vec<_>>();
    // Before a run in it, a project has what every project has.
    assert!(names(&one).contains(&"goal".to_string()) && !names(&one).contains(&"deploy".to_string()));

    // A run is told of its project's skills. They are kept for that project alone, and the window is told once.
    let command = |name: &str| json!({ "name": name, "description": "d" });
    let told = |listed: Value| json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "sessionId": "s1", "update": {
        "sessionUpdate": "available_commands_update", "availableCommands": listed } } });
    let wire = Wire::default();
    let mut run = a_ready_run(&wire);
    run.cwd = one.clone();
    let listed = json!([command("deploy"), command("named")]);
    assert!(matches!(&run.on_message(&told(listed.clone()))[..], [Effect::CommandsKept]));
    assert!(run.on_message(&told(listed)).is_empty());
    assert_eq!(names(&one), ["deploy", "named"]);
    assert!(!names(&two).iter().any(|name| name == "deploy" || name == "named"));
    assert_ne!(project_commands_file(&one), project_commands_file(&two));

    // What goes into the list every project has is what is not this one's own.
    let all = json!([command("goal"), command("deploy"), command("named"), command("my-skill")]);
    assert_eq!(shared_commands(&one, &all), json!([command("goal"), command("my-skill")]));
    assert_eq!(shared_commands(&two, &all), all);
    for cwd in [&one, &two] {
        let _ = std::fs::remove_file(project_commands_file(cwd));
    }
    let _ = std::fs::remove_dir_all(root);
}

/// The answer to the last request, once the talk is over.
fn deadline_passed(tell: &mpsc::Sender<Value>, lines: &[Value]) {
    for line in lines.iter().filter(|line| line["method"] == "session/close") {
        let _ = tell.send(json!({ "jsonrpc": "2.0", "id": line["id"], "result": null }));
    }
}

/// Plays Antigravity for a question on the side: answers each request as agy 1.5.31 did, and
/// asks once to run a command, which must be refused.
fn plays_antigravity(copy: &'static str) -> (Wire, mpsc::Receiver<Value>, std::thread::JoinHandle<()>) {
    let wire = Wire::default();
    let (tell, said) = mpsc::channel();
    let heard = wire.clone();
    let player = std::thread::spawn(move || {
        let mut answered = 0;
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            // Only whole lines: Ruddy may be writing one.
            let lines: Vec<Value> = {
                let written = heard.0.lock().unwrap();
                let text = String::from_utf8_lossy(&written).into_owned();
                let whole = text.rfind('\n').map_or("", |end| &text[..end]).to_string();
                whole.lines().map(|line| serde_json::from_str(line).unwrap()).collect()
            };
            if lines[answered..].iter().any(|line| line["method"] == "session/close") {
                deadline_passed(&tell, &lines[answered..]);
                return;
            }
            for line in &lines[answered..] {
                let id = line["id"].clone();
                let answer = |result: Value| json!({ "jsonrpc": "2.0", "id": id, "result": result });
                let says = |text: &str| json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "sessionId": copy, "update": {
                    "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": text } } } });
                let sent = match line["method"].as_str() {
                    Some("initialize") => vec![answer(json!({ "protocolVersion": 1 }))],
                    Some("session/fork") => vec![answer(json!({ "sessionId": copy }))],
                    Some("session/set_config_option") => vec![answer(json!({ "configOptions": [] }))],
                    Some("session/prompt") => vec![
                        json!({ "jsonrpc": "2.0", "id": 0, "method": "session/request_permission", "params": { "sessionId": copy,
                            "toolCall": { "toolCallId": "c1", "title": "ls" },
                            "options": [{ "optionId": "allow", "kind": "allow_once" }, { "optionId": "deny", "kind": "reject_once" }] } }),
                        // The thread's own session says something meanwhile: that is not the answer.
                        json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "sessionId": "s1", "update": {
                            "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": "busy" } } } }),
                        says("main"),
                        says(".rs"),
                        answer(json!({ "stopReason": "end_turn" })),
                    ],
                    Some("session/close") => vec![answer(Value::Null)],
                    _ => Vec::new(),
                };
                for message in sent {
                    let _ = tell.send(message);
                }
            }
            answered = lines.len();
            std::thread::sleep(Duration::from_millis(5));
        }
    });
    (wire, said, player)
}

#[test]
fn a_question_on_the_side_is_asked_in_a_copy_that_does_nothing() {
    let copy = "5fd137db-5d11-4720-856e-79b5647fe97a";
    let (wire, said, player) = plays_antigravity(copy);
    let asking = side::Asking { cwd: "/work/project", session: "cd7b2109-6560-45fa-9152-bd6a7c353f72", model: Some("gemini-4-carbon"), question: "Which file?" };
    let mut out = wire.clone();
    let mut made = None;
    let answer = side::converse(&mut out, &said, Instant::now() + Duration::from_secs(5), &asking, &mut made);
    assert_eq!(answer.as_deref(), Ok("main.rs"));
    assert_eq!(made.as_deref(), Some(copy), "the copy is known, to be deleted");
    let lines = wire.lines();
    let asked: Vec<&str> = lines.iter().filter_map(|line| line["method"].as_str()).collect();
    let set = "session/set_config_option";
    assert_eq!(asked, ["initialize", "session/fork", set, set, set, "session/prompt", "session/close"]);
    assert_eq!(lines[1]["params"], json!({ "sessionId": "cd7b2109-6560-45fa-9152-bd6a7c353f72", "cwd": "/work/project", "mcpServers": [] }));
    assert_eq!(lines[2]["params"]["value"], "gemini-4-carbon");
    assert_eq!(lines[3]["params"], json!({ "sessionId": copy, "configId": "thought_level", "value": "low" }));
    assert_eq!(lines[4]["params"], json!({ "sessionId": copy, "configId": "mode", "value": "default" }));
    assert_eq!(lines[5]["params"]["sessionId"], copy);
    assert_eq!(lines[5]["params"]["prompt"][0]["text"], crate::side::prompt("Which file?"));
    // The step it asked to take was refused.
    let refused = lines.iter().find(|line| line["id"] == 0 && line["method"].is_null()).expect("the request was answered");
    assert_eq!(refused["result"], json!({ "outcome": { "outcome": "selected", "optionId": "deny" } }));
    player.join().unwrap();

    // Only a whole id is ever taken for a copy, and so deleted.
    assert!(side::whole_id(copy));
    for not in ["5fd137db", "", "--yes", "5fd137db-5d11-4720-856e-79b5647fe97a-x", "5fd137db-5d11-4720-856e-79b5647fe97g"] {
        assert!(!side::whole_id(not), "{not}");
    }
    let (wire, said, player) = plays_antigravity("5fd137db");
    let mut out = wire.clone();
    let mut made = None;
    let answer = side::converse(&mut out, &said, Instant::now() + Duration::from_secs(5), &asking, &mut made);
    assert!(answer.is_err());
    assert_eq!(made, None);
    player.join().unwrap();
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
    assert!(thread.marks.session_lost, "it can go on in a new one");

    // Signed out, the session is still there for when the user is back.
    let mut run = a_run(&Wire::default(), Opening::Resume("kept".into()), on("gemini-4-neon", "high", "default"));
    let mut thread = a_thread();
    apply(&mut thread, run.on_message(&hello));
    let out = json!({ "jsonrpc": "2.0", "id": 2, "error": { "code": -32603, "message": "Internal error: user is not signed in" } });
    assert!(matches!(apply(&mut thread, run.on_message(&out)), Some(Outcome::Failed(_))));
    assert!(!thread.marks.session_lost);
}

/// Stands in for `agy acp`: a turn goes on until it is cancelled, and Antigravity takes a moment
/// to say that it has. What it is asked and when it goes is written down beside it, in order.
#[cfg(unix)]
const TAKES_ITS_TIME: &str = r#"#!/bin/sh
log="$0.log"
note() { echo "$$ $1" >> "$log"; }
id_of() { printf '%s' "$1" | sed -n 's/.*"id":\([0-9]*\).*/\1/p'; }
note begun
prompt=
while IFS= read -r line; do
  id=$(id_of "$line")
  case "$line" in
    *'"initialize"'*) echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{\"protocolVersion\":1}}" ;;
    *'"session/new"'*) note new; echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{\"sessionId\":\"s1\",\"configOptions\":[]}}" ;;
    *'"session/resume"'*) note resume; echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{\"configOptions\":[]}}" ;;
    *'"session/prompt"'*)
      note prompt; prompt=$id
      echo '{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s1","update":{"sessionUpdate":"agent_message_chunk","messageId":"r'$$'","content":{"type":"text","text":"On it."}}}}' ;;
    *'"session/cancel"'*)
      note cancel
      [ -f "$0.deaf" ] && continue
      sleep 0.7
      note answered
      echo "{\"jsonrpc\":\"2.0\",\"id\":$prompt,\"result\":{\"stopReason\":\"cancelled\"}}" ;;
    *) [ -n "$id" ] && echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{\"configOptions\":[]}}" ;;
  esac
done
note closed
sleep 0.5
note gone
"#;

#[cfg(unix)]
fn app_with_a_stand_in() -> (tauri::AppHandle<tauri::test::MockRuntime>, PathBuf, PathBuf) {
    use crate::sys::RealPath;
    use std::os::unix::fs::PermissionsExt;
    let (app, root) = app_with_a_project();
    let script = root.join("agy-stand-in.sh");
    std::fs::write(&script, TAKES_ITS_TIME).unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let folder = root.join("project").real_path().unwrap();
    STAND_INS.lock().unwrap().insert(folder.to_string_lossy().into_owned(), script.clone());
    (app, root, script)
}

/// What the stand-in wrote down, each process by the order it came in: "1 begun", "2 resume".
#[cfg(unix)]
fn noted(script: &Path) -> Vec<String> {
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

/// Stop gives the turn up and hears Antigravity out: its input is closed only once it has said
/// that the turn is over. Resume at once waits until that process has gone, to the last, before
/// another asks for the same session.
#[cfg(unix)]
#[test]
fn stop_hears_a_turn_out_and_resume_waits_for_its_process_to_go() {
    let (app, root, script) = app_with_a_stand_in();
    let options = || on("gemini-4-carbon", "low", "default");
    let sent = dispatch(&app, "p", "Build it.", Choice::New, options(), Vec::new()).unwrap();
    let id = sent.thread_id;
    until("the reply", || !replies(&current(&app, &id)).is_empty());

    crate::stop(app.clone(), id.clone());
    let stopping = current(&app, &id);
    assert_eq!((stopping.status, stopping.marks.stopping.is_some()), (Status::Working, true), "{stopping:#?}");
    let stopped = settled(&app, &id);
    assert!(stopped.halted().is_some_and(|halt| !halt.forced), "{stopped:#?}");
    assert_eq!(stopped.session_id.as_deref(), Some("s1"));
    assert_eq!(noted(&script)[..5], ["1 begun", "1 new", "1 prompt", "1 cancel", "1 answered"], "not closed before it had answered");

    // The process is still on its way out. Pressed twice, it goes on once.
    crate::thread_do(app.clone(), id.clone(), "resume".into(), None).unwrap();
    crate::thread_do(app.clone(), id.clone(), "resume".into(), None).unwrap();
    until("the next turn", || noted(&script).contains(&"2 prompt".to_string()));
    assert_eq!(noted(&script)[5..], ["1 closed", "1 gone", "2 begun", "2 resume", "2 prompt"]);
    let on = current(&app, &id);
    assert_eq!((on.status, on.halted()), (Status::Working, None), "{on:#?}");
    assert_eq!(on.items.iter().filter(|item| crate::model::is_resume(item)).count(), 1);
    assert_eq!(on.marks.ran.as_ref().and_then(|ran| ran.model.as_deref()), Some("gemini-4-carbon"), "on what the last turn ran on");

    // One that does not answer is ended at once when Stop is pressed again.
    std::fs::write(format!("{}.deaf", script.display()), "").unwrap();
    crate::stop(app.clone(), id.clone());
    until("the cancel", || noted(&script).last().is_some_and(|line| line == "2 cancel"));
    let pressed = Instant::now();
    crate::stop(app.clone(), id.clone());
    let forced = settled(&app, &id);
    assert!(pressed.elapsed() < Duration::from_secs(3), "{:?}", pressed.elapsed());
    assert!(forced.halted().is_some_and(|halt| halt.forced), "{forced:#?}");
    until("its run is let go", || !has_run(&id));
    let _ = std::fs::remove_dir_all(root);
}

/// A plan that waits has no run to end. Stop leaves it unanswered, and the thread is no longer
/// waiting on it.
#[test]
fn stop_puts_a_waiting_plan_away() {
    let (app, root) = app_with_a_project();
    let mut run = a_ready_run(&Wire::default());
    run.plan = Some(PlanMade { title: "Antigravity has a plan".into(), text: "1. Do it".into() });
    let mut thread = a_thread();
    thread.session_id = Some("s1".into());
    thread.items.push(serde_json::from_value(json!({ "kind": "user", "id": "m1", "at": 0, "text": "Plan it" })).unwrap());
    thread.status = Status::Idle;
    leave_plan(&mut thread, &mut run, true);
    let id = thread.id.clone();
    assert!(plan_waits(&id) && thread.status == Status::Waiting);
    app.state::<AppState>().store.lock().unwrap().data.threads.push(thread);

    crate::stop(app.clone(), id.clone());
    let thread = current(&app, &id);
    assert!(!plan_waits(&id));
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert!(thread.halted().is_some(), "{thread:#?}");
    assert!(thread.items.iter().any(|item| matches!(item, Item::Approval { plan: true, state: ApprovalState::Expired, .. })), "{thread:#?}");
    assert_eq!(notices(&thread), [STOPPED], "said once");
    let _ = std::fs::remove_dir_all(root);
}

/// A step Antigravity tells of, as it starts (`tool_call`) or as it ends (`tool_call_update`).
fn a_call(update: &str, id: &str, name: &str, input: Value) -> Value {
    let status = if update == "tool_call" { "in_progress" } else { "completed" };
    json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "sessionId": "s1", "update": {
        "sessionUpdate": update, "toolCallId": id, "name": name, "kind": "other", "title": format!("Run {name}"),
        "status": status, "rawInput": input } } })
}

fn checklists(thread: &Thread) -> Vec<Vec<(String, TodoState)>> {
    let lists = thread.items.iter().filter_map(|item| match item {
        Item::Checklist { steps, .. } => Some(steps.iter().map(|step| (step.title.clone(), step.status)).collect()),
        _ => None,
    });
    lists.collect()
}

#[test]
fn antigravity_s_checklist_is_one_item_a_turn_kept_up_to_date() {
    let wire = Wire::default();
    let mut run = a_ready_run(&wire);
    let mut thread = a_thread();
    apply(&mut thread, run.prompt(&[message("m1", "Add a pause key")]));
    let set_out = |done: usize| {
        let steps: Vec<Value> = ["Add the flag", "Bind the keys"]
            .iter()
            .enumerate()
            .map(|(at, title)| json!({ "title": title, "status": if at < done { "done" } else if at == done { "in_progress" } else { "pending" } }))
            .collect();
        json!({ "steps": steps })
    };
    for (id, done) in [("c1", 0), ("c2", 1)] {
        apply(&mut thread, run.on_message(&a_call("tool_call", id, "update_steps", set_out(done))));
        apply(&mut thread, run.on_message(&a_call("tool_call_update", id, "update_steps", set_out(done))));
    }
    // Each time it is told again, the one list changes where it was first set out, and no step row shows.
    assert_eq!(checklists(&thread), [[("Add the flag".to_string(), TodoState::Done), ("Bind the keys".to_string(), TodoState::InProgress)]]);
    assert!(steps(&thread).is_empty(), "{:?}", steps(&thread));
    // The next turn sets out its own.
    apply(&mut thread, run.prompt(&[message("m2", "And a resume key")]));
    apply(&mut thread, run.on_message(&a_call("tool_call", "c3", "update_steps", set_out(2))));
    assert_eq!(checklists(&thread).len(), 2);
    assert!(checklists(&thread)[1].iter().all(|(_, state)| *state == TodoState::Done));
}

#[test]
fn a_walkthrough_opens_in_the_page_tab_and_a_plan_waits_for_its_answer() {
    assert_eq!(doc_title("/b/implementation_plan.md"), "Plan");
    assert_eq!(doc_title("/b/walkthrough.md"), "Walkthrough");
    assert_eq!(doc_title("/b/release-notes.md"), "Release notes");
    let wire = Wire::default();
    let mut run = a_ready_run(&wire);
    let mut thread = a_thread();
    thread.session_id = Some("s1".into());
    apply(&mut thread, run.prompt(&[message("m1", "Plan a pause key")]));
    let brain = "/home/me/.gemini/antigravity-cli/brain/s1";
    let wrote = |file: &str, text: &str, review: bool| {
        json!({ "ArtifactMetadata": { "RequestFeedback": review, "Summary": "…", "UserFacing": true }, "Content": text, "Path": format!("{brain}/{file}"), "Overwrite": true })
    };
    // A file of its own that is not for the user stays an ordinary step.
    let mine = json!({ "ArtifactMetadata": { "UserFacing": false }, "Content": "x", "Path": format!("{brain}/notes.md") });
    apply(&mut thread, run.on_message(&a_call("tool_call", "c0", "write_file", mine)));
    apply(&mut thread, run.on_message(&a_call("tool_call", "c1", "write_file", wrote("walkthrough.md", "# Walkthrough", false))));
    apply(&mut thread, run.on_message(&a_call("tool_call", "c2", "write_file", wrote("implementation_plan.md", "# Plan\n1. Do it", true))));
    let pages: Vec<Option<Page>> = thread.items.iter().filter_map(|item| match item { Item::Tool { page, .. } => Some(page.clone()), _ => None }).collect();
    assert_eq!(pages[0], None);
    assert_eq!(pages[1], Some(Page::Doc { title: "Walkthrough".into(), path: format!("{brain}/walkthrough.md"), text: "# Walkthrough".into() }));
    assert!(matches!(&pages[2], Some(Page::Doc { title, .. }) if title == "Plan"));
    let summaries: Vec<String> = steps(&thread).into_iter().map(|(_, summary, _)| summary).collect();
    assert_eq!(&summaries[1..], ["Wrote the walkthrough", "Wrote the plan"]);
    assert_eq!(run.plan, Some(PlanMade { title: "Antigravity has a plan".into(), text: "# Plan\n1. Do it".into() }));

    // A turn that did not end well leaves no plan to answer.
    let mut stopped = thread.clone();
    leave_plan(&mut stopped, &mut a_ready_run(&wire), false);
    assert!(waiting(&stopped).is_none());

    // Once the turn is over the plan waits, at the end of the thread, with no run behind it.
    apply(&mut thread, run.on_message(&chunk("Have a look at the plan.")));
    thread.status = Status::Idle;
    leave_plan(&mut thread, &mut run, true);
    let (approval, title, detail, tool) = waiting(&thread).expect("the plan waits");
    assert_eq!((title.as_str(), detail.as_str(), tool.as_str()), ("Antigravity has a plan", "# Plan\n1. Do it", "Plan"));
    assert!(matches!(thread.items.last(), Some(Item::Approval { plan: true, .. })));
    assert_eq!(thread.status, Status::Waiting);
    assert!(plan_waits(&thread.id));

    // Approved, it is carried out in the plan's session, in the run's own mode, and what Antigravity is told is no message of the user's.
    let planned = take_plan(&thread.id, Some(&approval)).expect("its card answers it");
    assert!(!plan_waits(&thread.id));
    let args = carrying_out(&thread.id, planned);
    assert_eq!((args.resume.as_deref(), args.options.mode.as_deref(), args.options.model.as_deref()), (Some("s1"), Some("default"), Some("gemini-4-carbon")));
    assert_eq!(args.messages.iter().map(|message| message.text.as_str()).collect::<Vec<_>>(), ["Approved. Go ahead."]);

    // A message sent while it waits is its answer: not yet.
    leave_plan(&mut thread, &mut run, true);
    assert!(!plan_waits(&thread.id), "a plan is presented once");
    run.plan = Some(PlanMade { title: "Antigravity has a plan".into(), text: "again".into() });
    leave_plan(&mut thread, &mut run, true);
    assert!(take_plan(&thread.id, Some("another card")).is_none() && plan_waits(&thread.id));
    set_plan_aside(&mut thread);
    assert!(!plan_waits(&thread.id));
    assert!(waiting(&thread).is_none_or(|(id, ..)| id == approval), "the second plan is set aside");
}

/// The note on the card of a plan that a run on `options` ended on, and the run that carries it out.
fn a_plan_approved(options: RunOptions) -> (Option<String>, StartArgs) {
    let mut run = a_run(&Wire::default(), Opening::Resume("s1".into()), options);
    run.session = Some("s1".into());
    run.plan = Some(PlanMade { title: "Antigravity has a plan".into(), text: "1. Do it".into() });
    let mut thread = a_thread();
    leave_plan(&mut thread, &mut run, true);
    let Some(Item::Approval { id, note, plan: true, .. }) = thread.items.last() else { panic!("no plan waits: {thread:#?}") };
    let planned = take_plan(&thread.id, Some(id)).expect("its card answers it");
    (note.clone(), carrying_out(&thread.id, planned))
}

#[test]
fn a_plan_made_in_plan_is_carried_out_in_ask_first() {
    let (note, args) = a_plan_approved(on("gemini-4-carbon", "low", PLAN_MODE));
    assert_eq!(note.as_deref(), Some(CARRIES_OUT_NOTE));
    assert_eq!(args.options.mode.as_deref(), Some(CARRIES_OUT));
    assert_eq!((args.resume.as_deref(), args.options.model.as_deref()), (Some("s1"), Some("gemini-4-carbon")));
}

/// Antigravity may stop on a plan in any mode. Approving it does not take away what the user let it do.
#[test]
fn a_plan_made_in_another_mode_is_carried_out_in_that_mode() {
    for mode in [Some(FULL_ACCESS), Some("auto"), Some("accept-edits"), Some("default"), None] {
        let options = RunOptions { mode: mode.map(str::to_string), ..on("gemini-4-carbon", "low", "default") };
        let (note, args) = a_plan_approved(options);
        assert_eq!(note, None, "{mode:?}: the mode does not change, so the card names none");
        assert_eq!(args.options.mode.as_deref(), mode);
        assert_eq!((args.resume.as_deref(), args.options.model.as_deref()), (Some("s1"), Some("gemini-4-carbon")), "{mode:?}");
        let settings = Settings::from(&args.options).unwrap();
        assert_eq!(settings.skips_asking, mode == Some(FULL_ACCESS), "{mode:?}");
        assert_eq!(settings.args().contains(&"--dangerously-skip-permissions"), mode == Some(FULL_ACCESS), "{mode:?}");
    }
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

    // A question on the side is answered in a copy, which is deleted after.
    let conversations = PathBuf::from(std::env::var_os("HOME").unwrap()).join(".gemini/antigravity-cli/conversations");
    let side_answer = |question: &str| {
        let asked = Instant::now();
        let answer = crate::side::side_question(app.clone(), first.thread_id.clone(), question.into());
        let copy = side::MADE.lock().unwrap().last().cloned().expect("a copy was made");
        println!("asked on the side in {:?}: {answer:?}", asked.elapsed());
        assert!(!conversations.join(format!("{copy}.db")).exists(), "the copy {copy} was deleted");
        assert_ne!(copy, session);
        answer.unwrap()
    };
    let asked = "What exact text did I ask you to reply with? Reply with only that text.";
    assert!(side_answer(asked).contains("ruddy-agy-e2e"));

    // 2. Carried on: a command is asked for, allowed, and run in the project.
    let resume = || Choice::Resume { thread_id: first.thread_id.clone() };
    dispatch(&app, "p", "Run exactly this shell command in the project folder: echo e2e | tee e2e.txt  Then reply: done", resume(), options(), Vec::new()).unwrap();
    let thread = settled(&app, &first.thread_id);
    assert_eq!(thread.status, Status::Waiting, "{thread:#?}");
    let (approval, title, detail, _) = waiting(&thread).expect("the command is asked for");
    assert_eq!((title.as_str(), detail.as_str()), ("Antigravity wants to run a command", "echo e2e | tee e2e.txt"));
    crate::runner::answer(&app, &first.thread_id, &approval, Answer::Once).unwrap();
    let thread = settled(&app, &first.thread_id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert_eq!(thread.session_id.as_deref(), Some(session.as_str()));
    assert_eq!(std::fs::read_to_string(root.join("project/e2e.txt")).unwrap().trim(), "e2e");
    // What the command printed is kept for its card, without Antigravity's words around it.
    let (step, code) = thread
        .items
        .iter()
        .find_map(|item| match item {
            Item::Tool { id, run: Some(run), .. } if run.command.contains("tee") => Some((id.clone(), run.code)),
            _ => None,
        })
        .expect("the command's step");
    assert_eq!(code, Some(0));
    let kept = crate::outputs::read(&app.state::<AppState>().outputs, &first.thread_id, &step).unwrap_or_default();
    assert_eq!(kept.trim(), "e2e", "as kept: {kept:?}");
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
    // The side question is answered while the turn goes on.
    assert!(side_answer(asked).contains("ruddy-agy-e2e"));
    assert_eq!(current(&app, &first.thread_id).status, Status::Working);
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

    // 5. A goal is worked on for its turn; the mark that says it is met is not shown.
    dispatch(&app, "p", "/goal Reply with exactly the word ready and nothing else.", resume(), options(), Vec::new()).unwrap();
    let thread = settled(&app, &first.thread_id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    let goal = thread.goal.clone().expect("the thread has the goal");
    assert_eq!(goal.state, crate::model::GoalState::Met, "{thread:#?}");
    assert!(last_reply(&thread).contains("ready") && !last_reply(&thread).contains("GOAL"), "{thread:#?}");
    gone(&first.thread_id);

    // 6. Compact: Antigravity says nothing, and Ruddy says it was done.
    dispatch(&app, "p", "/compact", resume(), options(), Vec::new()).unwrap();
    let thread = settled(&app, &first.thread_id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert!(notices(&thread).last().is_some_and(|said| said.starts_with("Conversation compacted")), "{thread:#?}");
    assert_eq!(thread.tokens.as_ref().map(|count| count.context), Some(0));
    assert_eq!(thread.compacting, None);
    gone(&first.thread_id);
    // What it was told before is still known after.
    dispatch(&app, "p", "What exact text did I ask you to reply with in my first message? Reply with only that text.", resume(), options(), Vec::new()).unwrap();
    let thread = settled(&app, &first.thread_id);
    assert!(last_reply(&thread).contains("ruddy-agy-e2e"), "{thread:#?}");
    assert!(thread.tokens.as_ref().is_some_and(|count| count.context > 0));
    gone(&first.thread_id);

    let _ = std::fs::remove_dir_all(root);
}

/// Runs the real Antigravity in Full access: a command runs without a card, and in the same
/// thread's next turn, in Ask first, it is asked for again. Only when asked:
///
///     cargo test -- --ignored real_antigravity_works_without_asking
#[test]
#[ignore]
fn real_antigravity_works_without_asking_in_full_access() {
    notes_here();
    let (app, root) = app_with_a_project();
    let ask = |what: &str| format!("Run exactly this shell command in the project folder: {what}  Then reply: done");

    // 1. Full access: the command runs, and nothing is asked.
    let first = dispatch(&app, "p", &ask("rm -f gone.txt && echo full | tee full.txt"), Choice::New, on("gemini-4-carbon", "low", FULL_ACCESS), Vec::new()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(240);
    let thread = loop {
        let thread = current(&app, &first.thread_id);
        assert!(waiting(&thread).is_none(), "Full access asked: {thread:#?}");
        if thread.status != Status::Working {
            break thread;
        }
        assert!(Instant::now() < deadline, "the turn never ended: {thread:#?}");
        thread::sleep(Duration::from_millis(200));
    };
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert_eq!(std::fs::read_to_string(root.join("project/full.txt")).unwrap().trim(), "full");
    let deadline = Instant::now() + Duration::from_secs(15);
    while has_run(&first.thread_id) {
        assert!(Instant::now() < deadline, "the run never ended");
        thread::sleep(Duration::from_millis(50));
    }

    // 2. The same thread in Ask first: Antigravity is started as before, and asks.
    let resume = Choice::Resume { thread_id: first.thread_id.clone() };
    dispatch(&app, "p", &ask("echo asked | tee asked.txt"), resume, on("gemini-4-carbon", "low", "default"), Vec::new()).unwrap();
    let thread = settled(&app, &first.thread_id);
    assert_eq!(thread.status, Status::Waiting, "{thread:#?}");
    let (approval, title, ..) = waiting(&thread).expect("the command is asked for");
    assert_eq!(title, "Antigravity wants to run a command");
    crate::runner::answer(&app, &first.thread_id, &approval, Answer::Deny).unwrap();
    let thread = settled(&app, &first.thread_id);
    assert_ne!(thread.status, Status::Working, "{thread:#?}");
    assert!(!root.join("project/asked.txt").exists());

    let _ = std::fs::remove_dir_all(root);
}

/// Runs the real Antigravity in Plan mode: a plan it writes for the user waits over the box,
/// and, approved, is carried out with a checklist and a walkthrough. Only when asked:
///
///     cargo test -- --ignored real_antigravity_plans
#[test]
#[ignore]
fn real_antigravity_plans_then_carries_its_plan_out() {
    notes_here();
    let (app, root) = app_with_a_project();
    let ask = "Make a file named hello.txt in the project folder that holds the single line: hi from agy. \
               Write an implementation plan for it first and ask me to review it.";
    let first = dispatch(&app, "p", ask, Choice::New, on("gemini-4-carbon", "low", "plan"), Vec::new()).unwrap();
    // It may ask to look around first; that is allowed, until the plan waits.
    let deadline = Instant::now() + Duration::from_secs(240);
    let thread = loop {
        let thread = settled(&app, &first.thread_id);
        match waiting(&thread) {
            Some((id, _, _, tool)) if tool != "Plan" => crate::runner::answer(&app, &first.thread_id, &id, Answer::Once).unwrap(),
            _ => break thread,
        }
        assert!(Instant::now() < deadline, "no plan: {thread:#?}");
        thread::sleep(Duration::from_millis(300));
    };
    println!("{:#?}", thread.items);
    assert_eq!(thread.status, Status::Waiting, "{thread:#?}");
    let (approval, title, detail, tool) = waiting(&thread).expect("the plan waits for its answer");
    assert_eq!((title.as_str(), tool.as_str()), ("Antigravity has a plan", "Plan"));
    assert!(detail.contains("hello.txt"), "{detail}");
    assert!(plan_waits(&first.thread_id));
    assert!(!root.join("project/hello.txt").exists(), "nothing is done before it is approved");

    crate::runner::answer(&app, &first.thread_id, &approval, Answer::Once).unwrap();
    // Carried out in Ask first: whatever it asks for on the way is allowed.
    let deadline = Instant::now() + Duration::from_secs(240);
    let thread = loop {
        let thread = current(&app, &first.thread_id);
        match waiting(&thread) {
            Some((id, ..)) if thread.status == Status::Waiting => crate::runner::answer(&app, &first.thread_id, &id, Answer::Once).unwrap(),
            None if thread.status != Status::Working && thread.status != Status::Waiting => break thread,
            _ => {}
        }
        assert!(Instant::now() < deadline, "never finished: {thread:#?}");
        thread::sleep(Duration::from_millis(300));
    };
    println!("{:#?}", thread.items);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert_eq!(std::fs::read_to_string(root.join("project/hello.txt")).unwrap().trim(), "hi from agy");
    let said: Vec<&str> = thread.items.iter().filter_map(|item| match item { Item::User { text, .. } => Some(text.as_str()), _ => None }).collect();
    assert_eq!(said, [ask], "the approval is no message of the user's");
    let lists = checklists(&thread);
    let docs: Vec<String> = thread.items.iter().filter_map(|item| match item { Item::Tool { page: Some(Page::Doc { title, .. }), .. } => Some(title.clone()), _ => None }).collect();
    println!("checklists: {lists:?}\ndocuments: {docs:?}");
    assert!(docs.iter().any(|title| title == "Plan"), "{docs:?}");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_manager_s_own_swarm_command_is_let_through_unasked() {
    let wire = Wire::default();
    let mut run = a_ready_run(&wire);
    let mut thread = a_thread();
    apply(&mut thread, run.prompt(&[message("m1", "Make the game")]));
    let asks = |id: u64, command: &str| {
        json!({ "jsonrpc": "2.0", "id": id, "method": "session/request_permission", "params": { "sessionId": "s1",
            "toolCall": { "toolCallId": format!("c{id}"), "name": "run_command", "kind": "execute", "title": command,
                "rawInput": { "CommandLine": command, "WaitMsBeforeAsync": 500 } },
            "options": [{ "optionId": "allow", "kind": "allow_once", "name": "Allow" }, { "optionId": "deny", "kind": "reject_once", "name": "Deny" }] } })
    };
    let swarm = crate::team::call(&crate::team::Lead::new(), crate::agy::ID);
    apply(&mut thread, run.on_message(&asks(7, &format!("{swarm} spawn --agent codex --name art 'Draw six sprites.'"))));
    assert!(waiting(&thread).is_none(), "Ruddy's own command asks nothing");
    assert_eq!(wire.last(), json!({ "jsonrpc": "2.0", "id": 7, "result": { "outcome": { "outcome": "selected", "optionId": "allow" } } }));
    // Called by its older name, as a thread told before the rename calls it.
    let team = swarm.replacen("' swarm ", "' team ", 1);
    assert_ne!(team, swarm);
    apply(&mut thread, run.on_message(&asks(6, &format!("{team} list"))));
    assert!(waiting(&thread).is_none(), "nor by its older name");
    assert_eq!(wire.last(), json!({ "jsonrpc": "2.0", "id": 6, "result": { "outcome": { "outcome": "selected", "optionId": "allow" } } }));
    // Anything the shell would act on beside it is asked for as usual.
    apply(&mut thread, run.on_message(&asks(8, &format!("{swarm} list; rm -rf ."))));
    assert!(waiting(&thread).is_some());
    apply(&mut thread, run.on_message(&asks(9, "npm test")));
    assert_eq!(thread.items.iter().filter(|item| matches!(item, Item::Approval { .. })).count(), 2);
}

#[test]
fn ruddy_s_browser_asks_nothing_and_another_servers_does() {
    let wire = Wire::default();
    let mut run = a_ready_run(&wire);
    let mut thread = a_thread();
    apply(&mut thread, run.prompt(&[message("m1", "Check the game")]));
    // As Antigravity 1.5.31 asks before a server's step, in Auto too.
    let asks = |id: u64, server: &str, tool: &str, arguments: Value| {
        let call = json!({ "Arguments": arguments, "ServerName": server, "ToolName": tool });
        json!({ "jsonrpc": "2.0", "id": id.to_string(), "method": "session/request_permission", "params": { "sessionId": "s1",
            "toolCall": { "sessionUpdate": "tool_call", "toolCallId": format!("c{id}"), "name": "call_mcp_tool", "args": call,
                "status": "pending", "kind": "execute", "title": format!("MCP Tool {tool}"), "rawInput": call },
            "options": [{ "optionId": "allow", "name": "Allow", "kind": "allow_once" }, { "optionId": "deny", "name": "Deny", "kind": "reject_once" }] } })
    };
    let allowed = |id: u64| json!({ "jsonrpc": "2.0", "id": id.to_string(), "result": { "outcome": { "outcome": "selected", "optionId": "allow" } } });
    let browser = crate::browser::SERVER;
    let steps = [
        ("browser_navigate", json!({ "url": "http://127.0.0.1:4173/?m=b03&cp=2" })),
        ("browser_wait_for", json!({ "time": 3 })),
        ("browser_take_screenshot", json!({})),
        ("browser_console_messages", json!({})),
        ("browser_click", json!({ "element": "Start", "ref": "e4" })),
    ];
    for (n, (tool, arguments)) in steps.into_iter().enumerate() {
        let id = 10 + n as u64;
        apply(&mut thread, run.on_message(&asks(id, browser, tool, arguments)));
        assert_eq!(wire.last(), allowed(id), "{tool}");
    }
    assert!(waiting(&thread).is_none(), "{thread:#?}");
    // Another server's step is asked for, a look in the user's own Chrome included.
    apply(&mut thread, run.on_message(&asks(22, "claude-in-chrome", "computer", json!({ "action": "screenshot" }))));
    assert!(waiting(&thread).is_some());
    apply(&mut thread, run.on_message(&asks(23, "ruddy-browser-two", "browser_take_screenshot", json!({}))));
    assert_eq!(thread.items.iter().filter(|item| matches!(item, Item::Approval { .. })).count(), 2);
}

/// What agy 1.5.31 answered a prompt sent while a step of the turn waited on the user (2026-12-15).
fn refused(id: Option<u64>) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32603, "message": "Can't add this prompt to session s1: the running prompt is waiting for a permission or question answer; answer it or send session/cancel, then send this prompt again" } })
}

/// A command Antigravity asks to run.
fn asks_to_run(id: u64, command: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "method": "session/request_permission", "params": { "sessionId": "s1",
        "toolCall": { "toolCallId": format!("c{id}"), "name": "run_command", "kind": "execute", "title": command,
            "rawInput": { "CommandLine": command, "WaitMsBeforeAsync": 500 } },
        "options": [{ "optionId": "allow", "kind": "allow_once", "name": "Allow" }, { "optionId": "deny", "kind": "reject_once", "name": "Deny" }] } })
}

/// A message the user sent while the turn ran, as the thread keeps it until the agent reads it.
fn sent_mid_turn(thread: &mut Thread, id: &str, text: &str) {
    thread.items.push(Item::User {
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
    });
}

fn read(thread: &Thread, message: &str) -> bool {
    thread.items.iter().any(|item| matches!(item, Item::User { id, follow_up: None, steered: true, .. } if id == message))
}

fn prompts_of(wire: &Wire) -> Vec<Value> {
    wire.all("session/prompt").into_iter().map(|line| line["params"]["prompt"].clone()).collect()
}

fn words(text: &str) -> Value {
    json!([{ "type": "text", "text": text }])
}

#[test]
fn one_answer_only_acknowledges_one_steer_and_late_refusal_keeps_the_message() {
    let mut run = a_ready_run(&Wire::default());
    let mut thread = a_thread();
    apply(&mut thread, run.prompt(&[message("m1", "Start")]));
    let first = run.last_prompt;
    apply(&mut thread, run.on_message(&chunk("Before.")));
    sent_mid_turn(&mut thread, "m2", "Second");
    assert!(run.steer(&message("m2", "Second")));
    let second = run.last_prompt;
    sent_mid_turn(&mut thread, "m3", "Third");
    assert!(run.steer(&message("m3", "Third")));
    let answer = |id| json!({ "id": id, "result": { "stopReason": "end_turn" } });
    apply(&mut thread, run.on_message(&answer(first)));
    assert!(read(&thread, "m2"));
    assert!(!read(&thread, "m3"));
    apply(&mut thread, run.on_message(&chunk("After.")));
    assert_eq!(replies(&thread), ["Before.", "After."]);
    // The second prompt ends at the very moment the third is sent, then the third is refused.
    apply(&mut thread, run.on_message(&answer(second)));
    assert!(read(&thread, "m3"));
    assert_eq!(apply(&mut thread, run.on_message(&refused(run.last_prompt))), Some(Outcome::Completed));
    assert!(!read(&thread, "m3"));
    assert_eq!(thread.settle_follow_ups(true), [("m3".to_string(), "Third".to_string())]);
}

#[test]
fn a_failed_write_leaves_the_follow_up_unread() {
    let mut run = a_ready_run(&Wire::default());
    let mut thread = a_thread();
    apply(&mut thread, run.prompt(&[message("m1", "Start")]));
    let first = run.last_prompt;
    sent_mid_turn(&mut thread, "m2", "Keep me");
    // A zero-length slice cannot accept a JSON-RPC line.
    run.input = Some(Box::new(&mut [][..]));
    assert!(!run.steer(&message("m2", "Keep me")));
    assert_eq!(run.last_prompt, first);
    let answer = json!({ "id": first, "result": { "stopReason": "end_turn" } });
    assert_eq!(apply(&mut thread, run.on_message(&answer)), Some(Outcome::Completed));
    assert_eq!(thread.settle_follow_ups(true), [("m2".to_string(), "Keep me".to_string())]);
    assert!(matches!(apply(&mut thread, run.prompt(&[message("m2", "Keep me")])), Some(Outcome::Failed(_))));
    thread.settle_follow_ups(false);
    assert!(thread.waits("m2"));
}

#[test]
fn a_message_sent_while_a_step_waits_goes_once_it_is_allowed() {
    let wire = Wire::default();
    let mut run = a_ready_run(&wire);
    let mut thread = a_thread();
    apply(&mut thread, run.prompt(&[message("m1", "Check the level")]));
    let first = run.last_prompt;
    apply(&mut thread, run.on_message(&asks_to_run(7, "npm run vo")));
    let (approval, ..) = waiting(&thread).expect("the command is asked for");
    // Antigravity would refuse it now: it waits for the answer.
    sent_mid_turn(&mut thread, "m2", "the slider moves too fast");
    assert!(run.steer(&message("m2", "the slider moves too fast")));
    assert_eq!(prompts_of(&wire), vec![words("Check the level")]);
    // Allowed: the answer goes first, then the message.
    run.answer(&approval, Answer::Once).unwrap();
    let lines = wire.lines();
    assert_eq!(lines[lines.len() - 2], json!({ "jsonrpc": "2.0", "id": 7, "result": { "outcome": { "outcome": "selected", "optionId": "allow" } } }));
    assert_eq!(prompts_of(&wire), vec![words("Check the level"), words("the slider moves too fast")]);
    // Taken: the prompt before it is answered, the turn goes on, and the message is read.
    let effects = run.on_message(&json!({ "jsonrpc": "2.0", "id": first, "result": { "stopReason": "end_turn" } }));
    assert!(apply(&mut thread, effects).is_none());
    assert!(run.prompting);
    assert!(read(&thread, "m2"), "{thread:#?}");
    let effects = run.on_message(&json!({ "jsonrpc": "2.0", "id": run.last_prompt, "result": { "stopReason": "end_turn" } }));
    assert_eq!(apply(&mut thread, effects), Some(Outcome::Completed));
}

#[test]
fn a_message_antigravity_refuses_does_not_end_the_turn() {
    let wire = Wire::default();
    let mut run = a_ready_run(&wire);
    let mut thread = a_thread();
    apply(&mut thread, run.prompt(&[message("m1", "Check the level")]));
    let first = run.last_prompt;
    // The message goes just as a step is asked for, and Antigravity refuses it, as it did on 2026-12-15.
    sent_mid_turn(&mut thread, "m2", "the slider moves too fast");
    assert!(run.steer(&message("m2", "the slider moves too fast")));
    let steer = run.last_prompt;
    apply(&mut thread, run.on_message(&asks_to_run(7, "npm run vo")));
    let effects = run.on_message(&refused(steer));
    assert!(apply(&mut thread, effects).is_none(), "the turn goes on");
    assert!(run.prompting && run.input.is_some());
    assert_eq!(run.last_prompt, first);
    assert!(notices(&thread).is_empty(), "{:?}", notices(&thread));
    assert!(!read(&thread, "m2"));
    // It goes once the step is allowed.
    let (approval, ..) = waiting(&thread).unwrap();
    run.answer(&approval, Answer::Once).unwrap();
    assert_eq!(prompts_of(&wire).last(), Some(&words("the slider moves too fast")));
    assert_eq!(prompts_of(&wire).len(), 3);

    // A step Ruddy answers by itself can be asked in between too: the message is sent once more.
    sent_mid_turn(&mut thread, "m3", "and the jump");
    assert!(run.steer(&message("m3", "and the jump")));
    let steer = run.last_prompt;
    assert!(apply(&mut thread, run.on_message(&refused(steer))).is_none());
    assert_eq!(prompts_of(&wire).len(), 5);
    assert_eq!(prompts_of(&wire).last(), Some(&words("and the jump")));
    // Refused twice, it waits for the next turn, with the reason said.
    let steer = run.last_prompt;
    assert!(apply(&mut thread, run.on_message(&refused(steer))).is_none());
    assert_eq!(prompts_of(&wire).len(), 5);
    assert_eq!(notices(&thread).len(), 1);
    // The turn ends as it would have; the message is not read, so it starts the next one.
    let effects = run.on_message(&json!({ "jsonrpc": "2.0", "id": first, "result": { "stopReason": "end_turn" } }));
    assert!(apply(&mut thread, effects).is_none());
    assert!(read(&thread, "m2"));
    let effects = run.on_message(&json!({ "jsonrpc": "2.0", "id": run.last_prompt, "result": { "stopReason": "end_turn" } }));
    assert_eq!(apply(&mut thread, effects), Some(Outcome::Completed));
    thread.status = Status::Idle;
    assert_eq!(thread.settle_follow_ups(true), vec![("m3".to_string(), "and the jump".to_string())]);
}

#[test]
fn a_message_held_through_a_deny_starts_the_next_turn() {
    let wire = Wire::default();
    let mut run = a_ready_run(&wire);
    let mut thread = a_thread();
    apply(&mut thread, run.prompt(&[message("m1", "Check the level")]));
    let first = run.last_prompt;
    apply(&mut thread, run.on_message(&asks_to_run(7, "rm -rf build")));
    let (approval, ..) = waiting(&thread).unwrap();
    sent_mid_turn(&mut thread, "m2", "don't delete it, rename it");
    assert!(run.steer(&message("m2", "don't delete it, rename it")));
    run.answer(&approval, Answer::Deny).unwrap();
    assert_eq!(wire.last(), json!({ "jsonrpc": "2.0", "id": 7, "result": { "outcome": { "outcome": "selected", "optionId": "deny" } } }));
    assert_eq!(prompts_of(&wire).len(), 1);
    // Antigravity ends the turn at a Deny; the message starts the next one.
    let effects = run.on_message(&json!({ "jsonrpc": "2.0", "id": first, "result": { "stopReason": "end_turn" } }));
    assert_eq!(apply(&mut thread, effects), Some(Outcome::Completed));
    assert!(!read(&thread, "m2"));
    thread.status = Status::Idle;
    assert_eq!(thread.settle_follow_ups(true), vec![("m2".to_string(), "don't delete it, rename it".to_string())]);
}

#[test]
fn a_model_antigravity_moves_to_itself_becomes_the_threads() {
    let wire = Wire::default();
    let mut run = a_ready_run(&wire);
    let mut thread = a_thread();
    thread.model = Some("gemini-4-carbon".into());
    let update = |session: &str, options: Value| json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "sessionId": session, "update": {
        "sessionUpdate": "config_option_update", "configOptions": options } } });
    let model = |value: &str| json!([
        { "id": "model", "currentValue": value, "options": [] },
        { "id": "thought_level", "currentValue": "low", "options": [{ "value": "low" }] },
    ]);
    apply(&mut thread, run.on_message(&update("s1", model("gemini-4-flash"))));
    assert_eq!(thread.model.as_deref(), Some("gemini-4-flash"));
    // Another session's settings, or settings that name no model, change nothing.
    apply(&mut thread, run.on_message(&update("s2", model("gemini-4-ultra"))));
    apply(&mut thread, run.on_message(&update("s1", json!([{ "id": "mode", "currentValue": "plan" }]))));
    assert_eq!(thread.model.as_deref(), Some("gemini-4-flash"));
    assert!(wire.lines().iter().all(|line| line["method"] != "session/set_config_option"), "nothing is asked back of Antigravity");
}

/// A step that is over, with what it returned (`content` as ACP gives it) and its raw output.
fn a_call_ended(id: &str, name: &str, input: Value, content: Value, raw: Value) -> Value {
    json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "sessionId": "s1", "update": {
        "sessionUpdate": "tool_call_update", "toolCallId": id, "name": name, "kind": "other", "title": format!("Run {name}"),
        "status": "completed", "rawInput": input, "content": content, "rawOutput": raw } } })
}

/// Words a step returned, wrapped as ACP wraps them.
fn returned_words(text: &str) -> Value {
    json!([{ "type": "content", "content": { "type": "text", "text": text } }])
}

/// Starts a step and ends it as `ended` says: the detail kept for it, if any, and the marks on its line.
fn a_step_detail(name: &str, input: Value, ended: Value) -> (Option<details::Detail>, Option<Marks>) {
    let wire = Wire::default();
    let mut run = a_ready_run(&wire);
    let mut thread = a_thread();
    apply(&mut thread, run.prompt(&[message("m1", "Go")]));
    apply(&mut thread, run.on_message(&a_call("tool_call", "c1", name, input)));
    let mut detail = None;
    let effects: Vec<Effect> = run
        .on_message(&ended)
        .into_iter()
        .filter_map(|effect| match effect {
            Effect::Detail { step, detail: kept, marks } => {
                detail = Some(kept);
                Some(Effect::Detail { step, detail: details::Detail::Nothing, marks })
            }
            other => Some(other),
        })
        .collect();
    apply(&mut thread, effects);
    let marks = thread.items.iter().find_map(|item| match item {
        Item::Tool { marks, .. } => Some(marks.clone()),
        _ => None,
    });
    (detail, marks.flatten())
}

#[test]
fn a_file_antigravity_read_opens_on_its_lines() {
    let input = json!({ "AbsolutePath": "/work/project/src/main.rs" });
    let said = "Showing lines 5-6 of 40\n5\tlet x = 1;\n6\tlet y = 2;";
    let (detail, marks) = a_step_detail("view_file", input.clone(), a_call_ended("c1", "view_file", input.clone(), returned_words(said), Value::Null));
    assert_eq!(
        detail,
        Some(details::Detail::Read {
            path: "src/main.rs".into(),
            from: 5,
            lines: vec!["let x = 1;".into(), "let y = 2;".into()],
            total: Some(40),
            cut: false
        })
    );
    assert_eq!(marks, Some(Marks { lines: Some(2), ..Marks::default() }));
    // Only its raw output: that is what it read.
    let (detail, _) = a_step_detail("read_file", input.clone(), a_call_ended("c1", "read_file", input, json!([]), json!("one\ntwo\n")));
    assert!(matches!(detail, Some(details::Detail::Read { ref lines, .. }) if *lines == ["one", "two"]), "{detail:?}");
}

#[test]
fn a_change_antigravity_made_opens_as_a_diff_from_its_acp_blocks() {
    let input = json!({ "TargetFile": "/work/project/src/lib.rs" });
    let old: String = (1..=12).map(|n| format!("line {n}\n")).collect();
    let new = old.replace("line 2\n", "line two\n").replace("line 11\n", "line 11\nline 11b\n");
    let content = json!([
        { "type": "diff", "path": "/work/project/src/lib.rs", "oldText": old, "newText": new },
        { "type": "content", "content": { "type": "text", "text": "Edited the file." } }
    ]);
    let (detail, marks) = a_step_detail("replace_file_content", input.clone(), a_call_ended("c1", "replace_file_content", input, content, Value::Null));
    let Some(details::Detail::Diff { path, added, removed, hunks, cut }) = detail else { panic!("{detail:?}") };
    assert_eq!((path.as_str(), added, removed, cut), ("src/lib.rs", 2, 1, false));
    // Changes far apart are hunks of their own, each with three lines around it.
    assert_eq!(hunks.len(), 2);
    assert_eq!((hunks[0].old_start, hunks[0].new_start), (1, 1));
    assert_eq!(hunks[0].lines, [" line 1", "-line 2", "+line two", " line 3", " line 4", " line 5"]);
    assert_eq!((hunks[1].old_start, hunks[1].new_start), (9, 9));
    assert_eq!(hunks[1].lines, [" line 9", " line 10", " line 11", "+line 11b", " line 12"]);
    assert_eq!(marks, Some(Marks { added: Some(2), removed: Some(1), ..Marks::default() }));

    // A new file: every line added.
    let input = json!({ "TargetFile": "/work/project/notes.md" });
    let content = json!([{ "type": "diff", "path": "/work/project/notes.md", "oldText": null, "newText": "# Notes\nhi\n" }]);
    let (detail, marks) = a_step_detail("write_to_file", input.clone(), a_call_ended("c1", "write_to_file", input, content, Value::Null));
    let Some(details::Detail::Diff { hunks, .. }) = detail else { panic!("{detail:?}") };
    assert_eq!((hunks[0].old_start, hunks[0].new_start), (0, 1));
    assert_eq!(hunks[0].lines, ["+# Notes", "+hi"]);
    assert_eq!(marks, Some(Marks { added: Some(2), removed: Some(0), ..Marks::default() }));

    // No diff blocks: a diff in what it said, or else its words.
    let input = json!({ "TargetFile": "/work/project/a.txt" });
    let said = "@@ -1,1 +1,1 @@\n-old\n+new";
    let (detail, marks) = a_step_detail("edit_file", input.clone(), a_call_ended("c1", "edit_file", input.clone(), returned_words(said), Value::Null));
    assert!(matches!(detail, Some(details::Detail::Diff { added: 1, removed: 1, .. })), "{detail:?}");
    assert_eq!(marks, Some(Marks { added: Some(1), removed: Some(1), ..Marks::default() }));
    let (detail, marks) = a_step_detail("delete_file", input.clone(), a_call_ended("c1", "delete_file", input, returned_words("Deleted a.txt"), Value::Null));
    assert_eq!(detail, Some(details::Detail::Text { text: "Deleted a.txt".into(), cut: false }));
    assert_eq!(marks, None);
}

#[test]
fn a_search_or_a_server_s_tool_opens_on_what_it_returned() {
    let input = json!({ "Query": "fn main", "SearchPath": "/work/project" });
    let said = "src/main.rs:1: fn main() {";
    let (detail, marks) = a_step_detail("grep_search", input.clone(), a_call_ended("c1", "grep_search", input, returned_words(said), Value::Null));
    assert_eq!(detail, Some(details::Detail::Text { text: said.into(), cut: false }));
    assert_eq!(marks, None);
    // A server's tool that returned only raw output.
    let input = json!({ "ServerName": "notes", "ToolName": "find", "Arguments": { "q": "x" } });
    let (detail, _) = a_step_detail("call_mcp_tool", input.clone(), a_call_ended("c1", "call_mcp_tool", input, json!([]), json!({ "found": 2 })));
    assert_eq!(detail, Some(details::Detail::Text { text: "{\n  \"found\": 2\n}".into(), cut: false }));
    // A step that returned nothing keeps nothing; a command keeps what it printed, not a detail.
    let input = json!({ "DirectoryPath": "/work/project" });
    let (detail, _) = a_step_detail("list_dir", input.clone(), a_call_ended("c1", "list_dir", input, json!([]), Value::Null));
    assert_eq!(detail, None);
    let input = json!({ "CommandLine": "ls" });
    let (detail, _) = a_step_detail("run_command", input.clone(), a_call_ended("c1", "run_command", input, returned_words("a\nb"), json!({ "output": "a\nb", "exit_code": 0 })));
    assert_eq!(detail, None);
}

#[test]
fn the_mcp_servers_are_read_from_the_table_agy_prints() {
    // What agy 1.6.1 printed for servers added with `agy mcp add`, one of them switched off.
    let printed = "NAME                                TYPE   STATUS    COMMAND/URL\n\
                   api                                 http   disabled  https://example.com/mcp\n\
                   gh                                  stdio  enabled   docker run  -i img\n\
                   long-name-server-with-many-letters  http   enabled   https://example.com/a/very/long/path\n";
    let server = |name: &str, state: McpState| McpServer { name: name.into(), state, tools: None, why: None };
    assert_eq!(parse_mcp(printed), [server("api", McpState::Off), server("gh", McpState::On), server("long-name-server-with-many-letters", McpState::On)]);
    assert!(parse_mcp("No MCP servers configured.\n").is_empty());
    assert!(parse_mcp("").is_empty());
    // A word it has not used so far is shown as it is.
    assert_eq!(parse_mcp("NAME  TYPE  STATUS  COMMAND/URL\nx  http  blocked  https://x\n"), [server("x", McpState::Other("blocked".into()))]);
}

/// Antigravity's questions, as agy 1.6.7 asks them: a form under an id that is text, for a step of its own.
fn asks_questions(id: &str, call: &str, properties: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "method": "elicitation/create", "params": { "sessionId": "s1", "toolCallId": call,
        "mode": "form", "message": "The agent has 2 questions.", "requestedSchema": { "type": "object", "properties": properties } } })
}

/// The field for the user's own words beside a question.
fn other(question: &str) -> Value {
    json!({ "type": "string", "title": "Other", "description": format!("Optional free-form answer to: {question}") })
}

/// One answer to pick and several to pick, each with a field for the user's own words.
fn colour_and_fruits() -> Value {
    json!({
        "q1": { "type": "string", "title": "Pick a color?", "oneOf": [{ "const": "1", "title": "(Recommended) Red" }, { "const": "2", "title": "Blue" }] },
        "q1_other": other("Pick a color?"),
        "q2": { "type": "array", "title": "Pick fruits?", "items": { "anyOf": [{ "const": "1", "title": "Apple" }, { "const": "2", "title": "Banana" }, { "const": "3", "title": "Kiwi, peeled" }] } },
        "q2_other": other("Pick fruits?"),
    })
}

/// A run in a turn, and its thread.
fn a_turn(wire: &Wire) -> (Run, Thread) {
    let mut run = a_ready_run(wire);
    let mut thread = a_thread();
    apply(&mut thread, run.prompt(&[message("m1", "Ask me")]));
    (run, thread)
}

/// The card that waits on the user, with what it asks.
fn asked_on_card(thread: &Thread) -> (String, Ask) {
    let card = thread.items.iter().rev().find_map(|item| match item {
        Item::Approval { id, ask: Some(ask), state: ApprovalState::Pending, .. } => Some((id.clone(), ask.clone())),
        _ => None,
    });
    card.expect("questions wait on a card")
}

fn states(thread: &Thread) -> Vec<ApprovalState> {
    thread.items.iter().filter_map(|item| match item { Item::Approval { state, .. } => Some(*state), _ => None }).collect()
}

/// What goes back to Antigravity when a form of these fields gets these answers.
fn form_filled(properties: Value, answers: &[&str]) -> Value {
    let wire = Wire::default();
    let (mut run, mut thread) = a_turn(&wire);
    apply(&mut thread, run.on_message(&asks_questions("1", "call_1", properties)));
    let (card, _) = asked_on_card(&thread);
    let answers: Vec<String> = answers.iter().map(|answer| answer.to_string()).collect();
    run.answer_questions(&card, &answers).unwrap();
    assert!(run.pending.is_empty() && run.prompting && !run.denied);
    let sent = wire.last();
    assert_eq!((&sent["jsonrpc"], &sent["id"], &sent["result"]["action"]), (&json!("2.0"), &json!("1"), &json!("accept")), "{sent}");
    sent["result"]["content"].clone()
}

#[test]
fn antigravity_is_told_that_ruddy_puts_forms_to_the_user() {
    let wire = Wire::default();
    a_run(&wire, Opening::New, on("gemini-4-carbon", "low", "default"));
    let hello = wire.last();
    assert_eq!(hello["method"], "initialize");
    assert_eq!(
        hello["params"]["clientCapabilities"],
        json!({ "fs": { "readTextFile": false, "writeTextFile": false }, "terminal": false, "elicitation": { "form": {} } })
    );
}

#[test]
fn antigravity_s_questions_wait_on_a_card() {
    let wire = Wire::default();
    let (mut run, mut thread) = a_turn(&wire);
    apply(&mut thread, run.on_message(&piece("agent_thought_chunk", Some("r1"), "Which color?")));
    apply(&mut thread, run.on_message(&a_call("tool_call", "call_1", "ask_question", json!({}))));
    apply(&mut thread, run.on_message(&piece("agent_thought_chunk", Some("r1"), "And fruits.")));
    let before = wire.lines().len();
    apply(&mut thread, run.on_message(&asks_questions("1", "call_1", colour_and_fruits())));
    assert_eq!(wire.lines().len(), before, "nothing goes back before the user answers");
    assert_eq!(thread.status, Status::Waiting);
    assert!(run.thoughts.is_empty(), "what it was thinking is done");
    assert_eq!(thoughts(&thread), ["Which color?", "And fruits."]);
    let (_, title, detail, tool) = waiting(&thread).unwrap();
    assert_eq!((title.as_str(), detail.as_str(), tool.as_str()), ("Antigravity asks", "Pick a color?\nPick fruits?", "AskUserQuestion"));
    let (card, ask) = asked_on_card(&thread);
    let choice = |label: &str| model::Choice { label: label.into(), ..Default::default() };
    assert_eq!(
        ask.questions,
        [
            Question { question: "Pick a color?".into(), options: vec![choice("(Recommended) Red"), choice("Blue")], ..Default::default() },
            Question { question: "Pick fruits?".into(), multi_select: true, options: vec![choice("Apple"), choice("Banana"), choice("Kiwi, peeled")], ..Default::default() },
        ]
    );
    assert!(ask.answers.is_empty());
    assert_eq!(run.pending[&card].tool_call_id.as_deref(), Some("call_1"));
    assert!(matches!(thread.items.last(), Some(Item::Approval { can_always: false, plan: false, .. })));
}

#[test]
fn a_picked_option_goes_back_by_its_value_and_own_words_by_their_own_field() {
    let colour = || json!({ "q1": colour_and_fruits()["q1"], "q1_other": other("Pick a color?") });
    assert_eq!(form_filled(colour(), &["(Recommended) Red"]), json!({ "q1": "1" }));
    assert_eq!(form_filled(colour(), &[" Blue "]), json!({ "q1": "2" }));
    assert_eq!(form_filled(colour(), &["Teal, like the logo"]), json!({ "q1_other": "Teal, like the logo" }));
    // An option's value is not its name, and a part of a name is none.
    assert_eq!(form_filled(colour(), &["2"]), json!({ "q1_other": "2" }));
    assert_eq!(form_filled(colour(), &["Blue, but darker"]), json!({ "q1_other": "Blue, but darker" }));
    // With no field of their own, the user's words are the answer.
    assert_eq!(form_filled(json!({ "q1": colour_and_fruits()["q1"] }), &["Teal"]), json!({ "q1": "Teal" }));
    // Options listed by value alone, and ones without a name.
    assert_eq!(form_filled(json!({ "q1": { "type": "string", "title": "Size?", "enum": ["S", "M"] } }), &["M"]), json!({ "q1": "M" }));
    assert_eq!(form_filled(json!({ "q1": { "type": "string", "title": "Size?", "oneOf": [{ "const": "S" }, { "const": "M", "title": " " }] } }), &["M"]), json!({ "q1": "M" }));
}

#[test]
fn several_picks_and_own_words_go_back_together() {
    let fruits = || json!({ "q1": colour_and_fruits()["q2"], "q1_other": other("Pick fruits?") });
    assert_eq!(form_filled(fruits(), &["Apple"]), json!({ "q1": ["1"] }));
    assert_eq!(form_filled(fruits(), &["Banana, Apple"]), json!({ "q1": ["2", "1"] }));
    // An option with a comma of its own is one option.
    assert_eq!(form_filled(fruits(), &["Kiwi, peeled"]), json!({ "q1": ["3"] }));
    assert_eq!(form_filled(fruits(), &["Kiwi, peeled, Apple, figs, dried"]), json!({ "q1": ["3", "1"], "q1_other": "figs, dried" }));
    assert_eq!(form_filled(fruits(), &["figs, dried"]), json!({ "q1_other": "figs, dried" }));
    // A word that only begins like an option is the user's own, and an option counts once.
    assert_eq!(form_filled(fruits(), &["Apple, Applesauce"]), json!({ "q1": ["1"], "q1_other": "Applesauce" }));
    assert_eq!(form_filled(fruits(), &["Apple, Apple"]), json!({ "q1": ["1"] }));
    // Of two names that both fit, the longer is meant.
    let named = json!({ "q1": { "type": "array", "title": "Which?", "items": { "oneOf": [{ "const": "a", "title": "Tests" }, { "const": "b", "title": "Tests, slow ones" }, { "const": "c", "title": "Docs" }] } } });
    assert_eq!(form_filled(named.clone(), &["Tests, slow ones, Docs"]), json!({ "q1": ["b", "c"] }));
    assert_eq!(form_filled(named.clone(), &["Tests, Docs"]), json!({ "q1": ["a", "c"] }));
    // With no field of their own, the user's words go along with the picks.
    assert_eq!(form_filled(named, &["Docs, a changelog"]), json!({ "q1": ["c", "a changelog"] }));
    assert_eq!(form_filled(json!({ "q1": { "type": "array", "title": "Sizes?", "items": { "enum": ["S", "M", "L"] } } }), &["S, L"]), json!({ "q1": ["S", "L"] }));
}

#[test]
fn a_question_without_options_takes_any_words() {
    let named = || json!({ "q1": { "type": "string", "title": "  ", "description": " What should it be called? " } });
    assert_eq!(form_filled(named(), &[" Ruddy, the app "]), json!({ "q1": "Ruddy, the app" }));
    let mut with_other = named();
    with_other["q1_other"] = other("What should it be called?");
    assert_eq!(form_filled(with_other, &["Ruddy"]), json!({ "q1": "Ruddy" }), "its own field is the one for words");
    let (fields, ask) = questions_of(&asks_questions("1", "c", named())["params"]).unwrap();
    assert_eq!(ask.questions, [Question { question: "What should it be called?".into(), ..Default::default() }]);
    assert_eq!(fields, [QuestionField { key: "q1".into(), other_key: None, multi_select: false, choices: Vec::new() }]);
}

#[test]
fn ten_questions_come_and_go_back_in_their_order() {
    let mut properties = serde_json::Map::new();
    for n in 1..=10 {
        properties.insert(format!("q{n}"), json!({ "type": "string", "title": format!("Question {n}?"), "oneOf": [{ "const": format!("v{n}"), "title": "Yes" }] }));
        properties.insert(format!("q{n}_other"), other("…"));
    }
    let properties = Value::Object(properties);
    let (fields, ask) = questions_of(&asks_questions("1", "c", properties.clone())["params"]).unwrap();
    let wanted: Vec<String> = (1..=10).map(|n| format!("Question {n}?")).collect();
    assert_eq!(ask.questions.iter().map(|question| question.question.clone()).collect::<Vec<_>>(), wanted);
    assert_eq!(fields.iter().map(|field| field.key.as_str()).collect::<Vec<_>>(), ["q1", "q2", "q3", "q4", "q5", "q6", "q7", "q8", "q9", "q10"]);
    assert_eq!(fields[9].other_key.as_deref(), Some("q10_other"));
    // The second answer is the second question's, not the tenth's.
    let mut answers = vec!["Yes"; 10];
    answers[1] = "second";
    answers[9] = "tenth";
    let content = form_filled(properties, &answers);
    assert_eq!((&content["q2_other"], &content["q10_other"]), (&json!("second"), &json!("tenth")));
    assert!(content.get("q2").is_none() && content.get("q10").is_none());
    assert_eq!((&content["q1"], &content["q3"], &content["q9"]), (&json!("v1"), &json!("v3"), &json!("v9")));
}

#[test]
fn skipped_questions_let_the_turn_go_on_with_what_was_sent_meanwhile() {
    for skip in [Answer::Deny, Answer::Once, Answer::Always] {
        let wire = Wire::default();
        let (mut run, mut thread) = a_turn(&wire);
        let first = run.last_prompt;
        apply(&mut thread, run.on_message(&asks_questions("1", "call_1", colour_and_fruits())));
        let (card, _) = asked_on_card(&thread);
        // Antigravity takes no message while a question waits.
        sent_mid_turn(&mut thread, "m2", "you choose");
        assert!(run.steer(&message("m2", "you choose")));
        assert_eq!(prompts_of(&wire), [words("Ask me")]);
        run.answer(&card, skip).unwrap();
        let lines = wire.lines();
        assert_eq!(lines[lines.len() - 2], json!({ "jsonrpc": "2.0", "id": "1", "result": { "action": "decline" } }));
        assert_eq!(prompts_of(&wire), [words("Ask me"), words("you choose")]);
        assert!(!run.denied && run.held.is_empty() && run.pending.is_empty() && run.prompting);
        assert!(run.answer(&card, Answer::Deny).is_err(), "skipped once");
        // The turn ends like any other, with no word of a step that was denied.
        assert!(apply(&mut thread, run.on_message(&json!({ "jsonrpc": "2.0", "id": first, "result": { "stopReason": "end_turn" } }))).is_none());
        assert!(read(&thread, "m2"));
        let ended = run.on_message(&json!({ "jsonrpc": "2.0", "id": run.last_prompt, "result": { "stopReason": "end_turn" } }));
        assert_eq!(apply(&mut thread, ended), Some(Outcome::Completed));
        assert!(notices(&thread).is_empty(), "{:?}", notices(&thread));
    }
}

#[test]
fn a_message_sent_while_a_question_waits_goes_after_its_answers() {
    let wire = Wire::default();
    let (mut run, mut thread) = a_turn(&wire);
    apply(&mut thread, run.on_message(&asks_questions("1", "call_1", colour_and_fruits())));
    apply(&mut thread, run.on_message(&asks_to_run(7, "npm test")));
    let card = |tool: &str| thread.items.iter().find_map(|item| match item { Item::Approval { id, tool: of, .. } if of == tool => Some(id.clone()), _ => None }).unwrap();
    let (questions, step) = (card("AskUserQuestion"), card("Bash"));
    assert!(run.steer(&message("m2", "and hurry")));
    run.answer_questions(&questions, &["Blue".to_string(), "Apple".to_string()]).unwrap();
    assert_eq!(wire.last(), json!({ "jsonrpc": "2.0", "id": "1", "result": { "action": "accept", "content": { "q1": "2", "q2": ["1"] } } }));
    assert_eq!(run.held.len(), 1, "the command still waits");
    run.answer(&step, Answer::Once).unwrap();
    assert_eq!(prompts_of(&wire).last(), Some(&words("and hurry")));
    assert!(run.held.is_empty());
}

#[test]
fn stop_answers_questions_and_steps_each_in_their_own_words() {
    let wire = Wire::default();
    let (mut run, mut thread) = a_turn(&wire);
    apply(&mut thread, run.on_message(&asks_questions("1", "call_1", colour_and_fruits())));
    apply(&mut thread, run.on_message(&asks_to_run(7, "npm test")));
    assert!(run.cancel());
    assert!(run.pending.is_empty());
    let lines = wire.lines();
    let to = |id: Value| lines.iter().filter(|line| line["method"].is_null() && line["id"] == id).map(|line| line["result"].clone()).collect::<Vec<_>>();
    assert_eq!(to(json!("1")), [json!({ "action": "cancel" })]);
    assert_eq!(to(json!(7)), [json!({ "outcome": { "outcome": "cancelled" } })]);
    // The step that asked is told of as failed after that: it has nothing left to withdraw.
    apply(&mut thread, run.on_message(&json!({ "id": run.last_prompt, "result": { "stopReason": "cancelled" } })));
    tidy(&mut thread);
    assert_eq!(states(&thread), [ApprovalState::Expired, ApprovalState::Expired]);
}

#[test]
fn a_question_whose_step_is_over_can_be_answered_no_more() {
    for status in ["completed", "failed"] {
        // Whether or not Antigravity told of the step when it began.
        for told in [true, false] {
            let wire = Wire::default();
            let (mut run, mut thread) = a_turn(&wire);
            if told {
                apply(&mut thread, run.on_message(&a_call("tool_call", "call_1", "ask_question", json!({}))));
            }
            apply(&mut thread, run.on_message(&asks_questions("1", "call_1", colour_and_fruits())));
            let (card, _) = asked_on_card(&thread);
            assert!(run.steer(&message("m2", "never mind")));
            let mut over = a_call("tool_call_update", "call_2", "ask_question", json!({}));
            over["params"]["update"]["status"] = json!(status);
            // Another step that ends, or this one going on, leaves the card.
            apply(&mut thread, run.on_message(&over));
            over["params"]["update"]["toolCallId"] = json!("call_1");
            let mut going = over.clone();
            going["params"]["update"]["status"] = json!("in_progress");
            apply(&mut thread, run.on_message(&going));
            assert_eq!((states(&thread), thread.status), (vec![ApprovalState::Pending], Status::Waiting));
            assert_eq!(prompts_of(&wire).len(), 1);

            apply(&mut thread, run.on_message(&over));
            assert_eq!((states(&thread), thread.status), (vec![ApprovalState::Expired], Status::Working));
            assert!(run.pending.is_empty());
            assert_eq!(prompts_of(&wire).last(), Some(&words("never mind")));
            assert!(wire.lines().iter().all(|line| line["id"] != "1"), "nobody answered it");
            assert_eq!(run.answer_questions(&card, &["Blue".to_string(), "Apple".to_string()]), Err("These questions were already answered.".to_string()));
            if told {
                let state = if status == "completed" { ToolState::Ok } else { ToolState::Error };
                assert_eq!(steps(&thread), [("AskUserQuestion".to_string(), "Asked you".to_string(), state)]);
            }
        }
    }
    // With something else still to answer, the thread goes on waiting for that.
    let wire = Wire::default();
    let (mut run, mut thread) = a_turn(&wire);
    apply(&mut thread, run.on_message(&asks_questions("1", "call_1", colour_and_fruits())));
    apply(&mut thread, run.on_message(&asks_to_run(7, "npm test")));
    assert!(run.steer(&message("m2", "never mind")));
    apply(&mut thread, run.on_message(&a_call("tool_call_update", "call_1", "ask_question", json!({}))));
    assert_eq!((states(&thread), thread.status), (vec![ApprovalState::Expired, ApprovalState::Pending], Status::Waiting));
    assert_eq!((run.pending.len(), run.held.len()), (1, 1));
    // Leave for a step goes the same way once that step is over.
    apply(&mut thread, run.on_message(&a_call("tool_call_update", "c7", "run_command", json!({}))));
    assert_eq!((states(&thread), thread.status), (vec![ApprovalState::Expired, ApprovalState::Expired], Status::Working));
    assert_eq!(prompts_of(&wire).last(), Some(&words("never mind")));
}

#[test]
fn a_form_ruddy_cannot_show_is_refused_so_antigravity_goes_on() {
    let question = || colour_and_fruits()["q1"].clone();
    let mut forms: Vec<(&str, Value)> = [
        ("no fields", json!({})),
        ("no question among them", json!({ "email": { "type": "string", "title": "Your email" } })),
        ("something else beside a question", json!({ "q1": question(), "agree": { "type": "boolean", "title": "Agree?" } })),
        ("a yes or no", json!({ "q1": { "type": "boolean", "title": "Sure?" } })),
        ("a number", json!({ "q1": { "type": "integer", "title": "How many?" } })),
        ("no words", json!({ "q1": { "type": "string" } })),
        ("no options to pick several of", json!({ "q1": { "type": "array", "title": "Which?", "items": { "type": "string" } } })),
        ("an empty list of options", json!({ "q1": { "type": "string", "title": "Which?", "oneOf": [] } })),
        ("an option without a value", json!({ "q1": { "type": "string", "title": "Which?", "oneOf": [{ "title": "Red" }] } })),
        ("no zeroth question", json!({ "q0": question() })),
        ("no signed number", json!({ "q+1": question() })),
        ("own words for no question", json!({ "q1": question(), "q2_other": other("?") })),
        ("own words that are none", json!({ "q1": question(), "q1_other": { "type": "boolean", "title": "Other" } })),
    ]
    .into_iter()
    .map(|(what, properties)| (what, asks_questions("1", "call_1", properties)))
    .collect();
    let mut page = asks_questions("1", "call_1", colour_and_fruits());
    page["params"]["mode"] = json!("url");
    page["params"]["url"] = json!("https://example.com/sign-in");
    let mut unnamed = asks_questions("1", "call_1", colour_and_fruits());
    unnamed["params"].as_object_mut().unwrap().remove("mode");
    let mut listed = asks_questions("1", "call_1", json!([]));
    listed["params"]["requestedSchema"]["properties"] = json!([question()]);
    let mut bare = asks_questions("1", "call_1", json!({}));
    bare["params"].as_object_mut().unwrap().remove("requestedSchema");
    forms.extend([("a page to open", page), ("no mode", unnamed), ("fields in a list", listed), ("no form", bare)]);
    for (what, form) in forms {
        let wire = Wire::default();
        let (mut run, mut thread) = a_turn(&wire);
        assert!(run.on_message(&form).is_empty(), "{what}");
        assert_eq!(wire.last(), json!({ "jsonrpc": "2.0", "id": "1", "error": { "code": -32601, "message": "Not supported by Ruddy." } }), "{what}");
        assert!(run.pending.is_empty() && waiting(&thread).is_none() && thread.status == Status::Working, "{what}");
        // The turn goes on.
        apply(&mut thread, run.on_message(&chunk("Which color do you want?")));
        assert_eq!(replies(&thread), ["Which color do you want?"]);
    }
}

#[test]
fn asking_the_user_is_a_step_with_words_of_its_own() {
    let call = json!({ "title": "Run ask_question", "kind": "execute" });
    let step = step("ask_question", &json!({}), &call, "/work/project", None);
    assert_eq!((step.name.as_str(), step.summary.as_str()), ("AskUserQuestion", "Asked you"));
    assert!(step.page.is_none());
}

#[test]
fn answers_are_taken_once_and_only_when_whole() {
    let wire = Wire::default();
    let (mut run, mut thread) = a_turn(&wire);
    apply(&mut thread, run.on_message(&asks_questions("1", "call_1", colour_and_fruits())));
    let (card, _) = asked_on_card(&thread);
    let before = wire.lines().len();
    let say = |answers: &[&str]| answers.iter().map(|answer| answer.to_string()).collect::<Vec<_>>();
    let unfinished = Err("Answer every question first.".to_string());
    for answers in [say(&[]), say(&["Blue"]), say(&["Blue", "Apple", "More"]), say(&["Blue", ""]), say(&[" \n", "Apple"])] {
        assert_eq!(run.answer_questions(&card, &answers), unfinished, "{answers:?}");
    }
    assert_eq!((wire.lines().len(), run.pending.len()), (before, 1), "the card still waits");
    let gone = Err("These questions were already answered.".to_string());
    assert_eq!(run.answer_questions("another", &say(&["Blue", "Apple"])), gone);
    run.answer_questions(&card, &say(&["Blue", "Apple"])).unwrap();
    assert_eq!(run.answer_questions(&card, &say(&["Blue", "Apple"])), gone);
    assert_eq!(wire.lines().len(), before + 1);
    // Leave for a step is not given in words.
    apply(&mut thread, run.on_message(&asks_to_run(7, "npm test")));
    let (step, ..) = waiting(&thread).unwrap();
    assert_eq!(run.answer_questions(&step, &say(&["yes"])), gone);
    assert_eq!(run.pending.len(), 1);
}

/// From the card to Antigravity and back into the thread, the way the window and a manager answer.
#[test]
fn a_card_s_answers_reach_antigravity_and_stay_in_the_thread() {
    let (app, root) = app_with_a_project();
    let wire = Wire::default();
    let (mut run, mut thread) = a_turn(&wire);
    apply(&mut thread, run.on_message(&asks_questions("1", "call_1", colour_and_fruits())));
    apply(&mut thread, run.on_message(&asks_questions("2", "call_2", json!({ "q1": { "type": "string", "title": "Its name?" } }))));
    let cards: Vec<String> = thread.items.iter().filter_map(|item| match item { Item::Approval { id, .. } => Some(id.clone()), _ => None }).collect();
    let id = thread.id.clone();
    app.state::<AppState>().store.lock().unwrap().data.threads.push(thread);
    RUNS.lock().unwrap().insert(id.clone(), run);

    let answers = vec!["Blue".to_string(), "Apple, figs".to_string()];
    assert_eq!(crate::runner::answer_questions(&app, &id, &cards[0], vec!["Blue".into()]), Err("Answer every question first.".to_string()));
    crate::runner::answer_questions(&app, &id, &cards[0], answers.clone()).unwrap();
    assert_eq!(wire.last(), json!({ "jsonrpc": "2.0", "id": "1", "result": { "action": "accept", "content": { "q1": "2", "q2": ["1"], "q2_other": "figs" } } }));
    let now = current(&app, &id);
    assert_eq!((states(&now), now.status), (vec![ApprovalState::Allowed, ApprovalState::Pending], Status::Waiting));
    let kept = now.items.iter().find_map(|item| match item { Item::Approval { id, ask: Some(ask), .. } if *id == cards[0] => Some(ask.answers.clone()), _ => None });
    assert_eq!(kept, Some(answers.clone()));
    assert_eq!(crate::runner::answer_questions(&app, &id, &cards[0], answers), Err("These questions were already answered.".to_string()));

    // The other is skipped, and the turn is at work again.
    crate::runner::answer(&app, &id, &cards[1], Answer::Deny).unwrap();
    assert_eq!(wire.last(), json!({ "jsonrpc": "2.0", "id": "2", "result": { "action": "decline" } }));
    let now = current(&app, &id);
    assert_eq!((states(&now), now.status), (vec![ApprovalState::Allowed, ApprovalState::Denied], Status::Working));
    RUNS.lock().unwrap().remove(&id);
    let _ = std::fs::remove_dir_all(root);
}
