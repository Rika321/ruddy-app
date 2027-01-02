//! What the menu on a thread does besides a turn of the agent's (candidate C of the
//! right-click mocks): pin it, mark it unread, archive it, delete it, copy the agent's
//! session id, carry it on in Terminal. Rename, Fork, Export and Stop have commands of
//! their own. The menu bar's Thread menu offers all of it for the open thread, as Apple
//! asks of every command in a context menu; `thread_menu` keeps its items current.

use crate::model::{Item, RunOptions, Status, Stopping, Thread};
use crate::{agents, attach, loops, pi, pictures, runner, update_threads, AppState};
use serde::Deserialize;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use tauri::menu::{Submenu, SubmenuBuilder};
use tauri::{AppHandle, Manager, Runtime};

/// The agents whose own command carries on one of their sessions in a terminal.
/// DeepSeek Harness has `dsh tui --resume`, but only with a `tui` profile, which it does not ship.
const IN_TERMINAL: [&str; 5] = ["claude", "codex", crate::agy::ID, crate::grok::ID, pi::ID];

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
    /// When it was archived, in ms. None while it is not, and for one archived before Ruddy noted it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archived_at: Option<u64>,
    /// What its commands printed and its steps' details were removed to save space (`retention.rs`).
    /// The chat, pictures and attachments stay.
    #[serde(default, skip_serializing_if = "is_off")]
    pub logs_cleaned: bool,
    /// Stop was pressed and its turn is not over yet. Never read back from disk: a run that is
    /// gone is not stopping.
    #[serde(default, skip_serializing_if = "Option::is_none", skip_deserializing)]
    pub stopping: Option<Stopping>,
    /// Its agent no longer has the session it was asked to carry on. The thread can go on in a
    /// new one, from a summary (`retention::reset_session`).
    #[serde(default, skip_serializing_if = "is_off")]
    pub session_lost: bool,
    /// What its last turn was started with: Resume goes on with the same.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ran: Option<RunOptions>,
}

fn is_off(on: &bool) -> bool {
    !*on
}

fn busy(thread: &Thread) -> bool {
    matches!(thread.status, Status::Working | Status::Waiting)
}

#[tauri::command]
pub fn pin_threads<R: Runtime>(app: AppHandle<R>, thread_ids: Vec<String>, pinned: bool) {
    update_threads(&app, &thread_ids, |thread| thread.marks.pinned = pinned);
}

#[tauri::command]
pub fn mark_unread<R: Runtime>(app: AppHandle<R>, thread_ids: Vec<String>, unread: bool) {
    update_threads(&app, &thread_ids, |thread| thread.marks.unread = unread);
}

/// The threads named, and every Worker one of them leads (its `asked.by` is one of them),
/// in order, each once. A fork is never followed: it is a thread of its own.
pub fn expand_with_asked(threads: &[Thread], ids: &[String]) -> Vec<String> {
    let named: HashSet<&str> = ids.iter().map(String::as_str).collect();
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for id in ids {
        if seen.insert(id.clone()) {
            out.push(id.clone());
        }
    }
    for thread in threads {
        if thread.asked.as_ref().is_some_and(|a| named.contains(a.by.as_str())) && seen.insert(thread.id.clone()) {
            out.push(thread.id.clone());
        }
    }
    out
}

/// Takes a thread's own mark of the archive off. The threads that come back with it are
/// `unarchive_along`'s.
pub fn bring_back(thread: &mut Thread) {
    thread.marks.archived = false;
    thread.marks.archived_at = None;
}

