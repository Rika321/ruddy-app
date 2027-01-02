//! `/export`: a thread written out as Markdown, to a file the user picks. It is Ruddy's
//! own record that is written, so every agent's threads export the same way.

use crate::model::{Item, Thread};
use crate::{agents, agy, dsh, grok, loops, pi, AppState};
use serde::Serialize;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager, Runtime};

/// What people call the agent a thread runs on.
fn agent_name(agent: &str) -> &str {
    match agent {
        "claude" => "Claude Code",
        "codex" => "Codex",
        agy::ID => agy::NAME,
        grok::ID => grok::NAME,
        dsh::ID => dsh::NAME,
        pi::ID => pi::NAME,
        other => other,
    }
}

/// The thread as Markdown: its title, then each message under who said it. What the agent
/// did is a list of its steps, and what Ruddy noted is in italics. Approvals are left out.
pub fn markdown(thread: &Thread) -> String {
    let agent = agent_name(&thread.agent);
    let mut out = format!("# {}\n", one_line(&thread.title));
    // Whether the agent has the floor, whether its heading was only just written, and
    // whether the last thing written was one of its steps.
    let (mut agents_turn, mut fresh, mut listing) = (false, false, false);
    for item in &thread.items {
        match item {
            Item::User { text, attachments, lead, by, .. } => {
                let who = match by.as_deref() {
                    Some(loops::BY) => "You, sent again by the loop",
                    // The brief Ruddy wrote for an agent it asked, and the reports that came back.
                    Some("ruddy") => "Ruddy",
                    Some("team") => "Reports to Ruddy",
                    Some(crate::team::CHANGE) => "You changed the swarm, and Ruddy was told",
                    _ => "You",
                };
                out.push_str(&format!("\n## {who}\n\n"));
                let said = match lead {
                    Some(lead) => format!("{lead} {text}"),
                    None => text.clone(),
                };
                if !said.trim().is_empty() {
                    out.push_str(said.trim());
                    out.push('\n');
                }
                for file in attachments {
                    out.push_str(&format!("\n_Attached: {}_\n", one_line(&file.name)));
                }
                (agents_turn, fresh, listing) = (false, false, false);
            }
            // What the agent thought is not part of what it said or did.
            Item::Thought { .. } => {}
            Item::Text { text, .. } | Item::Tool { summary: text, .. } => {
                if !agents_turn {
                    out.push_str(&format!("\n## {agent}\n\n"));
                    (agents_turn, fresh, listing) = (true, true, false);
                }
                let step = matches!(item, Item::Tool { .. });
                // Paragraphs stand apart; the steps of one stretch of work are one list.
                if !fresh && !(step && listing) {
                    out.push('\n');
                }
                if step {
                    out.push_str(&format!("- {}\n", one_line(text)));
                } else {
                    out.push_str(text.trim());
                    out.push('\n');
                }
                (fresh, listing) = (false, step);
            }
            Item::Notice { text, .. } => {
                out.push_str(&format!("\n_{}_\n", one_line(text)));
                (fresh, listing) = (false, false);
            }
            Item::Asked { name, agent, .. } => {
                out.push_str(&format!("\n_Asked {} for {}_\n", agent_name(agent), one_line(name)));
                (fresh, listing) = (false, false);
            }
            Item::Background { what, .. } => {
                out.push_str(&format!("\n_Left running in the background: {}_\n", one_line(what)));
                (fresh, listing) = (false, false);
            }
            Item::Checklist { steps, .. } => {
                out.push('\n');
                for step in steps {
                    let mark = if step.status == crate::model::TodoState::Done { "x" } else { " " };
                    out.push_str(&format!("- [{mark}] {}\n", one_line(&step.title)));
                }
                (fresh, listing) = (false, false);
            }
            Item::Approval { .. } | Item::Woke { .. } => {}
        }
    }
    out
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A file name for the thread: its title without what a file name cannot hold.
pub fn file_name(title: &str) -> String {
    let kept: String = title.chars().map(|c| if c.is_alphanumeric() || "-_ ".contains(c) { c } else { ' ' }).collect();
    let name: String = one_line(&kept).chars().take(60).collect();
    let name = name.trim();
    format!("{}.md", if name.is_empty() { "Thread" } else { name })
}

/// What an export saved, for the line that says so: the file, the same put shortly
/// (`~/…`), and the app macOS opens it with, when it says.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Saved {
    pub path: String,
    pub shown: String,
    pub app: Option<String>,
}

