//! End-to-end checks against the real DeepSeek Harness, on the account it is signed in to:
//! what it offers, a turn, a thread carried on, and a step outside the project that asks.
//! They only run when asked. The first spends nothing; the second runs four short turns,
//! which spend a little of your DeepSeek allowance:
//!
//!     cargo test -- --ignored dsh_account
//!
//! The harness has no way to archive or remove a session from outside, so the second leaves
//! its two sessions in the harness's own list, under a folder named `.ruddy-dsh-e2e-…`.
//! Everything else about the harness is checked without an account (`dsh/tests.rs`).

use crate::sys::RealPath;
use crate::e2e::{current, last_reply, settled, RED_PNG};
use crate::model::{
    now_ms, new_id, ApprovalState, Attachment, AttachmentKind, Item, Project, RunOptions, Status, Thread,
};
use crate::runner::Answer;
use crate::store::Store;
use crate::{dispatch, dsh, runner, AppState, Choice};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::test::MockRuntime;
use tauri::{AppHandle, Manager};

/// Ruddy's own folder for the harness, as the app has it, so a test asks about the same
/// session the app does and leaves no second one behind.
fn as_the_app_does() {
    let home = PathBuf::from(crate::sys::home_var().expect("tests run with a home folder"));
    dsh::settle(&home.join("Library/Application Support/dev.ruddy.desktop/dsh"));
}

/// What the picker under the composer would send: the first model the harness offers, thinking as little as it can.
fn on_the_harness() -> RunOptions {
    let offered = dsh::options().expect("the harness lists its models");
    let model = offered.models.first().expect("it offers a model");
    RunOptions {
        agent: Some(dsh::ID.into()),
        model: std::env::var("RUDDY_DSH_MODEL").ok().filter(|model| !model.is_empty()).or(model.value.clone()),
        effort: model.efforts.first().cloned(),
        ..Default::default()
    }
}

/// Removes a test's folder when the test is over, however it ended.
struct Tidy(PathBuf);

