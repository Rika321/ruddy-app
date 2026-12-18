//! What the menu on a thread does besides a turn of the agent's (candidate C of the
//! right-click mocks): pin it, mark it unread, archive it, delete it, copy the agent's
//! session id, carry it on in Terminal. Rename, Fork, Export and Stop have commands of
//! their own. The menu bar's Thread menu offers all of it for the open thread, as Apple
//! asks of every command in a context menu; `thread_menu` keeps its items current.

use crate::model::{Item, Status, Thread};
use crate::{agents, attach, loops, pi, pictures, runner, update_thread, AppState};
use serde::Deserialize;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use tauri::menu::{Submenu, SubmenuBuilder};
use tauri::{AppHandle, Manager, Runtime};

/// The agents whose own command carries on one of their sessions in a terminal.
/// DeepSeek Harness has `dsh tui --resume`, but only with a `tui` profile, which it does not ship.
const IN_TERMINAL: [&str; 4] = ["claude", "codex", crate::agy::ID, pi::ID];

/// Whether the thread can be carried on in Terminal: the agent has a command for it, and the session is known.
pub fn in_terminal(thread: &Thread) -> bool {
    thread.session_id.is_some() && IN_TERMINAL.contains(&thread.agent.as_str())
}

/// The marks a thread carries in the projects column. Each is left out of the saved file while it is off.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Marks {
    /// Listed under Pinned, above the projects.
    #[serde(default, skip_serializing_if = "is_off")]
    pub pinned: bool,
    /// Out of the column until it is brought back.
    #[serde(default, skip_serializing_if = "is_off")]
    pub archived: bool,
    /// Something happened in it that the user has not seen.
    #[serde(default, skip_serializing_if = "is_off")]
    pub unread: bool,
    /// Apps the user let its agent use on the computer without asking again, in this thread.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub apps: Vec<crate::apps::App>,
}

fn is_off(on: &bool) -> bool {
    !*on
}

fn busy(thread: &Thread) -> bool {
    matches!(thread.status, Status::Working | Status::Waiting)
}

#[tauri::command]
pub fn pin_threads<R: Runtime>(app: AppHandle<R>, thread_ids: Vec<String>, pinned: bool) {
    for id in &thread_ids {
        update_thread(&app, id, true, |thread| thread.marks.pinned = pinned);
    }
}

#[tauri::command]
pub fn mark_unread<R: Runtime>(app: AppHandle<R>, thread_ids: Vec<String>, unread: bool) {
    for id in &thread_ids {
        update_thread(&app, id, true, |thread| thread.marks.unread = unread);
    }
}

/// Puts threads away, or brings them back. One put away while its agent works is stopped
/// first (the window has asked), and its loop is held, so nothing goes on out of sight.
#[tauri::command]
pub fn archive_threads<R: Runtime>(app: AppHandle<R>, thread_ids: Vec<String>, archived: bool) {
    for id in &thread_ids {
        if archived {
            let working = {
                let state = app.state::<AppState>();
                let store = state.store.lock().unwrap();
                store.data.threads.iter().any(|t| &t.id == id && busy(t))
            };
            if working {
                runner::stop(&app, id);
            }
        }
        update_thread(&app, id, true, |thread| {
            thread.marks.archived = archived;
            if archived {
                loops::hold(thread, loops::STOPPED);
            }
        });
    }
}

/// Forgets threads: their conversation in Ruddy, the pictures their steps returned, and
/// the attachments no other thread carries (a fork shares its parent's first messages).
/// The agent's own record of each session stays where the agent keeps it.
#[tauri::command]
pub fn delete_threads<R: Runtime>(app: AppHandle<R>, thread_ids: Vec<String>) {
    for id in &thread_ids {
        runner::stop(&app, id);
    }
    let state = app.state::<AppState>();
    let (gone, kept_messages) = {
        let mut store = state.store.lock().unwrap();
        let (gone, kept): (Vec<Thread>, Vec<Thread>) =
            std::mem::take(&mut store.data.threads).into_iter().partition(|t| thread_ids.contains(&t.id));
        store.data.threads = kept;
        store.save();
        (gone, message_ids(&store.data.threads))
    };
    for thread in &gone {
        crate::touched::forget(&thread.id);
        pictures::forget(&state.pictures, &thread.id);
        crate::outputs::forget(&state.outputs, &thread.id);
        crate::drafts::forget(&crate::drafts::dir(&state), &format!("thread:{}", thread.id));
        for id in message_ids(std::slice::from_ref(thread)).difference(&kept_messages) {
            attach::forget(&state.attachments, id);
        }
    }
}

