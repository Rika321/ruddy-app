//! Apps an agent may use on the computer without asking again.
//!
//! Codex's computer use asks before every step it takes in an app: each look, click and key.
//! Ruddy asks the user once per app instead, as Codex's own app and Claude do, and keeps the
//! answer: for one thread, with that thread (`Marks::apps`), or for every thread, in the app
//! data folder (`computer/allowed.json`). Ruddy answers the app's later steps itself.

use crate::{update_thread, AppState};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use tauri::{AppHandle, Emitter, Manager, Runtime};

/// An app on the computer, as an agent named it and as the Finder names it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct App {
    /// What the agent named it by: a bundle id such as `com.apple.Preview`, a path or a name.
    pub id: String,
    /// Its name as people know it: "QuickTime Player".
    pub name: String,
}

/// The id that stands for every app: a thread whose agent has full control has it.
pub const EVERY: &str = "*";

impl App {
    /// Every app on the computer.
    pub fn every() -> App {
        App { id: EVERY.into(), name: "Every app".into() }
    }

    /// The app an agent named, with its name looked up.
    pub fn named(id: &str) -> App {
        let id = id.trim();
        App { id: id.to_string(), name: name_of(id) }
    }

    /// The same app, named one way or the other.
    pub fn same(&self, other: &App) -> bool {
        self.id == EVERY || other.id == EVERY || self.id.eq_ignore_ascii_case(&other.id) || self.name.eq_ignore_ascii_case(&other.name)
    }
}

/// Whether a tool server is one an agent uses the computer through. Codex's is `cua_repl`.
pub fn is_computer(server: &str) -> bool {
    matches!(server, "cua_repl" | "node_repl" | "computer-use" | "computer_use")
}

/// A name for the app an agent named. A bundle id is looked up with Spotlight, once;
/// a path gives its file name, and a name is shown as it is.
pub fn name_of(id: &str) -> String {
    static NAMES: LazyLock<Mutex<HashMap<String, String>>> = LazyLock::new(Default::default);
    let id = id.trim();
    if let Some(name) = NAMES.lock().unwrap().get(id) {
        return name.clone();
    }
    let name = look_up(id);
    NAMES.lock().unwrap().insert(id.to_string(), name.clone());
    name
}

fn look_up(id: &str) -> String {
    let stem = |path: &str| path.trim_end_matches('/').rsplit('/').next().unwrap_or(path).trim_end_matches(".app").to_string();
    if id.contains('/') {
        return stem(id);
    }
    if let Some(bare) = id.strip_suffix(".app") {
        return bare.to_string();
    }
    let bundle = id.matches('.').count() >= 2 && id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'));
    if !bundle {
        return id.to_string();
    }
    if !cfg!(target_os = "macos") {
        return id.rsplit('.').next().unwrap_or(id).to_string();
    }
    let found = crate::sys::command("/usr/bin/mdfind")
        .arg(format!("kMDItemCFBundleIdentifier == '{id}'"))
        .output()
        .map(|out| String::from_utf8_lossy(&out.stdout).into_owned())
        .unwrap_or_default();
    let mut paths: Vec<&str> = found.lines().filter(|line| line.ends_with(".app")).collect();
    // The copy people open, before one inside another app or in a build folder.
    paths.sort_by_key(|path| (!(path.starts_with("/Applications/") || path.starts_with("/System/Applications/")), path.matches('/').count()));
    match paths.first() {
        Some(path) => stem(path),
        None => id.rsplit('.').next().unwrap_or(id).to_string(),
    }
}

/// A step an agent took in an app, as a line in the thread: "Pressed a key in Preview".
pub fn step(tool: &str, app: &str) -> String {
    match tool {
        "get_app_state" => format!("Looked at {app}"),
        "click" => format!("Clicked in {app}"),
        "drag" => format!("Dragged in {app}"),
        "paste" => format!("Pasted in {app}"),
        "perform_secondary_action" => format!("Used an action in {app}"),
        "press_key" => format!("Pressed a key in {app}"),
        "scroll" => format!("Scrolled in {app}"),
        "select_text" => format!("Selected text in {app}"),
        "set_value" => format!("Set a value in {app}"),
        "type_text" => format!("Typed in {app}"),
        _ => format!("Used {app}"),
    }
}

