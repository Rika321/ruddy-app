use super::*;
use crate::browser::SETTINGS;
use crate::browser::{prepare, stand_in};
use std::process::{Child, Command, Stdio};

const NOW: u64 = 100_000_000;

fn used(ago: u64) -> Told {
    Told { pid: 10, open: true, used: NOW - ago * 1000, ..Told::default() }
}

fn owner(live: bool) -> Owner {
    Owner { name: "a thread".into(), agent: "claude".into(), live, waits: false, active: 0 }
}

#[test]
fn one_that_is_not_used_is_closed_after_the_time_set() {
    let live = owner(true);
    assert_eq!(due(&used(299), Some(&live), 300, NOW), None);
    assert_eq!(due(&used(300), Some(&live), 300, NOW), Some(Why::Idle));
    assert_eq!(due(&used(60), Some(&live), 60, NOW), Some(Why::Idle));
    assert_eq!(due(&used(899), Some(&live), 900, NOW), None);
    // A filled-in form keeps it for an hour, and no longer.
    assert_eq!(due(&used(3599), Some(&live), 300, NOW), Some(Why::Idle));
    assert_eq!(due(&used(3600), Some(&live), 300, NOW), Some(Why::Hour));
    assert_eq!(due(&used(3600), Some(&live), 3600, NOW), Some(Why::Hour));
}

#[test]
fn one_that_is_used_or_waited_for_is_left_alone() {
    let step = Told { busy: true, ..used(9000) };
    assert_eq!(due(&step, Some(&owner(true)), 60, NOW), None);
    assert_eq!(due(&step, None, 60, NOW), None);
    let asks = Owner { waits: true, ..owner(true) };
    assert_eq!(due(&used(9000), Some(&asks), 60, NOW), None);
    assert_eq!(due(&Told { closing: true, ..used(9000) }, Some(&owner(true)), 60, NOW), None);
}

#[test]
fn one_whose_turn_is_over_is_closed_at_once() {
    assert_eq!(due(&used(9), Some(&owner(false)), 3600, NOW), None);
    assert_eq!(due(&used(10), Some(&owner(false)), 3600, NOW), Some(Why::Over));
    // The turn itself went on after its last step in the browser.
    let just_over = Owner { active: NOW - 4000, ..owner(false) };
    assert_eq!(due(&used(100), Some(&just_over), 3600, NOW), None);
    // Its thread was deleted.
    assert_eq!(due(&used(10), None, 3600, NOW), Some(Why::Over));
}

#[test]
fn with_never_none_is_closed() {
    let year = 31_536_000;
    let one = used(0);
    for ago in [0, 10, 3600, 43_200, year] {
        let now = NOW + ago * 1000;
        // In a turn, after it, and with the thread deleted.
        assert_eq!(due(&one, Some(&owner(true)), NEVER, now), None, "live, {ago} s");
        assert_eq!(due(&one, Some(&owner(false)), NEVER, now), None, "idle, {ago} s");
        assert_eq!(due(&one, None, NEVER, now), None, "deleted, {ago} s");
    }
}

#[test]
fn each_time_offered_is_waited_out() {
    let live = owner(true);
    for after in TIMES.into_iter().filter(|after| *after != NEVER) {
        assert_eq!(due(&used(after - 1), Some(&live), after, NOW), None, "{after}");
        assert_eq!(due(&used(after), Some(&live), after, NOW), Some(Why::Hour), "{after}");
    }
}

#[test]
fn what_one_is_doing() {
    let live = owner(true);
    let asks = Owner { waits: true, ..owner(true) };
    assert_eq!(doing(&Told { busy: true, ..used(0) }, Some(&asks), NOW), Doing::Step);
    assert_eq!(doing(&used(0), Some(&asks), NOW), Doing::Waiting);
    assert_eq!(doing(&used(59), Some(&live), NOW), Doing::Used);
    assert_eq!(doing(&used(60), Some(&live), NOW), Doing::Unused);
    assert_eq!(doing(&used(1), Some(&owner(false)), NOW), Doing::Unused);
}

