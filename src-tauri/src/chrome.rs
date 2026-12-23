//! The user's own Chrome, for Claude Code runs. Ruddy's browser (`browser.rs`) is hidden
//! and starts empty, so a page that needs the user's sign-in shows its login form there.
//! Claude Code can drive the user's real Chrome itself when it starts with `--chrome`:
//! its "Claude in Chrome" tools (`mcp__claude-in-chrome__navigate` and the rest) reach the
//! Claude extension in that Chrome through the user's claude.ai sign-in, and work in a tab
//! group of their own there. Ruddy turns that on for every Claude Code run, tells the agent
//! which of its two browsers is which, and words the steps and what they ask.
//!
//! Checked with Claude Code 2.1.326 and the Claude extension 1.0.109 (2026-12-02): with
//! `-p` and stream-json the tools are there from the start, connect on first use, and ask
//! over stdin and stdout like any other tool. Claude Code goes without them, and says
//! nothing, when the user signed in with an API key; a step then fails if the extension
//! is not connected. On each start Claude Code also writes its native-messaging file into
//! every Chromium browser's settings folder, as it does in a terminal.

use crate::browser;
use serde_json::Value;

/// The name Claude Code gives the server: its tools are `mcp__claude-in-chrome__navigate` and so on.
pub const SERVER: &str = "claude-in-chrome";

/// Whether Claude Code runs get the user's Chrome. `RUDDY_CHROME=off` turns it off.
pub fn on() -> bool {
    !std::env::var("RUDDY_CHROME").is_ok_and(|value| value.eq_ignore_ascii_case("off"))
}

/// Claude Code's flags for a run's browsers. `hidden` is what Ruddy's own browser adds
/// (`browser::flags`), which is nothing while that browser is not ready. Claude Code takes
/// one `--append-system-prompt`, so the note on the user's Chrome joins the one there.
pub fn flags(mut hidden: Vec<String>) -> Vec<String> {
    if !on() {
        return hidden;
    }
    let note = note(!hidden.is_empty());
    match hidden.iter().position(|flag| flag == "--append-system-prompt") {
        Some(at) if at + 1 < hidden.len() => hidden[at + 1] = format!("{}\n\n{note}", hidden[at + 1]),
        _ => hidden.extend(["--append-system-prompt".into(), note]),
    }
    hidden.push("--chrome".into());
    hidden
}

/// What the agent is told. Without it, asked to "use my browser" with a page that needs no
/// sign-in, an agent went on in the hidden browser and did not say that it was not the
/// user's (2026-12-02). Starting a tab group also opens an empty tab, which an agent then
/// left behind, calling it the user's.
fn note(hidden: bool) -> String {
    let other = hidden.then(|| format!("the mcp__{}__* tools", browser::SERVER));
    note_for(&format!("The Claude in Chrome tools (mcp__{SERVER}__*)"), other.as_deref())
}

/// What Claude Code starts its Chrome tools with, as a server of their own. The other
/// agents are given the same server: `claude --claude-in-chrome-mcp`.
const SERVE: &str = "--claude-in-chrome-mcp";

/// Steps that only look at what the agent has open in its own tab group, or close a tab
/// it opened. They never ask first on Codex and Pi. Claude Code decides for itself.
const LOOKS: [&str; 8] = [
    "tabs_context_mcp",
    "tabs_close_mcp",
    "read_page",
    "get_page_text",
    "find",
    "read_console_messages",
    "read_network_requests",
    "list_connected_browsers",
];

/// Whether a step in the user's Chrome, by the name after the server's, only looks: one of
/// `LOOKS`, or a screenshot.
pub fn only_looks(step: &str, input: &Value) -> bool {
    LOOKS.contains(&step) || (step == "computer" && matches!(input["action"].as_str(), Some("screenshot" | "zoom")))
}

/// What gives a Codex run the user's Chrome.
#[derive(Clone, Debug, PartialEq)]
pub struct ForCodex {
    /// The server, as Codex's settings describe one: the value of `mcp_servers.<SERVER>`.
    pub server: Value,
    /// What Codex is told about it.
    pub note: String,
}

/// What gives a Pi run the user's Chrome.
#[derive(Clone, Debug, PartialEq)]
pub struct ForPi {
    /// The server, as Pi's own settings describe one: an entry of `mcpServers`.
    pub server: Value,
    /// The tools that never ask first, by the names Pi gives them.
    pub free: Vec<String>,
}

/// Claude Code's Chrome server for another agent: the command and what it is given.
/// None when Claude Code is not installed, or the user's Chrome is turned off.
fn served() -> Option<(String, Vec<String>)> {
    serve_with(on().then(|| crate::agents::find_bin("claude")).flatten())
}