/// The files exported since Ruddy started: the only ones `open_export` opens.
static SAVED: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// Asks where to save the thread, and writes it there. `None` if the user did not pick a place.
#[tauri::command(async)]
pub fn export_thread<R: Runtime>(app: AppHandle<R>, thread_id: String) -> Result<Option<Saved>, String> {
    use tauri_plugin_dialog::DialogExt;
    let thread = {
        let state = app.state::<AppState>();
        let store = state.store.lock().unwrap();
        store.data.threads.iter().find(|t| t.id == thread_id).cloned().ok_or("That thread is no longer there.")?
    };
    let picked = app.dialog().file().set_title("Export thread").set_file_name(file_name(&thread.title)).add_filter("Markdown", &["md"]).blocking_save_file();
    let Some(picked) = picked else {
        return Ok(None);
    };
    let path = picked.into_path().map_err(|err| format!("Ruddy cannot write there: {err}"))?;
    std::fs::write(&path, markdown(&thread)).map_err(|err| format!("Could not save the file: {err}"))?;
    {
        let mut saved = SAVED.lock().unwrap();
        if !saved.contains(&path) {
            saved.push(path.clone());
        }
    }
    Ok(Some(Saved { path: path.to_string_lossy().into_owned(), shown: agents::short_path(&path), app: opener_of(&path) }))
}

/// Opens a file an export saved, in the app macOS opens it with.
#[tauri::command(async)]
pub fn open_export<R: Runtime>(app: AppHandle<R>, path: String) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    let path = PathBuf::from(path);
    let saved = SAVED.lock().unwrap().contains(&path);
    may_open(&path, saved)?;
    app.opener().open_path(path.to_string_lossy(), None::<&str>).map_err(|err| format!("Could not open {}: {err}", name_of(&path)))
}

/// Only a file saved by an export since Ruddy started, still a Markdown file where it was put.
/// Anything else could be a file that runs when opened (a `.command`, or a link to one).
fn may_open(path: &Path, saved: bool) -> Result<(), String> {
    if !saved {
        return Err("Ruddy opens only the files it exported.".into());
    }
    let plain = fs::symlink_metadata(path).is_ok_and(|meta| meta.is_file());
    if !plain {
        return Err(format!("{} is no longer there.", name_of(path)));
    }
    let markdown = path.extension().and_then(|ending| ending.to_str()).is_some_and(|ending| ending.eq_ignore_ascii_case("md"));
    if !markdown {
        return Err(format!("{} is not a Markdown file, so Ruddy does not open it.", name_of(path)));
    }
    Ok(())
}

fn name_of(path: &Path) -> String {
    path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_else(|| "The file".into())
}