#[test]
fn a_thread_says_whether_its_browser_is_wanted() {
    let mut thread: Thread = serde_json::from_value(json!({
        "id": "t", "projectId": "p", "title": "Check the header", "agent": "codex", "sessionId": null, "parentId": null,
        "createdAt": 0, "lastActiveAt": 7, "status": "idle", "items": [],
    }))
    .unwrap();
    let of = Owner::of(&thread);
    assert_eq!((of.name.as_str(), of.agent.as_str(), of.live, of.waits, of.active), ("Check the header", "codex", false, false, 7));
    thread.status = Status::Working;
    assert!(Owner::of(&thread).live);

    // A command left in the background does not use the browser; a helper may.
    thread.status = Status::Idle;
    let left = |command: Option<&str>| -> Item {
        serde_json::from_value(json!({ "kind": "background", "id": "b", "at": 0, "task": "1", "what": "w", "command": command, "since": 0, "state": "running" })).unwrap()
    };
    thread.items = vec![left(Some("npm run dev"))];
    assert!(!Owner::of(&thread).live);
    thread.items = vec![left(None)];
    assert!(Owner::of(&thread).live);

    let asks = |tool: &str| -> Item {
        serde_json::from_value(json!({ "kind": "approval", "id": "a", "at": 0, "tool": tool, "title": "", "detail": "", "canAlways": false, "state": "pending" })).unwrap()
    };
    thread.status = Status::Waiting;
    thread.items = vec![asks("Bash")];
    assert!(!Owner::of(&thread).waits);
    thread.items = vec![asks("mcp__ruddy-browser__browser_click")];
    assert!(Owner::of(&thread).waits);
}

#[test]
fn the_time_is_kept_and_only_one_that_is_offered() {
    let dir = std::env::temp_dir().join(format!("ruddy-browsers-{}", crate::model::new_id()));
    let browser = Browser::default();
    // Before the folder is known: nothing can be kept, and it does not say Never.
    assert!(browser.close_after(3600).is_err());
    assert_eq!(browser.list().close_after, 14_400);
    assert_eq!(browser.look(|_| HashMap::new(), NOW).close_after, 14_400);
    fs::create_dir_all(&dir).unwrap();
    browser.settle(&dir, Ok(stand_in()));
    assert_eq!(browser.list().close_after, 14_400);
    for seconds in [3600, 7200, 14_400, 43_200, 0] {
        browser.close_after(seconds).unwrap();
        // At once, after a look, and once Ruddy has started again: before its first look and after.
        assert_eq!(browser.list().close_after, seconds);
        assert_eq!(browser.look(|_| HashMap::new(), NOW).close_after, seconds);
        assert_eq!(browser.list().close_after, seconds);
        let again = Browser::default();
        again.settle(&dir, Ok(stand_in()));
        assert_eq!(again.list().close_after, seconds);
        assert_eq!(again.look(|_| HashMap::new(), NOW).close_after, seconds);
    }
    // One that is not offered, or no longer, is refused and changes nothing.
    for seconds in [1, 7, 60, 300, 900, 3601, u64::MAX] {
        assert!(browser.close_after(seconds).is_err(), "{seconds}");
    }
    assert_eq!(browser.list().close_after, 0);
    for text in ["{\"closeAfter\":1}", "{\"closeAfter\":900}", "{\"closeAfter\":null}", "{}", "not json"] {
        fs::write(dir.join(SETTINGS), text).unwrap();
        assert_eq!(kept(&dir), USUAL, "{text}");
    }
    let _ = fs::remove_dir_all(dir);
}

/// A server that has something running below it, as one with a browser open does.
#[cfg(unix)]
fn a_server() -> Child {
    let mut server = Command::new("/bin/sh").args(["-c", "sleep 60 & echo up; wait"]).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
    std::io::Read::read_exact(server.stdout.as_mut().unwrap(), &mut [0; 3]).unwrap();
    server
}

#[cfg(unix)]
fn end(mut server: Child) {
    strays::Below::of(&[server.id()]).end();
    let _ = server.kill();
    let _ = server.wait();
}