/// The step an agent asks to take first, for the card that asks for the app: "Press a key".
pub fn first_step(tool: &str) -> String {
    let said = match tool {
        "get_app_state" => "Look at its window",
        "click" => "Click",
        "drag" => "Drag",
        "paste" => "Paste",
        "perform_secondary_action" => "Use an action",
        "press_key" => "Press a key",
        "scroll" => "Scroll",
        "select_text" => "Select text",
        "set_value" => "Set a value",
        "type_text" => "Type",
        other => {
            let words = other.replace('_', " ");
            let mut chars = words.chars();
            return match chars.next() {
                Some(first) => first.to_uppercase().chain(chars).collect(),
                None => String::new(),
            };
        }
    };
    said.to_string()
}

/// Where the apps every thread may use are kept.
fn file(state: &AppState) -> PathBuf {
    state.attachments.with_file_name("computer").join("allowed.json")
}

#[derive(Default, Serialize, Deserialize)]
struct Kept {
    #[serde(default)]
    always: Vec<App>,
}

fn read(file: &Path) -> Vec<App> {
    fs::read_to_string(file).ok().and_then(|text| serde_json::from_str::<Kept>(&text).ok()).unwrap_or_default().always
}

fn write(file: &Path, always: &[App]) -> Result<(), String> {
    let text = serde_json::to_string_pretty(&Kept { always: always.to_vec() }).map_err(|err| err.to_string())?;
    // Written beside the file and moved into place, so the list is never left half written.
    let part = file.with_extension("json.part");
    file.parent()
        .map_or(Ok(()), fs::create_dir_all)
        .and_then(|_| fs::write(&part, text))
        .and_then(|_| fs::rename(&part, file))
        .map_err(|err| format!("Could not write {}: {err}", file.display()))
}

/// The apps every thread may use without asking.
pub fn always<R: Runtime>(app: &AppHandle<R>) -> Vec<App> {
    read(&file(&app.state::<AppState>()))
}

/// What a thread may use without asking: the apps allowed for it, and the ones always allowed.
pub fn allowed<R: Runtime>(app: &AppHandle<R>, thread_id: &str) -> Vec<App> {
    let mut all = {
        let state = app.state::<AppState>();
        let store = state.store.lock().unwrap();
        store.data.threads.iter().find(|t| t.id == thread_id).map(|t| t.marks.apps.clone()).unwrap_or_default()
    };
    for kept in always(app) {
        if !all.iter().any(|one| one.same(&kept)) {
            all.push(kept);
        }
    }
    all
}

/// Lets a thread use an app from now on.
pub fn allow_in_thread<R: Runtime>(app: &AppHandle<R>, thread_id: &str, allowed: App) {
    update_thread(app, thread_id, true, |thread| {
        if !thread.marks.apps.iter().any(|one| one.same(&allowed)) {
            thread.marks.apps.push(allowed);
        }
    });
}

/// Lets every thread use an app from now on.
pub fn allow_always<R: Runtime>(app: &AppHandle<R>, allowed: App) -> Result<(), String> {
    let file = file(&app.state::<AppState>());
    let mut all = read(&file);
    if !all.iter().any(|one| one.same(&allowed)) {
        all.push(allowed);
        write(&file, &all)?;
    }
    let _ = app.emit("ruddy:always-apps", &all);
    Ok(())
}

/// The apps every thread may use without asking.
#[tauri::command]
pub fn always_apps<R: Runtime>(app: AppHandle<R>) -> Vec<App> {
    always(&app)
}

