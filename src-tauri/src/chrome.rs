//! The user's own Chrome, for Claude Code runs. Ruddy's browser (`browser.rs`) is hidden
//! and starts empty, so a page that needs the user's sign-in shows its login form there.
//! Claude Code can drive the user's real Chrome itself when it starts with `--chrome`:
//! its "Claude in Chrome" tools (`mcp__claude-in-chrome__navigate` and the rest) reach the
//! Claude extension in that Chrome through the user's claude.ai sign-in, and work in a tab
//! group of their own there. Ruddy turns that on where the user has the extension and has not
//! turned it off in Settings, and words the steps and what they ask. No other agent gets it.
//!
//! Without the extension the flag would only cost: Claude Code tells the agent of those tools
//! all the same, in some 4,800 characters, and on each start writes its native-messaging file
//! into every Chromium browser's settings folder.
//!
//! Checked with Claude Code 2.1.326 and the Claude extension 1.0.109 (2026-12-02): with
//! `-p` and stream-json the tools are there from the start, connect on first use, and ask
//! over stdin and stdout like any other tool. Claude Code goes without them, and says
//! nothing, when the user signed in with an API key; a step then fails if the extension
//! is not connected.

use crate::browser;
use serde::Serialize;
use serde_json::Value;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

/// The name Claude Code gives the server: its tools are `mcp__claude-in-chrome__navigate` and so on.
pub const SERVER: &str = "claude-in-chrome";

/// The Claude extension, as Chrome's store names it. Claude Code 2.1.357 looks for the same one.
const EXTENSION: &str = "fcoeoabgfenejglbffodgkkbkcdhcgfn";

/// What a Claude Code run with both browsers is told of them.
const WHICH: &str = "ruddy-browser is hidden and signed in to nothing. For the user browser or a page needing their sign-in, use Claude in Chrome.";

/// Whether the user's Chrome may be used at all. `RUDDY_CHROME=off` turns it off.
pub fn on() -> bool {
    !std::env::var("RUDDY_CHROME").is_ok_and(|value| value.eq_ignore_ascii_case("off"))
}

/// Whether a Claude Code run gets the user's Chrome: `switched` is the switch in Settings.
/// Nothing of the user's browsers is looked at while it is off.
pub fn given(switched: bool) -> bool {
    switched && on() && extension() == Extension::Found
}

/// Claude Code's flags for a run's browsers. `hidden` is what Ruddy's own browser adds
/// (`browser::flags`), which is nothing while that browser is off or not ready. `chrome` says the
/// run gets the user's Chrome too (`given`). Only a run with both is told anything.
pub fn flags(mut hidden: Vec<String>, chrome: bool) -> Vec<String> {
    if !chrome {
        return hidden;
    }
    if !hidden.is_empty() {
        hidden.extend(["--append-system-prompt".into(), WHICH.into()]);
    }
    hidden.push("--chrome".into());
    hidden
}

/// Whether the Claude extension is in a browser of the user's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Extension {
    Found,
    Missing,
    /// The system would not let Ruddy look, and Claude Code has not seen it either.
    Unknown,
}

/// Looks for the Claude extension in the browsers Claude Code works with.
pub fn extension() -> Extension {
    look(&data_folders(), claude_codes_word)
}

/// Where those browsers keep their profiles.
fn data_folders() -> Vec<PathBuf> {
    #[cfg(target_os = "macos")]
    let (root, names) = (
        crate::sys::home_var().map(|home| PathBuf::from(home).join("Library").join("Application Support")),
        ["Google/Chrome", "Chromium", "BraveSoftware/Brave-Browser", "Microsoft Edge", "Arc/User Data", "Vivaldi", "com.operasoftware.Opera"],
    );
    #[cfg(windows)]
    let (root, names) = (
        std::env::var_os("LOCALAPPDATA").filter(|dir| !dir.is_empty()).map(PathBuf::from),
        ["Google/Chrome/User Data", "Chromium/User Data", "BraveSoftware/Brave-Browser/User Data", "Microsoft/Edge/User Data", "Vivaldi/User Data"],
    );
    #[cfg(not(any(target_os = "macos", windows)))]
    let (root, names) = (
        crate::sys::home_var().map(|home| PathBuf::from(home).join(".config")),
        ["google-chrome", "chromium", "BraveSoftware/Brave-Browser", "microsoft-edge", "vivaldi"],
    );
    root.map(|root| names.iter().map(|name| root.join(name)).collect()).unwrap_or_default()
}

