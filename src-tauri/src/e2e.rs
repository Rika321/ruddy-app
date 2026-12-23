//! End-to-end check against the real Claude Code CLI: run, resume, approve.
//! It spends a little of your Claude usage, so it only runs when asked:
//!
//!     RUDDY_MODEL=haiku cargo test -- --ignored

use crate::sys::RealPath;
use crate::model::{
    now_ms, new_id, ApprovalState, Attachment, AttachmentKind, BackgroundState, FollowUp, Item, Project, RunOptions, Status,
    Thread,
};
use crate::store::Store;
use crate::{browser, dispatch, pictures, runner, AppState, Choice};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager, Runtime};

pub(crate) fn current<R: Runtime>(app: &AppHandle<R>, thread_id: &str) -> Thread {
    let state = app.state::<AppState>();
    let store = state.store.lock().unwrap();
    store
        .data
        .threads
        .iter()
        .find(|t| t.id == thread_id)
        .cloned()
        .expect("the thread exists")
}

/// Polls until the thread is no longer mid-run, and returns it.
pub(crate) fn settled<R: Runtime>(app: &AppHandle<R>, thread_id: &str) -> Thread {
    let deadline = Instant::now() + Duration::from_secs(180);
    loop {
        let thread = current(app, thread_id);
        if thread.status != Status::Working {
            return thread;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {thread:#?}");
        std::thread::sleep(Duration::from_millis(200));
    }
}

pub(crate) fn last_reply(thread: &Thread) -> String {
    thread
        .items
        .iter()
        .rev()
        .find_map(|item| match item {
            Item::Text { text, .. } => Some(text.to_lowercase()),
            _ => None,
        })
        .unwrap_or_default()
}

#[test]
#[ignore = "runs the real Claude Code CLI"]
fn runs_resumes_and_asks_for_approval() {
    let root = std::env::temp_dir().join(format!("ruddy-e2e-{}", new_id()));
    let folder = root.join("project");
    std::fs::create_dir_all(&folder).unwrap();
    let folder = folder.real_path().unwrap();

    let app = tauri::test::mock_app();
    let mut store = Store::load(root.join("state.json"));
    store.data.projects.push(Project {
        id: "p".into(),
        name: "project".into(),
        path: folder.to_string_lossy().into_owned(),
        added_at: now_ms(),
    });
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
    // What the pickers under the composer would send. RUDDY_MODEL still fills in the model.
    let picked = || RunOptions {
        model: None,
        effort: Some("low".into()),
        mode: Some("default".into()),
        speed: None,
        agent: None,
        ruddy: false,
    };

    // 1. The first prompt starts a thread, and the agent's reply lands in it.
    let first =
        dispatch(&app, "p", "Reply with exactly this word and nothing else: pineapple", Choice::New, picked(), Vec::new()).unwrap();
    let thread = settled(&app, &first.thread_id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert!(thread.session_id.is_some(), "the agent's session id was recorded");
    assert!(thread.model.is_some(), "the model the agent ran on was recorded");
    assert!(last_reply(&thread).contains("pineapple"), "{thread:#?}");

    // 2. A reply in the thread carries it on, and the agent remembers.
    let resume = Choice::Resume { thread_id: first.thread_id.clone() };
    let second = dispatch(&app, "p", "Which fruit did you just name? Answer with one word.", resume, picked(), Vec::new()).unwrap();
    assert_eq!(second.thread_id, first.thread_id);
    let thread = settled(&app, &second.thread_id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert!(last_reply(&thread).contains("pineapple"), "{thread:#?}");

    // 3. A command that needs approval makes the thread wait, then carry on once allowed.
    //    (If your own Claude settings already allow it, there is nothing to answer.)
    let third = dispatch(
        &app,
        "p",
        "Use the Bash tool to run exactly this command: mkdir made-by-ruddy",
        Choice::New,
        picked(),
        Vec::new(),
    )
    .unwrap();
    assert_ne!(third.thread_id, first.thread_id);
    let mut thread = settled(&app, &third.thread_id);
    if thread.status == Status::Waiting {
        let approval = thread
            .items
            .iter()
            .find_map(|item| match item {
                Item::Approval { id, state: ApprovalState::Pending, .. } => Some(id.clone()),
                _ => None,
            })
            .expect("a waiting thread has a pending approval");
        runner::answer(&app, &third.thread_id, &approval, runner::Answer::Once).unwrap();
        thread = settled(&app, &third.thread_id);
        println!("approval was requested and answered");
    } else {
        println!("no approval was requested (already allowed by your Claude settings)");
    }
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert!(folder.join("made-by-ruddy").is_dir(), "{thread:#?}");

    let _ = std::fs::remove_dir_all(root);
}

#[test]
#[ignore = "runs the real Claude Code CLI"]
fn a_fork_from_a_message_knows_only_what_came_before_it() {
    let (app, root) = app_with_a_project();
    let state = app.state::<AppState>();
    let options = || RunOptions { effort: Some("low".into()), ..Default::default() };
    let say = |to: Choice, text: &str| dispatch(&app, "p", text, to, options(), Vec::new()).unwrap().thread_id;

    // Two turns, each with a word to remember.
    let parent = say(Choice::New, "Remember this word: pineapple. Reply with just OK.");
    let first = settled(&app, &parent);
    assert_eq!(first.status, Status::Idle, "{first:#?}");
    assert!(first.leaf.is_some(), "where the first turn ended was noted: {first:#?}");
    say(Choice::Resume { thread_id: parent.clone() }, "Remember this word too: lighthouse. Reply with just OK.");
    let before = settled(&app, &parent);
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
    let sent = crate::fork(app.clone(), state.clone(), parent.clone(), Some(second.0.clone()), ask.into(), Some(options()), None).unwrap();
    let fork = settled(&app, &sent.thread_id);
    assert_eq!(fork.status, Status::Idle, "{fork:#?}");
    let reply = last_reply(&fork).to_lowercase();
    assert!(reply.contains("pineapple") && !reply.contains("lighthouse"), "{reply}");
    assert!(fork.session_id.is_some() && fork.session_id != before.session_id, "{fork:#?}");
    assert_eq!((fork.parent_id.as_deref(), fork.forked_at.as_deref()), (Some(parent.as_str()), Some(second.0.as_str())));

    // A fork of the fork, from the message it began with, is cut at the same place:
    // the copy kept the names of what it copied.
    let began = match &fork.items[fork.carried] {
        Item::User { id, .. } => id.clone(),
        other => panic!("the fork's own first message: {other:?}"),
    };
    let again = crate::fork(app.clone(), state.clone(), sent.thread_id.clone(), Some(began), ask.into(), Some(options()), None).unwrap();
    let reply = last_reply(&settled(&app, &again.thread_id)).to_lowercase();
    assert!(reply.contains("pineapple") && !reply.contains("lighthouse"), "{reply}");

    // A fork of the whole thread knows both, and the thread itself is as it was.
    let whole = crate::fork(app.clone(), state, parent.clone(), None, ask.into(), Some(options()), None).unwrap();
    let reply = last_reply(&settled(&app, &whole.thread_id)).to_lowercase();
    assert!(reply.contains("pineapple") && reply.contains("lighthouse"), "{reply}");
    let after = current(&app, &parent);
    assert_eq!((after.items.len(), &after.session_id), (before.items.len(), &before.session_id));
    let _ = std::fs::remove_dir_all(root);
}

#[test]
#[ignore = "runs the real Claude Code CLI"]
fn a_shortened_conversation_shows_each_reply_once() {
    let (app, root) = app_with_a_project();
    let options = || RunOptions { effort: Some("low".into()), ..Default::default() };
    let say = |to: Choice, text: &str| dispatch(&app, "p", text, to, options(), Vec::new()).unwrap().thread_id;
    let replies = |thread: &Thread| thread.items.iter().filter(|item| matches!(item, Item::Text { .. })).count();
    let notices = |thread: &Thread| -> Vec<String> {
        thread.items.iter().filter_map(|item| match item { Item::Notice { text, .. } => Some(text.clone()), _ => None }).collect()
    };

    // One turn with a word to remember, then one of Claude Code's own commands, which answers without the model.
    let id = say(Choice::New, "Remember this word: pineapple. Reply with just OK.");
    let first = settled(&app, &id);
    assert_eq!((first.status, replies(&first)), (Status::Idle, 1), "{first:#?}");
    // The turn counted how full the context is, and its result named the model's window.
    let counted = first.tokens.clone().expect("the turn counted the context");
    let window = counted.window.expect("the result named the window");
    assert!(counted.context > 1_000 && counted.context < window, "{counted:?}");
    assert_eq!(counted.compacts_at, window.checked_sub(crate::context::CLAUDE_BUFFER), "{counted:?}");
    say(Choice::Resume { thread_id: id.clone() }, "/context");
    let told = settled(&app, &id);
    assert_eq!((told.status, replies(&told)), (Status::Idle, 2), "{told:#?}");
    assert!(last_reply(&told).contains("context"), "{told:#?}");

    // Shortening the conversation says so once, and repeats nothing that was said before.
    say(Choice::Resume { thread_id: id.clone() }, "/compact");
    let short = settled(&app, &id);
    assert_eq!(short.status, Status::Idle, "{short:#?}");
    assert_eq!(replies(&short), 2, "no reply came twice: {short:#?}");
    let said = notices(&short);
    assert!(said.iter().filter(|text| text.starts_with("Conversation compacted")).count() == 1, "{said:?}");
    // At the turn's end Claude Code says how full it is now, and the notice says it in that measure.
    let deadline = Instant::now() + Duration::from_secs(30);
    let recounted = loop {
        let thread = current(&app, &id);
        let note = notices(&thread).into_iter().find(|text| text.starts_with("Conversation compacted")).unwrap_or_default();
        if note.contains("tokens now") {
            break thread;
        }
        assert!(Instant::now() < deadline, "never recounted: {note:?} {:?}", thread.tokens);
        std::thread::sleep(Duration::from_millis(250));
    };
    let now = recounted.tokens.clone().expect("a count after compacting");
    assert!(now.context > 0 && now.window == Some(window), "{now:?}");
    let note = notices(&recounted).into_iter().find(|text| text.starts_with("Conversation compacted")).unwrap();
    assert!(note.starts_with(&format!("Conversation compacted: {} tokens now, down from ", crate::runner::tokens(now.context))), "{note}");

    // And the thread carries on, knowing what it was told.
    say(Choice::Resume { thread_id: id.clone() }, "Which word did I ask you to remember? Reply with just the word.");
    let after = settled(&app, &id);
    assert_eq!(after.status, Status::Idle, "{after:#?}");
    assert!(last_reply(&after).contains("pineapple"), "{after:#?}");
    assert_eq!(replies(&after), 3, "{after:#?}");
    // And the next reply counts it again.
    assert!(after.tokens.as_ref().is_some_and(|count| count.context > 0 && count.window == Some(window)), "{:?}", after.tokens);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
#[ignore = "runs the real Claude Code CLI"]
fn a_question_on_the_side_is_answered_and_stays_out_of_the_thread() {
    use crate::model::ToolState;
    let (app, root) = app_with_a_project();
    let options = || RunOptions { effort: Some("low".into()), mode: Some("bypassPermissions".into()), ..Default::default() };
    let id = dispatch(&app, "p", "Remember this word: heron. Reply with just OK.", Choice::New, options(), Vec::new()).unwrap().thread_id;
    let first = settled(&app, &id);
    assert_eq!(first.status, Status::Idle, "{first:#?}");

    // An idle thread is asked in a process of its own, and nothing joins the thread.
    let ask = |question: &str| crate::side::side_question(app.clone(), id.clone(), question.into());
    let idle = ask("Which word did I ask you to remember? Reply with just the word.");
    assert!(idle.as_ref().is_ok_and(|said| said.to_lowercase().contains("heron")), "{idle:?}");
    assert_eq!(current(&app, &id).items.len(), first.items.len());

    // Asked while the agent is on a step, it answers and the step goes on.
    reply(&app, &id, "Run this exact command with Bash, then reply with just what it printed: sleep 12; echo pelican", options());
    let deadline = Instant::now() + Duration::from_secs(60);
    while !current(&app, &id).items.iter().any(|item| matches!(item, Item::Tool { state: ToolState::Running, .. })) {
        assert!(Instant::now() < deadline, "the command never started: {:#?}", current(&app, &id));
        std::thread::sleep(Duration::from_millis(100));
    }
    let busy = ask("Which word did I ask you to remember at the very start? Reply with just the word.");
    assert!(busy.as_ref().is_ok_and(|said| said.to_lowercase().contains("heron")), "{busy:?}");
    assert_eq!(current(&app, &id).status, Status::Working, "the answer came while the command was still running");
    let done = settled(&app, &id);
    assert_eq!(done.status, Status::Idle, "{done:#?}");
    assert!(last_reply(&done).contains("pelican"), "{done:#?}");
    assert!(!format!("{:?}", done.items).contains("at the very start"), "the question stayed out of the thread: {done:#?}");

    // The agent's own record has none of it either: asked again in the thread, it knows of no side question.
    let _ = std::fs::remove_dir_all(root);
}

/// A 64×64 red square.
pub(crate) const RED_PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAEAAAABACAIAAAAlC+aJAAAAeUlEQVR4nO3PQQkAMAzAwEqqfyWTMxF7HINABFzm7H7dcEEDWtCAFjSgBQ1oQQNa0IAWNKAFDWhBA1rQgBY0oAUNaEEDWtCAFjSgBQ1oQQNa0IAWNKAFDWhBA1rQgBY0oAUNaEEDWtCAFjSgBQ1oQQNa0IAWNKAFj11DCoEeQfDvOQAAAABJRU5ErkJggg==";
/// A one-page PDF that says PELICAN.
const WORD_PDF: &str = "JVBERi0xLjQKMSAwIG9iago8PCAvVHlwZSAvQ2F0YWxvZyAvUGFnZXMgMiAwIFIgPj4KZW5kb2JqCjIgMCBvYmoKPDwgL1R5cGUgL1BhZ2VzIC9LaWRzIFszIDAgUl0gL0NvdW50IDEgPj4KZW5kb2JqCjMgMCBvYmoKPDwgL1R5cGUgL1BhZ2UgL1BhcmVudCAyIDAgUiAvTWVkaWFCb3ggWzAgMCAzMDAgMTAwXSAvQ29udGVudHMgNCAwIFIgL1Jlc291cmNlcyA8PCAvRm9udCA8PCAvRjEgNSAwIFIgPj4gPj4gPj4KZW5kb2JqCjQgMCBvYmoKPDwgL0xlbmd0aCAzNyA+PgpzdHJlYW0KQlQgL0YxIDI0IFRmIDIwIDQwIFRkIChQRUxJQ0FOKSBUaiBFVAplbmRzdHJlYW0KZW5kb2JqCjUgMCBvYmoKPDwgL1R5cGUgL0ZvbnQgL1N1YnR5cGUgL1R5cGUxIC9CYXNlRm9udCAvSGVsdmV0aWNhID4+CmVuZG9iagp4cmVmCjAgNgowMDAwMDAwMDAwIDY1NTM1IGYgCjAwMDAwMDAwMDkgMDAwMDAgbiAKMDAwMDAwMDA1OCAwMDAwMCBuIAowMDAwMDAwMTE1IDAwMDAwIG4gCjAwMDAwMDAyNDEgMDAwMDAgbiAKMDAwMDAwMDMyOCAwMDAwMCBuIAp0cmFpbGVyCjw8IC9TaXplIDYgL1Jvb3QgMSAwIFIgPj4Kc3RhcnR4cmVmCjM5OAolJUVPRgo=";

#[test]
#[ignore = "runs the real Claude Code CLI"]
fn attachments_reach_the_agent() {
    let root = std::env::temp_dir().join(format!("ruddy-e2e-{}", new_id()));
    let folder = root.join("project");
    std::fs::create_dir_all(&folder).unwrap();
    let folder = folder.real_path().unwrap();

    let app = tauri::test::mock_app();
    let mut store = Store::load(root.join("state.json"));
    store.data.projects.push(Project {
        id: "p".into(),
        name: "project".into(),
        path: folder.to_string_lossy().into_owned(),
        added_at: now_ms(),
    });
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
        file(AttachmentKind::Pdf, "word.pdf", "application/pdf", WORD_PDF),
        file(AttachmentKind::Text, "Pasted text", "text/plain", "The third answer is: lighthouse"),
    ];
    let options = RunOptions { mode: Some("plan".into()), ..Default::default() };
    let sent = dispatch(
        &app,
        "p",
        "Without using any tools: what colour is the image, what word is in the PDF, and what is the third answer \
         in the pasted text? Reply as: colour, word, answer",
        Choice::New,
        options,
        attachments,
    )
    .unwrap();

    let thread = settled(&app, &sent.thread_id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    let reply = last_reply(&thread);
    assert!(reply.contains("red") && reply.contains("pelican") && reply.contains("lighthouse"), "{reply}");
    // The message keeps what it carried, and the files themselves are kept for moving it.
    let Some(Item::User { id, attachments, .. }) = thread.items.iter().find(|i| matches!(i, Item::User { .. })) else {
        panic!("no message in {thread:#?}");
    };
    assert_eq!(attachments.len(), 3);
    assert!(root.join("attachments").join(format!("{id}.json")).is_file());

    let _ = std::fs::remove_dir_all(root);
}

/// An app with one project, "p", in a new folder. Returns it with the folder to remove afterwards.
pub(crate) fn app_with_a_project() -> (AppHandle<tauri::test::MockRuntime>, std::path::PathBuf) {
    let root = std::env::temp_dir().join(format!("ruddy-e2e-{}", new_id()));
    let folder = root.join("project");
    std::fs::create_dir_all(&folder).unwrap();
    let folder = folder.real_path().unwrap();

    let app = tauri::test::mock_app();
    let mut store = Store::load(root.join("state.json"));
    store.data.projects.push(Project {
        id: "p".into(),
        name: "project".into(),
        path: folder.to_string_lossy().into_owned(),
        added_at: now_ms(),
    });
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
    (app.handle().clone(), root)
}

#[test]
#[ignore = "runs the real Claude Code CLI"]
fn a_picture_the_agent_reads_is_kept() {
    let (app, root) = app_with_a_project();
    std::fs::write(root.join("project").join("square.png"), pictures::decode(RED_PNG).unwrap()).unwrap();
    let options = RunOptions {
        effort: Some("low".into()),
        mode: Some("default".into()),
        ..Default::default()
    };
    let sent = dispatch(
        &app,
        "p",
        "Read the file square.png with the Read tool, then reply with its colour in one word.",
        Choice::New,
        options,
        Vec::new(),
    )
    .unwrap();

    let thread = settled(&app, &sent.thread_id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert!(last_reply(&thread).contains("red"), "{thread:#?}");
    // The step that read the file carries the picture, and the picture is kept for the window to load.
    let kept: Vec<_> = thread
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Tool { pictures, .. } if !pictures.is_empty() => Some(pictures.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(kept.len(), 1, "{thread:#?}");
    let picture = &kept[0][0];
    assert_eq!((picture.media_type.as_str(), picture.width, picture.height), ("image/png", 64, 64));
    assert!(root.join("pictures").join(&thread.id).join(&picture.file).is_file());
    let served = pictures::respond(&root.join("pictures"), &format!("/{}~{}", thread.id, picture.file));
    assert_eq!(served.status(), tauri::http::StatusCode::OK);
    assert_eq!(served.body().len() as u64, picture.bytes);

    let _ = std::fs::remove_dir_all(root);
}

/// Serves one small page for as long as the tests run: a red page with one word on it.
/// Returns its address.
pub(crate) fn serve_a_page() -> String {
    use std::io::{Read, Write};
    const PAGE: &str = "<!doctype html><html><head><title>Stand-in shop</title></head>\
        <body style=\"margin:0;background:#c0392b;color:#fff;font:700 96px system-ui;display:grid;place-items:center;height:100vh\">\
        PELICAN</body></html>";
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://127.0.0.1:{}/", listener.local_addr().unwrap().port());
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut asked = [0u8; 2048];
            let _ = stream.read(&mut asked);
            let head = format!("HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", PAGE.len());
            let _ = stream.write_all(head.as_bytes()).and_then(|_| stream.write_all(PAGE.as_bytes()));
        }
    });
    address
}

/// Needs Node 20 or later and Chrome, and fetches the browser's tools from npm into a
/// folder of its own, as the app does once at start-up.
#[test]
#[ignore = "runs the real Claude Code CLI and a real browser"]
fn a_page_the_agent_opens_shows_as_a_picture() {
    let (app, root) = app_with_a_project();
    let state = app.state::<AppState>();
    let dir = root.join("browser");
    state.browser.settle(&dir, browser::prepare(&dir));
    assert!(state.browser.status().ready, "{:?}", state.browser.status());

    let address = serve_a_page();
    let shown = browser::address(&address);
    let options = RunOptions {
        effort: Some("low".into()),
        mode: Some("default".into()),
        ..Default::default()
    };
    let sent = dispatch(
        &app,
        "p",
        &format!("Open {address} in the browser and take a screenshot of it. Then reply with the word on the page."),
        Choice::New,
        options,
        Vec::new(),
    )
    .unwrap();

    // Opening a page asks first. "Always" allows the browser as a whole in this project,
    // so nothing the browser does later asks again.
    let mut asked = Vec::new();
    let mut thread = settled(&app, &sent.thread_id);
    while thread.status == Status::Waiting {
        let (id, title, detail, can_always) = thread
            .items
            .iter()
            .find_map(|item| match item {
                Item::Approval { id, title, detail, can_always, state: ApprovalState::Pending, .. } => {
                    Some((id.clone(), title.clone(), detail.clone(), *can_always))
                }
                _ => None,
            })
            .expect("a waiting thread has a pending approval");
        assert!(can_always, "{thread:#?}");
        asked.push((title, detail));
        runner::answer(&app, &sent.thread_id, &id, runner::Answer::Always).unwrap();
        thread = settled(&app, &sent.thread_id);
    }
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert_eq!(asked, [("Claude Code wants to open a page".to_string(), address.clone())], "{thread:#?}");
    let saved = std::fs::read_to_string(root.join("project").join(".claude").join("settings.local.json")).unwrap();
    assert!(saved.contains("\"mcp__ruddy-browser\""), "{saved}");
    assert!(last_reply(&thread).contains("pelican"), "{thread:#?}");

    // Each browser step says what it did, and every screenshot carries its picture, whether the
    // browser handed it back or saved it under a name the agent gave. A step that failed is left
    // out: an agent may first ask for its screenshot where the browser will not write.
    let steps: Vec<(&str, &str, &[crate::model::Picture])> = thread
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Tool { name, summary, pictures, state: crate::model::ToolState::Ok, .. } => {
                Some((name.as_str(), summary.as_str(), pictures.as_slice()))
            }
            _ => None,
        })
        .collect();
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

    // The browser left nothing in the project, whatever the agent called its screenshot: only
    // the settings the "always" answer saved are there. What it wrote for the agent went with the run.
    assert_eq!(left_in(&root.join("project")), [".claude"]);
    assert!(!dir.join("out").join(&thread.id).exists());

    let _ = std::fs::remove_dir_all(root);
}

/// The names of what a folder holds.
pub(crate) fn left_in(folder: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(folder)
        .unwrap()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// A screenshot the agent gives a file name is saved by the browser, which then answers
/// with a link and no picture. The step shows the picture all the same, and the file is
/// in the run's own folder, never in the project.
#[test]
#[ignore = "runs the real Claude Code CLI and a real browser"]
fn a_screenshot_the_agent_names_shows_and_stays_out_of_the_project() {
    let (app, root) = app_with_a_project();
    let state = app.state::<AppState>();
    let dir = root.join("browser");
    state.browser.settle(&dir, browser::prepare(&dir));
    assert!(state.browser.status().ready, "{:?}", state.browser.status());

    let address = serve_a_page();
    // Full access, so no step waits for an answer.
    let options = RunOptions {
        effort: Some("low".into()),
        mode: Some("bypassPermissions".into()),
        ..Default::default()
    };
    let sent = dispatch(
        &app,
        "p",
        &format!(
            "Open {address} in the browser. Take one screenshot of it, and give the screenshot tool the file name \
             named.png. Leave the file where the browser saves it. Then reply with the single word DONE."
        ),
        Choice::New,
        options,
        Vec::new(),
    )
    .unwrap();

    // The saved file is there while the run lasts, in the run's own folder.
    let named = dir.join("out").join(&sent.thread_id).join("named.png");
    let mut saved = false;
    let deadline = Instant::now() + Duration::from_secs(180);
    let thread = loop {
        saved |= named.is_file();
        let thread = current(&app, &sent.thread_id);
        if thread.status != Status::Working {
            break thread;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {thread:#?}");
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert!(saved, "the browser saved named.png in the run's folder: {thread:#?}");
    assert!(last_reply(&thread).contains("done"), "{thread:#?}");

    // Every screenshot that was taken shows its picture, though none was handed back.
    let shots: Vec<&[crate::model::Picture]> = thread
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Tool { name, pictures, state: crate::model::ToolState::Ok, .. }
                if name == "mcp__ruddy-browser__browser_take_screenshot" =>
            {
                Some(pictures.as_slice())
            }
            _ => None,
        })
        .collect();
    assert!(!shots.is_empty() && shots.iter().all(|pictures| pictures.len() == 1), "{thread:#?}");
    let picture = &shots[0][0];
    assert!(picture.media_type.starts_with("image/") && picture.width >= 320 && picture.height >= 200, "{picture:?}");
    let served = pictures::respond(&root.join("pictures"), &format!("/{}~{}", thread.id, picture.file));
    assert_eq!(served.status(), tauri::http::StatusCode::OK);
    assert_eq!(served.body().len() as u64, picture.bytes);

    // Nothing was written into the project, and the saved file went with the run.
    assert!(left_in(&root.join("project")).iter().all(|name| name == ".claude"), "{:?}", left_in(&root.join("project")));
    assert!(!named.exists());

    let _ = std::fs::remove_dir_all(root);
}

/// What the composer in the thread sends.
fn reply<R: Runtime>(app: &AppHandle<R>, thread_id: &str, text: &str, options: RunOptions) {
    let sent = dispatch(app, "p", text, Choice::Resume { thread_id: thread_id.into() }, options, Vec::new())
        .unwrap();
    assert_eq!(sent.thread_id, thread_id);
}

fn queued(thread: &Thread) -> bool {
    thread.items.iter().any(|item| matches!(item, Item::User { follow_up: Some(FollowUp::Queued), .. }))
}

/// The thread is done, nothing is left unread, and the follow-up was answered after the agent read it.
fn answered_after_reading(thread: &Thread, answer: &str) {
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert!(
        !thread.items.iter().any(|item| matches!(item, Item::User { follow_up: Some(_), .. })),
        "the agent read the follow-up: {thread:#?}"
    );
    let read_at = thread.items.iter().rposition(|item| matches!(item, Item::User { .. })).unwrap();
    let answered = thread.items[read_at..]
        .iter()
        .any(|item| matches!(item, Item::Text { text, .. } if text.contains(answer)));
    assert!(answered, "{thread:#?}");
}

const FOLLOW_UP: &str = "Also: what is 7 times 6? Put the number in your reply.";

#[test]
#[ignore = "runs the real Claude Code CLI"]
fn a_follow_up_reaches_the_running_agent() {
    let (app, root) = app_with_a_project();
    // Full access, so the command runs without an approval to answer.
    let options = RunOptions {
        effort: Some("low".into()),
        mode: Some("bypassPermissions".into()),
        ..Default::default()
    };
    let first = dispatch(
        &app,
        "p",
        "Use the Bash tool to run exactly this command: sleep 6\nThen reply with the single word DONE.",
        Choice::New,
        options.clone(),
        Vec::new(),
    )
    .unwrap();

    // Once the agent is on its command, ask something else in the same thread.
    let deadline = Instant::now() + Duration::from_secs(90);
    while !current(&app, &first.thread_id).items.iter().any(|item| matches!(item, Item::Tool { .. })) {
        assert!(Instant::now() < deadline, "the agent never started its command");
        std::thread::sleep(Duration::from_millis(100));
    }
    reply(&app, &first.thread_id, FOLLOW_UP, options);
    let waiting = current(&app, &first.thread_id);
    assert!(queued(&waiting), "the follow-up waits for the agent to read it: {waiting:#?}");

    answered_after_reading(&settled(&app, &first.thread_id), "42");
    let _ = std::fs::remove_dir_all(root);
}

const LONG_LIST: &str =
    "Without using any tools, write a numbered list of 150 different bird species, one per line, each with a six word description.";

#[test]
#[ignore = "runs the real Claude Code CLI"]
fn a_message_sent_now_cuts_a_reply_short() {
    let (app, root) = app_with_a_project();
    let options = RunOptions { effort: Some("low".into()), ..Default::default() };
    let first = dispatch(&app, "p", LONG_LIST, Choice::New, options.clone(), Vec::new()).unwrap();
    // The agent is on no step, only writing. It is not left to finish: the list stops where
    // it is, a line says why, and the message is answered.
    std::thread::sleep(Duration::from_secs(4));
    reply(&app, &first.thread_id, FOLLOW_UP, options);

    let thread = settled(&app, &first.thread_id);
    answered_after_reading(&thread, "42");
    let cut_at = thread.items.iter().position(|item| matches!(item, Item::Notice { text, .. } if text == runner::CUT_SHORT));
    let asked_at = thread.items.iter().position(|item| matches!(item, Item::User { text, .. } if text == FOLLOW_UP));
    assert!(cut_at.is_some() && cut_at < asked_at, "the line comes before the message: {thread:#?}");
    let longest = thread
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Text { text, .. } => Some(text.lines().count()),
            _ => None,
        })
        .max()
        .unwrap_or(0);
    assert!(longest < 150, "the list was cut short: {thread:#?}");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
#[ignore = "runs the real Claude Code CLI"]
fn a_message_sent_while_it_compacts_is_read_once_the_compacting_is_done() {
    let (app, root) = app_with_a_project();
    let options = RunOptions { effort: Some("low".into()), ..Default::default() };
    let first = dispatch(&app, "p", "Without using any tools, write three short paragraphs about lighthouses, about 250 words in all.", Choice::New, options.clone(), Vec::new()).unwrap();
    settled(&app, &first.thread_id);
    reply(&app, &first.thread_id, "/compact", options.clone());
    let deadline = Instant::now() + Duration::from_secs(60);
    while current(&app, &first.thread_id).compacting.is_none() {
        assert!(Instant::now() < deadline, "{:#?}", current(&app, &first.thread_id));
        std::thread::sleep(Duration::from_millis(100));
    }
    std::thread::sleep(Duration::from_secs(1));
    // Sent with ↩ while it compacts: the compacting is not given up for it.
    reply(&app, &first.thread_id, FOLLOW_UP, options);

    let thread = settled(&app, &first.thread_id);
    answered_after_reading(&thread, "42");
    assert!(thread.compacting.is_none(), "{thread:#?}");
    assert!(
        !thread.items.iter().any(|item| matches!(item, Item::Text { text, .. } if text.contains("Compaction canceled"))),
        "the compacting was given up: {thread:#?}"
    );
    assert!(!thread.items.iter().any(|item| matches!(item, Item::Notice { text, .. } if text == runner::CUT_SHORT)), "{thread:#?}");
    let compacted_at = thread.items.iter().position(|item| matches!(item, Item::Notice { text, .. } if text.starts_with("Conversation compacted")));
    let asked_at = thread.items.iter().rposition(|item| matches!(item, Item::User { text, .. } if text == FOLLOW_UP));
    assert!(compacted_at.is_some() && compacted_at < asked_at, "compacted, then the message was read: {thread:#?}");
    let _ = std::fs::remove_dir_all(root);
}

const IN_THE_BACKGROUND: &str = "Use the Bash tool with run_in_background set to true to run exactly: \
python3 -I -c 'import time; time.sleep(45)' . Do not wait for it or check on it. Then reply with only the word started.";

#[test]
#[ignore = "runs the real Claude Code CLI"]
fn a_message_sent_while_a_command_runs_in_the_background_is_answered_at_once() {
    let (app, root) = app_with_a_project();
    let options = RunOptions {
        effort: Some("low".into()),
        mode: Some("bypassPermissions".into()),
        ..Default::default()
    };
    let first = dispatch(&app, "p", IN_THE_BACKGROUND, Choice::New, options.clone(), Vec::new()).unwrap();
    // The turn is over; the command it left running keeps the process there.
    let deadline = Instant::now() + Duration::from_secs(60);
    while current(&app, &first.thread_id).leaf.is_none() {
        assert!(Instant::now() < deadline, "{:#?}", current(&app, &first.thread_id));
        std::thread::sleep(Duration::from_millis(200));
    }
    let pid = runner::run_pid(&app, &first.thread_id).expect("the run");
    // The turn is over all the same: the thread is idle, and the command has a card.
    let thread = current(&app, &first.thread_id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    let card = thread.items.iter().find_map(|item| match item {
        Item::Background { command, state, .. } => Some((command.clone(), *state)),
        _ => None,
    });
    assert!(
        card.as_ref().is_some_and(|(command, state)| command.as_deref().is_some_and(|c| c.contains("time.sleep(45)")) && *state == BackgroundState::Running),
        "{thread:#?}"
    );
    let sent = Instant::now();
    reply(&app, &first.thread_id, FOLLOW_UP, options);
    // Answered by that process long before the command is over.
    loop {
        let thread = current(&app, &first.thread_id);
        let read_at = thread.items.iter().rposition(|item| matches!(item, Item::User { follow_up: None, text, .. } if text == FOLLOW_UP));
        if read_at.is_some_and(|at| thread.items[at..].iter().any(|item| matches!(item, Item::Text { text, .. } if text.contains("42")))) {
            break;
        }
        assert!(sent.elapsed() < Duration::from_secs(25), "not answered while the command ran: {thread:#?}");
        std::thread::sleep(Duration::from_millis(200));
    }
    eprintln!("answered {:.1}s after it was sent", sent.elapsed().as_secs_f32());
    assert_eq!(runner::run_pid(&app, &first.thread_id), Some(pid));

    let thread = settled(&app, &first.thread_id);
    answered_after_reading(&thread, "42");
    // The command ends: its card says so, the agent takes a turn of its own to say it, and goes.
    let deadline = Instant::now() + Duration::from_secs(120);
    let thread = loop {
        let thread = current(&app, &first.thread_id);
        if runner::run_pid(&app, &first.thread_id).is_none() && thread.status == Status::Idle {
            break thread;
        }
        assert!(Instant::now() < deadline, "{thread:#?}");
        std::thread::sleep(Duration::from_millis(500));
    };
    assert!(thread.items.iter().any(|item| matches!(item, Item::Background { state: BackgroundState::Done, .. })), "{thread:#?}");
    let woke = thread.items.iter().position(|item| matches!(item, Item::Woke { .. })).expect("a turn of its own");
    assert!(thread.items[woke..].iter().any(|item| matches!(item, Item::Text { .. })), "{thread:#?}");
    let _ = std::fs::remove_dir_all(root);
}

const A_LONG_COMMAND: &str = "Use the Bash tool once, in the foreground (do not set run_in_background; timeout 120000), to run exactly: \
python3 -I -c 'import time; time.sleep(60); print(\"rendered\")' . When you know what it printed, say what it printed in one line.";

#[test]
#[ignore = "runs the real Claude Code CLI"]
fn a_message_sent_during_a_long_command_is_answered_while_the_command_runs_on() {
    let (app, root) = app_with_a_project();
    let options = RunOptions { effort: Some("low".into()), mode: Some("bypassPermissions".into()), ..Default::default() };
    let first = dispatch(&app, "p", A_LONG_COMMAND, Choice::New, options.clone(), Vec::new()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(60);
    let on_it = |thread: &Thread| thread.items.iter().any(|item| matches!(item, Item::Tool { state: crate::model::ToolState::Running, .. }));
    while !(running("time.sleep(60)") && on_it(&current(&app, &first.thread_id))) {
        assert!(Instant::now() < deadline, "{:#?}", current(&app, &first.thread_id));
        std::thread::sleep(Duration::from_millis(200));
    }
    let pid = runner::run_pid(&app, &first.thread_id).expect("the run");
    // Sent now, while the command has a minute to go. Claude Code reads a message only between
    // steps: the step is left running in the background, and the message is answered.
    let sent = Instant::now();
    reply(&app, &first.thread_id, FOLLOW_UP, options);
    loop {
        let thread = current(&app, &first.thread_id);
        let read_at = thread.items.iter().rposition(|item| matches!(item, Item::User { follow_up: None, text, .. } if text == FOLLOW_UP));
        if let Some(at) = read_at.filter(|at| thread.items[*at..].iter().any(|item| matches!(item, Item::Text { text, .. } if text.contains("42")))) {
            assert!(matches!(&thread.items[at - 1], Item::Notice { text, .. } if text == runner::LEFT_RUNNING), "{thread:#?}");
            break;
        }
        assert!(sent.elapsed() < Duration::from_secs(30), "not answered while the command ran: {thread:#?}");
        std::thread::sleep(Duration::from_millis(200));
    }
    eprintln!("answered {:.1}s after it was sent", sent.elapsed().as_secs_f32());
    assert!(running("time.sleep(60)"), "the command runs on");
    assert_eq!(runner::run_pid(&app, &first.thread_id), Some(pid));
    // The command ends, the agent is told and says what it printed, and the process goes.
    let deadline = Instant::now() + Duration::from_secs(240);
    let thread = loop {
        let thread = current(&app, &first.thread_id);
        if runner::run_pid(&app, &first.thread_id).is_none() && thread.status == Status::Idle {
            break thread;
        }
        assert!(Instant::now() < deadline, "{thread:#?}");
        std::thread::sleep(Duration::from_millis(500));
    };
    let cards: Vec<_> = thread.items.iter().filter_map(|item| match item { Item::Background { what, command, state, .. } => Some((what.clone(), command.clone(), *state)), _ => None }).collect();
    eprintln!("cards: {cards:?}");
    assert!(!running("time.sleep(60)"), "{thread:#?}");
    assert!(!thread.items.iter().any(|item| matches!(item, Item::User { follow_up: Some(_), .. })), "{thread:#?}");
    assert!(thread.items.iter().any(|item| matches!(item, Item::Text { text, .. } if text.contains("rendered"))), "{thread:#?}");
    assert!(cards.iter().all(|(_, _, state)| *state != BackgroundState::Running), "{thread:#?}");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
#[ignore = "runs the real Claude Code CLI"]
fn compact_now_runs_while_the_command_the_agent_was_on_runs_on() {
    let (app, root) = app_with_a_project();
    let options = RunOptions { effort: Some("low".into()), mode: Some("bypassPermissions".into()), ..Default::default() };
    let first = dispatch(&app, "p", A_LONG_COMMAND, Choice::New, options.clone(), Vec::new()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(60);
    let on_it = |thread: &Thread| thread.items.iter().any(|item| matches!(item, Item::Tool { state: crate::model::ToolState::Running, .. }));
    while !(running("time.sleep(60)") && on_it(&current(&app, &first.thread_id))) {
        assert!(Instant::now() < deadline, "{:#?}", current(&app, &first.thread_id));
        std::thread::sleep(Duration::from_millis(200));
    }
    let pid = runner::run_pid(&app, &first.thread_id).expect("the run");
    let resume = || Choice::Resume { thread_id: first.thread_id.clone() };
    // Queued, as the box leaves it while the agent works. Then Compact now, on its row.
    crate::dispatch_as(&app, "p", "/compact", resume(), options.clone(), Vec::new(), crate::How { queue: true, ..Default::default() }).unwrap();
    let held = current(&app, &first.thread_id)
        .items
        .iter()
        .find_map(|item| match item {
            Item::User { id, text, follow_up: Some(FollowUp::Held), .. } if text == "/compact" => Some(id.clone()),
            _ => None,
        })
        .expect("queued");
    let sent = Instant::now();
    crate::dispatch_as(&app, "p", "/compact", resume(), options, Vec::new(), crate::How { cut: true, replaces: Some(held), ..Default::default() }).unwrap();
    // Compacted long before the command's minute is over, and the command runs on.
    let compacted = |thread: &Thread| thread.items.iter().any(|item| matches!(item, Item::Notice { text, .. } if text.contains("ompacted")));
    while !compacted(&current(&app, &first.thread_id)) {
        assert!(sent.elapsed() < Duration::from_secs(45), "not compacted while the command ran: {:#?}", current(&app, &first.thread_id));
        std::thread::sleep(Duration::from_millis(200));
    }
    eprintln!("compacted {:.1}s after it was asked", sent.elapsed().as_secs_f32());
    assert!(running("time.sleep(60)"), "the command runs on");
    assert_eq!(runner::run_pid(&app, &first.thread_id), Some(pid));
    let thread = current(&app, &first.thread_id);
    let at = thread.items.iter().position(|item| matches!(item, Item::User { text, follow_up: None, .. } if text == "/compact")).expect("read");
    assert!(matches!(&thread.items[at - 1], Item::Notice { text, .. } if text == runner::LEFT_RUNNING), "{thread:#?}");
    assert!(!thread.items.iter().any(|item| matches!(item, Item::Text { text, .. } if text.to_lowercase().contains("/compact"))), "read as a command, not as words: {thread:#?}");
    // The command ends, the agent is told and says what it printed, and the process goes.
    let deadline = Instant::now() + Duration::from_secs(240);
    let thread = loop {
        let thread = current(&app, &first.thread_id);
        if runner::run_pid(&app, &first.thread_id).is_none() && thread.status == Status::Idle {
            break thread;
        }
        assert!(Instant::now() < deadline, "{thread:#?}");
        std::thread::sleep(Duration::from_millis(500));
    };
    let notes: Vec<_> = thread.items.iter().filter_map(|item| match item { Item::Notice { text, .. } => Some(text.clone()), _ => None }).collect();
    eprintln!("notices: {notes:?}; context {:?}", thread.tokens.as_ref().map(|count| count.context));
    assert!(!running("time.sleep(60)"), "{thread:#?}");
    assert!(!thread.items.iter().any(|item| matches!(item, Item::User { follow_up: Some(_), .. })), "{thread:#?}");
    assert!(thread.items.iter().any(|item| matches!(item, Item::Woke { .. })), "{thread:#?}");
    assert!(thread.items.iter().any(|item| matches!(item, Item::Text { text, .. } if text.contains("rendered"))), "{thread:#?}");
    let _ = std::fs::remove_dir_all(root);
}

/// Whether a process whose command line has `words` in it runs.
fn running(words: &str) -> bool {
    let listed = crate::sys::command("/bin/ps").args(["-axww", "-o", "command="]).output();
    listed.is_ok_and(|out| String::from_utf8_lossy(&out.stdout).lines().any(|line| line.contains(words) && !line.contains("ps -axww")))
}

/// Starts a command in the background that sleeps for `secs`, and waits for the turn to be over.
fn left_in_the_background<R: Runtime>(app: &AppHandle<R>, secs: u32) -> (String, String) {
    let options = RunOptions { effort: Some("low".into()), mode: Some("bypassPermissions".into()), ..Default::default() };
    let prompt = format!(
        "Use the Bash tool with run_in_background set to true to run exactly: python3 -I -c 'import time; time.sleep({secs})' . \
         Do not wait for it or check on it. Then reply with only the word started."
    );
    let first = dispatch(app, "p", &prompt, Choice::New, options, Vec::new()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let thread = current(app, &first.thread_id);
        let task = thread.items.iter().find_map(|item| match item {
            Item::Background { task, .. } => Some(task.clone()),
            _ => None,
        });
        if let Some(task) = task.filter(|_| thread.status == Status::Idle) {
            assert!(running(&format!("time.sleep({secs})")), "{thread:#?}");
            return (first.thread_id, task);
        }
        assert!(Instant::now() < deadline, "{thread:#?}");
        std::thread::sleep(Duration::from_millis(200));
    }
}

#[test]
#[ignore = "runs the real Claude Code CLI"]
fn a_command_left_in_the_background_stops_from_its_card() {
    let (app, root) = app_with_a_project();
    let (thread_id, task) = left_in_the_background(&app, 47);
    crate::thread_do(app.clone(), thread_id.clone(), format!("background-stop:{task}"), None).unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let thread = current(&app, &thread_id);
        let stopped = thread.items.iter().any(|item| matches!(item, Item::Background { state: BackgroundState::Stopped, .. }));
        if stopped && !running("time.sleep(47)") && runner::run_pid(&app, &thread_id).is_none() {
            assert_eq!(thread.status, Status::Idle, "{thread:#?}");
            assert!(!thread.items.iter().any(|item| matches!(item, Item::Woke { .. })), "stopping it begins no turn: {thread:#?}");
            break;
        }
        assert!(Instant::now() < deadline, "{thread:#?}");
        std::thread::sleep(Duration::from_millis(200));
    }
    let _ = std::fs::remove_dir_all(root);
}

#[test]
#[ignore = "runs the real Claude Code CLI"]
fn compact_sent_while_a_command_runs_in_the_background_runs_at_once() {
    let (app, root) = app_with_a_project();
    let (thread_id, _) = left_in_the_background(&app, 53);
    let pid = runner::run_pid(&app, &thread_id).expect("the run");
    let options = RunOptions { effort: Some("low".into()), mode: Some("bypassPermissions".into()), ..Default::default() };
    let sent = Instant::now();
    reply(&app, &thread_id, "/compact", options);
    // The process that waits on the command takes it as it would between any two turns.
    loop {
        let thread = current(&app, &thread_id);
        let compacted = thread.items.iter().any(|item| matches!(item, Item::Notice { text, .. } if text.starts_with("Conversation compacted")));
        if compacted && thread.status == Status::Idle {
            break;
        }
        assert!(sent.elapsed() < Duration::from_secs(45), "not compacted while the command ran: {thread:#?}");
        std::thread::sleep(Duration::from_millis(200));
    }
    eprintln!("compacted {:.1}s after it was sent", sent.elapsed().as_secs_f32());
    assert_eq!(runner::run_pid(&app, &thread_id), Some(pid), "the same process");
    assert!(running("time.sleep(53)"));
    let thread = current(&app, &thread_id);
    assert!(thread.items.iter().any(|item| matches!(item, Item::Background { state: BackgroundState::Running, .. })), "{thread:#?}");
    assert!(!thread.items.iter().any(|item| matches!(item, Item::User { follow_up: Some(_), .. })), "nothing waits: {thread:#?}");
    // How full it is now is counted while that process stays, and the notice says it in that measure.
    let deadline = Instant::now() + Duration::from_secs(15);
    let thread = loop {
        let thread = current(&app, &thread_id);
        let note = thread.items.iter().find_map(|item| match item {
            Item::Notice { text, .. } if text.starts_with("Conversation compacted") => Some(text.clone()),
            _ => None,
        });
        if note.is_some_and(|note| note.contains("tokens now")) {
            break thread;
        }
        assert!(Instant::now() < deadline, "never counted: {:?} {thread:#?}", thread.tokens);
        std::thread::sleep(Duration::from_millis(200));
    };
    assert!(thread.tokens.as_ref().is_some_and(|count| count.context > 0), "{:?}", thread.tokens);
    assert_eq!(runner::run_pid(&app, &thread_id), Some(pid), "counted while it stays");
    runner::stop(&app, &thread_id);
    let deadline = Instant::now() + Duration::from_secs(10);
    while running("time.sleep(53)") || runner::run_pid(&app, &thread_id).is_some() {
        assert!(Instant::now() < deadline, "{:#?}", current(&app, &thread_id));
        std::thread::sleep(Duration::from_millis(200));
    }
    let _ = std::fs::remove_dir_all(root);
}

#[test]
#[ignore = "runs the real Claude Code CLI"]
fn stopping_a_thread_ends_the_command_it_left_running() {
    let (app, root) = app_with_a_project();
    let (thread_id, _) = left_in_the_background(&app, 49);
    runner::stop(&app, &thread_id);
    let deadline = Instant::now() + Duration::from_secs(10);
    while running("time.sleep(49)") || runner::run_pid(&app, &thread_id).is_some() {
        assert!(Instant::now() < deadline, "the command still runs: {:#?}", current(&app, &thread_id));
        std::thread::sleep(Duration::from_millis(200));
    }
    let thread = current(&app, &thread_id);
    assert!(thread.items.iter().any(|item| matches!(item, Item::Background { state: BackgroundState::Stopped, .. })), "{thread:#?}");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
#[ignore = "runs the real Claude Code CLI"]
fn a_queued_message_waits_for_the_turn_to_end() {
    let (app, root) = app_with_a_project();
    let options = RunOptions {
        effort: Some("low".into()),
        mode: Some("bypassPermissions".into()),
        ..Default::default()
    };
    let first = dispatch(
        &app,
        "p",
        "Use the Bash tool to run exactly this command: sleep 5\nThen reply with the single word DONE.",
        Choice::New,
        options.clone(),
        Vec::new(),
    )
    .unwrap();
    let deadline = Instant::now() + Duration::from_secs(90);
    while !current(&app, &first.thread_id).items.iter().any(|item| matches!(item, Item::Tool { .. })) {
        assert!(Instant::now() < deadline, "the agent never started its command");
        std::thread::sleep(Duration::from_millis(100));
    }
    // Queued while the agent is on its command, the message is not read when the command
    // is over, as one sent now would be. It starts a turn of its own after the reply.
    let to = Choice::Resume { thread_id: first.thread_id.clone() };
    let how = crate::How { queue: true, ..Default::default() };
    crate::dispatch_as(&app, "p", FOLLOW_UP, to, options, Vec::new(), how).unwrap();
    let waiting = current(&app, &first.thread_id);
    assert!(
        waiting.items.iter().any(|item| matches!(item, Item::User { follow_up: Some(FollowUp::Held), .. })),
        "it waits in the thread: {waiting:#?}"
    );

    let thread = settled(&app, &first.thread_id);
    answered_after_reading(&thread, "42");
    let asked_at = thread.items.iter().position(|item| matches!(item, Item::User { text, .. } if text == FOLLOW_UP)).unwrap();
    let before = &thread.items[..asked_at];
    assert!(matches!(before.last(), Some(Item::Text { .. })), "the first turn ended on its reply before the message was read: {thread:#?}");
    assert!(
        !before.iter().any(|item| matches!(item, Item::Text { text, .. } if text.contains("42"))),
        "the first turn knew nothing of the message: {thread:#?}"
    );
    let _ = std::fs::remove_dir_all(root);
}

#[test]
#[ignore = "runs the real Claude Code CLI"]
fn a_follow_up_that_missed_the_run_starts_the_next_turn() {
    let (app, root) = app_with_a_project();
    let options = RunOptions { effort: Some("low".into()), ..Default::default() };
    let first =
        dispatch(&app, "p", "Reply with exactly this word and nothing else: pineapple", Choice::New, options, Vec::new()).unwrap();
    // As if it was sent after the agent's reply, when the run could no longer take it.
    crate::update_thread(&app, &first.thread_id, true, |thread| {
        thread.items.push(Item::User {
            id: new_id(),
            at: now_ms(),
            text: FOLLOW_UP.into(),
            attachments: Vec::new(),
            follow_up: Some(FollowUp::Queued),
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
    });

    let thread = settled(&app, &first.thread_id);
    answered_after_reading(&thread, "42");
    assert!(last_reply(&thread).contains("42"), "{thread:#?}");
    assert!(
        thread.items.iter().any(|item| matches!(item, Item::Text { text, .. } if text.to_lowercase().contains("pineapple"))),
        "{thread:#?}"
    );
    let _ = std::fs::remove_dir_all(root);
}

/// Claude Code's own record of a session, read from where it keeps them.
fn record_of(session: &str) -> Option<String> {
    let projects = std::path::PathBuf::from(crate::sys::home_var()?).join(".claude/projects");
    std::fs::read_dir(projects).ok()?.flatten().find_map(|folder| std::fs::read_to_string(folder.path().join(format!("{session}.jsonl"))).ok())
}

#[test]
#[ignore = "runs the real Claude Code CLI"]
fn status_and_usage_come_without_a_message_and_a_new_title_reaches_claude_code() {
    use crate::model::ToolState;
    use crate::report::{report, Report};
    let (app, root) = app_with_a_project();
    let options = || RunOptions { effort: Some("low".into()), mode: Some("bypassPermissions".into()), ..Default::default() };
    let rows = |said: &Report, title: &str| -> Vec<(String, String)> {
        said.sections.iter().filter(|section| section.title == title).flat_map(|section| section.rows.iter().map(|row| (row.label.clone().unwrap_or_default(), row.value.clone()))).collect()
    };
    let titles = |said: &Report| -> Vec<String> { said.sections.iter().map(|section| section.title.clone()).collect() };

    // At a project's home there is no thread: the agent says who is signed in, how full an empty context is, and the plan.
    let home = report(app.clone(), "status".into(), "p".into(), Some("claude".into()), None, None).unwrap();
    assert!(rows(&home, "Claude Code").iter().any(|(label, _)| label == "Version"), "{:?}", titles(&home));
    assert!(rows(&home, "Context").first().is_some_and(|(label, value)| label == "In use" && value.contains(" of ")), "{:?}", titles(&home));
    let plan = report(app.clone(), "usage".into(), "p".into(), Some("claude".into()), None, None).unwrap();
    assert_eq!(titles(&plan), ["Plan limits"]);
    assert!(report(app.clone(), "nonsense".into(), "p".into(), None, None, None).is_err());

    let id = dispatch(&app, "p", "Reply with the single word: hello", Choice::New, options(), Vec::new()).unwrap().thread_id;
    let first = settled(&app, &id);
    assert_eq!(first.status, Status::Idle, "{first:#?}");
    let session = first.session_id.clone().expect("the thread has a session");

    // An idle thread is asked in a process of its own: its session, what fills its context, what it has used.
    let ask = |kind: &str| report(app.clone(), kind.into(), "p".into(), None, Some(id.clone()), None);
    let status = ask("status").unwrap();
    assert!(rows(&status, "Claude Code").contains(&("Session ID".to_string(), session.clone())), "{:?}", rows(&status, "Claude Code").iter().map(|(label, _)| label).collect::<Vec<_>>());
    let context = status.sections.iter().find(|section| section.title == "Context").expect("how full the context is");
    assert!(context.rows[0].percent.is_some() && context.rows.iter().any(|row| row.label.as_deref() == Some("Messages")), "{context:#?}");
    let usage = ask("usage").unwrap();
    assert_eq!(titles(&usage), ["This thread", "Plan limits"]);
    assert!(rows(&usage, "This thread").iter().any(|(label, value)| label == "Tokens" && value.contains("read")), "{:#?}", rows(&usage, "This thread"));
    println!("this thread: {:?}", rows(&usage, "This thread"));
    println!("plan limits: {:?}", rows(&usage, "Plan limits").iter().map(|(label, _)| label).collect::<Vec<_>>());
    let after = current(&app, &id);
    assert_eq!((after.items.len(), after.status), (first.items.len(), Status::Idle), "nothing joined the thread");

    // A new title is Ruddy's at once, and Claude Code's own record of the session takes it too.
    crate::rename_thread(app.clone(), id.clone(), "Ruddy e2e: a renamed thread".into()).unwrap();
    assert_eq!(current(&app, &id).title, "Ruddy e2e: a renamed thread");
    let record = record_of(&session).expect("Claude Code's record of the session");
    assert!(record.contains("custom-title") && record.contains("Ruddy e2e: a renamed thread"), "the record has the title");

    // Asked while the agent is on a step, it answers and the step goes on.
    reply(&app, &id, "Run this exact command with Bash, then reply with just what it printed: sleep 12; echo pelican", options());
    let deadline = Instant::now() + Duration::from_secs(60);
    while !current(&app, &id).items.iter().any(|item| matches!(item, Item::Tool { state: ToolState::Running, .. })) {
        assert!(Instant::now() < deadline, "the command never started: {:#?}", current(&app, &id));
        std::thread::sleep(Duration::from_millis(100));
    }
    let busy = ask("status").unwrap();
    let used = ask("usage").unwrap();
    crate::rename_thread(app.clone(), id.clone(), "Ruddy e2e: renamed at work".into()).unwrap();
    assert_eq!(current(&app, &id).status, Status::Working, "the answers came while the command was still running");
    assert!(rows(&busy, "Claude Code").contains(&("Session ID".to_string(), session.clone())) && titles(&busy).contains(&"Context".to_string()), "{:?}", titles(&busy));
    assert_eq!(titles(&used), ["This thread", "Plan limits"]);
    let done = settled(&app, &id);
    assert_eq!(done.status, Status::Idle, "{done:#?}");
    assert!(last_reply(&done).contains("pelican"), "{done:#?}");
    // The thread is still the one session: asking about it did not start another, or leave anything in it.
    assert_eq!(done.session_id.as_deref(), Some(session.as_str()));
    assert!(record_of(&session).is_some_and(|record| record.contains("Ruddy e2e: renamed at work")));
    let _ = std::fs::remove_dir_all(root);
}

#[test]
#[ignore = "runs the real Claude Code CLI; no model call (/autocompact is Claude Code's own), settings in a throwaway folder"]
fn the_window_claude_code_compacts_in_is_asked_at_each_turns_end() {
    let (app, root) = app_with_a_project();
    // /autocompact saves to Claude Code's own settings: here a throwaway folder, not the user's.
    let config = root.join("claude-config");
    std::fs::create_dir_all(&config).unwrap();
    unsafe { std::env::set_var("CLAUDE_CONFIG_DIR", &config) };
    let options = || RunOptions { model: Some("haiku".into()), ..Default::default() };
    let say = |to: Choice, text: &str| dispatch(&app, "p", text, to, options(), Vec::new()).unwrap().thread_id;
    let window = |thread: &Thread| thread.tokens.as_ref().map(|count| (count.window, count.compacts_at));

    let id = say(Choice::New, "/autocompact 400k");
    let thread = settled(&app, &id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert!(last_reply(&thread).contains("set to 400k tokens"), "{thread:#?}");
    // The answer comes as the process goes: wait for it.
    let deadline = Instant::now() + Duration::from_secs(20);
    while window(&current(&app, &id)) != Some((Some(400_000), Some(367_000))) {
        assert!(Instant::now() < deadline, "{:#?}", current(&app, &id));
        std::thread::sleep(Duration::from_millis(100));
    }
    let saved = std::fs::read_to_string(config.join("settings.json")).unwrap();
    assert!(saved.contains("\"autoCompactWindow\": 400000"), "{saved}");

    say(Choice::Resume { thread_id: id.clone() }, "/autocompact auto");
    settled(&app, &id);
    let deadline = Instant::now() + Duration::from_secs(20);
    while window(&current(&app, &id)) != Some((Some(1_000_000), Some(967_000))) {
        assert!(Instant::now() < deadline, "{:#?}", current(&app, &id));
        std::thread::sleep(Duration::from_millis(100));
    }
    let thread = current(&app, &id);
    assert!(!thread.items.iter().any(|item| matches!(item, Item::Notice { .. })), "set by the user, so nothing is said: {thread:#?}");
    unsafe { std::env::remove_var("CLAUDE_CONFIG_DIR") };
    let _ = std::fs::remove_dir_all(root);
}

#[test]
#[ignore = "runs the real Claude Code CLI; no model call (/autocompact is Claude Code's own), settings in a throwaway folder"]
fn a_command_in_a_thread_ruddy_leads_reaches_claude_code_as_typed() {
    let (app, root) = app_with_a_project();
    let config = root.join("claude-config");
    std::fs::create_dir_all(&config).unwrap();
    unsafe { std::env::set_var("CLAUDE_CONFIG_DIR", &config) };
    let options = RunOptions { model: Some("haiku".into()), ruddy: true, ..Default::default() };

    // With the team's words before it, Claude Code would take it for words to the model.
    let id = dispatch(&app, "p", "/autocompact 400k", Choice::New, options, Vec::new()).unwrap().thread_id;
    let thread = settled(&app, &id);
    assert!(thread.team.is_some(), "Ruddy leads it: {thread:#?}");
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert!(last_reply(&thread).contains("set to 400k tokens"), "{thread:#?}");
    let saved = std::fs::read_to_string(config.join("settings.json")).unwrap();
    assert!(saved.contains("\"autoCompactWindow\": 400000"), "{saved}");
    unsafe { std::env::remove_var("CLAUDE_CONFIG_DIR") };
    let _ = std::fs::remove_dir_all(root);
}

#[test]
#[ignore = "runs the real Claude Code CLI"]
fn a_side_chat_follow_up_knows_the_answers_before_it() {
    let (app, root) = app_with_a_project();
    let options = RunOptions { effort: Some("low".into()), mode: Some("bypassPermissions".into()), ..Default::default() };
    let id = dispatch(&app, "p", "Reply with just OK.", Choice::New, options, Vec::new()).unwrap().thread_id;
    assert_eq!(settled(&app, &id).status, Status::Idle);
    let before = current(&app, &id).items.len();

    // What the first answer said is only in the side chat, so the follow-up can know it only from there.
    let asked = crate::side::side_ask(app.clone(), id.clone(), "Name one fruit other than apple. Reply with just its name.".into()).unwrap();
    assert!(asked.exchanges[0].answer.is_none(), "answered later, not at once");
    let first = crate::side::settled_side(&app, &id, 1);
    let fruit = first.exchanges[0].answer.clone().unwrap_or_else(|| panic!("{first:?}")).trim().trim_end_matches('.').to_lowercase();
    crate::side::side_ask(app.clone(), id.clone(), "Which fruit did you just name? Reply with just the word.".into()).unwrap();
    let second = crate::side::settled_side(&app, &id, 2);
    let again = second.exchanges[1].answer.clone().unwrap_or_else(|| panic!("{second:?}")).to_lowercase();
    assert!(again.contains(&fruit), "{fruit} then {again}");
    assert_eq!(current(&app, &id).items.len(), before, "nothing joined the thread");

    // Asked while the agent is on a step, the running process is given the earlier exchanges too.
    let options = RunOptions { effort: Some("low".into()), mode: Some("bypassPermissions".into()), ..Default::default() };
    reply(&app, &id, "Run this exact command with Bash, then reply with just what it printed: sleep 15; echo pelican", options);
    let deadline = Instant::now() + Duration::from_secs(60);
    while !current(&app, &id).items.iter().any(|item| matches!(item, Item::Tool { state: crate::model::ToolState::Running, .. })) {
        assert!(Instant::now() < deadline, "the command never started: {:#?}", current(&app, &id));
        std::thread::sleep(Duration::from_millis(100));
    }
    crate::side::side_ask(app.clone(), id.clone(), "Which fruit did you name on the side, first of all? Reply with just the word.".into()).unwrap();
    let third = crate::side::settled_side(&app, &id, 3);
    let busy = third.exchanges[2].answer.clone().unwrap_or_else(|| panic!("{third:?}")).to_lowercase();
    assert!(busy.contains(&fruit), "{fruit} then, mid-step, {busy}");
    assert_eq!(current(&app, &id).status, Status::Working, "answered while the command still ran");
    let done = settled(&app, &id);
    assert!(last_reply(&done).contains("pelican"), "{done:#?}");
    assert!(!format!("{:?}", done.items).contains("first of all"), "the question stayed out of the thread");

    // Kept on disk, beside the attachments.
    let kept = std::fs::read_to_string(root.join("side.json")).unwrap();
    assert!(kept.contains("Which fruit did you just name?"));
    crate::side::side_clear(app.clone(), id.clone());
    assert!(crate::side::side_chats(app.clone()).is_empty());
    let _ = std::fs::remove_dir_all(root);
}

/// Asked to use "my browser", the agent works in the user's own Chrome, not in the hidden
/// browser it also has, and each step there says so. It opens a page and tabs in the user's
/// Chrome, so it runs only when asked:
///
///     RUDDY_CHROME_TEST=1 RUDDY_MODEL=haiku cargo test -- --ignored claude_code_uses_the_users_own_chrome
///
/// Needs Node 20 or later and Chrome, Claude Code signed in to claude.ai, and the Claude extension in Chrome.
#[test]
#[ignore = "runs the real Claude Code CLI in the user's own Chrome"]
fn claude_code_uses_the_users_own_chrome_when_asked_for_it() {
    if !crate::chrome::tests_allowed() {
        return;
    }
    let (app, root) = app_with_a_project();
    let state = app.state::<AppState>();
    let dir = root.join("browser");
    state.browser.settle(&dir, browser::prepare(&dir));
    assert!(state.browser.status().ready, "{:?}", state.browser.status());
    let options = RunOptions { effort: Some("low".into()), mode: Some("default".into()), ..Default::default() };
    let sent = dispatch(&app, "p", "Use my browser to open https://example.com and tell me the page's title.", Choice::New, options, Vec::new())
        .unwrap();

    // Steps in the user's Chrome are allowed once each; anything else is refused.
    let mut asked = Vec::new();
    let mut thread = settled(&app, &sent.thread_id);
    while thread.status == Status::Waiting {
        let (id, title, tool) = thread
            .items
            .iter()
            .find_map(|item| match item {
                Item::Approval { id, title, tool, state: ApprovalState::Pending, .. } => Some((id.clone(), title.clone(), tool.clone())),
                _ => None,
            })
            .expect("a waiting thread has a pending approval");
        let chromes = tool.starts_with("mcp__claude-in-chrome__");
        asked.push((tool, title));
        runner::answer(&app, &sent.thread_id, &id, if chromes { runner::Answer::Once } else { runner::Answer::Deny }).unwrap();
        thread = settled(&app, &sent.thread_id);
    }
    println!("asked: {asked:#?}");
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert!(asked.iter().all(|(tool, title)| !tool.starts_with("mcp__claude-in-chrome__") || title.ends_with("in your Chrome")), "{asked:#?}");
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
    let _ = std::fs::remove_dir_all(root);
}

/// With `--include-partial-messages`, a reply shows as Claude Code writes it, and its whole
/// message takes the same item's place: it is never shown twice.
#[test]
#[ignore = "runs the real Claude Code CLI"]
fn a_reply_shows_as_it_is_written_and_once() {
    let (app, _root) = app_with_a_project();
    let options = RunOptions { model: None, effort: Some("low".into()), mode: Some("default".into()), speed: None, agent: None, ruddy: false };
    let ask = "Write four plain sentences about rivers, about 80 words in all. No headings, no lists, no tools.";
    let sent = dispatch(&app, "p", ask, Choice::New, options, Vec::new()).unwrap();
    // How long the reply's words were, each time the thread was looked at while the agent wrote.
    let mut seen: Vec<usize> = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(180);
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
    let texts: Vec<&str> = thread.items.iter().filter_map(|item| if let Item::Text { text, .. } = item { Some(text.as_str()) } else { None }).collect();
    assert_eq!(texts.len(), 1, "{texts:#?}");
    assert!(texts[0].to_lowercase().contains("river"), "{texts:#?}");
    assert!(seen.len() >= 3 && seen[0] < texts[0].len(), "the words came a few at a time: {seen:?}");
}