fn serve_with(claude: Option<std::path::PathBuf>) -> Option<(String, Vec<String>)> {
    Some((claude?.to_string_lossy().into_owned(), vec![SERVE.to_string()]))
}

/// The user's Chrome for a Codex run. `asks` is false in a mode that never asks. `hidden`
/// says the run has Ruddy's own browser too, which the note then sets it apart from.
pub fn for_codex(asks: bool, hidden: bool) -> Option<ForCodex> {
    codex_with(served()?, asks, hidden)
}

/// What only Codex is told besides: it can also work the user's Chrome as an app of the Mac,
/// through its own computer use. That asks per app like any other (`apps.rs`). It stands in
/// for the extension when the user asks for it or the extension's prompt gets no answer, but
/// not to get round a no. The same plugin's browser tabs need Codex's own app.
const CODEX_FALLBACK: &str = "If the user explicitly asks for macOS computer use instead of the Claude extension, \
     or the extension is unavailable or its permission prompt is blocked or times out, you may control the user's Chrome \
     as a desktop app through `cua_repl`, with `cua.getApp(\"com.google.Chrome\")`, instead of waiting for the \
     extension. Ruddy's approval for using the app still applies. If the user refused the site or the step, do not \
     use this to get around it. Do not use the browser-tab functions of `cua_repl` (`cua.listBrowsers`, \
     `cua.createBrowserTab`): they work only inside the Codex app and fail here.";

fn codex_with((command, args): (String, Vec<String>), asks: bool, hidden: bool) -> Option<ForCodex> {
    let server = if asks {
        let looks: serde_json::Map<String, Value> =
            LOOKS.iter().map(|step| (step.to_string(), serde_json::json!({ "approval_mode": "approve" }))).collect();
        serde_json::json!({ "command": command, "args": args, "default_tools_approval_mode": "prompt", "tools": looks })
    } else {
        serde_json::json!({ "command": command, "args": args, "default_tools_approval_mode": "approve" })
    };
    let other = hidden.then(|| format!("`{}`", browser::SERVER));
    let note = note_for(&format!("the `{SERVER}` tools (`navigate`, `computer`, `tabs_context_mcp` and the rest)"), other.as_deref());
    Some(ForCodex { server, note: format!("{note} {CODEX_FALLBACK}") })
}

/// The user's Chrome for a Pi run, whose gate asks before every step but the ones that only look.
pub fn for_pi(hidden: bool) -> Option<ForPi> {
    pi_with(served()?, hidden)
}

fn pi_with((command, args): (String, Vec<String>), hidden: bool) -> Option<ForPi> {
    // Pi writes a server's name into its tools' names with `_` for every `-`.
    let prefix = format!("mcp__{}__", SERVER.replace('-', "_"));
    let other = hidden.then(|| format!("the `{}` tools", browser::SERVER.replace('-', "_")));
    let server = serde_json::json!({
        "command": command,
        "args": args,
        // Each tool is offered to the model as itself, not through a script or a search.
        "exposure": "direct",
        "description": note_for("These tools", other.as_deref()),
    });
    Some(ForPi { server, free: LOOKS.iter().map(|step| format!("{prefix}{step}")).collect() })
}

/// The user's Chrome for an agent that takes servers with each session: DeepSeek Harness.
/// Such an agent cannot ask before a server's step, so nothing it does there is asked about,
/// in any mode: the user chose to give it in every mode anyway (2026-12-02).
pub fn for_acp() -> Option<Value> {
    served().map(acp_with)
}

fn acp_with((command, args): (String, Vec<String>)) -> Value {
    serde_json::json!({ "name": SERVER, "command": command, "args": args, "env": [] })
}

/// What an agent other than Claude Code is told, in its own place for it. `tools` names the
/// Chrome tools as that agent sees them; `other` names the hidden browser's, if it has one.
fn note_for(tools: &str, other: Option<&str>) -> String {
    let which = match other {
        Some(other) => format!(
            " The other browser, {other}, is hidden and signed in to nothing. Use the user's Chrome when the user \
             asks for their browser or their Chrome, or when a page needs their sign-in; use the hidden one for \
             anything else."
        ),
        None => " Use it when the user asks for their browser or their Chrome, or when a page needs their sign-in.".into(),
    };
    format!(
        "{tools} drive the user's own Chrome, where the user is signed in to their accounts.{which} \
         The tools can see only tabs in this session's Claude (MCP) tab group. If the task needs an existing tab's \
         current page state, tell the user how to move that tab into this group. When reopening the page works for \
         the task, use its URL in a new tab in this signed-in profile, asking for the URL if needed. \
         Before opening a site, tell the user to look for Claude's site permission prompt in Chrome. If it times out, \
         wait until the user is ready to approve before retrying. Say which browser you used. Close only the tabs you \
         opened, including the group's initial empty tab, unless the user wants them kept."
    )
}