fn message_ids(threads: &[Thread]) -> HashSet<String> {
    threads
        .iter()
        .flat_map(|t| &t.items)
        .filter_map(|item| match item {
            Item::User { id, .. } => Some(id.clone()),
            _ => None,
        })
        .collect()
}

/// The thread's agent, session and project folder.
fn place<R: Runtime>(app: &AppHandle<R>, thread_id: &str) -> Result<(String, Option<String>, String), String> {
    let state = app.state::<AppState>();
    let store = state.store.lock().unwrap();
    let thread = store.data.threads.iter().find(|t| t.id == thread_id).ok_or("That thread is no longer there.")?;
    let cwd = store
        .data
        .projects
        .iter()
        .find(|p| p.id == thread.project_id)
        .map(|p| p.path.clone())
        .ok_or("That project is no longer in Ruddy.")?;
    Ok((thread.agent.clone(), thread.session_id.clone(), cwd))
}

const NO_SESSION: &str = "The agent has not started this thread yet.";

/// Puts the agent's own id for the thread's session on the clipboard, through `pbcopy`:
/// the menu bar's choice is no click in the page, which WebKit would want for the clipboard.
#[tauri::command(async)]
pub fn copy_session_id<R: Runtime>(app: AppHandle<R>, thread_id: String) -> Result<(), String> {
    let (_, session, _) = place(&app, &thread_id)?;
    let session = session.ok_or(NO_SESSION)?;
    crate::sys::copy(&session).map_err(|err| format!("Could not copy: {err}"))
}

/// The agent's own command that carries the session on, in the agent's interactive mode.
fn resume_command(agent: &str, session: &str) -> Result<(PathBuf, Vec<String>), String> {
    let found = |bin: Option<PathBuf>, name: &str| bin.ok_or_else(|| format!("{name} is not installed."));
    Ok(match agent {
        "claude" => (found(agents::find_bin("claude"), "Claude Code")?, vec!["--resume".into(), session.into()]),
        "codex" => (found(agents::find_bin("codex"), "Codex")?, vec!["resume".into(), session.into()]),
        pi::ID => (found(pi::find(), "Pi")?, vec!["--session".into(), session.into()]),
        crate::agy::ID => (found(crate::agy::find(), crate::agy::NAME)?, vec!["--conversation".into(), session.into()]),
        _ => return Err("This agent cannot carry on a thread in a terminal.".into()),
    })
}

/// A word the shell takes as it is.
#[cfg_attr(windows, allow(dead_code))]
fn quoted(word: &str) -> String {
    format!("'{}'", word.replace('\'', r"'\''"))
}

/// The script Terminal runs: the agent's command in the project's folder, on the PATH Ruddy gives its agents.
#[cfg_attr(windows, allow(dead_code))]
fn script(cwd: &str, bin: &Path, args: &[String]) -> String {
    let path = agents::child_path();
    let command: Vec<String> = std::iter::once(quoted(&bin.to_string_lossy())).chain(args.iter().map(|a| quoted(a))).collect();
    format!(
        "#!/bin/zsh\nexport PATH={}\ncd {} || exit 1\nclear\nexec {}\n",
        quoted(&path.to_string_lossy()),
        quoted(cwd),
        command.join(" ")
    )
}

/// Opens Terminal on the thread's session, with the agent's own command, in the project's
/// folder. Terminal runs a `.command` file it is handed, which needs no permission to
/// control it; the file is kept in Ruddy's folder, one per thread.
#[tauri::command(async)]
pub fn open_in_terminal<R: Runtime>(app: AppHandle<R>, thread_id: String) -> Result<(), String> {
    let (agent, session, cwd) = place(&app, &thread_id)?;
    let session = session.ok_or(NO_SESSION)?;
    let (bin, args) = resume_command(&agent, &session)?;
    let dir = crate::home().join("terminal");
    std::fs::create_dir_all(&dir).map_err(|err| format!("Could not write the script for Terminal: {err}"))?;
    // Thread ids are Ruddy's own UUIDs; anything else is left out of the file's name all the same.
    let name: String = thread_id.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
    open_terminal(&dir.join(&name), &cwd, &bin, &args)
}