/// Whether one of the `folders` has the extension in a profile. macOS can keep an app from
/// another's folder: what Claude Code found for itself (`word`) then says.
fn look(folders: &[PathBuf], word: impl FnOnce() -> bool) -> Extension {
    let mut refused = false;
    for folder in folders {
        for profile in inside(folder, &mut refused) {
            let name = profile.file_name().unwrap_or_default().to_string_lossy().into_owned();
            if name != "Default" && !name.starts_with("Profile ") {
                continue;
            }
            // One folder to a version. The browser can leave an empty one behind.
            if inside(&profile.join("Extensions").join(EXTENSION), &mut refused).iter().any(|version| version.is_dir()) {
                return Extension::Found;
            }
        }
    }
    match (refused, refused && word()) {
        (_, true) => Extension::Found,
        (true, false) => Extension::Unknown,
        (false, false) => Extension::Missing,
    }
}

/// What a folder holds. One that is not there holds nothing; `refused` says one could not be read.
fn inside(folder: &Path, refused: &mut bool) -> Vec<PathBuf> {
    match fs::read_dir(folder) {
        Ok(entries) => entries.flatten().map(|entry| entry.path()).collect(),
        Err(err) => {
            *refused |= !matches!(err.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory);
            Vec::new()
        }
    }
}

/// Whether Claude Code noted in its own settings that it found the extension.
fn claude_codes_word() -> bool {
    let dir = std::env::var_os("CLAUDE_CONFIG_DIR").filter(|dir| !dir.is_empty()).or_else(crate::sys::home_var);
    dir.is_some_and(|dir| noted(&PathBuf::from(dir).join(".claude.json")))
}

fn noted(file: &Path) -> bool {
    let settings: Option<Value> = fs::read(file).ok().and_then(|text| serde_json::from_slice(&text).ok());
    settings.is_some_and(|settings| settings["cachedChromeExtensionInstalled"] == true)
}

/// What a step of the user's Chrome does, from its tool's name: `navigate` for `mcp__claude-in-chrome__navigate`.
pub fn step(tool: &str) -> Option<&str> {
    let rest = tool.strip_prefix("mcp__")?.strip_prefix(SERVER)?.strip_prefix("__")?;
    (!rest.is_empty()).then_some(rest)
}

fn cut(text: &str, max: usize) -> String {
    let line = text.lines().next().unwrap_or_default().trim();
    if line.chars().count() > max {
        format!("{}…", line.chars().take(max).collect::<String>())
    } else {
        line.to_string()
    }
}

fn plural(n: usize, one: &str, many: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {many}")
    }
}