/// Stops letting an app be used without asking: in one thread, or in every thread when no
/// thread is named. A step it asks for next is asked of the user again.
#[tauri::command]
pub fn forget_app<R: Runtime>(app: AppHandle<R>, thread_id: Option<String>, id: String) -> Result<(), String> {
    match thread_id {
        Some(thread_id) => update_thread(&app, &thread_id, true, |thread| thread.marks.apps.retain(|one| one.id != id)),
        None => {
            let file = file(&app.state::<AppState>());
            let mut all = read(&file);
            all.retain(|one| one.id != id);
            write(&file, &all)?;
            let _ = app.emit("ruddy:always-apps", &all);
        }
    }
    crate::codex::apps_changed(&app);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_app_is_the_same_as_any_one() {
        let preview = App { id: "com.apple.Preview".into(), name: "Preview".into() };
        assert!(App::every().same(&preview) && preview.same(&App::every()));
        assert!(!preview.same(&App { id: "org.blenderfoundation.blender".into(), name: "Blender".into() }));
    }

    #[test]
    fn an_app_is_named_as_people_know_it() {
        assert_eq!(name_of("/Applications/Blender.app"), "Blender");
        assert_eq!(name_of("Blender.app"), "Blender");
        assert_eq!(name_of("QuickTime Player"), "QuickTime Player");
        // An id Spotlight does not know keeps its last part.
        assert_eq!(name_of("dev.ruddy.no-such-app-here"), "no-such-app-here");
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn a_bundle_id_is_looked_up() {
        // Every Mac has QuickTime Player, unless Spotlight is off.
        let name = name_of("com.apple.QuickTimePlayerX");
        assert!(name == "QuickTime Player" || name == "QuickTimePlayerX", "{name}");
    }

    #[test]
    fn the_same_app_by_either_name() {
        let by_id = App { id: "com.apple.Preview".into(), name: "Preview".into() };
        assert!(by_id.same(&App { id: "Preview".into(), name: "Preview".into() }));
        assert!(by_id.same(&App { id: "COM.APPLE.PREVIEW".into(), name: "x".into() }));
        assert!(!by_id.same(&App { id: "com.apple.finder".into(), name: "Finder".into() }));
    }

    #[test]
    fn steps_read_as_words() {
        assert_eq!(step("press_key", "QuickTime Player"), "Pressed a key in QuickTime Player");
        assert_eq!(step("get_app_state", "Preview"), "Looked at Preview");
        assert_eq!(step("something_new", "Preview"), "Used Preview");
        assert_eq!(first_step("press_key"), "Press a key");
        assert_eq!(first_step("start_audio_recording"), "Start audio recording");
    }

    #[test]
    fn an_app_is_kept_for_a_thread_or_for_every_thread_and_taken_back() {
        let (app, root) = crate::e2e::app_with_a_project();
        let thread = |id: &str| -> crate::model::Thread {
            serde_json::from_value(serde_json::json!({
                "id": id, "projectId": "p", "title": id, "agent": "codex", "sessionId": null,
                "parentId": null, "createdAt": 0, "lastActiveAt": 0, "status": "idle", "items": []
            }))
            .unwrap()
        };
        app.state::<AppState>().store.lock().unwrap().data.threads.extend([thread("one"), thread("two")]);
        let names = |list: Vec<App>| list.into_iter().map(|one| one.name).collect::<Vec<_>>();
        let preview = App { id: "com.apple.Preview".into(), name: "Preview".into() };
        let player = App { id: "com.apple.QuickTimePlayerX".into(), name: "QuickTime Player".into() };

        // For a thread: kept with that thread, once however often it is allowed.
        allow_in_thread(&app, "one", preview.clone());
        allow_in_thread(&app, "one", App { id: "Preview".into(), name: "Preview".into() });
        assert_eq!(names(allowed(&app, "one")), ["Preview"]);
        assert!(allowed(&app, "two").is_empty());
        let saved = {
            let state = app.state::<AppState>();
            let store = state.store.lock().unwrap();
            serde_json::to_value(store.data.threads.iter().find(|t| t.id == "one").unwrap()).unwrap()
        };
        assert_eq!(saved["apps"], serde_json::json!([{ "id": "com.apple.Preview", "name": "Preview" }]));

        // For every thread: kept in the app's folder, and every thread may use it.
        allow_always(&app, player.clone()).unwrap();
        assert_eq!(names(always_apps(app.clone())), ["QuickTime Player"]);
        assert_eq!(names(allowed(&app, "one")), ["Preview", "QuickTime Player"]);
        assert_eq!(names(allowed(&app, "two")), ["QuickTime Player"]);
        assert!(file(&app.state::<AppState>()).exists());

        // Taken back: from the thread, then from every thread.
        forget_app(app.clone(), Some("one".into()), preview.id.clone()).unwrap();
        assert_eq!(names(allowed(&app, "one")), ["QuickTime Player"]);
        forget_app(app.clone(), None, player.id.clone()).unwrap();
        assert!(allowed(&app, "one").is_empty() && always_apps(app.clone()).is_empty());
        // The test's own folder, and nothing above it.
        assert!(root.file_name().and_then(|name| name.to_str()).is_some_and(|name| name.starts_with("ruddy-e2e-")), "{}", root.display());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn the_always_list_survives_a_bad_file() {
        let dir = std::env::temp_dir().join(format!("ruddy-apps-{}", crate::model::new_id()));
        let file = dir.join("allowed.json");
        assert!(read(&file).is_empty());
        write(&file, &[App { id: "com.apple.Preview".into(), name: "Preview".into() }]).unwrap();
        assert_eq!(read(&file).len(), 1);
        fs::write(&file, "not json").unwrap();
        assert!(read(&file).is_empty());
        let _ = fs::remove_dir_all(&dir);
    }
}