impl Drop for Tidy {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// An app with one project, "p", under the home folder and not among the temporary ones:
/// the harness lets every mode write to those.
fn app_with_a_project_at_home() -> (AppHandle<MockRuntime>, PathBuf, PathBuf, Tidy) {
    let home = PathBuf::from(crate::sys::home_var().expect("tests run with a home folder"));
    let root = home.join(format!(".ruddy-dsh-e2e-{}", new_id()));
    std::fs::create_dir_all(&root).unwrap();
    let root = root.real_path().unwrap();
    let tidy = Tidy(root.clone());
    let (project, outside) = (root.join("project"), root.join("outside"));
    std::fs::create_dir_all(&project).unwrap();
    std::fs::create_dir_all(&outside).unwrap();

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

/// Waits for the thread's process to have gone.
fn gone(thread_id: &str) {
    let deadline = Instant::now() + Duration::from_secs(15);
    while dsh::has_run(thread_id) {
        assert!(Instant::now() < deadline, "the run of {thread_id} never ended");
        std::thread::sleep(Duration::from_millis(50));
    }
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

/// Reads what this machine's harness reports. Starts no turn, so it spends nothing.
#[test]
#[ignore = "asks the real DeepSeek Harness what it offers"]
fn dsh_account_is_seen_and_its_models_are_listed() {
    as_the_app_does();
    let status = dsh::status();
    // Who is signed in stays out of the test's output: the harness does not say, and Ruddy does not look.
    println!(
        "{}: installed {}, signed in {:?}, version {:?}, path {:?}, plan {:?}, key from {:?}",
        status.name, status.installed, status.signed_in, status.version, status.path, status.plan, status.key_source
    );
    assert!(status.installed && status.supported);
    assert!(status.version.is_some() && status.path.is_some());
    assert_eq!(status.app.as_deref(), Some("DeepSeek Harness"));
    assert_eq!(status.signed_in, Some(true), "this test wants the harness signed in");

    let asked = Instant::now();
    let offered = dsh::options().unwrap();
    println!("listed in {:?}", asked.elapsed());
    for model in &offered.models {
        println!("  {:?} “{}” levels {:?} · {}", model.value, model.name, model.efforts, model.description);
    }
    assert!(!offered.models.is_empty());
    assert!(offered.models.iter().all(|model| model.value.as_deref().is_some_and(runner::is_model_name)), "{offered:#?}");
    assert_eq!(offered.modes.len(), 3);
    // Asked again at once, the answer is the one it already has.
    let again = Instant::now();
    assert_eq!(dsh::options().unwrap(), offered);
    assert!(again.elapsed() < Duration::from_millis(100), "{:?}", again.elapsed());
}

#[test]
#[ignore = "runs the real DeepSeek Harness on your account"]
fn dsh_account_runs_a_turn_carries_it_on_and_asks_before_leaving_the_project() {
    as_the_app_does();
    let options = on_the_harness();
    let (app, _project, outside, _tidy) = app_with_a_project_at_home();

    // 1. The first prompt starts a thread on the harness, and the agent's reply lands in it.
    let asked = Instant::now();
    let first =
        dispatch(&app, "p", "Reply with exactly this word and nothing else: pineapple", Choice::New, options.clone(), Vec::new()).unwrap();
    let thread = settled(&app, &first.thread_id);
    println!("first turn on {:?} at {:?}: {:?}", options.model, options.effort, asked.elapsed());
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert_eq!(thread.agent, dsh::ID);
    assert_eq!(thread.model, options.model, "the model the harness ran on was recorded");
    assert!(thread.session_id.is_some(), "the harness's id of the session was recorded");
    assert!(last_reply(&thread).contains("pineapple"), "{thread:#?}");
    gone(&first.thread_id);

    // 2. A reply in the thread carries it on, in a new process, and the agent remembers.
    let resume = Choice::Resume { thread_id: first.thread_id.clone() };
    let second =
        dispatch(&app, "p", "Which fruit did you just name? Answer with one word.", resume, options.clone(), Vec::new()).unwrap();
    assert_eq!(second.thread_id, first.thread_id);
    let thread = settled(&app, &second.thread_id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert!(last_reply(&thread).contains("pineapple"), "{thread:#?}");
    gone(&second.thread_id);

    // 3. A picture sent along is looked at.
    let picture = Attachment {
        kind: AttachmentKind::Image,
        name: "square.png".into(),
        media_type: "image/png".into(),
        data: RED_PNG.into(),
        detail: String::new(),
        thumb: None,
    };
    let resume = Choice::Resume { thread_id: first.thread_id.clone() };
    dispatch(&app, "p", "What colour is this square? Answer with one word.", resume, options.clone(), vec![picture]).unwrap();
    let thread = settled(&app, &first.thread_id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert!(last_reply(&thread).contains("red"), "{thread:#?}");
    println!("steps with a picture: {:#?}", steps(&thread));
    gone(&first.thread_id);

    // 4. A file outside the project: the harness refuses, the agent asks for that one step, and
    //    the thread waits. Allowed, the file is written.
    let wanted = outside.join("hello.txt");
    let prompt = format!("Create the file {} containing the single word hi. Do not use any other location.", wanted.display());
    let third = dispatch(&app, "p", &prompt, Choice::New, options, Vec::new()).unwrap();
    let mut asked = Vec::new();
    let mut thread = settled(&app, &third.thread_id);
    while thread.status == Status::Waiting {
        let (id, title, detail) = thread
            .items
            .iter()
            .find_map(|item| match item {
                Item::Approval { id, title, detail, can_always, state: ApprovalState::Pending, .. } => {
                    assert!(!can_always, "the harness has no always");
                    Some((id.clone(), title.clone(), detail.clone()))
                }
                _ => None,
            })
            .expect("a thread that waits has an approval");
        assert!(!wanted.exists(), "nothing is written before the answer");
        runner::answer(&app, &third.thread_id, &id, Answer::Once).unwrap();
        asked.push((title, detail));
        assert!(asked.len() < 6, "the agent keeps asking: {asked:#?}");
        std::thread::sleep(Duration::from_millis(100));
        thread = settled(&app, &third.thread_id);
    }
    println!("asked: {asked:#?}\nsteps: {:#?}", steps(&thread));
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert!(
        // The agent may write the file, or run a command that does: either way it names the file.
        asked.iter().any(|(title, detail)| title.starts_with("DeepSeek Harness wants to ") && detail.contains(&wanted.to_string_lossy().into_owned())),
        "{asked:#?}"
    );
    assert_eq!(std::fs::read_to_string(&wanted).unwrap().trim(), "hi");
    gone(&third.thread_id);

    let left: Vec<Option<String>> =
        [&first.thread_id, &third.thread_id].iter().map(|id| current(&app, id).session_id).collect();
    println!("sessions left in the harness's own list: {left:?}");
}

/// Asks on the side, in a copy of the conversation that goes once it has answered: while the
/// thread is idle, and while its turn runs a command. Spends a little of your DeepSeek allowance:
///
///     cargo test -- --ignored dsh_account_answers_on_the_side
#[test]
#[ignore = "runs the real DeepSeek Harness: two short turns and two questions on the side"]
fn dsh_account_answers_on_the_side_in_a_copy_it_then_takes_away() {
    as_the_app_does();
    let options = on_the_harness();
    let (app, _project, _outside, _tidy) = app_with_a_project_at_home();
    let first = dispatch(&app, "p", "Reply with exactly this word and nothing else: pineapple", Choice::New, options.clone(), Vec::new()).unwrap();
    let thread = settled(&app, &first.thread_id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    gone(&first.thread_id);
    let session = thread.session_id.clone().unwrap();
    // The sessions the harness keeps for the project: the copy is made among them.
    let home = std::env::var_os("DSH_HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap()).join(".dsh"));
    let folder = std::fs::read_dir(home.join("sessions")).unwrap().flatten().map(|project| project.path()).find(|project| project.join(&session).is_dir()).unwrap();
    let sessions = || std::fs::read_dir(&folder).unwrap().count();
    let before = sessions();

    let asked = Instant::now();
    let answer = crate::side::side_question(app.clone(), first.thread_id.clone(), "Which fruit did you name? Answer with one word.".into());
    println!("asked on the side while idle, in {:?}: {answer:?}", asked.elapsed());
    assert!(answer.as_deref().unwrap_or_default().to_lowercase().contains("pineapple"), "{answer:?}");
    assert_eq!(sessions(), before, "the copy was taken away");

    let resume = Choice::Resume { thread_id: first.thread_id.clone() };
    dispatch(&app, "p", "Run exactly this shell command in the project folder: sleep 20  Then reply: slept", resume, options, Vec::new()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(90);
    loop {
        let thread = current(&app, &first.thread_id);
        let running = thread.items.iter().any(|item| matches!(item, Item::Tool { summary, state: crate::model::ToolState::Running, .. } if summary.contains("sleep")));
        if running {
            break;
        }
        assert!(thread.status == Status::Working && Instant::now() < deadline, "the command never ran: {thread:#?}");
        std::thread::sleep(Duration::from_millis(200));
    }
    let asked = Instant::now();
    let answer = crate::side::side_question(app.clone(), first.thread_id.clone(), "Which fruit did you name first? Answer with one word.".into());
    println!("asked on the side mid-turn, in {:?}: {answer:?}", asked.elapsed());
    assert!(answer.as_deref().unwrap_or_default().to_lowercase().contains("pineapple"), "{answer:?}");
    let thread = settled(&app, &first.thread_id);
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert!(last_reply(&thread).contains("slept"), "{thread:#?}");
    assert_eq!(thread.session_id.as_deref(), Some(session.as_str()));
    gone(&first.thread_id);
    assert_eq!(sessions(), before);
}