/// A tool's name as the thread keeps it, from the name Pi gives it.
pub fn from_pi(tool: &str) -> Option<String> {
    let rest = tool.strip_prefix(&format!("mcp__{}__", SERVER.replace('-', "_")))?;
    Some(format!("mcp__{SERVER}__{rest}"))
}

/// What a step of the user's Chrome does, from its tool's name: `navigate` for `mcp__claude-in-chrome__navigate`.
pub fn step(tool: &str) -> Option<&str> {
    let rest = tool.strip_prefix("mcp__")?.strip_prefix(SERVER)?.strip_prefix("__")?;
    (!rest.is_empty()).then_some(rest)
}

/// Chrome asks for site permission in its own window. Codex can report the timeout as either a
/// failed MCP result or a tool error.
pub fn approval_timed_out(item: &Value) -> bool {
    let timed_out = |text: &str| text.contains("No response to the Claude in Chrome permission prompt before it timed out");
    item["error"]["message"].as_str().is_some_and(timed_out)
        || (item["result"]["isError"] == true
            && item["result"]["content"].as_array().into_iter().flatten().any(|part| {
                part["type"] == "text" && part["text"].as_str().is_some_and(timed_out)
            }))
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

/// The next step of a stand-in model told "CHROME <address>", as the tools' own descriptions
/// tell an agent: start a tab group in the user's Chrome, open the address in its tab, then
/// close the group's tabs one by one. The server opens no page without a tab to open it in.
/// `tools` are the tools offered, `results` what each step of the turn so far returned.
#[cfg(test)]
pub(crate) fn stand_in_step(tools: &[&str], results: &[String], address: &str) -> Option<(String, Value)> {
    let tool = |step: &str| tools.iter().find(|tool| tool.contains("chrome") && tool.ends_with(&format!("__{step}"))).map(|tool| tool.to_string());
    let tabs = || results.first().map(|listing| tab_ids(listing)).unwrap_or_default();
    match results.len() {
        0 => tool("tabs_context_mcp").map(|tool| (tool, serde_json::json!({ "createIfEmpty": true }))),
        1 => {
            let id = *tabs().first()?;
            tool("navigate").map(|tool| (tool, serde_json::json!({ "url": address, "tabId": id })))
        }
        done => {
            let id = *tabs().get(done - 2)?;
            tool("tabs_close_mcp").map(|tool| (tool, serde_json::json!({ "tabId": id })))
        }
    }
}

/// The tab ids a listing of the tabs names, in order, each once: `"tabId":1010716413`.
#[cfg(test)]
fn tab_ids(listing: &str) -> Vec<u64> {
    let mut ids = Vec::new();
    for (at, _) in listing.match_indices("tabId") {
        let rest = listing[at + "tabId".len()..].trim_start_matches(['"', '\\', ':', ' ']);
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        if let Ok(id) = digits.parse::<u64>() {
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
    }
    ids
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_stand_in_finds_the_tabs_to_close_in_a_listing() {
        let listing = r#"{"availableTabs":[{"tabId":11,"title":"New Tab"},{"tabId":12,"title":"Example"}],"tabGroupId":9} Tab Context: tabId 11"#;
        assert_eq!(tab_ids(listing), [11, 12]);
        assert_eq!(tab_ids(r#"{\"tabId\":7}"#), [7]);
        let tools = ["mcp__claude_in_chrome__navigate", "mcp__claude_in_chrome__tabs_context_mcp", "mcp__claude_in_chrome__tabs_close_mcp"];
        assert_eq!(stand_in_step(&tools, &[], "x").unwrap(), ("mcp__claude_in_chrome__tabs_context_mcp".to_string(), json!({ "createIfEmpty": true })));
        assert_eq!(stand_in_step(&tools, &[listing.into()], "https://example.com").unwrap().1, json!({ "url": "https://example.com", "tabId": 11 }));
        let after = [listing.to_string(), "opened".into(), "closed".into()];
        assert_eq!(stand_in_step(&tools, &after, "x").unwrap().1, json!({ "tabId": 12 }));
        assert_eq!(stand_in_step(&tools, &[after.to_vec(), vec!["closed".into()]].concat(), "x"), None);
        assert_eq!(stand_in_step(&tools, &["No MCP tab groups found.".into()], "x"), None);
        assert_eq!(stand_in_step(&["mcp__ruddy_browser__browser_navigate"], &[], "x"), None);
    }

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
    fn the_note_joins_the_hidden_browsers_note_and_chrome_is_turned_on() {
        let hidden = vec!["--mcp-config".to_string(), "{}".into(), "--append-system-prompt".into(), "About the browser.".into()];
        let given = flags(hidden);
        assert_eq!(given.iter().filter(|flag| *flag == "--append-system-prompt").count(), 1, "{given:?}");
        assert_eq!(given.last().map(String::as_str), Some("--chrome"));
        let note = &given[3];
        assert!(note.starts_with("About the browser.\n\nThe Claude in Chrome tools (mcp__claude-in-chrome__*) drive"), "{note}");
        assert!(note.contains("mcp__ruddy-browser__*") && note.contains("signed in to nothing"), "{note}");
    }

    #[test]
    fn without_the_hidden_browser_the_note_stands_alone() {
        let given = flags(Vec::new());
        assert_eq!(given[0], "--append-system-prompt");
        assert!(given[1].starts_with("The Claude in Chrome tools") && !given[1].contains("ruddy-browser"), "{}", given[1]);
        assert_eq!(given[2], "--chrome");
        assert_eq!(given.len(), 3);
    }

    fn claude() -> (String, Vec<String>) {
        serve_with(Some("/bin/claude".into())).unwrap()
    }

    #[test]
    fn other_agents_get_the_server_claude_code_starts_for_itself() {
        assert_eq!(claude(), ("/bin/claude".to_string(), vec!["--claude-in-chrome-mcp".to_string()]));
        assert_eq!(serve_with(None), None);
    }

    #[test]
    fn on_codex_only_the_steps_that_look_go_unasked() {
        let given = codex_with(claude(), true, true).unwrap();
        assert_eq!(given.server["command"], "/bin/claude");
        assert_eq!(given.server["default_tools_approval_mode"], "prompt");
        assert_eq!(given.server["tools"]["read_page"]["approval_mode"], "approve");
        assert!(given.server["tools"]["navigate"].is_null() && given.server["tools"]["computer"].is_null());
        assert!(given.note.starts_with("the `claude-in-chrome` tools") && given.note.contains("`ruddy-browser`"), "{}", given.note);
        let never = codex_with(claude(), false, false).unwrap();
        assert_eq!(never.server["default_tools_approval_mode"], "approve");
        assert!(!never.note.contains("ruddy-browser"), "{}", never.note);
    }

    #[test]
    fn only_codex_is_told_it_can_work_chrome_as_an_app() {
        for hidden in [true, false] {
            let told = codex_with(claude(), true, hidden).unwrap().note;
            // It comes after what every agent is told, which stays whole.
            assert!(told.contains("look for Claude's site permission prompt in Chrome"), "{told}");
            assert!(told.ends_with(&format!("unless the user wants them kept. {CODEX_FALLBACK}")), "{told}");
            assert!(told.contains("explicitly asks for macOS computer use"), "{told}");
            assert!(told.contains("unavailable or its permission prompt is blocked or times out"), "{told}");
            assert!(told.contains("`cua.getApp(\"com.google.Chrome\")`"), "{told}");
            assert!(told.contains("Ruddy's approval for using the app still applies"), "{told}");
            assert!(told.contains("If the user refused the site or the step, do not use this to get around it"), "{told}");
            assert!(told.contains("(`cua.listBrowsers`, `cua.createBrowserTab`): they work only inside the Codex app"), "{told}");

            // Claude Code and Pi are told what they were, and nothing of Codex's tools.
            let pi = pi_with(claude(), hidden).unwrap().server["description"].as_str().unwrap().to_string();
            for other in [note(hidden), pi] {
                assert!(other.ends_with("unless the user wants them kept."), "{other}");
                assert!(!other.contains("cua") && !other.contains("computer use"), "{other}");
            }
        }
    }

    #[test]
    fn on_pi_the_gate_knows_the_steps_that_look_by_pis_own_names() {
        let given = pi_with(claude(), true).unwrap();
        assert!(given.free.contains(&"mcp__claude_in_chrome__tabs_context_mcp".to_string()), "{:?}", given.free);
        assert!(!given.free.iter().any(|free| free.ends_with("navigate")), "{:?}", given.free);
        assert!(given.server["description"].as_str().unwrap().contains("the `ruddy_browser` tools"), "{}", given.server);
        assert_eq!(from_pi("mcp__claude_in_chrome__navigate").as_deref(), Some("mcp__claude-in-chrome__navigate"));
        assert_eq!(from_pi("mcp__ruddy_browser__browser_navigate"), None);
    }

    #[test]
    fn deepseek_harness_gets_it_as_a_server_of_its_session() {
        let given = acp_with(claude());
        assert_eq!(given["name"], "claude-in-chrome");
        assert_eq!(given["args"], json!(["--claude-in-chrome-mcp"]));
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