/// The archived threads that come back when something goes on in the thread `id`: itself, and
/// with it the Workers it leads, as `archive_threads` brings them; and the Manager that asked for
/// it, with that one's own, up to the first. Not the Manager's other Workers, and never a fork or
/// what it was forked from. `away`: the thread itself was archived. Where it was not, a Worker of
/// its put away by hand stays so: each message to a Manager would undo that otherwise.
fn coming_back(threads: &[Thread], id: &str, away: bool) -> Vec<String> {
    let one = |id: &str| threads.iter().find(|t| t.id == id);
    let mut out = if away { expand_with_asked(threads, &[id.to_string()]) } else { Vec::new() };
    let mut seen = HashSet::from([id.to_string()]);
    let mut by = one(id).and_then(|t| t.asked.as_ref()).map(|a| a.by.clone());
    while let Some(lead) = by.filter(|by| seen.insert(by.clone())).and_then(|by| one(&by)) {
        if !out.contains(&lead.id) {
            out.push(lead.id.clone());
        }
        by = lead.asked.as_ref().map(|a| a.by.clone());
    }
    out.retain(|id| one(id).is_some_and(|t| t.marks.archived));
    out
}

/// Something went on in the thread `id`: brings it back with the threads that come along
/// (`coming_back`), for a caller that holds the store. Returns those that changed, to be saved
/// and told of.
pub(crate) fn unarchive_along(threads: &mut [Thread], id: &str, away: bool) -> Vec<String> {
    let back = coming_back(threads, id, away);
    threads.iter_mut().filter(|t| back.contains(&t.id)).for_each(bring_back);
    back
}

/// The same, saved and told to the window. Nothing is written where nothing was archived.
pub fn unarchive<R: Runtime>(app: &AppHandle<R>, id: &str) {
    let back = {
        let state = app.state::<AppState>();
        let store = state.store.lock().unwrap_or_else(|e| e.into_inner());
        let threads = &store.data.threads;
        coming_back(threads, id, threads.iter().any(|t| t.id == id && t.marks.archived))
    };
    if !back.is_empty() {
        update_threads(app, &back, bring_back);
    }
}

/// Puts threads away, or brings them back, a Manager's Workers with it. One put away while its
/// agent works is stopped first (the window has asked), and its loop is held, so nothing goes on
/// out of sight. A Manager put away with a Worker at work is held too: the stopped Worker's report
/// would start its next turn, and bring it back. Returns the threads that changed. `exact` acts on the threads named and no
/// others: Undo gives back what was changed, and a Worker archived before stays so.
#[tauri::command]
pub fn archive_threads<R: Runtime>(app: AppHandle<R>, thread_ids: Vec<String>, archived: bool, exact: Option<bool>) -> Vec<String> {
    let (targets, working, leads) = {
        let state = app.state::<AppState>();
        let store = state.store.lock().unwrap();
        let threads = &store.data.threads;
        // Only those whose mark changes: Undo brings back what this did, and no more.
        let named = if exact.unwrap_or(false) { thread_ids.clone() } else { expand_with_asked(threads, &thread_ids) };
        let targets: Vec<String> = named
            .into_iter()
            .filter(|id| threads.iter().any(|t| &t.id == id && t.marks.archived != archived))
            .collect();
        let working: HashSet<String> = threads.iter().filter(|t| targets.contains(&t.id) && busy(t)).map(|t| t.id.clone()).collect();
        let leads: HashSet<String> = threads.iter().filter(|t| working.contains(&t.id)).filter_map(|t| t.asked.as_ref()).map(|a| a.by.clone()).collect();
        (targets, working, leads)
    };
    for id in targets.iter().filter(|id| archived && leads.contains(*id) && !working.contains(*id)) {
        crate::team::stopping(&app, id);
    }
    for id in targets.iter().filter(|id| archived && working.contains(*id)) {
        crate::team::stopping(&app, id);
        runner::stop(&app, id);
    }
    // All of them changed first, and saved once.
    let now = crate::model::now_ms();
    update_threads(&app, &targets, |thread| {
        thread.marks.archived = archived;
        thread.marks.archived_at = archived.then_some(now);
        if archived {
            loops::hold(thread, loops::STOPPED);
        }
    });
    targets
}