/// The app macOS opens the file with, by name. Asked of AppKit through JavaScript for
/// Automation, which needs no crate; given up after a few seconds.
fn opener_of(path: &Path) -> Option<String> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    const ASK: &str = "function run(argv) { ObjC.import('AppKit'); const app = $.NSWorkspace.sharedWorkspace.URLForApplicationToOpenURL($.NSURL.fileURLWithPath(argv[0])); return app.isNil() ? '' : ObjC.unwrap(app.path); }";
    let mut child = crate::sys::command("/usr/bin/osascript")
        .args(["-l", "JavaScript", "-e", ASK])
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let patience = Instant::now() + Duration::from_secs(3);
    while matches!(child.try_wait(), Ok(None)) {
        if Instant::now() > patience {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let mut out = String::new();
    child.stdout.take()?.read_to_string(&mut out).ok()?;
    app_name(out.trim())
}

/// `/Applications/Google Chrome.app` as `Google Chrome`.
fn app_name(bundle: &str) -> Option<String> {
    let name = Path::new(bundle).file_stem()?.to_str()?.trim();
    (!name.is_empty()).then(|| name.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_thread_is_written_out_under_who_said_what() {
        let thread: Thread = serde_json::from_value(json!({
            "id": "t", "projectId": "p", "title": " Fix the\nlogin bug ", "agent": "codex", "sessionId": null, "parentId": null,
            "createdAt": 0, "lastActiveAt": 0, "status": "idle", "items": [
                { "kind": "user", "id": "1", "at": 0, "text": "Why does login fail?", "attachments": [{ "kind": "text", "name": "Pasted text", "detail": "2 lines", "thumb": null }] },
                { "kind": "tool", "id": "2", "at": 0, "name": "Read", "summary": "Read src/login.rs", "state": "ok" },
                { "kind": "tool", "id": "3", "at": 0, "name": "Bash", "summary": "Ran cargo\ntest", "state": "error" },
                { "kind": "text", "id": "4", "at": 0, "text": "The token is read before it is set.\n\nI can fix that." },
                { "kind": "approval", "id": "5", "at": 0, "tool": "Bash", "title": "Run it", "detail": "", "canAlways": false, "state": "allowed" },
                { "kind": "text", "id": "6", "at": 0, "text": "Done." },
                { "kind": "notice", "id": "7", "at": 0, "text": "Stopped." },
                { "kind": "user", "id": "8", "at": 0, "text": "check the build", "lead": "/loop 5m" },
                { "kind": "text", "id": "9", "at": 0, "text": "It builds." },
                { "kind": "user", "id": "10", "at": 0, "text": "check the build", "by": "loop" },
            ],
        }))
        .unwrap();
        let expected = "# Fix the login bug\n\
            \n## You\n\nWhy does login fail?\n\n_Attached: Pasted text_\n\
            \n## Codex\n\n- Read src/login.rs\n- Ran cargo test\n\nThe token is read before it is set.\n\nI can fix that.\n\nDone.\n\
            \n_Stopped._\n\
            \n## You\n\n/loop 5m check the build\n\
            \n## Codex\n\nIt builds.\n\
            \n## You, sent again by the loop\n\ncheck the build\n";
        assert_eq!(markdown(&thread), expected);
    }

    #[test]
    fn a_title_becomes_a_file_name() {
        assert_eq!(file_name("Fix the login bug"), "Fix the login bug.md");
        assert_eq!(file_name("a/b: c?  \"d\" ../e"), "a b c d e.md");
        assert_eq!(file_name("你能画一个鹈鹕俯冲捕鱼的gif吗？"), "你能画一个鹈鹕俯冲捕鱼的gif吗.md");
        assert_eq!(file_name(" /// "), "Thread.md");
        assert_eq!(file_name(&"long ".repeat(40)).chars().count(), 59 + 3);
    }

    #[cfg(unix)]
    #[test]
    fn only_a_markdown_file_an_export_saved_opens() {
        let dir = std::env::temp_dir().join(format!("ruddy-export-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let (note, script, link) = (dir.join("Good.md"), dir.join("Good.command"), dir.join("Link.md"));
        fs::write(&note, "# Good\n").unwrap();
        fs::write(&script, "echo hi\n").unwrap();
        let _ = fs::remove_file(&link);
        std::os::unix::fs::symlink(&script, &link).unwrap();

        assert_eq!(may_open(&note, true), Ok(()));
        assert_eq!(may_open(&note, false), Err("Ruddy opens only the files it exported.".into()));
        assert_eq!(may_open(&script, true), Err("Good.command is not a Markdown file, so Ruddy does not open it.".into()));
        assert_eq!(may_open(&link, true), Err("Link.md is no longer there.".into()));
        assert_eq!(may_open(&dir.join("Moved.md"), true), Err("Moved.md is no longer there.".into()));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_app_is_named_by_its_bundle() {
        assert_eq!(app_name("/Applications/Google Chrome.app").as_deref(), Some("Google Chrome"));
        assert_eq!(app_name("/System/Applications/TextEdit.app").as_deref(), Some("TextEdit"));
        assert_eq!(app_name(""), None);
    }

    /// Asks this Mac which app opens Markdown. Run by hand: the answer is the Mac's own.
    #[test]
    #[ignore]
    fn this_mac_names_the_app_for_markdown() {
        let note = std::env::temp_dir().join(format!("ruddy-opener-{}.md", std::process::id()));
        fs::write(&note, "# Note\n").unwrap();
        let app = opener_of(&note);
        fs::remove_file(&note).unwrap();
        eprintln!("opens with: {app:?}");
        assert!(app.is_some());
    }
}