#[cfg(not(windows))]
fn open_terminal(base: &Path, cwd: &str, bin: &Path, args: &[String]) -> Result<(), String> {
    let file = base.with_extension("command");
    std::fs::write(&file, script(cwd, bin, args)).map_err(|err| format!("Could not write the script for Terminal: {err}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o700))
            .map_err(|err| format!("Could not write the script for Terminal: {err}"))?;
    }
    let status = std::process::Command::new("/usr/bin/open")
        .args(["-a", "Terminal"])
        .arg(&file)
        .status()
        .map_err(|err| format!("Could not open Terminal: {err}"))?;
    if !status.success() {
        return Err("Could not open Terminal.".into());
    }
    Ok(())
}

/// On Windows: a batch file with the agent's command, run by `cmd` in Windows Terminal when
/// it is there, else in a console window of its own.
#[cfg(windows)]
fn open_terminal(base: &Path, cwd: &str, bin: &Path, args: &[String]) -> Result<(), String> {
    let file = base.with_extension("cmd");
    std::fs::write(&file, batch(cwd, bin, args)).map_err(|err| format!("Could not write the script for the terminal: {err}"))?;
    let terminal = std::env::var_os("LOCALAPPDATA").map(|local| Path::new(&local).join("Microsoft").join("WindowsApps").join("wt.exe"));
    let cmd = crate::sys::system32("cmd.exe");
    // Not `sys::command`: these are meant to be seen.
    let started = match terminal.filter(|wt| wt.exists()) {
        Some(wt) => std::process::Command::new(wt).arg("-d").arg(cwd).arg(&cmd).arg("/k").arg(&file).spawn(),
        None => std::process::Command::new(&cmd).arg("/c").arg("start").arg("Ruddy").arg(&cmd).arg("/k").arg(&file).spawn(),
    };
    started.map(|_| ()).map_err(|err| format!("Could not open a terminal: {err}"))
}

/// The batch file the terminal runs: the agent's command in the project's folder, on the PATH
/// Ruddy gives its agents. `%` is doubled, as a batch file reads it.
#[cfg_attr(not(windows), allow(dead_code))]
fn batch(cwd: &str, bin: &Path, args: &[String]) -> String {
    let plain = |text: &str| text.replace('%', "%%");
    let word = |text: &str| if text.chars().all(|c| c.is_ascii_alphanumeric() || "-_.:/\\".contains(c)) { plain(text) } else { format!("\"{}\"", plain(text)) };
    let path = agents::child_path();
    let command: Vec<String> = std::iter::once(format!("\"{}\"", plain(&bin.to_string_lossy()))).chain(args.iter().map(|arg| word(arg))).collect();
    format!(
        "@echo off\r\nset \"PATH={}\"\r\ncd /d \"{}\" || exit /b 1\r\ncls\r\n{}\r\n",
        plain(&path.to_string_lossy()),
        plain(cwd),
        command.join(" ")
    )
}

/// Thread › …: New Thread and Fork Thread, what the thread's menu in the column does, and
/// Stop. The items for the open thread start greyed; the window sends what is open.
pub fn submenu<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<Submenu<R>> {
    let item = |id: &str, text: &str| crate::sys::menu_item(id, text, keys_of(id)).enabled(id == "new-thread").build(app);
    SubmenuBuilder::new(app, "Thread")
        .item(&item("new-thread", "New Thread")?)
        .item(&item("fork-thread", "Fork Thread")?)
        .separator()
        .item(&item("rename-thread", "Rename Thread")?)
        .item(&item("pin-thread", "Pin Thread")?)
        .item(&item("unread-thread", "Mark as Unread")?)
        .separator()
        .item(&item("terminal-thread", "Open in Terminal")?)
        .item(&item("copy-session", "Copy Session ID")?)
        .item(&item("export-thread", "Export…")?)
        .separator()
        .item(&item("stop", "Stop the Agent")?)
        .separator()
        .item(&item("archive-thread", "Archive Thread")?)
        .item(&item("delete-thread", "Delete Thread…")?)
        .build()
}

/// The keys of the Thread menu's items. Mail's: ⇧⌘U marks unread, ⌃⌘A archives (Ctrl+Alt+A
/// on Windows, which has no second key for it).
fn keys_of(id: &str) -> Option<&'static str> {
    match id {
        "new-thread" => Some("CmdOrCtrl+N"),
        "unread-thread" => Some("CmdOrCtrl+Shift+U"),
        "stop" => Some("CmdOrCtrl+."),
        "archive-thread" => Some(if cfg!(windows) { "Ctrl+Alt+A" } else { "Ctrl+Cmd+A" }),
        _ => None,
    }
}

/// What the window says of the open thread, for the Thread menu.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Open {
    pub pinned: bool,
    pub unread: bool,
    pub archived: bool,
    pub busy: bool,
    pub session: bool,
    pub terminal: bool,
}