// Its stand-in is a shell script.
#[cfg(unix)]
#[test]
fn open_browsers_are_listed_and_asked_to_close() {
    let dir = std::env::temp_dir().join(format!("ruddy-browsers-{}", crate::model::new_id()));
    let browser = Browser::default();
    fs::create_dir_all(&dir).unwrap();
    browser.settle(&dir, Ok(stand_in()));
    browser.close_after(0).unwrap();
    let ctl = dir.join(CTL);
    let write = |thread: &str, pid: u32, said: serde_json::Value| {
        fs::create_dir_all(ctl.join(thread)).unwrap();
        fs::write(ctl.join(thread).join(format!("{pid}.json")), said.to_string()).unwrap();
    };
    let asked = |thread: &str, pid: u32| fs::read_to_string(ctl.join(thread).join(format!("{pid}.ask"))).ok();
    let live = |ids: &[String]| ids.iter().map(|id| (id.clone(), owner(true))).collect::<HashMap<_, _>>();
    let (one, two, three) = (a_server(), a_server(), a_server());
    write("used", one.id(), json!({ "pid": one.id(), "open": true, "used": NOW - 5000, "url": "http://localhost:1420/" }));
    write("idle", two.id(), json!({ "pid": two.id(), "open": true, "used": NOW - 3_700_000, "held": "text" }));
    // Its browser is not open yet.
    write("new", three.id(), json!({ "pid": three.id(), "open": false, "used": NOW }));
    // The server was killed: nothing is listed, and its file goes.
    write("dead", 99_999_999, json!({ "pid": 99_999_999, "open": false, "used": NOW }));
    // Half a file is none.
    fs::write(ctl.join("new").join("7.json"), "{\"pid\":").unwrap();

    // With Never nobody is asked to close, whether the thread is live, idle or deleted.
    let idle = |ids: &[String]| ids.iter().map(|id| (id.clone(), owner(false))).collect::<HashMap<_, _>>();
    for list in [browser.look(live, NOW), browser.look(idle, NOW), browser.look(|_| HashMap::new(), NOW)] {
        assert_eq!((list.browsers.len(), list.close_after), (2, 0));
        assert_eq!((asked("idle", two.id()), asked("used", one.id())), (None, None));
    }
    // A time set again counts from the next look.
    browser.close_after(3600).unwrap();
    let list = browser.look(live, NOW);
    let ids: Vec<&str> = list.browsers.iter().map(|row| row.thread_id.as_str()).collect();
    assert_eq!(ids, ["idle", "used"]);
    assert_eq!((list.browsers[0].doing, list.browsers[1].doing), (Doing::Unused, Doing::Used));
    assert_eq!(list.browsers[0].held.as_deref(), Some("text"));
    assert_eq!(list.browsers[1].address.as_deref(), Some("localhost:1420"));
    assert!(!ctl.join("dead").join("99999999.json").exists());
    // Only the one nobody used for an hour is asked to close, and not again at each look.
    assert_eq!(asked("idle", two.id()).as_deref(), Some("hour"));
    assert_eq!(asked("used", one.id()), None);
    fs::remove_file(ctl.join("idle").join(format!("{}.ask", two.id()))).unwrap();
    browser.look(live, NOW + 2000);
    assert_eq!(asked("idle", two.id()), None);

    // The user closes the other. A name that is not listed closes nothing.
    browser.close("../../elsewhere/1").unwrap();
    assert!(!dir.join("elsewhere").exists());
    browser.close(&list.browsers[1].id).unwrap();
    assert_eq!(asked("used", one.id()).as_deref(), Some("user"));
    assert!(browser.list().browsers[1].closing);
    let after = browser.look(live, NOW + 2000);
    assert_eq!(after.browsers.iter().map(|row| row.closing).collect::<Vec<_>>(), [false, true]);

    // Once it is gone it is listed no more.
    write("used", one.id(), json!({ "pid": one.id(), "open": false, "used": NOW }));
    end(two);
    assert_eq!(browser.look(live, NOW + 4000).browsers, []);
    assert_eq!(fs::read_dir(ctl.join("new")).unwrap().count(), 2);
    end(one);
    end(three);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn only_pages_of_the_web_and_files_can_be_opened_and_their_address_stays_whole() {
    for url in [
        "http://localhost:5173/",
        "https://vite.dev/config?a=1&b=2#server",
        "HTTPS://Example.com/A",
        "https://ada:secret@staging.acme.dev/checkout",
        "file:///Users/ada/a%20report.html",
        "http://localhost:5173/全部",
    ] {
        assert_eq!(openable(url).as_deref(), Some(url));
    }
    for url in [
        "", "about:blank", "chrome-error://chromewebdata/", "chrome://settings", "data:text/html,<h1>Here</h1>", "blob:http://localhost:5173/1", "javascript:alert(1)",
        "view-source:https://vite.dev/", "ftp://example.com/", "mailto:a@example.com", "ruddy://open", "localhost:5173", "/Applications/Calculator.app", "-a Calculator",
        // What is read as an address here, and could be something else to the program that opens it.
        " https://vite.dev/", "ht\ntps://vite.dev/", "https://vite.dev/ -a Calculator", "https://vite.dev/\0", "file:///Users/ada/a report.html",
    ] {
        assert_eq!(openable(url), None, "{url:?}");
    }
    let of = |long: usize| format!("http://localhost/?{}", "a".repeat(long - 18));
    assert_eq!(openable(&of(LONGEST)).map(|url| url.len()), Some(LONGEST));
    assert_eq!(openable(&of(LONGEST + 1)), None);
}

#[test]
fn an_address_is_shown_short_and_without_its_password() {
    assert_eq!(shown("http://localhost:5173/scores"), "localhost:5173/scores");
    assert_eq!(shown("https://ada:secret@staging.acme.dev/"), "staging.acme.dev");
    assert_eq!(shown("https://token@staging.acme.dev/a?to=b@c.dev"), "staging.acme.dev/a?to=b@c.dev");
    assert_eq!(shown("http://localhost:5173/@fs/a@b"), "localhost:5173/@fs/a@b");
    assert_eq!(shown("about:blank"), "about:blank");
    // Cut first, a long one would show its start with nothing to tell it by.
    let hidden = shown(&format!("https://{}:{}@acme.dev/{}", "u".repeat(150), "p".repeat(150), "x".repeat(300)));
    assert!(hidden.starts_with("acme.dev/xxx") && hidden.chars().count() == 201, "{hidden}");
}

/// Notes how each page would be opened, and opens none.
fn noted(urls: &[&str], fails: &str) -> (Vec<PageOpened>, Vec<String>) {
    let mut ways = Vec::new();
    let opened = open_each(urls.iter().map(|url| url.to_string()).collect(), |way| {
        ways.push(format!("{way:?}"));
        if !fails.is_empty() && ways.last().unwrap().contains(fails) { Err("It did not open.".into()) } else { Ok(()) }
    });
    (opened, ways)
}

#[test]
fn pages_are_opened_in_turn_and_each_has_its_answer() {
    let urls = ["http://localhost:1/a", "javascript:alert(1)", "http://localhost:2/b", "data:text/html,x", "https://ada:secret@acme.dev/?q=1#c"];
    let (opened, ways) = noted(&urls, ":2/b");
    assert_eq!(ways, ["Browser(\"http://localhost:1/a\")", "Browser(\"http://localhost:2/b\")", "Browser(\"https://ada:secret@acme.dev/?q=1#c\")"]);
    assert_eq!(opened.iter().map(|one| one.url.as_str()).collect::<Vec<_>>(), urls);
    assert_eq!(opened.iter().map(|one| one.how).collect::<Vec<_>>(), [Some("browser"), None, None, None, Some("browser")]);
    assert_eq!(opened[2].error.as_deref(), Some("It did not open."));
    assert!(opened[1].error.is_some() && opened[3].error.is_some() && opened[0].error.is_none());
    assert_eq!(serde_json::to_value(&opened[2]).unwrap(), json!({ "url": "http://localhost:2/b", "how": null, "error": "It did not open." }));

    // No more than so many, and the rest are told so.
    let many: Vec<String> = (0..MOST + 3).map(|at| format!("http://localhost:{}/", 5000 + at)).collect();
    let (opened, ways) = noted(&many.iter().map(String::as_str).collect::<Vec<_>>(), "");
    assert_eq!((opened.len(), ways.len()), (MOST + 3, MOST));
    assert!(opened[..MOST].iter().all(|one| one.how == Some("browser")));
    assert!(opened[MOST..].iter().all(|one| one.how.is_none() && one.error.is_some()));
}

// Its stand-in is a shell script.
#[cfg(unix)]
#[test]
fn a_page_is_listed_whole_with_the_others_and_only_listed_files_are_opened() {
    let dir = std::env::temp_dir().join(format!("ruddy-browsers-{}", crate::model::new_id()));
    let browser = Browser::default();
    fs::create_dir_all(dir.join("real/site")).unwrap();
    browser.settle(&dir, Ok(stand_in()));
    fs::write(dir.join("real/run me.command"), "echo").unwrap();
    fs::write(dir.join("real/secret.txt"), "x").unwrap();
    // A page is opened by a path that leads through a link, as macOS's own /var does.
    std::os::unix::fs::symlink(dir.join("real"), dir.join("linked")).unwrap();
    let url = |path: &str| tauri::Url::from_file_path(dir.join(path)).unwrap().to_string();
    let live = |ids: &[String]| ids.iter().map(|id| (id.clone(), owner(true))).collect::<HashMap<_, _>>();
    let (one, two, three) = (a_server(), a_server(), a_server());
    let write = |thread: &str, server: &Child, said: serde_json::Value| {
        let mut all = json!({ "pid": server.id(), "open": true, "used": NOW - 5000 });
        all.as_object_mut().unwrap().extend(said.as_object().unwrap().clone());
        fs::create_dir_all(dir.join(CTL).join(thread)).unwrap();
        fs::write(dir.join(CTL).join(thread).join(format!("{}.json", server.id())), all.to_string()).unwrap();
    };

    // Before they are listed, neither the folder nor the file is opened.
    let (site, script, secret) = (url("linked/site"), url("linked/run me.command"), url("real/secret.txt"));
    let (opened, ways) = noted(&[&site, &script], "");
    assert!(ways.is_empty() && opened.iter().all(|one| one.error.as_deref().is_some_and(|error| error.contains("is not open in an agent’s browser"))), "{opened:?}");

    let long = format!("http://localhost:5173/?q={}", "a".repeat(5000));
    write("a", &one, json!({ "url": long, "tabs": ["https://ada:secret@acme.dev/", "about:blank", script, "data:text/html,x"] }));
    // As a server that was started by an earlier Ruddy says it: with no word of other pages.
    write("b", &two, json!({ "url": "about:blank" }));
    write("c", &three, json!({ "url": site, "tabs": [] }));
    let list = browser.look(live, NOW);
    let row = |thread: &str| list.browsers.iter().find(|row| row.thread_id == thread).unwrap();
    assert_eq!(row("a").url.as_deref(), Some(long.as_str()));
    assert!(row("a").address.as_ref().is_some_and(|address| address.starts_with("localhost:5173/?q=aaa") && address.chars().count() == 201));
    assert_eq!(row("a").tabs.iter().map(|tab| tab.url.as_str()).collect::<Vec<_>>(), ["https://ada:secret@acme.dev/", &script]);
    assert_eq!(row("a").tabs[0].address, "acme.dev");
    assert_eq!((row("b").url.as_deref(), row("b").address.as_deref(), row("b").tabs.len()), (None, Some("about:blank"), 0));
    assert_eq!(row("c").url.as_deref(), Some(site.as_str()));
    let told = serde_json::to_value(&list).unwrap();
    assert!(told["browsers"].as_array().unwrap().iter().all(|row| row.get("url").is_some() && row["tabs"].is_array()), "{told:#}");

    // Listed, they are: the folder in Finder, and what would run is only shown there. What was not listed stays shut.
    let (opened, ways) = noted(&[&site, &script, &secret, &url("real/site"), &url("real/gone.html"), "file://elsewhere/share/a.html"], "");
    assert_eq!(opened.iter().map(|one| one.how).collect::<Vec<_>>(), [Some("app"), Some("finder"), None, Some("app"), None, None], "{opened:?}");
    let real = dir.join("real").real_path().unwrap();
    assert_eq!(ways, [format!("App({:?})", real.join("site")), format!("Finder({:?})", real.join("run me.command")), format!("App({:?})", real.join("site"))]);
    assert_eq!(opened[2].error.as_deref(), Some("secret.txt is not open in an agent’s browser."));
    assert_eq!(opened[4].error.as_deref(), Some("gone.html is no longer there."));
    assert_eq!(opened[5].error.as_deref(), Some("Only files on this computer are opened."));

    // Gone since it was listed; and a link that leads elsewhere by now opens nothing else.
    fs::remove_dir(dir.join("real/site")).unwrap();
    fs::remove_file(dir.join("linked")).unwrap();
    fs::create_dir_all(dir.join("other")).unwrap();
    fs::write(dir.join("other/run me.command"), "echo").unwrap();
    std::os::unix::fs::symlink(dir.join("other"), dir.join("linked")).unwrap();
    let (opened, ways) = noted(&[&site, &script], "");
    assert!(ways.is_empty(), "{ways:?}");
    assert_eq!(opened[0].error.as_deref(), Some("site is no longer there."));
    assert_eq!(opened[1].error.as_deref(), Some("run me.command is not open in an agent’s browser."));
    [one, two, three].into_iter().for_each(end);
    let _ = fs::remove_dir_all(dir);
}

// Its stand-in is a shell script.
#[cfg(unix)]
#[test]
fn the_window_is_told_when_something_changed_and_only_then() {
    use crate::store::Store;
    use std::sync::Arc;
    use tauri::Listener;
    let dir = std::env::temp_dir().join(format!("ruddy-browsers-{}", crate::model::new_id()));
    let mut store = Store::load(dir.join("state.json"));
    store.data.threads.push(
        serde_json::from_value(json!({
            "id": "t", "projectId": "p", "title": "Check the header", "agent": "codex", "sessionId": null, "parentId": null,
            "createdAt": 0, "lastActiveAt": 0, "status": "working", "items": [],
        }))
        .unwrap(),
    );
    let app = tauri::test::mock_app();
    app.manage(AppState {
        store: Mutex::new(store),
        runs: Default::default(),
        dictation: Default::default(),
        attachments: dir.join("attachments"),
        pictures: dir.join("pictures"),
        outputs: dir.join("outputs"),
        pane: Default::default(),
        browser: Default::default(),
    });
    let app = app.handle().clone();
    app.state::<AppState>().browser.settle(&dir, Ok(stand_in()));
    let heard: Arc<Mutex<Vec<serde_json::Value>>> = Default::default();
    let hears = heard.clone();
    app.listen("ruddy:browsers", move |event| hears.lock().unwrap().push(serde_json::from_str(event.payload()).unwrap()));

    let server = a_server();
    let file = dir.join(CTL).join("t").join(format!("{}.json", server.id()));
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, json!({ "pid": server.id(), "open": true, "used": now_ms(), "url": "http://localhost:1420/" }).to_string()).unwrap();
    let mut before = None;
    assert!(!tick(&app, &mut before));
    tick(&app, &mut before);
    {
        let heard = heard.lock().unwrap();
        assert_eq!(heard.len(), 1, "{heard:#?}");
        let row = &heard[0]["browsers"][0];
        assert_eq!((&row["name"], &row["agent"], &row["doing"], &row["threadId"]), (&json!("Check the header"), &json!("codex"), &json!("used"), &json!("t")));
        assert_eq!((&row["address"], &row["closing"], &heard[0]["closeAfter"]), (&json!("localhost:1420"), &json!(false), &json!(14_400)));
    }
    // Closed by the user: the next look says so, and looks come quickly until it is gone.
    app.state::<AppState>().browser.close(&format!("t/{}", server.id())).unwrap();
    assert!(tick(&app, &mut before));
    fs::remove_file(&file).unwrap();
    assert!(!tick(&app, &mut before));
    let heard = heard.lock().unwrap();
    assert_eq!(heard.len(), 3);
    assert_eq!((&heard[1]["browsers"][0]["closing"], &heard[2]["browsers"]), (&json!(true), &json!([])));
    end(server);
    let _ = fs::remove_dir_all(dir);
}

