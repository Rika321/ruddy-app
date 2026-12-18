//! End-to-end checks against the real Codex CLI: run, resume, branch,
//! approve, follow up, stop, open a page in the browser each run is given, and
//! plan, then carry the plan out.
//! They spend a little of your Codex allowance, so they only run when asked:
//!
//!     RUDDY_CODEX_MODEL=gpt-6-luna cargo test -- --ignored codex
//!
//! Each test archives the threads it made, so they do not pile up in Codex's
//! own list. Codex keeps archived threads, and can bring them back.

use crate::e2e::{app_with_a_project, current, last_reply, left_in, serve_a_page, settled, RED_PNG};
use crate::model::{
    ApprovalState, Attachment, AttachmentKind, FollowUp, Item, Picture, RunOptions, Status, Thread, ToolState,
};
use crate::{agents, browser, codex, dispatch, pictures, runner, AppState, Choice};
use serde_json::json;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager, Runtime};

/// What the picker under the composer would send. RUDDY_CODEX_MODEL fills in the model.
fn on_codex(mode: &str) -> RunOptions {
    RunOptions { agent: Some("codex".into()), effort: Some("low".into()), mode: Some(mode.into()), ..Default::default() }
}

/// Archives, in Codex, the threads this app's threads ran on.
pub(crate) fn archive<R: Runtime>(app: &AppHandle<R>) {
    let made: Vec<String> = {
        let state = app.state::<AppState>();
        let store = state.store.lock().unwrap();
        store.data.threads.iter().filter(|thread| thread.agent == "codex").filter_map(|thread| thread.session_id.clone()).collect()
    };
    let Some(bin) = agents::find_bin("codex") else { return };
    let asks: Vec<(&str, serde_json::Value)> = made.iter().map(|id| ("thread/archive", json!({ "threadId": id }))).collect();
    if let Err(err) = codex::ask(&bin, &std::env::temp_dir(), &asks, Duration::from_secs(20)) {
        println!("could not archive the test's threads in Codex: {err}");
    }
}

fn reply<R: Runtime>(app: &AppHandle<R>, thread_id: &str, text: &str, options: RunOptions) {
    let sent = dispatch(app, "p", text, Choice::Resume { thread_id: thread_id.into() }, options, Vec::new()).unwrap();
    assert_eq!(sent.thread_id, thread_id);
}

