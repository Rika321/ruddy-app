//! Apps an agent may use on the computer without asking again.
//!
//! Codex's computer use asks before every step it takes in an app: each look, click and key.
//! Ruddy asks the user once per app instead, as Codex's own app and Claude do, and keeps the
//! answer: for one thread, with that thread (`Marks::apps`), or for every thread, in the app
//! data folder (`computer/allowed.json`). Ruddy answers the app's later steps itself.

use crate::{update_thread, AppState};
use serde::{Deserialize, Serialize};
use serde_json::Value;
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

/// The plugin of Codex's that holds its computer use, as `config.toml` names it.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const CUA_PLUGIN: &str = "unified-computer-use@openai-bundled";

/// Whether Codex can use this Mac's apps, through what ChatGPT.app installs for it, and what to
/// say of it in Settings.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CodexComputerUse {
    pub ready: bool,
    pub label: String,
    pub detail: String,
}

impl CodexComputerUse {
    fn new(ready: bool, label: &str, detail: &str) -> CodexComputerUse {
        CodexComputerUse { ready, label: label.into(), detail: detail.into() }
    }
}

/// Whether Codex can use this computer's apps now. Where it can, a Codex run works the user's
/// Chrome as one of them and is not given Claude's extension for it (`chrome.rs`).
/// `RUDDY_CODEX_CUA=off` turns it off, and so does `RUDDY_CHROME_TEST=1`, whose tests are of
/// that extension.
#[cfg(target_os = "macos")]
pub fn codex_computer_use() -> CodexComputerUse {
    let set = |name: &str| std::env::var(name).ok();
    if cua_turned_off(set("RUDDY_CODEX_CUA").as_deref(), set("RUDDY_CHROME_TEST").as_deref()) {
        return CodexComputerUse::new(false, "Off", "Turned off for this run of Ruddy.");
    }
    let codex_home = std::env::var_os("CODEX_HOME")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .or_else(|| crate::sys::home_var().map(|home| PathBuf::from(home).join(".codex")));
    match codex_home {
        Some(codex_home) => detect_codex_computer_use(&codex_home, Path::new("/Applications/ChatGPT.app")),
        None => CodexComputerUse::new(false, "Not ready", "Could not find the home folder."),
    }
}

#[cfg(not(target_os = "macos"))]
pub fn codex_computer_use() -> CodexComputerUse {
    CodexComputerUse::new(false, "macOS only", "Codex desktop control requires macOS.")
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn cua_turned_off(codex_cua: Option<&str>, chrome_test: Option<&str>) -> bool {
    codex_cua.is_some_and(|value| value.trim().eq_ignore_ascii_case("off")) || chrome_test == Some("1")
}

/// As `codex_computer_use`, from Codex's own folder and where ChatGPT.app would be. Ready means
/// that everything a run would need is there: the plugin is on, the program of its `cua_repl`
/// server exists, and so does the service that program works the apps through. A run that is told
/// it is ready gets no other way to the user's Chrome, so anything in doubt is not ready.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn detect_codex_computer_use(codex_home: &Path, chatgpt_app: &Path) -> CodexComputerUse {
    let enabled = fs::read_to_string(codex_home.join("config.toml")).is_ok_and(|config| plugin_enabled(&config, CUA_PLUGIN));
    let server = cua_server(codex_home);
    let program = server.as_ref().is_some_and(|server| {
        server["command"].as_str().map(|command| Path::new(command.trim())).is_some_and(|command| command.is_absolute() && command.is_file())
    });
    let ready = enabled
        && program
        && server.as_ref().is_some_and(|server| server["enabled"] != false && cua_service(server, codex_home).is_file());
    if ready {
        CodexComputerUse::new(true, "Ready", "via ChatGPT.app")
    } else if !chatgpt_app.exists() && !program {
        CodexComputerUse::new(false, "Needs ChatGPT.app", "Install ChatGPT.app and enable Computer Use once.")
    } else {
        CodexComputerUse::new(false, "Enable in ChatGPT.app", "Open ChatGPT.app and enable Computer Use once.")
    }
}