/// Forgets threads, a Manager's Workers with it (never its forks): their conversation in Ruddy,
/// the pictures and outputs of their steps, their drafts, side chats and browser files, and the
/// attachments no other thread carries (a fork shares its parent's first messages). The agent's
/// own record of each session stays where the agent keeps it. Returns the threads deleted.
#[tauri::command]
pub fn delete_threads<R: Runtime>(app: AppHandle<R>, thread_ids: Vec<String>) -> Vec<String> {
    let (targets, to_stop) = {
        let state = app.state::<AppState>();
        let store = state.store.lock().unwrap();
        let threads = &store.data.threads;
        let targets = expand_with_asked(threads, &thread_ids);
        // Only what is at work, or about to start again, is stopped: each stop saves the store.
        let to_stop: Vec<String> = threads
            .iter()
            .filter(|t| targets.contains(&t.id) && (busy(t) || t.asked.as_ref().is_some_and(|a| a.restart.is_some())))
            .map(|t| t.id.clone())
            .collect();
        (targets, to_stop)
    };
    for id in &to_stop {
        crate::team::stopping(&app, id);
        runner::stop(&app, id);
    }
    let state = app.state::<AppState>();
    let (gone, kept_messages) = {
        let mut store = state.store.lock().unwrap();
        let (gone, kept): (Vec<Thread>, Vec<Thread>) =
            std::mem::take(&mut store.data.threads).into_iter().partition(|t| targets.contains(&t.id));
        store.data.threads = kept;
        for thread in &gone {
            store.data.fresh_starts.remove(&thread.id);
        }
        // The threads left are as they were: only the index changes, and the files of those that went.
        store.save_index();
        (gone, message_ids(&store.data.threads))
    };
    // A `wait` on a worker that is gone, or by a leader that is, ends at once (`team.rs`).
    if gone.iter().any(|t| t.team.is_some() || t.asked.is_some()) {
        crate::team::wake();
    }
    for thread in &gone {
        crate::touched::forget(&thread.id);
        state.browser.forget(&thread.id);
        pictures::forget(&state.pictures, &thread.id);
        crate::outputs::forget(&state.outputs, &thread.id);
        crate::drafts::forget(&crate::drafts::dir(&state), &format!("thread:{}", thread.id));
        crate::side::forget(&app, &thread.id);
        crate::retention::forget_terminal(&thread.id);
        for id in message_ids(std::slice::from_ref(thread)).difference(&kept_messages) {
            attach::forget(&state.attachments, id);
        }
    }
    gone.into_iter().map(|t| t.id).collect()
}