/// The whole of it, with the real server and Chrome:
/// `cargo test --lib -- --ignored a_real_browser --nocapture`
/// `RUDDY_BROWSER_DIR` is a browser folder that has the server already; else it is fetched.
#[test]
#[ignore = "starts Node and Chrome"]
fn a_real_browser_is_listed_closed_and_opened_again() {
    use std::io::{BufRead, BufReader, Write};
    let own = std::env::temp_dir().join(format!("ruddy-browsers-{}", crate::model::new_id()));
    let dir = std::env::var_os("RUDDY_BROWSER_DIR").map_or(own.clone(), PathBuf::from);
    fs::create_dir_all(&dir).unwrap();
    let browser = Browser::default();
    browser.settle(&dir, Ok(prepare(&dir).expect("the browser is ready")));
    // `dir` may be one the caller keeps: its time is put back at the end.
    let before = kept(&dir);
    browser.close_after(3600).unwrap();
    let given = browser.for_acp("real-thread").unwrap().server;
    let args: Vec<String> = serde_json::from_value(given["args"].clone()).unwrap();
    let mut server = Command::new(given["command"].as_str().unwrap()).args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let mut answers = BufReader::new(server.stdout.take().unwrap()).lines();
    let mut asks = server.stdin.take().unwrap();
    let mut id = 0;
    let mut ask = |method: &str, params: serde_json::Value| -> String {
        id += 1;
        writeln!(asks, "{}", json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })).unwrap();
        // The server has news of its own between the answers.
        answers.by_ref().map(Result::unwrap).find(|line| serde_json::from_str::<serde_json::Value>(line).unwrap()["id"] == id).unwrap()
    };
    ask("initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "test", "version": "1" } }));
    let live = |ids: &[String]| ids.iter().map(|id| (id.clone(), owner(true))).collect::<HashMap<_, _>>();
    assert_eq!(browser.look(live, now_ms()).browsers, []);

    let page = "data:text/html,<title>Here</title><h1>Here</h1>";
    ask("tools/call", json!({ "name": "browser_navigate", "arguments": { "url": page } }));
    let list = browser.look(live, now_ms());
    println!("{list:#?}");
    assert_eq!(list.browsers.len(), 1);
    assert!(list.browsers[0].mb.is_some_and(|mb| mb > 50) && list.browsers[0].doing == Doing::Used);

    let until_none = |now: &dyn Fn() -> u64, what: &str| {
        let started = Instant::now();
        while !browser.look(live, now()).browsers.is_empty() {
            assert!(started.elapsed() < Duration::from_secs(15), "{what}: still open");
            thread::sleep(Duration::from_millis(100));
        }
        println!("{what}: closed in {:?}", started.elapsed());
    };
    browser.close(&list.browsers[0].id).unwrap();
    until_none(&now_ms, "by the user");
    let back = ask("tools/call", json!({ "name": "browser_snapshot", "arguments": {} }));
    assert!(back.contains("The user closed this browser") && back.contains("Here"), "{back}");
    assert_eq!(browser.look(live, now_ms()).browsers.len(), 1);
    // An hour and a minute on, with nobody using it.
    until_none(&|| now_ms() + 3_660_000, "unused");
    drop(asks);
    assert!(server.wait().unwrap().success());
    browser.close_after(before).unwrap();
    let _ = fs::remove_dir_all(own);
}