/// The `cua_repl` server as the newest version of the plugin that describes one has it. An older
/// version is only read when a newer one has no such server or cannot be read: where the newest
/// turns the server off, it is off.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn cua_server(codex_home: &Path) -> Option<Value> {
    let versions = codex_home.join("plugins").join("cache").join("openai-bundled").join("unified-computer-use");
    // By the numbers in the name, so that 26.1218 comes after 26.913.
    let mut found: Vec<(Vec<u64>, PathBuf)> = fs::read_dir(versions)
        .ok()?
        .flatten()
        .map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            (name.split(|c: char| !c.is_ascii_digit()).filter_map(|part| part.parse().ok()).collect(), entry.path())
        })
        .collect();
    found.sort_by(|a, b| b.cmp(a));
    found.into_iter().find_map(|(_, dir)| {
        let text = fs::read_to_string(dir.join(".mcp.json")).ok()?;
        let settings: Value = serde_json::from_str(&text).ok()?;
        settings["mcpServers"]["cua_repl"].is_object().then(|| settings["mcpServers"]["cua_repl"].clone())
    })
}

/// The service `cua_repl` works the apps through. It opens the one its settings name, whether or
/// not that is there, and looks in Codex's folder only when they name none.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn cua_service(server: &Value, codex_home: &Path) -> PathBuf {
    let app = match server["env"]["SKY_CUA_SERVICE_PATH"].as_str().map(str::trim).filter(|path| !path.is_empty()) {
        Some(named) => PathBuf::from(named),
        None => codex_home.join("computer-use").join("Codex Computer Use.app"),
    };
    app.join("Contents").join("MacOS").join("SkyComputerUseService")
}

/// Whether Codex's `config.toml` turns a plugin on: `enabled = true` in its own section,
/// `[plugins."<name>"]`, or the same key written out in another. A table written on one line,
/// which Codex does not write, is not read, and counts as off.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn plugin_enabled(config: &str, plugin: &str) -> bool {
    let mut section: Vec<String> = Vec::new();
    // Inside a string of several lines, which may hold what looks like a section.
    let mut within: Option<&str> = None;
    for line in config.trim_start_matches('\u{feff}').lines() {
        if let Some(quotes) = within {
            if line.contains(quotes) {
                within = None;
            }
            continue;
        }
        let line = without_comment(line).trim();
        if line.starts_with("[[") {
            section = vec![String::new()];
            continue;
        }
        if let Some(keys) = line.strip_prefix('[').and_then(|rest| rest.strip_suffix(']')).and_then(dotted) {
            section = keys;
            continue;
        }
        let Some((key, value)) = line.split_once('=') else { continue };
        let value = value.trim();
        within = ["\"\"\"", "'''"].into_iter().find(|quotes| value.strip_prefix(quotes).is_some_and(|rest| !rest.contains(quotes)));
        let Some(key) = dotted(key) else { continue };
        let whole = section.iter().chain(&key).map(String::as_str);
        if whole.eq(["plugins", plugin, "enabled"]) {
            return value == "true";
        }
    }
    false
}

/// A line of TOML up to its comment. A `#` in quotes starts none.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn without_comment(line: &str) -> &str {
    let mut quote = None;
    let mut escaped = false;
    for (at, c) in line.char_indices() {
        match quote {
            Some(_) if escaped => escaped = false,
            Some('"') if c == '\\' => escaped = true,
            Some(open) if c == open => quote = None,
            Some(_) => {}
            None if c == '#' => return &line[..at],
            None if c == '"' || c == '\'' => quote = Some(c),
            None => {}
        }
    }
    line
}

/// The parts of a TOML key: `plugins` and `a.b` for `plugins."a.b"`. None where it is not a key.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn dotted(key: &str) -> Option<Vec<String>> {
    let mut parts = Vec::new();
    let mut rest = key.trim();
    loop {
        let (part, after) = match rest.chars().next()? {
            quote @ ('"' | '\'') => rest[1..].split_once(quote)?,
            _ => {
                let end = rest.find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_')).unwrap_or(rest.len());
                if end == 0 {
                    return None;
                }
                rest.split_at(end)
            }
        };
        parts.push(part.to_string());
        let after = after.trim_start();
        if after.is_empty() {
            return Some(parts);
        }
        rest = after.strip_prefix('.')?.trim_start();
    }
}