pub(crate) fn message_ids(threads: &[Thread]) -> HashSet<String> {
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
        crate::grok::ID => (found(crate::grok::find(), crate::grok::NAME)?, vec!["--resume".into(), session.into()]),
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
        .item(&item("resume-thread", "Resume")?)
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
    /// Stop was pressed, and its agent is still ending its turn.
    pub stopping: bool,
    /// It stands at a stop, for Resume to go on from.
    pub stopped: bool,
    /// The user's stop paused agents it leads, which Resume takes along.
    pub paused: bool,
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
        ("stop", o(|o| o.busy), Some(if o(|o| o.stopping) { "Force Stop" } else { "Stop the Agent" })),
        ("resume-thread", o(|o| o.stopped && !o.busy), Some(if o(|o| o.paused) { "Resume All" } else { "Resume" })),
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
        if let Ok((_, args)) = resume_command(crate::grok::ID, "s1") {
            assert_eq!(args, ["--resume", "s1"]);
        }
        assert!(IN_TERMINAL.contains(&crate::grok::ID));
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

    #[test]
    fn the_thread_menu_stops_forces_and_resumes() {
        let of = |open: Open, id: &str| entries(Some(&open)).into_iter().find(|(i, ..)| *i == id).map(|(_, on, name)| (on, name.unwrap())).unwrap();
        let working = || Open { busy: true, ..Default::default() };
        assert_eq!(of(working(), "stop"), (true, "Stop the Agent"));
        assert_eq!(of(working(), "resume-thread"), (false, "Resume"));
        assert_eq!(of(Open { stopping: true, ..working() }, "stop"), (true, "Force Stop"));
        let stopped = || Open { stopped: true, ..Default::default() };
        assert_eq!(of(stopped(), "stop"), (false, "Stop the Agent"));
        assert_eq!(of(stopped(), "resume-thread"), (true, "Resume"));
        assert_eq!(of(Open { paused: true, ..stopped() }, "resume-thread"), (true, "Resume All"));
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
        // And it is gone from the saved files too.
        let index = std::fs::read_to_string(root.join("index.json")).unwrap();
        assert!(!index.contains("\"parent\""));
        assert!(!root.join("threads/parent.json").exists());
        assert!(root.join("threads/fork.json").exists());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn archive_holds_the_loop_and_comes_back_unchanged() {
        let (app, root) = with_threads(vec![thread("a", "idle", &["m1"])]);
        pin_threads(app.clone(), vec!["a".into()], true);
        archive_threads(app.clone(), vec!["a".into()], true, None);
        let put_away = marks(&app, "a");
        assert!(put_away.archived_at.is_some(), "when it was put away is noted");
        assert_eq!(put_away, Marks { pinned: true, archived: true, unread: false, archived_at: put_away.archived_at, ..Default::default() });
        {
            let state = app.state::<AppState>();
            let store = state.store.lock().unwrap();
            let held = store.data.threads[0].repeat.as_ref().and_then(|r| r.held.clone());
            assert_eq!(held.as_deref(), Some(loops::STOPPED), "a loop out of sight sends nothing");
        }
        archive_threads(app.clone(), vec!["a".into()], false, None);
        mark_unread(app.clone(), vec!["a".into(), "not-there".into()], true);
        assert_eq!(marks(&app, "a"), Marks { pinned: true, archived: false, unread: true, ..Default::default() });
        let summary = crate::model::summarize(&app.state::<AppState>().store.lock().unwrap().data.threads[0], &[]);
        let json = serde_json::to_value(&summary).unwrap();
        assert_eq!(json["pinned"], true);
        assert_eq!(json["unread"], true);
        assert!(json.get("archived").is_none(), "an off mark is left out");
        assert!(json.get("archivedAt").is_none(), "unarchived, it has no date");
        assert_eq!(json["session"], true);
        assert_eq!(json["terminal"], true);
        let _ = std::fs::remove_dir_all(root);
    }

    /// A thread as `thread` makes it, Ruddy asked for by `by`, or forked from `parent`.
    fn worker(id: &str, by: &str, status: &str, messages: &[&str]) -> Thread {
        let mut t = thread(id, status, messages);
        t.asked = Some(crate::team::Asked { by: by.into(), name: id.into(), ..Default::default() });
        t
    }

    fn fork_of(id: &str, parent: &str, messages: &[&str]) -> Thread {
        let mut t = thread(id, "idle", messages);
        t.parent_id = Some(parent.into());
        t
    }

    fn ids(app: &AppHandle<tauri::test::MockRuntime>) -> Vec<String> {
        app.state::<AppState>().store.lock().unwrap().data.threads.iter().map(|t| t.id.clone()).collect()
    }

    /// Leaves something of each kind Ruddy keeps for a thread on disk.
    fn keep_files_for(state: &AppState, id: &str, messages: &[&str]) {
        for dir in [&state.outputs, &state.pictures] {
            std::fs::create_dir_all(dir.join(id)).unwrap();
            std::fs::write(dir.join(id).join("x.txt"), "x").unwrap();
        }
        let drafts = crate::drafts::dir(state);
        std::fs::create_dir_all(&drafts).unwrap();
        std::fs::write(drafts.join(format!("thread-{id}.json")), "{}").unwrap();
        std::fs::create_dir_all(&state.attachments).unwrap();
        for m in messages {
            std::fs::write(state.attachments.join(format!("{m}.json")), "[]").unwrap();
        }
    }

    fn side_file(state: &AppState) -> PathBuf {
        state.attachments.with_file_name("side.json")
    }

    #[test]
    fn expand_follows_asked_only_in_order_and_once() {
        let threads = vec![
            thread("lead", "idle", &[]),
            worker("w1", "lead", "idle", &[]),
            fork_of("f1", "lead", &[]),
            worker("w2", "lead", "idle", &[]),
            worker("other", "elsewhere", "idle", &[]),
        ];
        let got = expand_with_asked(&threads, &["lead".into(), "w2".into(), "lead".into()]);
        assert_eq!(got, ["lead", "w2", "w1"]);
        assert!(expand_with_asked(&threads, &["f1".into()]) == ["f1"], "a fork leads no one");
    }

    #[test]
    fn delete_lead_cascades_to_asked_workers_and_cleans_files() {
        let (app, root) = with_threads(vec![
            thread("lead", "idle", &["l1"]),
            worker("w1", "lead", "working", &["a1"]),
            worker("w2", "lead", "idle", &["a2"]),
            thread("bystander", "idle", &["b1"]),
        ]);
        let state = app.state::<AppState>();
        for (id, m) in [("lead", "l1"), ("w1", "a1"), ("w2", "a2"), ("bystander", "b1")] {
            keep_files_for(&state, id, &[m]);
        }
        let side: serde_json::Value = serde_json::json!({
            "lead": [{ "id": "q1", "question": "?", "answer": "!", "askedAt": 0 }],
            "w1": [{ "id": "q2", "question": "?", "answer": "!", "askedAt": 0 }],
            "bystander": [{ "id": "q3", "question": "?", "answer": "!", "askedAt": 0 }],
        });
        std::fs::write(side_file(&state), side.to_string()).unwrap();

        let mut deleted = delete_threads(app.clone(), vec!["lead".into()]);
        deleted.sort();
        assert_eq!(deleted, ["lead", "w1", "w2"]);
        assert_eq!(ids(&app), ["bystander"]);
        let saved = std::fs::read_to_string(root.join("index.json")).unwrap();
        for gone in ["lead", "w1", "w2"] {
            assert!(!saved.contains(&format!("\"{gone}\"")), "{gone} left in index.json");
            assert!(!root.join(format!("threads/{gone}.json")).exists(), "{gone}'s file left");
        }
        assert!(root.join("threads/bystander.json").exists());
        let drafts = crate::drafts::dir(&state);
        for (id, m) in [("lead", "l1"), ("w1", "a1"), ("w2", "a2")] {
            assert!(!state.outputs.join(id).exists(), "outputs of {id}");
            assert!(!state.pictures.join(id).exists(), "pictures of {id}");
            assert!(!drafts.join(format!("thread-{id}.json")).exists(), "draft of {id}");
            assert!(!state.attachments.join(format!("{m}.json")).exists(), "attachments of {id}");
        }
        assert!(state.outputs.join("bystander").exists());
        assert!(state.pictures.join("bystander").exists());
        assert!(drafts.join("thread-bystander.json").exists());
        assert!(state.attachments.join("b1.json").exists());
        let side: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(side_file(&state)).unwrap()).unwrap();
        let left: Vec<&String> = side.as_object().unwrap().keys().collect();
        assert_eq!(left, ["bystander"]);
        // Asking again for what is gone deletes nothing more.
        assert!(delete_threads(app.clone(), vec!["lead".into()]).is_empty());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn delete_drops_a_summary_waiting_for_the_threads_that_went() {
        let (app, root) = with_threads(vec![thread("lead", "idle", &["l1"]), worker("w1", "lead", "idle", &["a1"]), thread("other", "idle", &["o1"])]);
        let state = app.state::<AppState>();
        {
            let mut store = state.store.lock().unwrap();
            store.save();
            for id in ["lead", "w1", "other"] {
                store.data.fresh_starts.insert(id.into(), format!("summary of {id}"));
            }
        }
        delete_threads(app.clone(), vec!["lead".into()]);
        let left: Vec<String> = state.store.lock().unwrap().data.fresh_starts.keys().cloned().collect();
        assert_eq!(left, ["other"]);
        // Saved: the index no longer carries them.
        let back = crate::store::Store::load(root.join("state.json"));
        assert_eq!(back.data.fresh_starts.keys().collect::<Vec<_>>(), ["other"]);
        assert_eq!(back.data.threads.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["other"]);
        assert!(!root.join("threads/lead.json").exists() && !root.join("threads/w1.json").exists());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn delete_without_side_chats_makes_no_side_file() {
        let (app, root) = with_threads(vec![thread("solo", "idle", &["m1"])]);
        let state = app.state::<AppState>();
        assert_eq!(delete_threads(app.clone(), vec!["solo".into()]), ["solo"]);
        assert!(!side_file(&state).exists());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn delete_lead_keeps_forks_and_shared_attachments() {
        // The lead's fork shares its first message; the worker's fork shares the worker's.
        let (app, root) = with_threads(vec![
            thread("lead", "idle", &["l1", "l2"]),
            worker("w1", "lead", "idle", &["a1", "a2"]),
            fork_of("leadfork", "lead", &["l1", "f1"]),
            fork_of("workerfork", "w1", &["a1", "g1"]),
        ]);
        let state = app.state::<AppState>();
        keep_files_for(&state, "lead", &["l1", "l2"]);
        keep_files_for(&state, "w1", &["a1", "a2"]);
        keep_files_for(&state, "leadfork", &["f1"]);
        keep_files_for(&state, "workerfork", &["g1"]);

        let mut deleted = delete_threads(app.clone(), vec!["lead".into()]);
        deleted.sort();
        assert_eq!(deleted, ["lead", "w1"]);
        assert_eq!(ids(&app), ["leadfork", "workerfork"]);
        for (m, kept) in [("l1", true), ("l2", false), ("a1", true), ("a2", false), ("f1", true), ("g1", true)] {
            assert_eq!(state.attachments.join(format!("{m}.json")).exists(), kept, "attachments of {m}");
        }
        for id in ["leadfork", "workerfork"] {
            assert!(state.outputs.join(id).exists() && state.pictures.join(id).exists(), "files of {id}");
        }
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn archive_lead_cascades_to_asked_workers_and_unarchives_together() {
        let (app, root) = with_threads(vec![
            thread("lead", "idle", &["l1"]),
            worker("w1", "lead", "idle", &["a1"]),
            worker("w2", "lead", "idle", &["a2"]),
            fork_of("leadfork", "lead", &["l1"]),
            fork_of("workerfork", "w1", &["a1"]),
            thread("bystander", "idle", &[]),
        ]);
        let mut put_away = archive_threads(app.clone(), vec!["lead".into()], true, None);
        put_away.sort();
        assert_eq!(put_away, ["lead", "w1", "w2"]);
        for id in ["lead", "w1", "w2"] {
            assert!(marks(&app, id).archived, "{id} archived");
        }
        for id in ["leadfork", "workerfork", "bystander"] {
            assert!(!marks(&app, id).archived, "{id} left alone");
        }
        // A worker alone takes no one with it, and a name not there is passed over.
        assert_eq!(archive_threads(app.clone(), vec!["workerfork".into(), "gone".into()], true, None), ["workerfork"]);
        let mut back = archive_threads(app.clone(), vec!["lead".into()], false, None);
        back.sort();
        assert_eq!(back, ["lead", "w1", "w2"]);
        for id in ["lead", "w1", "w2", "leadfork", "bystander"] {
            assert!(!marks(&app, id).archived, "{id} back");
        }
        assert!(marks(&app, "workerfork").archived, "the fork stays where it was put");
        let _ = std::fs::remove_dir_all(root);
    }

    fn away(mut t: Thread) -> Thread {
        t.marks.archived = true;
        t.marks.archived_at = Some(1);
        t
    }

    #[test]
    fn what_goes_on_brings_back_its_own_manager_and_workers_only() {
        let threads = vec![
            away(thread("lead", "idle", &[])),
            away(worker("w1", "lead", "idle", &[])),
            away(worker("w2", "lead", "idle", &[])),
            worker("open", "lead", "idle", &[]),
            away(fork_of("leadfork", "lead", &[])),
            away(fork_of("workerfork", "w1", &[])),
            away(thread("bystander", "idle", &[])),
        ];
        assert_eq!(coming_back(&threads, "lead", true), ["lead", "w1", "w2"]);
        assert_eq!(coming_back(&threads, "w1", true), ["w1", "lead"], "not the other worker");
        assert_eq!(coming_back(&threads, "open", false), ["lead"], "a worker brought back alone brings its manager");
        assert_eq!(coming_back(&threads, "leadfork", true), ["leadfork"]);
        assert_eq!(coming_back(&threads, "workerfork", true), ["workerfork"]);
        assert!(coming_back(&threads, "gone", false).is_empty());
        // A manager that was not archived leaves a worker where the user put it.
        let threads = vec![thread("lead", "idle", &[]), away(worker("w1", "lead", "idle", &[]))];
        assert!(coming_back(&threads, "lead", false).is_empty());
        // Two that name each other end the walk.
        let threads = vec![away(worker("a", "b", "idle", &[])), away(worker("b", "a", "idle", &[]))];
        assert_eq!(coming_back(&threads, "a", true), ["a", "b"]);
    }

    /// The report of a worker stopped as its manager is put away starts no turn of the manager's,
    /// which would bring both back at once.
    #[test]
    fn a_manager_put_away_with_a_worker_at_work_stays_away() {
        let mut lead = thread("lead", "idle", &["l1"]);
        lead.team = Some(crate::team::Lead::new());
        let (app, root) = with_threads(vec![lead, worker("w1", "lead", "working", &["a1"])]);
        archive_threads(app.clone(), vec!["lead".into()], true, None);
        let owes = {
            let state = app.state::<AppState>();
            let store = state.store.lock().unwrap();
            store.data.threads.iter().any(|t| t.id == "w1" && !busy(t) && t.asked.as_ref().unwrap().owes)
        };
        assert!(owes, "the stopped worker has a report to give");
        assert_eq!(crate::team::tick(&app), 0);
        assert!(marks(&app, "lead").archived && marks(&app, "w1").archived);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn archive_returns_only_what_it_changed_so_undo_keeps_an_earlier_archive() {
        let (app, root) = with_threads(vec![
            thread("lead", "idle", &[]),
            worker("old", "lead", "idle", &[]),
            worker("live", "lead", "idle", &[]),
        ]);
        assert_eq!(archive_threads(app.clone(), vec!["old".into()], true, None), ["old"]);
        // The lead and its active Worker change; the one archived before does not.
        assert_eq!(archive_threads(app.clone(), vec!["lead".into()], true, None), ["lead", "live"]);
        // Undo, as the window does it, with what came back.
        assert_eq!(archive_threads(app.clone(), vec!["lead".into(), "live".into()], false, Some(true)), ["lead", "live"]);
        assert!(!marks(&app, "lead").archived && !marks(&app, "live").archived);
        assert!(marks(&app, "old").archived, "archived earlier, it stays archived");
        // Archiving what is already archived changes nothing.
        assert!(archive_threads(app.clone(), vec!["old".into()], true, None).is_empty());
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