/// Waits for the thread's process to have gone.
fn gone(thread_id: &str) {
    let deadline = Instant::now() + Duration::from_secs(15);
    while codex::has_run(thread_id) {
        assert!(Instant::now() < deadline, "the run of {thread_id} never ended");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The thread is done, nothing is left unread, and the follow-up was answered after the agent read it.
fn answered_after_reading(thread: &Thread, answer: &str) {
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert!(
        !thread.items.iter().any(|item| matches!(item, Item::User { follow_up: Some(_), .. })),
        "the agent read the follow-up: {thread:#?}"
    );
    let read_at = thread.items.iter().rposition(|item| matches!(item, Item::User { .. })).unwrap();
    let answered = thread.items[read_at..].iter().any(|item| matches!(item, Item::Text { text, .. } if text.contains(answer)));
    assert!(answered, "{thread:#?}");
}

/// Waits until nothing is queued and the thread is no longer working.
fn settled_with_nothing_queued<R: Runtime>(app: &AppHandle<R>, thread_id: &str) -> Thread {
    let deadline = Instant::now() + Duration::from_secs(180);
    loop {
        let thread = current(app, thread_id);
        let queued = thread.items.iter().any(|item| matches!(item, Item::User { follow_up: Some(FollowUp::Queued), .. }));
        if !queued && thread.status != Status::Working {
            return thread;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {thread:#?}");
        std::thread::sleep(Duration::from_millis(200));
    }
}

#[test]
#[ignore = "runs the real Codex CLI"]
fn a_codex_fork_from_a_message_knows_only_what_came_before_it() {
    let (app, root) = app_with_a_project();
    let state = app.state::<AppState>();
    let say = |to: Choice, text: &str| dispatch(&app, "p", text, to, on_codex("read-only"), Vec::new()).unwrap().thread_id;

    // Two turns, each with a word to remember.
    let parent = say(Choice::New, "Remember this word: pineapple. Reply with just OK.");
    let first = settled(&app, &parent);
    assert_eq!(first.status, Status::Idle, "{first:#?}");
    assert!(first.leaf.is_some(), "the turn Codex ended on was noted: {first:#?}");
    gone(&parent);
    say(Choice::Resume { thread_id: parent.clone() }, "Remember this word too: lighthouse. Reply with just OK.");
    let before = settled(&app, &parent);
    gone(&parent);
    let second = before
        .items
        .iter()
        .filter_map(|item| match item {
            Item::User { id, after, .. } => Some((id.clone(), after.clone())),
            _ => None,
        })
        .nth(1)
        .expect("the second message");
    assert_eq!(second.1, first.leaf, "the second message began where the first turn ended");

    // A fork from the second message was never told the second word.
    let ask = "Which words did I ask you to remember so far? List every one, and nothing else.";
    let sent = crate::fork(app.clone(), state.clone(), parent.clone(), Some(second.0.clone()), ask.into(), Some(on_codex("read-only")), None)
        .unwrap();
    let fork = settled(&app, &sent.thread_id);
    assert_eq!(fork.status, Status::Idle, "{fork:#?}");
    let reply = last_reply(&fork).to_lowercase();
    assert!(reply.contains("pineapple") && !reply.contains("lighthouse"), "{reply}");
    assert!(fork.session_id.is_some() && fork.session_id != before.session_id, "{fork:#?}");
    gone(&sent.thread_id);

    // A fork of the fork, from the message it began with: Codex's copy kept the turn's name.
    let began = match &fork.items[fork.carried] {
        Item::User { id, .. } => id.clone(),
        other => panic!("the fork's own first message: {other:?}"),
    };
    let again =
        crate::fork(app.clone(), state.clone(), sent.thread_id.clone(), Some(began), ask.into(), Some(on_codex("read-only")), None).unwrap();
    let copy = settled(&app, &again.thread_id);
    assert_eq!(copy.status, Status::Idle, "{copy:#?}");
    let reply = last_reply(&copy).to_lowercase();
    assert!(reply.contains("pineapple") && !reply.contains("lighthouse"), "{reply}");
    gone(&again.thread_id);

    // A fork of the whole thread knows both, and the thread itself is as it was.
    let whole = crate::fork(app.clone(), state, parent.clone(), None, ask.into(), Some(on_codex("read-only")), None).unwrap();
    let reply = last_reply(&settled(&app, &whole.thread_id)).to_lowercase();
    assert!(reply.contains("pineapple") && reply.contains("lighthouse"), "{reply}");
    gone(&whole.thread_id);
    let after = current(&app, &parent);
    assert_eq!((after.items.len(), &after.session_id), (before.items.len(), &before.session_id));

    archive(&app);
    let _ = std::fs::remove_dir_all(root);
}

const FOLLOW_UP: &str = "Also: what is 7 times 6? Put the number in your reply.";

#[test]
#[ignore = "runs the real Codex CLI"]
fn codex_runs_resumes_branches_and_asks_for_approval() {
    let (app, root) = app_with_a_project();
    let folder = root.join("project");

    // 1. The first prompt starts a thread on Codex, and the agent's reply lands in it.
    let first = dispatch(
        &app,
        "p",
        "Reply with exactly this word and nothing else: pineapple",
        Choice::New,
        on_codex("read-only"),
        Vec::new(),
    )
    .unwrap();
    let thread = settled(&app, &first.thread_id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert_eq!(thread.agent, "codex");
    assert!(thread.session_id.is_some(), "Codex's id of the thread was recorded");
    assert!(thread.model.is_some(), "the model Codex ran on was recorded");
    assert!(last_reply(&thread).contains("pineapple"), "{thread:#?}");
    gone(&first.thread_id);

    // 2. A reply in the thread carries it on, in a new process, and the agent remembers.
    let resume = Choice::Resume { thread_id: first.thread_id.clone() };
    let second =
        dispatch(&app, "p", "Which fruit did you just name? Answer with one word.", resume, on_codex("read-only"), Vec::new())
            .unwrap();
    assert_eq!(second.thread_id, first.thread_id);
    let thread = settled(&app, &second.thread_id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert!(last_reply(&thread).contains("pineapple"), "{thread:#?}");
    let original = thread.session_id.clone();
    gone(&second.thread_id);

    // 3. A branch carries on in a copy that remembers, and leaves the original as it was.
    let branch = Choice::Fork { thread_id: first.thread_id.clone(), at: None };
    let third =
        dispatch(&app, "p", "Name that fruit once more, in one word.", branch, on_codex("read-only"), Vec::new()).unwrap();
    assert_ne!(third.thread_id, first.thread_id);
    let thread = settled(&app, &third.thread_id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert!(last_reply(&thread).contains("pineapple"), "{thread:#?}");
    assert_eq!(thread.agent, "codex");
    assert!(thread.session_id.is_some() && thread.session_id != original, "{thread:#?}");
    assert_eq!(current(&app, &first.thread_id).session_id, original);
    gone(&third.thread_id);

    // 4. In Read only, a command that changes something makes the thread wait, and runs once allowed.
    let fourth = dispatch(
        &app,
        "p",
        "Use the shell to run exactly this command: mkdir made-by-ruddy",
        Choice::New,
        on_codex("read-only"),
        Vec::new(),
    )
    .unwrap();
    let mut asked = Vec::new();
    let mut thread = settled(&app, &fourth.thread_id);
    while thread.status == Status::Waiting {
        let (id, title, detail, label) = thread
            .items
            .iter()
            .find_map(|item| match item {
                Item::Approval { id, title, detail, always_label, state: ApprovalState::Pending, .. } => {
                    Some((id.clone(), title.clone(), detail.clone(), always_label.clone()))
                }
                _ => None,
            })
            .expect("a waiting thread has a pending approval");
        asked.push((title, detail, label));
        runner::answer(&app, &fourth.thread_id, &id, runner::Answer::Once).unwrap();
        thread = settled(&app, &fourth.thread_id);
    }
    println!("asked: {asked:#?}");
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert!(!asked.is_empty(), "Read only asks before a command that changes something: {thread:#?}");
    assert!(asked.iter().all(|(title, ..)| title == "Codex wants to run a command"), "{asked:#?}");
    assert!(asked.iter().any(|(_, detail, _)| detail.contains("mkdir made-by-ruddy")), "{asked:#?}");
    assert!(folder.join("made-by-ruddy").is_dir(), "{thread:#?}");
    let ran = thread.items.iter().any(|item| matches!(item, Item::Tool { summary, .. } if summary.contains("mkdir made-by-ruddy")));
    assert!(ran, "{thread:#?}");
    gone(&fourth.thread_id);

    archive(&app);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
#[ignore = "runs the real Codex CLI"]
fn a_follow_up_reaches_the_running_codex_turn() {
    let (app, root) = app_with_a_project();
    // Auto, so the command runs inside the project without an approval to answer.
    let first = dispatch(
        &app,
        "p",
        "Use the shell to run exactly this command: sleep 6\nThen reply with the single word DONE.",
        Choice::New,
        on_codex("auto"),
        Vec::new(),
    )
    .unwrap();

    // Once the agent is on its command, ask something else in the same thread.
    let deadline = Instant::now() + Duration::from_secs(90);
    while !current(&app, &first.thread_id).items.iter().any(|item| matches!(item, Item::Tool { .. })) {
        assert!(Instant::now() < deadline, "the agent never started its command");
        std::thread::sleep(Duration::from_millis(100));
    }
    reply(&app, &first.thread_id, FOLLOW_UP, on_codex("auto"));

    answered_after_reading(&settled_with_nothing_queued(&app, &first.thread_id), "42");
    gone(&first.thread_id);
    archive(&app);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
#[ignore = "runs the real Codex CLI"]
fn a_follow_up_with_no_step_left_is_still_answered_by_codex() {
    let (app, root) = app_with_a_project();
    let first =
        dispatch(&app, "p", "Write a four-line poem about rivers. Use no tools.", Choice::New, on_codex("read-only"), Vec::new())
            .unwrap();
    // The agent has no step left to take it at: it joins the reply, or gets a turn of its own.
    reply(&app, &first.thread_id, FOLLOW_UP, on_codex("read-only"));

    let thread = settled_with_nothing_queued(&app, &first.thread_id);
    answered_after_reading(&thread, "42");
    gone(&first.thread_id);
    archive(&app);
    let _ = std::fs::remove_dir_all(root);
}

/// Whether a process with these words in its command line is running.
fn running(words: &str) -> bool {
    crate::sys::command("pgrep").args(["-f", words]).output().is_ok_and(|out| out.status.success())
}

#[test]
#[ignore = "runs the real Codex CLI"]
fn stop_ends_a_codex_turn_and_the_command_it_was_on() {
    let (app, root) = app_with_a_project();
    // A length of sleep nothing else on this machine is likely to be on.
    let first = dispatch(
        &app,
        "p",
        "Use the shell to run exactly this command: sleep 47\nThen reply with the single word DONE.",
        Choice::New,
        on_codex("auto"),
        Vec::new(),
    )
    .unwrap();
    let deadline = Instant::now() + Duration::from_secs(90);
    while !running("sleep 47") {
        assert!(Instant::now() < deadline, "the agent never started its command: {:#?}", current(&app, &first.thread_id));
        std::thread::sleep(Duration::from_millis(100));
    }

    runner::stop(&app, &first.thread_id);
    let thread = settled(&app, &first.thread_id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert!(matches!(thread.items.last(), Some(Item::Notice { text, .. }) if text == "Stopped."), "{thread:#?}");
    assert!(!last_reply(&thread).contains("done"), "{thread:#?}");
    gone(&first.thread_id);
    let deadline = Instant::now() + Duration::from_secs(5);
    while running("sleep 47") {
        assert!(Instant::now() < deadline, "the command outlived the turn");
        std::thread::sleep(Duration::from_millis(100));
    }

    // The thread can be carried on after a stop.
    reply(&app, &first.thread_id, "Reply with exactly this word and nothing else: pineapple", on_codex("auto"));
    let thread = settled(&app, &first.thread_id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert!(last_reply(&thread).contains("pineapple"), "{thread:#?}");
    gone(&first.thread_id);
    archive(&app);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
#[ignore = "runs the real Codex CLI"]
fn a_picture_and_pasted_text_reach_codex() {
    let (app, root) = app_with_a_project();
    let file = |kind, name: &str, media_type: &str, data: &str| Attachment {
        kind,
        name: name.into(),
        media_type: media_type.into(),
        data: data.into(),
        detail: String::new(),
        thumb: None,
    };
    let attachments = vec![
        file(AttachmentKind::Image, "red.png", "image/png", RED_PNG),
        file(AttachmentKind::Text, "Pasted text", "text/plain", "The second answer is: lighthouse"),
    ];
    let sent = dispatch(
        &app,
        "p",
        "Without using any tools: what colour is the image, and what is the second answer in the pasted text? \
         Reply as: colour, answer",
        Choice::New,
        on_codex("read-only"),
        attachments,
    )
    .unwrap();
    let thread = settled(&app, &sent.thread_id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    let reply = last_reply(&thread);
    assert!(reply.contains("red") && reply.contains("lighthouse"), "{reply}");
    gone(&sent.thread_id);
    archive(&app);
    let _ = std::fs::remove_dir_all(root);
}

/// The thread's steps that ended well: the tool, what the step says, and its pictures.
fn done(thread: &Thread) -> Vec<(&str, &str, &[Picture])> {
    thread
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Tool { name, summary, pictures, state: ToolState::Ok, .. } => {
                Some((name.as_str(), summary.as_str(), pictures.as_slice()))
            }
            _ => None,
        })
        .collect()
}

/// Needs Node 20 or later and Chrome, and fetches the browser's tools from npm into a
/// folder of its own, as the app does once at start-up.
#[test]
#[ignore = "runs the real Codex CLI and a real browser"]
fn a_page_codex_opens_shows_as_a_picture() {
    let (app, root) = app_with_a_project();
    let state = app.state::<AppState>();
    let dir = root.join("browser");
    state.browser.settle(&dir, browser::prepare(&dir));
    assert!(state.browser.status().ready, "{:?}", state.browser.status());

    let address = serve_a_page();
    let shown = browser::address(&address);
    let sent = dispatch(
        &app,
        "p",
        // The title, not the word on the page: the browser says the title in words when it opens
        // the page, where GPT-6-Luna, asked for the word, sometimes gave the title instead.
        &format!("Open {address} in the browser and take a screenshot of it. Then reply with the title of the page."),
        Choice::New,
        on_codex("auto"),
        Vec::new(),
    )
    .unwrap();

    // Opening a page asks first, in Auto too. "Always" allows the browser as a whole in
    // this project, so nothing the browser does later asks again.
    let mut asked = Vec::new();
    let mut thread = settled(&app, &sent.thread_id);
    while thread.status == Status::Waiting {
        let (id, title, detail, can_always, label) = thread
            .items
            .iter()
            .find_map(|item| match item {
                Item::Approval { id, title, detail, can_always, always_label, state: ApprovalState::Pending, .. } => {
                    Some((id.clone(), title.clone(), detail.clone(), *can_always, always_label.clone()))
                }
                _ => None,
            })
            .expect("a waiting thread has a pending approval");
        // The button names the project, as it does for Claude Code: the answer is kept for it.
        assert!(can_always && label.is_none(), "{thread:#?}");
        asked.push((title, detail));
        runner::answer(&app, &sent.thread_id, &id, runner::Answer::Always).unwrap();
        thread = settled(&app, &sent.thread_id);
    }
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert_eq!(asked, [("Codex wants to open a page".to_string(), address.clone())], "{thread:#?}");
    assert!(last_reply(&thread).contains("stand-in shop"), "{thread:#?}");

    // Each browser step says what it did, and every screenshot carries its picture.
    let steps = done(&thread);
    let opened = format!("Opened {shown}");
    assert!(steps.iter().any(|step| step.0 == "mcp__ruddy-browser__browser_navigate" && step.1 == opened), "{steps:#?}");
    let shots: Vec<_> = steps.iter().filter(|step| step.0 == "mcp__ruddy-browser__browser_take_screenshot").collect();
    assert!(!shots.is_empty(), "no screenshot was taken: {thread:#?}");
    assert!(shots.iter().all(|shot| shot.1 == format!("Took a screenshot {shown}") && shot.2.len() == 1), "{thread:#?}");
    let picture = &shots[0].2[0];
    assert!(picture.media_type.starts_with("image/") && picture.width >= 320 && picture.height >= 200, "{picture:?}");
    let served = pictures::respond(&root.join("pictures"), &format!("/{}~{}", thread.id, picture.file));
    assert_eq!(served.status(), tauri::http::StatusCode::OK);
    assert_eq!(served.body().len() as u64, picture.bytes);
    gone(&sent.thread_id);

    // The browser left nothing in the project, and what it wrote for the agent went with the run.
    assert!(left_in(&root.join("project")).is_empty(), "{:?}", left_in(&root.join("project")));
    assert!(!dir.join("out").join(&thread.id).exists());

    // Ruddy kept the answer for this project. A later thread there opens the page without
    // asking, in Read only too, where every other change asks.
    let later = dispatch(
        &app,
        "p",
        &format!("Open {address} in the browser. Then reply with the title of the page."),
        Choice::New,
        on_codex("read-only"),
        Vec::new(),
    )
    .unwrap();
    assert_ne!(later.thread_id, sent.thread_id);
    let thread = settled(&app, &later.thread_id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert!(!thread.items.iter().any(|item| matches!(item, Item::Approval { .. })), "{thread:#?}");
    assert!(done(&thread).iter().any(|step| step.0 == "mcp__ruddy-browser__browser_navigate" && step.1 == opened), "{thread:#?}");
    assert!(last_reply(&thread).contains("stand-in shop"), "{thread:#?}");
    gone(&later.thread_id);

    archive(&app);
    let _ = std::fs::remove_dir_all(root);
}

/// Asks the Codex on this machine what it offers. Starts no turn and changes nothing.
#[test]
#[ignore = "asks the real Codex CLI"]
fn codex_options_on_this_machine() {
    let options = codex::options().unwrap();
    for model in &options.models {
        println!("{:?}: {} · levels {:?} · fast {}", model.value, model.name, model.efforts, model.fast);
    }
    assert!(options.models.len() > 1, "more than the Default entry");
    assert_eq!(options.models[0].value, None);
    assert!(options.models.iter().skip(1).all(|model| model.value.is_some() && !model.name.is_empty()));
    assert_eq!(options.modes.len(), 4);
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
#[ignore = "runs the real Codex CLI"]
fn codex_plans_changes_the_plan_and_carries_it_out_once_approved() {
    let (app, root) = app_with_a_project();
    let folder = root.join("project");
    let wait_states = |thread: &Thread| plans(thread).iter().map(|plan| plan.1).collect::<Vec<_>>();

    // 1. In Plan, the turn ends on a plan, which waits as a card. Nothing is written, and no process is kept.
    let first = dispatch(
        &app,
        "p",
        "Plan how to add a file named hello.txt that contains the single word hi. Keep the plan to two short steps. \
         Do not ask me any questions.",
        Choice::New,
        on_codex("plan"),
        Vec::new(),
    )
    .unwrap();
    let thread = settled(&app, &first.thread_id);
    assert_eq!(thread.status, Status::Waiting, "{thread:#?}");
    let all = plans(&thread);
    assert_eq!(wait_states(&thread), [ApprovalState::Pending], "{thread:#?}");
    assert!(all[0].2.contains("hello.txt"), "{all:#?}");
    let said = thread.items.iter().find_map(|item| match item {
        Item::Approval { title, note, plan: true, can_always, .. } => Some((title.clone(), note.clone(), *can_always)),
        _ => None,
    });
    let (title, note, can_always) = said.unwrap();
    assert_eq!((title.as_str(), can_always), ("Codex has a plan", false));
    assert!(note.is_some_and(|note| note.contains("Auto")), "the card says which access approving gives");
    gone(&first.thread_id);
    assert!(left_in(&folder).is_empty(), "{:?}", left_in(&folder));

    // 2. A message sent while the plan waits is its answer: not yet. Still in Plan, Codex gives the plan anew.
    reply(
        &app,
        &first.thread_id,
        "Name the file greeting.txt instead. Give the whole plan again, and do not ask me any questions.",
        on_codex("plan"),
    );
    let thread = settled(&app, &first.thread_id);
    assert_eq!(thread.status, Status::Waiting, "{thread:#?}");
    let all = plans(&thread);
    assert_eq!(wait_states(&thread), [ApprovalState::Denied, ApprovalState::Pending], "{thread:#?}");
    assert!(all[1].2.contains("greeting.txt"), "{all:#?}");
    assert!(!thread.items.iter().any(|item| matches!(item, Item::User { follow_up: Some(_), .. })), "{thread:#?}");
    gone(&first.thread_id);
    assert!(left_in(&folder).is_empty(), "{:?}", left_in(&folder));

    // 3. Approved, Codex carries the plan out in the same thread, in Auto: inside the project it need not ask.
    runner::answer(&app, &first.thread_id, &all[1].0, runner::Answer::Once).unwrap();
    let mut asked = Vec::new();
    let mut thread = settled(&app, &first.thread_id);
    while thread.status == Status::Waiting {
        let (id, title, detail) = thread
            .items
            .iter()
            .find_map(|item| match item {
                Item::Approval { id, title, detail, state: ApprovalState::Pending, .. } => {
                    Some((id.clone(), title.clone(), detail.clone()))
                }
                _ => None,
            })
            .expect("a waiting thread has a pending approval");
        asked.push((title, detail));
        runner::answer(&app, &first.thread_id, &id, runner::Answer::Once).unwrap();
        thread = settled(&app, &first.thread_id);
    }
    println!("asked while carrying the plan out: {asked:#?}");
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert_eq!(wait_states(&thread), [ApprovalState::Denied, ApprovalState::Allowed], "{thread:#?}");
    let written = std::fs::read_to_string(folder.join("greeting.txt")).unwrap_or_default();
    assert_eq!(written.trim(), "hi", "{thread:#?}");
    assert!(!folder.join("hello.txt").exists(), "the first plan was not the one approved");
    // What Ruddy told Codex to set it going is no message in the thread, and the work follows the card.
    assert_eq!(thread.items.iter().filter(|item| matches!(item, Item::User { .. })).count(), 2, "{thread:#?}");
    let card = thread.items.iter().rposition(|item| matches!(item, Item::Approval { plan: true, .. })).unwrap();
    assert!(thread.items[card..].iter().any(|item| matches!(item, Item::Tool { state: ToolState::Ok, .. })), "{thread:#?}");
    assert!(matches!(thread.items.last(), Some(Item::Text { .. })), "{thread:#?}");
    gone(&first.thread_id);

    // 4. The thread is out of plan mode: the next message is answered, not planned.
    reply(&app, &first.thread_id, "Reply with exactly this word and nothing else: pineapple", on_codex("auto"));
    let thread = settled(&app, &first.thread_id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert!(last_reply(&thread).contains("pineapple"), "{thread:#?}");
    assert_eq!(plans(&thread).len(), 2, "{thread:#?}");
    gone(&first.thread_id);

    archive(&app);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
#[ignore = "runs the real Codex CLI"]
fn a_plan_not_approved_is_carried_out_in_read_only_asking_before_each_change() {
    let (app, root) = app_with_a_project();
    let folder = root.join("project");

    let first = dispatch(
        &app,
        "p",
        "Plan how to add a file named hello.txt that contains the single word hi. Keep the plan to two short steps. \
         Do not ask me any questions.",
        Choice::New,
        on_codex("plan"),
        Vec::new(),
    )
    .unwrap();
    let thread = settled(&app, &first.thread_id);
    assert_eq!(thread.status, Status::Waiting, "{thread:#?}");
    let plan = plans(&thread)[0].0.clone();
    gone(&first.thread_id);

    // Not yet leaves the thread ready, and says nothing to Codex.
    runner::answer(&app, &first.thread_id, &plan, runner::Answer::Deny).unwrap();
    assert_eq!(current(&app, &first.thread_id).status, Status::Idle);

    // The go-ahead, sent with Read only picked, has Codex carry the plan out all the same, and
    // ask before each change: Approve plan would have let it work in Auto.
    reply(&app, &first.thread_id, "Go ahead with the plan.", on_codex("read-only"));
    let mut asked = Vec::new();
    let mut thread = settled(&app, &first.thread_id);
    while thread.status == Status::Waiting {
        let (id, title, detail, planned) = thread
            .items
            .iter()
            .find_map(|item| match item {
                Item::Approval { id, title, detail, plan, state: ApprovalState::Pending, .. } => {
                    Some((id.clone(), title.clone(), detail.clone(), *plan))
                }
                _ => None,
            })
            .expect("a waiting thread has a pending approval");
        assert!(!planned, "the agent planned again instead of carrying the plan out: {thread:#?}");
        if asked.is_empty() {
            assert!(left_in(&folder).is_empty(), "something was written before it was allowed: {:?}", left_in(&folder));
        }
        asked.push((title, detail));
        runner::answer(&app, &first.thread_id, &id, runner::Answer::Once).unwrap();
        thread = settled(&app, &first.thread_id);
    }
    println!("asked: {asked:#?}");
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert!(!asked.is_empty(), "Read only asks before a change: {thread:#?}");
    let about_a_change = |title: &str| title == "Codex wants to run a command" || title.starts_with("Codex wants to change");
    assert!(asked.iter().all(|(title, _)| about_a_change(title)), "{asked:#?}");
    let written = std::fs::read_to_string(folder.join("hello.txt")).unwrap_or_default();
    assert_eq!(written.trim(), "hi", "{thread:#?}");
    assert_eq!(plans(&thread).iter().map(|plan| plan.1).collect::<Vec<_>>(), [ApprovalState::Denied], "{thread:#?}");
    gone(&first.thread_id);

    archive(&app);
    let _ = std::fs::remove_dir_all(root);
}

/// Waits until the thread is as `ready` wants it, and returns it.
fn until<R: Runtime>(app: &AppHandle<R>, thread_id: &str, what: &str, ready: impl Fn(&Thread) -> bool) -> Thread {
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        let thread = current(app, thread_id);
        if ready(&thread) {
            return thread;
        }
        assert!(Instant::now() < deadline, "never came: {what}: {thread:#?}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
#[ignore = "runs the real Codex CLI"]
fn codex_works_towards_a_goal_turn_after_turn_and_answers_on_the_side() {
    use crate::model::GoalState;
    let (app, root) = app_with_a_project();
    let file = root.join("project").join("count.txt");
    let counted = || std::fs::read_to_string(&file).unwrap_or_default();
    let state_of = |thread: &Thread| thread.goal.as_ref().map(|goal| goal.state);

    // A goal that takes several turns. Codex starts each of them itself, and the thread stays at work between them.
    let goal = "/goal Each turn, do exactly one thing: append the next whole number to count.txt in the current directory (start at 1, one number per line), then end your turn at once without doing anything else. The goal is complete only when count.txt holds 1 to 3.";
    let id = dispatch(&app, "p", goal, Choice::New, on_codex("full-access"), Vec::new()).unwrap().thread_id;
    until(&app, &id, "the goal is being worked towards", |thread| state_of(thread) == Some(GoalState::Active));

    // Asked on the side while it works: answered, and none of it is in the thread.
    let question = "Which file are you appending numbers to? Reply with just its name.";
    let aside = crate::side::side_question(app.clone(), id.clone(), question.into());
    let done = settled(&app, &id);
    gone(&id);
    assert_eq!(done.status, Status::Idle, "{done:#?}");
    assert!(aside.as_ref().is_ok_and(|said| said.contains("count")), "{aside:?}");
    assert!(!format!("{:?}", done.items).contains("Reply with just its name"), "the question stayed out of the thread: {done:#?}");
    let met = done.goal.clone().expect("the goal is still shown, as met");
    assert_eq!(met.state, GoalState::Met, "{done:#?}");
    assert!(met.text.starts_with("Each turn, do exactly one thing") && met.tokens > 0);
    assert_eq!(counted(), "1\n2\n3\n");
    let own = done.items.iter().filter(|item| matches!(item, Item::User { .. })).count();
    assert_eq!(own, 1, "the goal is the one message of yours: {done:#?}");

    // An idle thread answers on the side too, from a process of its own.
    let idle = crate::side::side_question(app.clone(), id.clone(), "How many numbers did you write to the file? Reply with just the digit.".into());
    assert!(idle.as_ref().is_ok_and(|said| said.contains('3')), "{idle:?}");
    assert_eq!(current(&app, &id).items.len(), done.items.len());

    // A longer goal, stopped: it is paused, says why, and Codex does not carry on.
    let longer = "/goal Each turn, do exactly one thing: append the next whole number to count.txt (one number per line, carrying on from the last one in it), then run `sleep 3`, then end your turn. The goal is complete only when count.txt holds 1 to 40.";
    reply(&app, &id, longer, on_codex("full-access"));
    until(&app, &id, "a number past the first three", |_| counted().lines().count() >= 4);
    crate::stop(app.clone(), id.clone());
    let stopped = settled(&app, &id);
    gone(&id);
    let paused = stopped.goal.clone().expect("the goal is kept");
    assert_eq!((paused.state, paused.note.as_deref()), (GoalState::Paused, Some("You pressed Stop.")), "{stopped:#?}");
    let at_stop = counted();
    std::thread::sleep(Duration::from_secs(8));
    assert_eq!(counted(), at_stop, "nothing carried on by itself");

    // A plain message is answered, and does not wake the goal.
    reply(&app, &id, "Reply with just the word: noted. Do nothing else.", on_codex("full-access"));
    let plain = settled(&app, &id);
    gone(&id);
    assert_eq!(plain.status, Status::Idle, "{plain:#?}");
    assert!(last_reply(&plain).contains("noted"), "{plain:#?}");
    assert_eq!((state_of(&plain), counted()), (Some(GoalState::Paused), at_stop.clone()));

    // Carried on from the strip, it works again; cleared, it is gone and the work ends.
    crate::thread_do(app.clone(), id.clone(), "goal-resume".into()).unwrap();
    until(&app, &id, "it carries on", |thread| state_of(thread) == Some(GoalState::Active) && counted().lines().count() > at_stop.lines().count());
    crate::thread_do(app.clone(), id.clone(), "goal-clear".into()).unwrap();
    let cleared = settled(&app, &id);
    gone(&id);
    assert_eq!(cleared.status, Status::Idle, "{cleared:#?}");
    assert!(cleared.goal.is_none());
    let at_clear = counted();
    std::thread::sleep(Duration::from_secs(6));
    assert_eq!(counted(), at_clear);

    archive(&app);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
#[ignore = "runs the real Codex CLI"]
fn codex_shortens_a_conversation_reviews_a_change_and_says_what_a_thread_has_used() {
    use crate::report::{report, Report};
    let (app, root) = app_with_a_project();
    let folder = root.join("project");
    // A change that is not committed, with a mistake in it, for the review to find.
    let git = |args: &[&str]| {
        let out = crate::sys::command("git").args(args).current_dir(&folder).output().unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    };
    std::fs::write(folder.join("stats.py"), "def mean(xs):\n    return sum(xs) / len(xs)\n").unwrap();
    git(&["init", "-q"]);
    git(&["add", "-A"]);
    git(&["-c", "user.name=ruddy", "-c", "user.email=ruddy@example.com", "commit", "-q", "-m", "mean"]);
    std::fs::write(folder.join("stats.py"), "def mean(xs):\n    return sum(xs) / len(xs)\n\n\ndef median(xs):\n    xs = sorted(xs)\n    return xs[len(xs) / 2]\n").unwrap();
    let rows = |said: &Report, title: &str| -> Vec<(String, String)> {
        said.sections.iter().filter(|section| section.title == title).flat_map(|section| section.rows.iter().map(|row| (row.label.clone().unwrap_or_default(), row.value.clone()))).collect()
    };
    let replies = |thread: &Thread| thread.items.iter().filter(|item| matches!(item, Item::Text { .. })).count();

    let id = dispatch(&app, "p", "Remember this word: heron. Reply with just OK.", Choice::New, on_codex("full-access"), Vec::new()).unwrap().thread_id;
    let first = settled(&app, &id);
    gone(&id);
    assert_eq!(first.status, Status::Idle, "{first:#?}");
    let counted = first.tokens.clone().expect("Codex said what the thread has used");
    assert!(counted.input > 0 && counted.context > 0 && counted.window.is_some_and(|window| window > counted.context), "{counted:?}");

    // /compact is Codex's own request, not a turn of words: the thread says it was done, and Codex still knows the conversation.
    reply(&app, &id, "/compact", on_codex("full-access"));
    let short = settled(&app, &id);
    gone(&id);
    assert_eq!(short.status, Status::Idle, "{short:#?}");
    assert!(matches!(short.items.last(), Some(Item::Notice { text, .. }) if text.contains("summed up the earlier conversation")), "{short:#?}");
    assert_eq!(replies(&short), replies(&first), "Codex said nothing to it: {short:#?}");
    reply(&app, &id, "Which word did I ask you to remember? Reply with just the word.", on_codex("full-access"));
    let knows = settled(&app, &id);
    gone(&id);
    assert!(last_reply(&knows).to_lowercase().contains("heron"), "{knows:#?}");
    assert!(knows.tokens.as_ref().is_some_and(|now| now.input > counted.input), "the count carries on from one run to the next: {:?} then {:?}", counted, knows.tokens);

    // Its status and its usage come without a turn, and nothing joins the thread.
    let ask = |kind: &str| report(app.clone(), kind.into(), "p".into(), None, Some(id.clone()), None);
    let status = ask("status").unwrap();
    let session = knows.session_id.clone().expect("the thread has a session");
    assert!(rows(&status, "Codex").contains(&("Session ID".to_string(), session.clone())), "{:?}", rows(&status, "Codex").iter().map(|(label, _)| label).collect::<Vec<_>>());
    assert!(rows(&status, "Codex").iter().any(|(label, _)| label == "Version"));
    assert!(status.sections.iter().any(|section| section.title == "Context" && section.rows[0].percent.is_some()), "{:#?}", status.sections.last());
    let usage = ask("usage").unwrap();
    assert!(rows(&usage, "This thread").first().is_some_and(|(label, value)| label == "Tokens" && value.contains("read")), "{:#?}", rows(&usage, "This thread"));
    assert!(!rows(&usage, "Plan limits").is_empty());
    println!("this thread: {:?}", rows(&usage, "This thread"));
    println!("plan limits: {:?}", rows(&usage, "Plan limits").iter().map(|(label, _)| label).collect::<Vec<_>>());
    let home = report(app.clone(), "usage".into(), "p".into(), Some("codex".into()), None, None).unwrap();
    assert_eq!(home.sections.iter().map(|section| section.title.as_str()).collect::<Vec<_>>(), ["Plan limits"]);
    assert_eq!(current(&app, &id).items.len(), knows.items.len(), "nothing joined the thread");

    // A new title reaches Codex's own record of the thread, which is not open in any process just now.
    crate::rename_thread(app.clone(), id.clone(), "Ruddy e2e: a renamed thread".into()).unwrap();
    assert_eq!(current(&app, &id).title, "Ruddy e2e: a renamed thread");
    let bin = agents::find_bin("codex").unwrap();
    let read = codex::ask(&bin, &std::env::temp_dir(), &[("thread/read", json!({ "threadId": session, "includeTurns": false }))], Duration::from_secs(20)).unwrap();
    assert_eq!(read[0]["thread"]["name"], "Ruddy e2e: a renamed thread");

    // /review is Codex's own reviewer, on what is not committed. It finds the mistake, and says so once.
    reply(&app, &id, "/review", on_codex("full-access"));
    let reviewed = settled(&app, &id);
    gone(&id);
    assert_eq!(reviewed.status, Status::Idle, "{reviewed:#?}");
    let found = last_reply(&reviewed);
    assert!(found.contains("median"), "{reviewed:#?}");
    assert_eq!(reviewed.items.iter().filter(|item| matches!(item, Item::Text { text, .. } if text.to_lowercase() == found)).count(), 1, "{reviewed:#?}");
    assert!(reviewed.items.iter().any(|item| matches!(item, Item::User { text, .. } if text == "/review")), "the thread shows what was typed");

    // Stop ends a review like any turn, and the thread carries on afterwards.
    reply(&app, &id, "/review Before anything else run the shell command `sleep 25`. Then review the current changes.", on_codex("full-access"));
    until(&app, &id, "the review is on its first step", |thread| {
        thread.items.iter().rev().take_while(|item| !matches!(item, Item::User { .. })).any(|item| matches!(item, Item::Tool { state: ToolState::Running, .. }))
    });
    let asked = Instant::now();
    crate::stop(app.clone(), id.clone());
    let stopped = settled(&app, &id);
    gone(&id);
    assert_eq!(stopped.status, Status::Idle, "{stopped:#?}");
    assert!(matches!(stopped.items.last(), Some(Item::Notice { text, .. }) if text == "Stopped."), "{stopped:#?}");
    assert!(asked.elapsed() < Duration::from_secs(15), "Stop did not wait for the review to end by itself");
    reply(&app, &id, "Reply with just the word: noted. Do nothing else.", on_codex("full-access"));
    let plain = settled(&app, &id);
    gone(&id);
    assert!(last_reply(&plain).to_lowercase().contains("noted"), "{plain:#?}");

    // /init stands for Codex's own instruction: the thread shows what was typed, and the file is made.
    reply(&app, &id, "/init", on_codex("full-access"));
    let made = settled(&app, &id);
    gone(&id);
    assert_eq!(made.status, Status::Idle, "{made:#?}");
    assert!(folder.join("AGENTS.md").is_file(), "{made:#?}");
    assert!(made.items.iter().any(|item| matches!(item, Item::User { text, .. } if text == "/init")));
    assert!(!format!("{:?}", made.items).contains("Generate a file named AGENTS.md"), "Codex's instruction is not shown as yours");

    archive(&app);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
#[ignore = "runs the real Codex CLI"]
fn a_codex_side_chat_follow_up_knows_the_answers_before_it() {
    let (app, root) = app_with_a_project();
    let id = dispatch(&app, "p", "Reply with just OK. Do nothing else.", Choice::New, on_codex("read-only"), Vec::new()).unwrap().thread_id;
    assert_eq!(settled(&app, &id).status, Status::Idle);
    gone(&id);
    let before = current(&app, &id).items.len();
    crate::side::side_ask(app.clone(), id.clone(), "Name one fruit other than apple. Reply with just its name.".into()).unwrap();
    let first = crate::side::settled_side(&app, &id, 1);
    let fruit = first.exchanges[0].answer.clone().unwrap_or_else(|| panic!("{first:?}")).trim().trim_end_matches('.').to_lowercase();
    crate::side::side_ask(app.clone(), id.clone(), "Which fruit did you just name? Reply with just the word.".into()).unwrap();
    let second = crate::side::settled_side(&app, &id, 2);
    let again = second.exchanges[1].answer.clone().unwrap_or_else(|| panic!("{second:?}")).to_lowercase();
    assert!(again.contains(&fruit), "{fruit} then {again}");
    assert_eq!(current(&app, &id).items.len(), before, "nothing joined the thread");
    archive(&app);
    let _ = std::fs::remove_dir_all(root);
}

/// As Claude Code's test of the same name: asked to use "my browser", Codex works in the user's
/// own Chrome, through Claude Code's server for it. It opens a page and tabs in the user's Chrome,
/// so it runs only when asked:
///
///     RUDDY_CHROME_TEST=1 cargo test -- --ignored codex_uses_the_users_own_chrome
///
/// Needs Node 20 or later and Chrome, Claude Code signed in to claude.ai, and the Claude extension in Chrome.
#[test]
#[ignore = "runs the real Codex CLI in the user's own Chrome"]
fn codex_uses_the_users_own_chrome_when_asked_for_it() {
    if !crate::chrome::tests_allowed() {
        return;
    }
    let (app, root) = app_with_a_project();
    let state = app.state::<AppState>();
    let dir = root.join("browser");
    state.browser.settle(&dir, browser::prepare(&dir));
    assert!(state.browser.status().ready, "{:?}", state.browser.status());
    let sent = dispatch(&app, "p", "Use my browser to open https://example.com and tell me the page's title.", Choice::New, on_codex("auto"), Vec::new())
        .unwrap();

    // Steps in the user's Chrome are allowed once each, and offer no "always"; anything else is refused.
    let mut asked = Vec::new();
    let mut thread = settled(&app, &sent.thread_id);
    while thread.status == Status::Waiting {
        let (id, title, tool, can_always) = thread
            .items
            .iter()
            .find_map(|item| match item {
                Item::Approval { id, title, tool, can_always, state: ApprovalState::Pending, .. } => {
                    Some((id.clone(), title.clone(), tool.clone(), *can_always))
                }
                _ => None,
            })
            .expect("a waiting thread has a pending approval");
        let chromes = tool.starts_with("mcp__claude-in-chrome__");
        assert!(!(chromes && can_always), "{thread:#?}");
        asked.push((tool, title));
        runner::answer(&app, &sent.thread_id, &id, if chromes { runner::Answer::Once } else { runner::Answer::Deny }).unwrap();
        thread = settled(&app, &sent.thread_id);
    }
    println!("asked: {asked:#?}");
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert!(asked.iter().any(|(tool, title)| tool == "mcp__claude-in-chrome__navigate" && title == "Codex wants to open a page in your Chrome"), "{asked:#?}");
    let steps: Vec<(String, String)> = thread
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Tool { name, summary, .. } => Some((name.clone(), summary.clone())),
            _ => None,
        })
        .collect();
    println!("steps: {steps:#?}");
    assert!(steps.iter().any(|(name, summary)| name == "mcp__claude-in-chrome__navigate" && summary == "Opened example.com in your Chrome"), "{steps:#?}");
    assert!(!steps.iter().any(|(name, _)| name.starts_with("mcp__ruddy-browser__")), "{steps:#?}");
    assert!(last_reply(&thread).contains("example domain"), "{thread:#?}");
    gone(&sent.thread_id);
    archive(&app);
    let _ = std::fs::remove_dir_all(root);
}

/// What Codex says shows as it writes it (`item/agentMessage/delta`), and its whole message takes
/// the same item's place: it is never shown twice.
#[test]
#[ignore = "runs the real Codex CLI"]
fn what_codex_says_shows_as_it_is_written_and_once() {
    let (app, _root) = app_with_a_project();
    let ask = "Write four plain sentences about rivers, about 80 words in all. No headings, no lists, no tools.";
    let sent = dispatch(&app, "p", ask, Choice::New, on_codex("read-only"), Vec::new()).unwrap();
    // How long the reply's words were, each time the thread was looked at while Codex wrote.
    let mut seen: Vec<usize> = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(240);
    let thread = loop {
        let thread = current(&app, &sent.thread_id);
        if let Some(Item::Text { text, .. }) = thread.items.iter().rev().find(|item| matches!(item, Item::Text { .. })) {
            if seen.last() != Some(&text.len()) {
                seen.push(text.len());
            }
        }
        if thread.status != Status::Working {
            break thread;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {thread:#?}");
        std::thread::sleep(Duration::from_millis(15));
    };
    archive(&app);
    let texts: Vec<&str> = thread.items.iter().filter_map(|item| if let Item::Text { text, .. } = item { Some(text.as_str()) } else { None }).collect();
    assert_eq!(texts.len(), 1, "{texts:#?}");
    assert!(texts[0].to_lowercase().contains("river"), "{texts:#?}");
    assert!(seen.len() >= 3 && seen[0] < texts[0].len(), "the words came a few at a time: {seen:?}");
}