/// Each item of the Thread menu: whether it can be chosen, and its name, with this thread open.
fn entries(open: Option<&Open>) -> Vec<(&'static str, bool, Option<&'static str>)> {
    let on = open.is_some();
    let o = |test: fn(&Open) -> bool| open.is_some_and(test);
    vec![
        ("fork-thread", on, None),
        ("rename-thread", on, None),
        ("pin-thread", on, Some(if o(|o| o.pinned) { "Unpin Thread" } else { "Pin Thread" })),
        ("unread-thread", o(|o| !o.busy), Some(if o(|o| o.unread) { "Mark as Read" } else { "Mark as Unread" })),
        ("terminal-thread", o(|o| o.terminal && !o.busy), None),
        ("copy-session", o(|o| o.session), None),
        ("export-thread", on, None),
        ("stop", o(|o| o.busy), None),
        ("archive-thread", on, Some(if o(|o| o.archived) { "Unarchive Thread" } else { "Archive Thread" })),
        ("delete-thread", on, None),
    ]
}

/// Greys what cannot be done to the open thread, or to none, and names Pin, Mark as Unread
/// and Archive after what they do now. Menu bar items are greyed, never hidden.
#[tauri::command]
pub fn thread_menu<R: Runtime>(app: AppHandle<R>, open: Option<Open>) -> Result<(), String> {
    let Some(menu) = app.menu() else {
        return Ok(());
    };
    let thread = menu
        .items()
        .map_err(|e| e.to_string())?
        .into_iter()
        .find_map(|item| item.as_submenu().filter(|sub| sub.text().is_ok_and(|text| text == "Thread")).cloned());
    let Some(thread) = thread else {
        return Ok(());
    };
    for (id, enabled, text) in entries(open.as_ref()) {
        let Some(found) = thread.get(id) else { continue };
        let Some(entry) = found.as_menuitem() else { continue };
        entry.set_enabled(enabled).map_err(|e| e.to_string())?;
        if let Some(text) = text {
            entry.set_text(crate::sys::menu_text(text, keys_of(id))).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quoted_word_survives_the_shell() {
        assert_eq!(quoted("plain"), "'plain'");
        assert_eq!(quoted("it's here"), r"'it'\''s here'");
        let made = script("/Users/me/my app", Path::new("/opt/bin/claude"), &["--resume".into(), "abc-1".into()]);
        assert!(made.starts_with("#!/bin/zsh\n"));
        assert!(made.contains("\ncd '/Users/me/my app' || exit 1\n"));
        assert!(made.ends_with("\nexec '/opt/bin/claude' '--resume' 'abc-1'\n"));
    }

    // Its stand-in is a shell script, or its paths are Unix paths.
    #[cfg(unix)]
    #[test]
    fn the_script_runs_in_zsh_with_its_words_intact() {
        // A folder and a session with a quote and a space, and echo standing in for the agent.
        let root = std::env::temp_dir().join(format!("ruddy-terminal-{}", crate::model::new_id()));
        let folder = root.join("it's here");
        std::fs::create_dir_all(&folder).unwrap();
        let made = script(&folder.to_string_lossy(), Path::new("/bin/echo"), &["--resume".into(), "a'b c".into()]);
        let file = root.join("t.command");
        std::fs::write(&file, made).unwrap();
        let out = crate::sys::command("/bin/zsh").arg(&file).env("TERM", "dumb").output().unwrap();
        let said = String::from_utf8_lossy(&out.stdout);
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert!(said.trim_end().ends_with("--resume a'b c"), "{said:?}");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn each_agent_resumes_with_its_own_words() {
        // The binaries may be missing here; the words are what matter.
        if let Ok((_, args)) = resume_command("claude", "s1") {
            assert_eq!(args, ["--resume", "s1"]);
        }
        if let Ok((_, args)) = resume_command("codex", "s1") {
            assert_eq!(args, ["resume", "s1"]);
        }
        if let Ok((_, args)) = resume_command(pi::ID, "s1") {
            assert_eq!(args, ["--session", "s1"]);
        }
        assert!(resume_command(crate::dsh::ID, "s1").is_err());
    }

    #[test]
    fn the_thread_menu_greys_what_cannot_be_done() {
        let none = entries(None);
        assert!(none.iter().all(|(_, enabled, _)| !enabled));
        let working = Open { busy: true, session: true, terminal: true, pinned: true, ..Default::default() };
        let got = entries(Some(&working));
        let find = |id: &str| got.iter().find(|(i, ..)| *i == id).cloned().unwrap();
        assert!(find("stop").1);
        assert!(!find("unread-thread").1, "a thread at work is not marked unread");
        assert!(!find("terminal-thread").1, "two programs on one session at once");
        assert_eq!(find("pin-thread").2, Some("Unpin Thread"));
        let idle = Open { unread: true, archived: true, ..Default::default() };
        let got = entries(Some(&idle));
        let find = |id: &str| got.iter().find(|(i, ..)| *i == id).cloned().unwrap();
        assert!(!find("stop").1);
        assert!(!find("copy-session").1, "no session yet");
        assert_eq!(find("unread-thread").2, Some("Mark as Read"));
        assert_eq!(find("archive-thread").2, Some("Unarchive Thread"));
    }

    /// A thread of messages only, built as the saved file has it, so no field is left to list.
    fn thread(id: &str, status: &str, messages: &[&str]) -> Thread {
        let items: Vec<_> = messages.iter().map(|m| serde_json::json!({ "kind": "user", "id": m, "at": 0, "text": m })).collect();
        serde_json::from_value(serde_json::json!({
            "id": id, "projectId": "p", "title": id, "agent": "claude", "sessionId": format!("s-{id}"),
            "parentId": null, "createdAt": 0, "lastActiveAt": 0, "status": status, "items": items,
            "repeat": { "text": "again", "every": 60, "nextAt": 0, "runs": 1, "since": 0 }
        }))
        .unwrap()
    }

    fn with_threads(threads: Vec<Thread>) -> (AppHandle<tauri::test::MockRuntime>, PathBuf) {
        let (app, root) = crate::e2e::app_with_a_project();
        app.state::<AppState>().store.lock().unwrap().data.threads.extend(threads);
        (app, root)
    }

    fn marks(app: &AppHandle<tauri::test::MockRuntime>, id: &str) -> Marks {
        let state = app.state::<AppState>();
        let store = state.store.lock().unwrap();
        store.data.threads.iter().find(|t| t.id == id).unwrap().marks.clone()
    }

    #[test]
    fn delete_keeps_what_a_fork_still_carries() {
        // The fork carried the parent's first message, and with it the same attachments file.
        let (app, root) = with_threads(vec![thread("parent", "idle", &["m1", "m2"]), thread("fork", "idle", &["m1", "m3"])]);
        let state = app.state::<AppState>();
        std::fs::create_dir_all(&state.attachments).unwrap();
        for m in ["m1", "m2", "m3"] {
            std::fs::write(state.attachments.join(format!("{m}.json")), "[]").unwrap();
        }
        std::fs::create_dir_all(state.pictures.join("parent")).unwrap();
        delete_threads(app.clone(), vec!["parent".into()]);
        let left: Vec<String> = state.store.lock().unwrap().data.threads.iter().map(|t| t.id.clone()).collect();
        assert_eq!(left, ["fork"]);
        assert!(state.attachments.join("m1.json").exists(), "the fork still shows it");
        assert!(!state.attachments.join("m2.json").exists());
        assert!(state.attachments.join("m3.json").exists());
        assert!(!state.pictures.join("parent").exists());
        // And it is gone from the saved file too.
        let saved = std::fs::read_to_string(root.join("state.json")).unwrap();
        assert!(!saved.contains("\"parent\""));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn archive_holds_the_loop_and_comes_back_unchanged() {
        let (app, root) = with_threads(vec![thread("a", "idle", &["m1"])]);
        pin_threads(app.clone(), vec!["a".into()], true);
        archive_threads(app.clone(), vec!["a".into()], true);
        assert_eq!(marks(&app, "a"), Marks { pinned: true, archived: true, unread: false, ..Default::default() });
        {
            let state = app.state::<AppState>();
            let store = state.store.lock().unwrap();
            let held = store.data.threads[0].repeat.as_ref().and_then(|r| r.held.clone());
            assert_eq!(held.as_deref(), Some(loops::STOPPED), "a loop out of sight sends nothing");
        }
        archive_threads(app.clone(), vec!["a".into()], false);
        mark_unread(app.clone(), vec!["a".into(), "not-there".into()], true);
        assert_eq!(marks(&app, "a"), Marks { pinned: true, archived: false, unread: true, ..Default::default() });
        let summary = crate::model::summarize(&app.state::<AppState>().store.lock().unwrap().data.threads[0], &[]);
        let json = serde_json::to_value(&summary).unwrap();
        assert_eq!(json["pinned"], true);
        assert_eq!(json["unread"], true);
        assert!(json.get("archived").is_none(), "an off mark is left out");
        assert_eq!(json["session"], true);
        assert_eq!(json["terminal"], true);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn marks_left_off_stay_out_of_the_saved_file() {
        let marks = Marks::default();
        assert_eq!(serde_json::to_string(&marks).unwrap(), "{}");
        let back: Marks = serde_json::from_str(r#"{"pinned":true}"#).unwrap();
        assert!(back.pinned && !back.archived && !back.unread);
    }
}