/// What Codex is told where it can use the Mac's apps. The user's Chrome is one of them, so a run
/// told this is given no other way there. `hidden` says it has Ruddy's own browser too. The same
/// plugin's browser tabs are ruled out by name: they need Codex's own app.
pub fn codex_note(hidden: bool) -> String {
    let ordinary = if hidden {
        format!(
            " For an ordinary page that needs no sign-in, use the `{}` tools instead: that browser stays hidden and \
             never takes the focus from the user's windows.",
            crate::browser::SERVER
        )
    } else {
        String::new()
    };
    format!(
        "You have macOS Computer Use through `cua_repl`: `cua.getApp` controls the apps on this Mac. When the user asks \
         for their own browser or their Chrome, or when a page needs their sign-in, use \
         `cua.getApp(\"com.google.Chrome\")`: it is the user's own Chrome, signed in to their accounts. Ruddy handles \
         the approval for each app.{ordinary} Never use the browser-tab functions of `cua_repl` (`cua.listBrowsers`, \
         `cua.createBrowserTab`, `cua.listTabs`, `cua.getTab`): they work only inside the Codex app and fail here."
    )
}

/// Whether Codex can use this computer's apps, for Settings.
#[tauri::command]
pub fn codex_computer_use_status() -> CodexComputerUse {
    codex_computer_use()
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

    /// Codex's folder and ChatGPT.app as they are once computer use is on, in a folder of the test's own.
    struct Mac {
        root: PathBuf,
    }

    impl Mac {
        fn new() -> Mac {
            let mac = Mac { root: std::env::temp_dir().join(format!("ruddy-cua-{}", crate::model::new_id())) };
            mac.put(&mac.codex().join("config.toml"), "model = \"gpt-6.3-astra\"\n\n[plugins.\"unified-computer-use@openai-bundled\"]\nenabled = true\n");
            mac.put(&mac.program(), "");
            mac.put(&mac.service(), "");
            mac.version("26.1218.42203", &mac.server());
            mac
        }

        fn codex(&self) -> PathBuf {
            self.root.join("codex")
        }

        fn chatgpt(&self) -> PathBuf {
            self.root.join("ChatGPT.app")
        }

        fn program(&self) -> PathBuf {
            self.chatgpt().join("Contents/Resources/cua_node/bin/node_repl")
        }

        /// The service in Codex's own folder.
        fn service(&self) -> PathBuf {
            self.codex().join("computer-use/Codex Computer Use.app/Contents/MacOS/SkyComputerUseService")
        }

        fn server(&self) -> Value {
            serde_json::json!({
                "command": self.program(), "args": ["--require-browser-access"], "enabled": true,
                "env": { "SKY_CUA_SERVICE_PATH": self.codex().join("computer-use/Codex Computer Use.app") }
            })
        }

        fn put(&self, file: &Path, text: &str) {
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, text).unwrap();
        }

        fn mcp(&self, version: &str) -> PathBuf {
            self.codex().join("plugins/cache/openai-bundled/unified-computer-use").join(version).join(".mcp.json")
        }

        /// A version of the plugin, with its `cua_repl` server.
        fn version(&self, version: &str, server: &Value) {
            self.put(&self.mcp(version), &serde_json::json!({ "mcpServers": { "cua_repl": server } }).to_string());
        }

        fn config(&self, text: &str) {
            self.put(&self.codex().join("config.toml"), text);
        }

        fn is(&self) -> CodexComputerUse {
            detect_codex_computer_use(&self.codex(), &self.chatgpt())
        }
    }

    impl Drop for Mac {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    fn enable_it() -> CodexComputerUse {
        CodexComputerUse::new(false, "Enable in ChatGPT.app", "Open ChatGPT.app and enable Computer Use once.")
    }

    #[test]
    fn codex_can_use_the_mac_once_all_of_it_is_there() {
        let mac = Mac::new();
        assert_eq!(mac.is(), CodexComputerUse { ready: true, label: "Ready".into(), detail: "via ChatGPT.app".into() });
        assert_eq!(serde_json::to_value(mac.is()).unwrap(), serde_json::json!({ "ready": true, "label": "Ready", "detail": "via ChatGPT.app" }));

        // A server that names no service uses the one in Codex's folder, and one that does not say it is on is on.
        for env in [serde_json::json!({}), serde_json::json!({ "SKY_CUA_SERVICE_PATH": " " })] {
            mac.version("26.1218.42203", &serde_json::json!({ "command": mac.program(), "env": env }));
            assert!(mac.is().ready, "{env}");
        }
    }

    #[test]
    fn without_chatgpt_codex_needs_it() {
        let mac = Mac::new();
        fs::remove_dir_all(mac.chatgpt()).unwrap();
        let needs = CodexComputerUse::new(false, "Needs ChatGPT.app", "Install ChatGPT.app and enable Computer Use once.");
        assert_eq!(mac.is(), needs);
        // Nothing of Codex's there either.
        fs::remove_dir_all(mac.codex()).unwrap();
        assert_eq!(mac.is(), needs);
        // ChatGPT.app is there, without the program: it is only to be opened.
        fs::create_dir_all(mac.chatgpt()).unwrap();
        assert_eq!(mac.is(), enable_it());

        // ChatGPT.app somewhere else: its program is what counts.
        let mac = Mac::new();
        let elsewhere = mac.root.join("Other.app/node_repl");
        mac.put(&elsewhere, "");
        let mut server = mac.server();
        server["command"] = serde_json::json!(elsewhere);
        mac.version("26.1218.42203", &server);
        fs::remove_dir_all(mac.chatgpt()).unwrap();
        assert!(mac.is().ready);
        mac.config("");
        assert_eq!(mac.is(), enable_it());
    }

    #[test]
    fn without_its_service_codex_cannot_use_the_mac() {
        let mac = Mac::new();
        fs::remove_file(mac.service()).unwrap();
        assert_eq!(mac.is(), enable_it());
        // A folder in its place is no program.
        fs::create_dir_all(mac.service()).unwrap();
        assert_eq!(mac.is(), enable_it());

        // The service the settings name is the one that is used, so another does not make up for it.
        let mac = Mac::new();
        let mut server = mac.server();
        server["env"]["SKY_CUA_SERVICE_PATH"] = serde_json::json!(mac.root.join("Named.app"));
        mac.version("26.1218.42203", &server);
        assert_eq!(mac.is(), enable_it());
        mac.put(&mac.root.join("Named.app/Contents/MacOS/SkyComputerUseService"), "");
        assert!(mac.is().ready);
    }

    #[test]
    fn the_plugin_must_be_on_and_another_ones_being_on_does_not_count() {
        let mac = Mac::new();
        mac.config(
            "[plugins.\"browser@openai-bundled\"]\nenabled = true\n\n\
             [plugins.\"unified-computer-use@openai-bundled\"]\nenabled = false\n\n\
             [plugins.\"computer-use@openai-bundled\"]\nenabled = true\n",
        );
        assert_eq!(mac.is(), enable_it());
    }

    #[test]
    fn a_plugins_section_is_read_as_toml() {
        let on = |config: &str| plugin_enabled(config, CUA_PLUGIN);
        for config in [
            "[plugins.\"unified-computer-use@openai-bundled\"]\nenabled = true",
            "[plugins.'unified-computer-use@openai-bundled']\r\nenabled=true\r\n",
            "  [ plugins . \"unified-computer-use@openai-bundled\" ]  # computer use\n\n  # on\n\tenabled\t=\ttrue # yes\n",
            "[plugins.\"unified-computer-use@openai-bundled\"]\nnote = \"a # b\"\n\"enabled\" = true",
            "[plugins]\n\"unified-computer-use@openai-bundled\".enabled = true",
            "about = \"\"\"\n[plugins.\"unified-computer-use@openai-bundled\"]\nenabled = false\n\"\"\"\n[plugins.\"unified-computer-use@openai-bundled\"]\nenabled = true",
        ] {
            assert!(on(config), "{config}");
        }
        for config in [
            "",
            "enabled = true",
            "[plugins.\"unified-computer-use@openai-bundled\"]",
            "[plugins.\"unified-computer-use@openai-bundled\"]\nenabled = false # true",
            "[plugins.\"unified-computer-use@openai-bundled\"]\n# enabled = true",
            "[plugins.\"unified-computer-use@openai-bundled\"]\nenabled = \"true\"",
            "# [plugins.\"unified-computer-use@openai-bundled\"]\nenabled = true",
            // Another section follows, or one inside the plugin's own.
            "[plugins.\"unified-computer-use@openai-bundled\"]\n[plugins.\"visualize@openai-bundled\"]\nenabled = true",
            "[plugins.\"unified-computer-use@openai-bundled\".tools]\nenabled = true",
            "[plugins.\"unified-computer-use@openai-bundled\"]\n[[skills.config]]\nenabled = true",
            "[plugins.\"computer-use@openai-bundled\"]\nenabled = true",
            "[plugins.\"unified-computer-use@somewhere-else\"]\nenabled = true",
            // Words in the user's own instructions.
            "developer_instructions = \"\"\"\n[plugins.\"unified-computer-use@openai-bundled\"]\nenabled = true\n\"\"\"",
        ] {
            assert!(!on(config), "{config}");
        }
    }

    #[test]
    fn a_server_turned_off_is_off_and_the_newest_version_says() {
        let mac = Mac::new();
        let mut off = mac.server();
        off["enabled"] = serde_json::json!(false);
        mac.version("26.1218.42203", &off);
        assert_eq!(mac.is(), enable_it());
        // An older version that has it on does not count, though its name sorts after as words.
        mac.version("26.913.7", &mac.server());
        assert_eq!(mac.is(), enable_it());
        // A newer one does.
        mac.version("26.1219.1", &mac.server());
        assert!(mac.is().ready);
        // One that is not whole yet leaves it to the one before.
        mac.put(&mac.mcp("26.1220.1"), "{ \"mcpServers\": ");
        assert!(mac.is().ready);
    }

    #[test]
    fn settings_that_are_missing_or_broken_are_not_ready() {
        let mac = Mac::new();
        fs::remove_file(mac.codex().join("config.toml")).unwrap();
        assert_eq!(mac.is(), enable_it());
        mac.config("[plugins.\"unified-computer-use@openai-bundled\"\nenabled = true");
        assert_eq!(mac.is(), enable_it());

        for text in ["", "not json", "[]", "{}", "{\"mcpServers\":{}}", "{\"mcpServers\":{\"cua_repl\":true}}", "{\"mcpServers\":{\"cua_repl\":{}}}"] {
            let mac = Mac::new();
            mac.put(&mac.mcp("26.1218.42203"), text);
            assert_eq!(mac.is(), enable_it(), "{text}");
        }
        let mac = Mac::new();
        fs::remove_file(mac.mcp("26.1218.42203")).unwrap();
        assert_eq!(mac.is(), enable_it());
        // A program that is only a name is not one that is known to be there.
        mac.version("26.1218.42203", &serde_json::json!({ "command": "node_repl" }));
        assert_eq!(mac.is(), enable_it());
    }

    #[test]
    fn computer_use_can_be_turned_off_and_is_for_the_tests_in_the_users_chrome() {
        assert!(!cua_turned_off(None, None));
        assert!(cua_turned_off(Some("off"), None) && cua_turned_off(Some("OFF"), None));
        assert!(!cua_turned_off(Some("on"), None) && !cua_turned_off(Some(""), None));
        assert!(cua_turned_off(None, Some("1")) && !cua_turned_off(None, Some("0")));
    }

    #[test]
    fn codex_is_told_which_browser_is_which() {
        for hidden in [true, false] {
            let note = codex_note(hidden);
            assert!(note.contains("macOS Computer Use through `cua_repl`: `cua.getApp`"), "{note}");
            assert!(note.contains("asks for their own browser or their Chrome, or when a page needs their sign-in, use `cua.getApp(\"com.google.Chrome\")`"), "{note}");
            assert!(note.contains("Ruddy handles the approval for each app"), "{note}");
            assert!(note.contains("Never use the browser-tab functions of `cua_repl` (`cua.listBrowsers`, `cua.createBrowserTab`, `cua.listTabs`, `cua.getTab`)"), "{note}");
            assert!(note.contains("work only inside the Codex app and fail here"), "{note}");
            // The hidden browser is spoken of only where there is one, and Claude's extension never.
            assert_eq!(note.contains("use the `ruddy-browser` tools instead: that browser stays hidden"), hidden, "{note}");
            assert_eq!(note.contains("ruddy-browser"), hidden, "{note}");
            assert!(!note.contains("claude-in-chrome") && !note.contains("  "), "{note}");
        }
    }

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