/// What a step did, for its row in the thread. Each ends "in your Chrome", which the
/// window sets apart from an address or a key before it.
pub fn summary(step: &str, input: &Value) -> String {
    let text = |key: &str| input[key].as_str().unwrap_or_default().trim();
    let done = match step {
        "navigate" => match text("url") {
            "back" => "Went back".to_string(),
            "forward" => "Went forward".to_string(),
            "" => "Opened a page".to_string(),
            url => format!("Opened {}", browser::address(url)),
        },
        "computer" => match text("action") {
            "left_click" => "Clicked".into(),
            "right_click" => "Right-clicked".into(),
            "double_click" => "Double-clicked".into(),
            "triple_click" => "Triple-clicked".into(),
            "type" => "Typed".into(),
            "key" if !text("text").is_empty() => format!("Pressed {}", cut(text("text"), 40)),
            "key" => "Pressed a key".into(),
            "screenshot" => "Took a screenshot".into(),
            "zoom" => "Took a close look".into(),
            "scroll" | "scroll_to" => "Scrolled".into(),
            "hover" => "Pointed at the page".into(),
            "left_click_drag" => "Dragged".into(),
            "wait" => match input["duration"].as_f64() {
                Some(seconds) => format!("Waited {seconds}s"),
                None => "Waited".into(),
            },
            _ => "Used the mouse and keys".into(),
        },
        "form_input" => "Filled in a field".into(),
        "find" if !text("query").is_empty() => format!("Searched the page for {}", cut(text("query"), 40)),
        "find" => "Searched the page".into(),
        "read_page" | "get_page_text" => "Read the page".into(),
        "read_console_messages" => "Read the console".into(),
        "read_network_requests" => "Read the network requests".into(),
        "javascript_tool" => "Ran a script on the page".into(),
        "tabs_context_mcp" => "Looked at the tabs".into(),
        "tabs_create_mcp" => "Opened a tab".into(),
        "tabs_close_mcp" => "Closed a tab".into(),
        "resize_window" => "Resized the window".into(),
        "gif_creator" => match text("action") {
            "start_recording" => "Started recording a GIF".into(),
            "stop_recording" => "Stopped recording a GIF".into(),
            "export" => "Made a GIF".into(),
            _ => "Cleared a GIF".into(),
        },
        "upload_image" => "Uploaded a screenshot".into(),
        "file_upload" => match input["paths"].as_array().map_or(0, Vec::len) {
            0 | 1 => "Chose a file".into(),
            n => format!("Chose {n} files"),
        },
        "browser_batch" => format!("Took {}", plural(input["actions"].as_array().map_or(0, Vec::len), "step", "steps")),
        // Steps about which Chrome to use, when more than one is connected.
        "list_connected_browsers" => return "Looked for your browsers".into(),
        "select_browser" | "switch_browser" => return "Picked a browser".into(),
        other => format!("Used it to {}", other.replace('_', " ")),
    };
    format!("{done} in your Chrome")
}