/// A real agent whose browser the user closes in the middle of a step: the step is not cut, and
/// the agent's next one finds the page open again. Antigravity, or the one `RUDDY_AGENT` names:
/// `RUDDY_AGENT=codex cargo test --lib -- --ignored a_real_agent --nocapture`
#[test]
#[ignore = "runs a real agent, signed in as the user, and a real browser"]
fn a_real_agent_goes_on_after_the_user_closed_its_browser() {
    use crate::e2e::{app_with_a_project, current, last_reply, serve_a_page};
    use crate::model::{RunOptions, ToolState};
    use crate::{dispatch, runner, Choice};
    let agent = std::env::var("RUDDY_AGENT").unwrap_or_else(|_| "agy".into());
    let (app, root) = app_with_a_project();
    if agent == "agy" {
        crate::agy::settle(&root.join("agy"));
    }
    let dir = std::env::var_os("RUDDY_BROWSER_DIR").map_or(root.join("browser"), PathBuf::from);
    app.state::<AppState>().browser.settle(&dir, Ok(prepare(&dir).expect("the browser is ready")));
    let page = serve_a_page();
    let options = RunOptions { agent: Some(agent.clone()), model: std::env::var("RUDDY_MODEL").ok(), effort: Some("low".into()), mode: Some(if agent == "codex" { "auto" } else { "default" }.into()), ..Default::default() };
    let asked = format!(
        "Use only the ruddy-browser tools, one after the other, and never close the browser. 1. browser_navigate to {page} \
         2. browser_wait_for with time 12 3. browser_snapshot 4. Reply with the title of the page the last snapshot shows, \
         and with what that snapshot says happened to the browser."
    );
    let sent = dispatch(&app, "p", &asked, Choice::New, options, Vec::new()).unwrap();

    let started = Instant::now();
    let at = || format!("{:5.1}s", started.elapsed().as_secs_f64());
    let mut before = None;
    let (mut closed, mut went, mut back) = (None, None, None);
    let mut said = String::new();
    let thread = loop {
        tick(&app, &mut before);
        let list = before.clone().unwrap();
        let line = list.browsers.iter().map(|row| format!("{} {:?} {:?} {:?} MB{}", row.agent, row.address, row.doing, row.mb, if row.closing { " closing" } else { "" })).collect::<Vec<_>>().join("; ");
        if line != said {
            println!("{} {}", at(), if line.is_empty() { "no browser" } else { &line });
            said = line;
        }
        let thread = current(&app, &sent.thread_id);
        let waits = thread.items.iter().any(|item| matches!(item, Item::Tool { name, state: ToolState::Running, .. } if name.ends_with("browser_wait_for")));
        match list.browsers.first() {
            Some(row) if closed.is_none() && waits && row.doing == Doing::Step => {
                assert_eq!((&row.agent, &row.thread_id), (&agent, &sent.thread_id));
                println!("{} the user closes it", at());
                app.state::<AppState>().browser.close(&row.id).unwrap();
                closed = Some(Instant::now());
            }
            None if closed.is_some() && went.is_none() => went = Some(Instant::now()),
            Some(row) if went.is_some() && back.is_none() && row.address.is_some() => back = Some(row.address.clone().unwrap()),
            _ => {}
        }
        if let Some(id) = thread.items.iter().find_map(|item| match item { Item::Approval { id, state: ApprovalState::Pending, .. } => Some(id.clone()), _ => None }) {
            runner::answer(&app, &sent.thread_id, &id, runner::Answer::Always).unwrap();
        } else if matches!(thread.status, Status::Idle | Status::Failed) {
            break thread;
        }
        assert!(started.elapsed() < Duration::from_secs(240), "{thread:#?}");
        thread::sleep(Duration::from_millis(100));
    };
    for item in &thread.items {
        if let Item::Tool { summary, state, .. } = item {
            println!("       {summary}: {state:?}");
        }
    }
    println!("       “{}”", last_reply(&thread));
    assert_eq!(thread.status, Status::Idle, "{thread:#?}");
    assert!(closed.is_some() && went.is_some(), "it was never closed: {thread:#?}");
    // The step it was on ended well, though the close was asked during it.
    assert!(thread.items.iter().any(|item| matches!(item, Item::Tool { name, state: ToolState::Ok, .. } if name.ends_with("browser_wait_for"))), "{thread:#?}");
    assert_eq!(back.as_deref(), Some(address(&page).as_str()), "it did not come back at its page: {thread:#?}");
    assert!(last_reply(&thread).contains("stand-in shop"), "{thread:#?}");
    // With the turn over, nothing of it stays.
    let over = Instant::now();
    loop {
        tick(&app, &mut before);
        if before.as_ref().unwrap().browsers.is_empty() {
            break;
        }
        assert!(over.elapsed() < Duration::from_secs(40), "still open after the turn: {before:#?}");
        thread::sleep(Duration::from_millis(200));
    }
    println!("{} nothing left", at());
    let _ = fs::remove_dir_all(root);
}