/// What a step asks leave for, to follow "wants to", and what to show under it.
pub fn approval(step: &str, input: &Value) -> (String, String) {
    let text = |key: &str| input[key].as_str().unwrap_or_default().trim().to_string();
    let at = || match (input["coordinate"].as_array(), text("ref")) {
        (_, named) if !named.is_empty() => format!("Element {named}"),
        (Some(point), _) if point.len() == 2 => format!("At {}, {}", point[0], point[1]),
        _ => String::new(),
    };
    let (wants, detail): (&str, String) = match step {
        "navigate" => match text("url").as_str() {
            "back" => ("go back a page", String::new()),
            "forward" => ("go forward a page", String::new()),
            url => ("open a page", url.to_string()),
        },
        "computer" => match text("action").as_str() {
            "left_click" | "right_click" | "double_click" | "triple_click" => ("click on a page", at()),
            "type" => ("type on a page", cut(&text("text"), 300)),
            "key" => ("press a key on a page", text("text")),
            "left_click_drag" => ("drag on a page", at()),
            "screenshot" | "zoom" => ("take a screenshot", String::new()),
            "scroll" | "scroll_to" => ("scroll a page", at()),
            "hover" => ("point at something on a page", at()),
            "wait" => ("wait", String::new()),
            _ => ("use the mouse and keys", cut(&input.to_string(), 300)),
        },
        "form_input" => ("fill in a field on a page", cut(&input["value"].as_str().map_or_else(|| input["value"].to_string(), str::to_string), 300)),
        "find" | "read_page" | "get_page_text" => ("read a page", text("query")),
        "read_console_messages" => ("read a page’s console", String::new()),
        "read_network_requests" => ("read a page’s network requests", String::new()),
        "javascript_tool" => ("run a script on a page", text("text")),
        "tabs_context_mcp" => ("look at the tabs", String::new()),
        "tabs_create_mcp" => ("open a tab", String::new()),
        "tabs_close_mcp" => ("close a tab", String::new()),
        "resize_window" => ("resize a window", String::new()),
        "gif_creator" => ("record a GIF", text("action").replace('_', " ")),
        "upload_image" => ("upload a screenshot to a page", String::new()),
        "file_upload" => {
            let paths: Vec<&str> = input["paths"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
            ("choose a file on a page", paths.join("\n"))
        }
        "browser_batch" => {
            let steps: Vec<String> = input["actions"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|action| {
                    let name = action["name"].as_str().unwrap_or_default();
                    let done = summary(name, &action["input"]);
                    done.strip_suffix(" in your Chrome").unwrap_or(&done).to_string()
                })
                .collect();
            ("take several steps", steps.join("\n"))
        }
        "list_connected_browsers" | "select_browser" | "switch_browser" => return ("choose a browser".into(), String::new()),
        _ => ("use your Chrome", cut(&input.to_string(), 300)),
    };
    // "Use your Chrome" says it already.
    let wants = if wants == "use your Chrome" { wants.to_string() } else { format!("{wants} in your Chrome") };
    (wants, detail)
}

/// Whether the tests that act in the user's own Chrome may run: they open and close tabs
/// there, so they run only when asked, with `RUDDY_CHROME_TEST=1`, besides `--ignored`.
#[cfg(test)]
pub(crate) fn tests_allowed() -> bool {
    let allowed = std::env::var("RUDDY_CHROME_TEST").is_ok_and(|value| value == "1");
    if !allowed {
        eprintln!("skipped: acts in the user's own Chrome; set RUDDY_CHROME_TEST=1 to run it");
    }
    allowed
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_step_of_the_users_chrome_is_known_by_its_server() {
        assert_eq!(step("mcp__claude-in-chrome__navigate"), Some("navigate"));
        assert_eq!(step("mcp__claude-in-chrome__browser_batch"), Some("browser_batch"));
        assert_eq!(step("mcp__ruddy-browser__browser_navigate"), None);
        assert_eq!(step("mcp__claude-in-chromeX__navigate"), None);
        assert_eq!(step("mcp__claude-in-chrome__"), None);
        assert_eq!(step("Bash"), None);
    }

    #[test]
    fn only_a_run_with_both_browsers_is_told_which_is_which() {
        let hidden = || vec!["--mcp-config".to_string(), "{}".into()];
        assert_eq!(flags(hidden(), true), ["--mcp-config", "{}", "--append-system-prompt", WHICH, "--chrome"]);
        assert_eq!(
            WHICH,
            "ruddy-browser is hidden and signed in to nothing. For the user browser or a page needing their sign-in, use Claude in Chrome."
        );
        // With one of them, or neither, the agent's prompt is left alone.
        assert_eq!(flags(hidden(), false), hidden());
        assert_eq!(flags(Vec::new(), true), ["--chrome"]);
        assert!(flags(Vec::new(), false).is_empty());
        assert!(!given(false), "turned off in Settings");
    }

    #[test]
    fn the_extension_is_looked_for_in_every_profile() {
        let root = std::env::temp_dir().join(format!("ruddy-chrome-{}", crate::model::new_id()));
        let folders = [root.join("Chrome"), root.join("Brave")];
        let unasked = || panic!("Claude Code's word is only for a folder that cannot be read");
        // No browser, then one with other extensions, and with an empty folder left of this one.
        assert_eq!(look(&folders, unasked), Extension::Missing);
        fs::create_dir_all(folders[0].join("Default/Extensions/another/1.0_0")).unwrap();
        fs::create_dir_all(folders[0].join("Default/Extensions").join(EXTENSION)).unwrap();
        // Not a profile, though it looks like one inside.
        fs::create_dir_all(folders[0].join("Backup/Extensions").join(EXTENSION).join("1.0.109_0")).unwrap();
        assert_eq!(look(&folders, unasked), Extension::Missing);
        // In a second profile of a second browser.
        fs::create_dir_all(folders[1].join("Profile 2/Extensions").join(EXTENSION).join("1.0.109_0")).unwrap();
        assert_eq!(look(&folders, unasked), Extension::Found);
        let _ = fs::remove_dir_all(root);
    }

    #[cfg(unix)]
    #[test]
    fn where_ruddy_may_not_look_claude_codes_word_counts() {
        use std::os::unix::fs::PermissionsExt;
        let root = std::env::temp_dir().join(format!("ruddy-chrome-{}", crate::model::new_id()));
        let folders = [root.join("Chrome"), root.join("Brave")];
        fs::create_dir_all(&folders[0]).unwrap();
        let may = |mode: u32| fs::set_permissions(&folders[0], fs::Permissions::from_mode(mode)).unwrap();
        may(0o000);
        // Root may read anything, so there is nothing to see as root.
        if fs::read_dir(&folders[0]).is_err() {
            assert_eq!(look(&folders, || true), Extension::Found);
            assert_eq!(look(&folders, || false), Extension::Unknown);
            // Another browser that can be read and has it settles it.
            fs::create_dir_all(folders[1].join("Default/Extensions").join(EXTENSION).join("1.0.109_0")).unwrap();
            assert_eq!(look(&folders, || false), Extension::Found);
        }
        may(0o700);

        let file = root.join(".claude.json");
        for (text, there) in [(r#"{"cachedChromeExtensionInstalled":true}"#, true), (r#"{"cachedChromeExtensionInstalled":false}"#, false), ("{}", false), ("not json", false)] {
            fs::write(&file, text).unwrap();
            assert_eq!(noted(&file), there, "{text}");
        }
        assert!(!noted(&root.join("missing.json")));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn steps_say_they_were_in_the_users_chrome() {
        let said = |step: &str, input: Value| summary(step, &input);
        assert_eq!(said("navigate", json!({ "url": "https://example.com/", "tabId": 1 })), "Opened example.com in your Chrome");
        assert_eq!(said("navigate", json!({ "url": "back" })), "Went back in your Chrome");
        assert_eq!(said("computer", json!({ "action": "left_click", "coordinate": [10, 20] })), "Clicked in your Chrome");
        assert_eq!(said("computer", json!({ "action": "key", "text": "cmd+a" })), "Pressed cmd+a in your Chrome");
        assert_eq!(said("computer", json!({ "action": "screenshot" })), "Took a screenshot in your Chrome");
        assert_eq!(said("computer", json!({ "action": "wait", "duration": 2 })), "Waited 2s in your Chrome");
        assert_eq!(said("find", json!({ "query": "search box" })), "Searched the page for search box in your Chrome");
        assert_eq!(said("tabs_create_mcp", json!({})), "Opened a tab in your Chrome");
        assert_eq!(said("tabs_context_mcp", json!({ "createIfEmpty": true })), "Looked at the tabs in your Chrome");
        assert_eq!(said("browser_batch", json!({ "actions": [{}, {}] })), "Took 2 steps in your Chrome");
        assert_eq!(said("select_browser", json!({})), "Picked a browser");
        assert_eq!(said("something_new", json!({})), "Used it to something new in your Chrome");
    }

    #[test]
    fn what_a_step_asks_names_the_users_chrome() {
        let asks = |step: &str, input: Value| approval(step, &input);
        assert_eq!(
            asks("navigate", json!({ "url": "https://www.autodl.com/console" })),
            ("open a page in your Chrome".to_string(), "https://www.autodl.com/console".to_string())
        );
        assert_eq!(asks("computer", json!({ "action": "left_click", "coordinate": [10, 20] })).1, "At 10, 20");
        assert_eq!(asks("computer", json!({ "action": "left_click", "ref": "ref_4" })).1, "Element ref_4");
        assert_eq!(asks("computer", json!({ "action": "type", "text": "wan2.2" })), ("type on a page in your Chrome".into(), "wan2.2".into()));
        assert_eq!(asks("form_input", json!({ "ref": "ref_1", "value": true })).1, "true");
        assert_eq!(asks("tabs_create_mcp", json!({})).0, "open a tab in your Chrome");
        let batch = json!({ "actions": [
            { "name": "navigate", "input": { "url": "https://example.com" } },
            { "name": "computer", "input": { "action": "screenshot" } },
        ] });
        assert_eq!(asks("browser_batch", batch), ("take several steps in your Chrome".into(), "Opened example.com\nTook a screenshot".into()));
        assert_eq!(asks("unknown", json!({ "a": 1 })), ("use your Chrome".into(), "{\"a\":1}".into()));
    }
}
