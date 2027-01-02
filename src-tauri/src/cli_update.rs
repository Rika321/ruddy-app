//! The agents' own commands kept up to date: the newest version each publishes, how the copy
//! Ruddy runs was installed, and its update, run the way that install expects.
//!
//! What is newest is asked of the place the install itself updates from (npm, Homebrew's API,
//! Claude Code's and Antigravity's release manifests, pi.dev, or Grok Build's own `grok update
//! --check`, which only looks) on a thread of its own, and kept
//! for six hours, so the agents' status is never held up by it. A check that fails says nothing.
//!
//! Only an install whose owner is known is updated: the agent's own updater for its own
//! installer's copy, Homebrew for a cask or formula, and npm, pnpm or Bun for a global package.
//! A copy inside an app belongs to that app, and a command chosen in Settings, or one from
//! anywhere else (Nix, say), is never written over: Settings shows the command to run instead.

use crate::agents;
use crate::find::{self, Source};
use crate::model::Status;
use crate::sys::Start;
use crate::AppState;
use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, LazyLock, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager, Runtime};

/// How long a newest version that was found is believed.
const KEPT_FOR: Duration = Duration::from_secs(6 * 60 * 60);
/// How long a check that failed waits before it is tried again by itself.
const FAILED_FOR: Duration = Duration::from_secs(10 * 60);
/// The longest one question to a release server may take.
const ASK_TIMEOUT: Duration = Duration::from_secs(15);
/// The most a release server's answer may be.
const ASK_LIMIT: usize = 2 * 1024 * 1024;
/// The longest an update may run before it is stopped.
const UPDATE_TIMEOUT: Duration = Duration::from_secs(20 * 60);
/// The longest line of an update's output that is passed on.
const MAX_LINE: usize = 600;

/// How an agent's command was installed, and so who updates it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    /// The agent's own installer: it updates itself (`claude update`, `agy update`, `grok update`, `pi update --self`).
    Native,
    BrewCask,
    BrewFormula,
    Npm,
    Pnpm,
    Bun,
    /// Inside an app, which updates it.
    App,
    /// The command chosen in Settings: never written over.
    Custom,
    /// Ruddy cannot tell who installed it (Nix, a copy put there by hand).
    Unknown,
}

/// Where the newest version is asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Feed {
    /// The npm registry, at a dist-tag: `latest`, or Claude Code's `stable`.
    Npm { package: String, tag: String },
    /// Homebrew's API for a cask.
    Cask(String),
    /// Homebrew's API for a formula.
    Formula(String),
    /// Claude Code's own releases, on a channel: `latest` or `stable`.
    Claude(String),
    /// Antigravity's manifest for a platform, e.g. `darwin_arm64`.
    Agy(String),
    /// Pi's installer releases.
    Pi,
    /// Grok Build's own command at this path, which asks for its channel's newest (`update --check`).
    Grok(PathBuf),
}

impl Feed {
    /// Where the version is asked for. For Grok Build it is its command, asked by `ask_grok`.
    fn url(&self) -> String {
        match self {
            Feed::Grok(bin) => bin.to_string_lossy().into_owned(),
            Feed::Npm { package, tag } => format!("https://registry.npmjs.org/{package}/{tag}"),
            Feed::Cask(token) => format!("https://formulae.brew.sh/api/cask/{token}.json"),
            Feed::Formula(name) => format!("https://formulae.brew.sh/api/formula/{name}.json"),
            Feed::Claude(channel) => format!("https://downloads.claude.ai/claude-code-releases/{channel}"),
            Feed::Agy(platform) => format!("https://antigravity-cli-auto-updater-974169037036.us-central1.run.app/manifests/{platform}.json"),
            Feed::Pi => "https://pi.dev/api/installer/releases/latest".into(),
        }
    }

    /// The version in what the server answered.
    fn read(&self, said: &str) -> Option<String> {
        let version = match self {
            Feed::Claude(_) => said.trim().to_string(),
            Feed::Formula(_) => serde_json::from_str::<Value>(said).ok()?["versions"]["stable"].as_str()?.to_string(),
            // A cask's version can carry a build after a comma: `2.42.0,6194469217894400`.
            Feed::Cask(_) => serde_json::from_str::<Value>(said).ok()?["version"].as_str()?.split(',').next()?.to_string(),
            Feed::Grok(_) => serde_json::from_str::<Value>(said.trim()).ok()?["latestVersion"].as_str()?.to_string(),
            Feed::Npm { .. } | Feed::Agy(_) | Feed::Pi => serde_json::from_str::<Value>(said).ok()?["version"].as_str()?.to_string(),
        };
        parse(&version).is_some().then_some(version)
    }
}

/// How one agent's command is updated.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub kind: Kind,
    /// What runs the update, program first. None when Ruddy will not run one.
    pub run: Option<Vec<String>>,
    /// The command to copy and run by hand, when Ruddy will not run it.
    pub hint: Option<String>,
    /// How it was installed, in a few words.
    pub via: String,
    /// The app that owns it, for a command inside one.
    pub app: Option<String>,
    pub feed: Option<Feed>,
}

/// An agent's package on npm, and its cask on Homebrew.
fn packages(agent: &str) -> (Option<&'static str>, Option<&'static str>) {
    match agent {
        "claude" => (Some("@anthropic-ai/claude-code"), Some("claude-code")),
        "codex" => (Some("@openai/codex"), Some("codex")),
        "dsh" => (Some("@deepseek-ai/dsh"), Some("deepseek-harness")),
        "pi" => (Some("@earendil-works/pi-coding-agent"), None),
        _ => (None, None),
    }
}

/// The app that carries an agent's command inside it.
fn app_of(agent: &str) -> Option<&'static str> {
    match agent {
        "codex" => Some("ChatGPT"),
        "dsh" => Some(crate::dsh::NAME),
        _ => None,
    }
}

/// Antigravity's name for this computer, as its installer builds it.
fn agy_platform() -> String {
    let os = if cfg!(target_os = "macos") {
        "darwin"
    } else if cfg!(windows) {
        "windows"
    } else {
        "linux"
    };
    let arch = if cfg!(target_arch = "aarch64") { "arm64" } else { "amd64" };
    format!("{os}_{arch}")
}

/// Claude Code's update channel, from its settings: `stable` or (by default) `latest`.
fn claude_channel() -> String {
    let dir = std::env::var_os("CLAUDE_CONFIG_DIR")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .or_else(|| crate::sys::home_var().map(|home| PathBuf::from(home).join(".claude")));
    let said = dir.and_then(|dir| std::fs::read_to_string(dir.join("settings.json")).ok());
    channel_in(said.as_deref())
}

fn channel_in(settings: Option<&str>) -> String {
    let chosen = settings.and_then(|text| serde_json::from_str::<Value>(text).ok()).and_then(|v| v["autoUpdatesChannel"].as_str().map(str::to_string));
    match chosen.as_deref() {
        Some("stable") => "stable".into(),
        _ => "latest".into(),
    }
}

/// A path with forward slashes, for matching what Windows and Unix write alike.
fn slashed(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// The folder name right after `marker` in `path`: the token in `/Caskroom/<token>/`.
fn after<'a>(path: &'a str, marker: &str) -> Option<(&'a str, &'a str)> {
    let at = path.find(marker)?;
    let rest = &path[at + marker.len()..];
    let name = rest.split('/').next().filter(|name| !name.is_empty())?;
    Some((&path[..at], name))
}

/// The package a path inside `node_modules` belongs to. The agent's own package wins where
/// it is named: a package may keep its platform's program in a `node_modules` of its own.
fn node_package(path: &str, known: Option<&str>) -> Option<String> {
    if let Some(known) = known
        && path.contains(&format!("node_modules/{known}/"))
    {
        return Some(known.to_string());
    }
    let mut parts = path.split("node_modules/").skip(1);
    parts.find_map(|rest| {
        let mut names = rest.split('/');
        let first = names.next().filter(|name| !name.is_empty() && *name != ".pnpm" && *name != ".bin")?;
        if first.starts_with('@') {
            names.next().filter(|name| !name.is_empty()).map(|name| format!("{first}/{name}"))
        } else {
            Some(first.to_string())
        }
    })
}

/// The program's name as a person types it: `brew`, not `/opt/homebrew/bin/brew`.
fn typed(program: &str) -> String {
    let name = program.rsplit(['/', '\\']).next().unwrap_or(program);
    let name = name.strip_suffix(".exe").or_else(|| name.strip_suffix(".cmd")).unwrap_or(name);
    name.to_string()
}

/// A command as words to copy: `brew upgrade --cask codex`.
fn words(run: &[String]) -> String {
    run.iter()
        .enumerate()
        .map(|(at, part)| {
            let part = if at == 0 { typed(part) } else { part.clone() };
            if part.contains(char::is_whitespace) { format!("\"{part}\"") } else { part }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// How `agent`'s command, found at `found` (as `source` says) and leading to `real` once its
/// links are followed, was installed, and how it is updated. Only reads the paths, and asks
/// `exists` about a few files beside them, so tests can give their own.
pub fn plan(agent: &str, found: &Path, real: &Path, source: Source, home: Option<&Path>, exists: &dyn Fn(&Path) -> bool) -> Plan {
    let detected = detect(agent, found, real, source, home, exists);
    if source != Source::Chosen {
        return detected;
    }
    // A command chosen in Settings is the user's own: what would update it is shown, not run.
    Plan {
        kind: Kind::Custom,
        hint: detected.run.as_deref().map(words).or(detected.hint),
        run: None,
        via: "the command chosen in Settings".into(),
        app: None,
        feed: detected.feed.or_else(|| usual_feed(agent, found)),
    }
}

/// Where the newest version of an agent is asked for, when its install does not say.
fn usual_feed(agent: &str, found: &Path) -> Option<Feed> {
    match agent {
        crate::grok::ID => Some(Feed::Grok(found.to_path_buf())),
        "claude" => Some(Feed::Claude(claude_channel())),
        "agy" => Some(Feed::Agy(agy_platform())),
        "pi" => Some(Feed::Pi),
        _ => packages(agent).0.map(|package| Feed::Npm { package: package.into(), tag: "latest".into() }),
    }
}

fn detect(agent: &str, found: &Path, real: &Path, source: Source, home: Option<&Path>, exists: &dyn Fn(&Path) -> bool) -> Plan {
    let (package, cask) = packages(agent);
    let shown = slashed(found);
    let resolved = slashed(real);
    let home = home.map(slashed).map(|home| home.trim_end_matches('/').to_string());
    let under = |path: &str, rest: &str| home.as_ref().is_some_and(|home| path.starts_with(&format!("{home}/{rest}")));
    let either = |marker: &str| resolved.contains(marker) || shown.contains(marker);
    let npm_feed = || package.map(|package| Feed::Npm { package: package.into(), tag: "latest".into() });
    let program = shown.clone();
    let nothing = |kind, via: &str| Plan { kind, run: None, hint: None, via: via.into(), app: None, feed: usual_feed(agent, found) };

    // Inside the agent's app (ChatGPT's Codex, DeepSeek Harness's own): the app updates it.
    if source == Source::App {
        let app = app_of(agent).unwrap_or("its app").to_string();
        // An app Homebrew put there is upgraded with Homebrew, by hand.
        let hint = cask.filter(|_| agent == crate::dsh::ID).and_then(|token| {
            ["/opt/homebrew", "/usr/local"]
                .iter()
                .find(|prefix| exists(&PathBuf::from(format!("{prefix}/Caskroom/{token}"))))
                .map(|_| format!("brew upgrade --cask {token}"))
        });
        return Plan { kind: Kind::App, run: None, hint, via: format!("the {app} app"), app: Some(app), feed: cask.map(|token| Feed::Cask(token.into())).or_else(npm_feed) };
    }

    // Homebrew: a cask or a formula, upgraded by the brew of the same prefix.
    for (marker, kind) in [("/Caskroom/", Kind::BrewCask), ("/Cellar/", Kind::BrewFormula)] {
        let hit = after(&resolved, marker).or_else(|| after(&shown, marker));
        if let Some((prefix, token)) = hit {
            let brew = format!("{prefix}/bin/brew");
            let brew = if exists(Path::new(&brew)) { brew } else { "brew".into() };
            let (args, via, feed): (Vec<&str>, _, _) = match kind {
                Kind::BrewCask => (vec!["upgrade", "--cask", token], "Homebrew cask", Feed::Cask(token.into())),
                _ => (vec!["upgrade", token], "Homebrew", Feed::Formula(token.into())),
            };
            let run = std::iter::once(brew).chain(args.into_iter().map(String::from)).collect();
            return Plan { kind, run: Some(run), hint: None, via: via.into(), app: None, feed: Some(feed) };
        }
    }

    // Nix keeps its store read-only, and updates from the user's own configuration.
    if either("/nix/store/") || either("/.nix-profile/") {
        return nothing(Kind::Unknown, "Nix");
    }

    // Claude Code's old local install keeps a package of its own under ~/.claude/local, which
    // `claude update` looks after: it is no global package.
    if agent == "claude" && (under(&resolved, ".claude/local/") || under(&shown, ".claude/local/")) {
        return Plan {
            kind: Kind::Native,
            run: Some(vec![program, "update".into()]),
            hint: None,
            via: "its own installer".into(),
            app: None,
            feed: npm_feed(),
        };
    }

    // A global package of npm, pnpm or Bun, told apart by where it lives.
    let bun = either("/.bun/");
    let pnpm = either("/pnpm/") || either("/.pnpm/") || either("/pnpm-global/");
    let yarn = either("/yarn/") || either("/.yarn/");
    let in_modules = node_package(&resolved, package);
    let npm_shim = shown.contains("/AppData/Roaming/npm/");
    if in_modules.is_some() || bun || pnpm || yarn || npm_shim {
        if let Some(name) = in_modules.or_else(|| package.map(String::from)) {
            let spec = format!("{name}@latest");
            let feed = Some(Feed::Npm { package: name.clone(), tag: "latest".into() });
            if yarn {
                return Plan { kind: Kind::Unknown, run: None, hint: Some(format!("yarn global add {spec}")), via: "Yarn".into(), app: None, feed };
            }
            let (kind, run, via) = if bun {
                let bun_bin = home.as_ref().map(|home| format!("{home}/.bun/bin/bun")).filter(|bin| exists(Path::new(bin))).unwrap_or_else(|| "bun".into());
                (Kind::Bun, vec![bun_bin, "add".into(), "-g".into(), spec], "Bun")
            } else if pnpm {
                (Kind::Pnpm, vec!["pnpm".into(), "add".into(), "-g".into(), spec], "pnpm")
            } else {
                // The npm of the same Node: `<prefix>/lib/node_modules/…` beside `<prefix>/bin/npm`.
                let npm = resolved
                    .find("/lib/node_modules/")
                    .map(|at| format!("{}/bin/npm", &resolved[..at]))
                    .filter(|npm| exists(Path::new(npm)))
                    .unwrap_or_else(|| "npm".into());
                (Kind::Npm, vec![npm, "install".into(), "-g".into(), spec], "npm")
            };
            return Plan { kind, run: Some(run), hint: None, via: via.into(), app: None, feed };
        }
    }

    // The agents' own installers, each of which updates its copy itself.
    let native = |args: &[&str], feed: Option<Feed>| Plan {
        kind: Kind::Native,
        run: Some(std::iter::once(program.clone()).chain(args.iter().map(|arg| arg.to_string())).collect()),
        hint: None,
        via: "its own installer".into(),
        app: None,
        feed,
    };
    let in_local_bin = shown.contains("/.local/bin/");
    match agent {
        "claude" if under(&resolved, ".local/share/claude/") || (in_local_bin && under(&shown, ".local/bin/")) => {
            return native(&["update"], Some(Feed::Claude(claude_channel())));
        }
        "codex" if under(&resolved, ".codex/") || (in_local_bin && under(&shown, ".local/bin/")) || shown.contains("/Programs/OpenAI/Codex/") => {
            return native(&["update"], npm_feed());
        }
        "pi" if under(&resolved, ".pi/agent/") || under(&shown, ".pi/agent/") => {
            return native(&["update", "--self"], Some(Feed::Pi));
        }
        // Antigravity's installer puts a single program in the home folder; it updates itself.
        "agy" if home.as_ref().is_some_and(|home| resolved.starts_with(&format!("{home}/"))) && !resolved.contains(".app/Contents/") => {
            return native(&["update"], Some(Feed::Agy(agy_platform())));
        }
        // Grok Build's installer keeps its programs in ~/.grok, and links them from there or from ~/.local/bin.
        crate::grok::ID if under(&resolved, ".grok/") || under(&shown, ".grok/") || (in_local_bin && under(&shown, ".local/bin/")) => {
            return native(&["update"], usual_feed(agent, found));
        }
        _ => {}
    }

    // Some other app carries it.
    if let Some(at) = resolved.find(".app/Contents/") {
        let name = resolved[..at].rsplit('/').next().unwrap_or("its app").to_string();
        return Plan { kind: Kind::App, run: None, hint: None, via: format!("the {name} app"), app: Some(name), feed: usual_feed(agent, found) };
    }
    nothing(Kind::Unknown, "an install Ruddy does not know")
}

// ---------------------------------------------------------------------------
// Versions
// ---------------------------------------------------------------------------

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Part {
    Number(u64),
    Word(String),
}

/// A version as semver orders it: its numbers (at least three), then its pre-release parts.
/// A build after `+` counts for nothing. None when it is not a version.
fn parse(version: &str) -> Option<(Vec<u64>, Vec<Part>)> {
    let version = version.trim().trim_start_matches('v');
    let version = version.split('+').next()?;
    let (core, pre) = match version.split_once('-') {
        Some((core, pre)) => (core, Some(pre)),
        None => (version, None),
    };
    let mut numbers = core.split('.').map(|n| n.parse::<u64>().ok()).collect::<Option<Vec<_>>>()?;
    if numbers.is_empty() || numbers.len() > 4 {
        return None;
    }
    numbers.resize(numbers.len().max(3), 0);
    let pre = match pre {
        Some(pre) if pre.is_empty() => return None,
        Some(pre) => pre
            .split('.')
            .map(|part| match part.parse::<u64>() {
                Ok(n) if !part.is_empty() => Some(Part::Number(n)),
                _ if !part.is_empty() => Some(Part::Word(part.to_string())),
                _ => None,
            })
            .collect::<Option<Vec<_>>>()?,
        None => Vec::new(),
    };
    Some((numbers, pre))
}

/// Whether `latest` is a newer version than `current`. Anything that is not a version is not newer.
pub fn is_newer(latest: &str, current: &str) -> bool {
    let (Some((mut a, a_pre)), Some((mut b, b_pre))) = (parse(latest), parse(current)) else {
        return false;
    };
    let len = a.len().max(b.len());
    a.resize(len, 0);
    b.resize(len, 0);
    match a.cmp(&b) {
        std::cmp::Ordering::Equal => match (a_pre.is_empty(), b_pre.is_empty()) {
            (true, true) => false,
            // A release is newer than any of its pre-releases.
            (true, false) => true,
            (false, true) => false,
            (false, false) => a_pre > b_pre,
        },
        order => order.is_gt(),
    }
}

// ---------------------------------------------------------------------------
// Asking the release servers
// ---------------------------------------------------------------------------

/// What each release server said last, by its address.
static LATEST: LazyLock<Mutex<HashMap<String, (Instant, Option<String>, u64)>>> = LazyLock::new(Default::default);

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// Asks one server, with curl as the system has it. Nothing about the user is sent.
fn ask(url: &str) -> Option<String> {
    let curl = agents::find_bin("curl").unwrap_or_else(|| PathBuf::from("curl"));
    let mut command = crate::sys::command(curl);
    command.args(["-fsSL", "--proto", "=https", "--connect-timeout", "6", "--max-time", "12", "-H", "Accept: application/json", url]);
    let (ended, said) = find::run(&mut command, ASK_TIMEOUT, ASK_LIMIT).ok()?;
    ended.success().then(|| String::from_utf8_lossy(&said).into_owned())
}

/// What Grok Build's own command says of its newest version: `{"currentVersion", "latestVersion",
/// "updateAvailable"}`. `--check` installs nothing.
fn ask_grok(bin: &Path) -> Option<String> {
    let mut command = crate::sys::command(bin);
    command.args(GROK_CHECK).env("PATH", agents::child_path());
    let (ended, said) = find::run(&mut command, ASK_TIMEOUT, ASK_LIMIT).ok()?;
    ended.success().then(|| String::from_utf8_lossy(&said).into_owned())
}

const GROK_CHECK: [&str; 3] = ["update", "--check", "--json"];

/// The newest version `feed` says, and when it was asked: kept for six hours, or (`fresh`) asked again.
fn latest(feed: &Feed, fresh: bool) -> (Option<String>, Option<u64>) {
    let url = feed.url();
    if !fresh
        && let Some((at, version, when)) = LATEST.lock().unwrap_or_else(|p| p.into_inner()).get(&url)
        && at.elapsed() < if version.is_some() { KEPT_FOR } else { FAILED_FOR }
    {
        return (version.clone(), version.as_ref().map(|_| *when));
    }
    let said = match feed {
        Feed::Grok(bin) => ask_grok(bin),
        _ => ask(&url),
    };
    let version = said.and_then(|said| feed.read(&said));
    let mut known = LATEST.lock().unwrap_or_else(|p| p.into_inner());
    // A failed check keeps what an earlier one found: offline is no news.
    let kept = match (&version, known.get(&url)) {
        (None, Some((_, Some(was), when))) => (Some(was.clone()), Some(*when)),
        _ => (version.clone(), version.as_ref().map(|_| now_ms())),
    };
    known.insert(url, (Instant::now(), kept.0.clone(), kept.1.unwrap_or(0)));
    kept
}

// ---------------------------------------------------------------------------
// What the window is told
// ---------------------------------------------------------------------------

/// One agent's command: its version, the newest, and how it is updated.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CliUpdate {
    pub agent: String,
    pub current: Option<String>,
    pub latest: Option<String>,
    /// The newest is newer than this copy.
    pub newer: bool,
    pub kind: Kind,
    /// Ruddy can run the update itself.
    pub can_update: bool,
    /// The update as words: what Ruddy runs, or what to run by hand.
    pub command: Option<String>,
    /// How it was installed, in a few words.
    pub via: String,
    pub app: Option<String>,
    /// When the newest version was last found, in milliseconds since 1970.
    pub checked_at: Option<u64>,
}

/// How the command Ruddy runs for `agent` is updated, or None when there is none.
fn plan_for(agent: &str) -> Option<(PathBuf, Plan)> {
    let found = find::command(agent).ok()?;
    let real = dunce::canonicalize(&found.path).unwrap_or_else(|_| found.path.clone());
    let home = crate::sys::home_var().map(PathBuf::from);
    let plan = plan(agent, &found.path, &real, found.source, home.as_deref(), &|path: &Path| path.exists());
    Some((found.path, plan))
}

/// Every installed agent's command and whether a newer one is out. The servers are asked at
/// once, each on its own thread; `fresh` asks them again rather than going by the last answer.
pub fn check(fresh: bool) -> Vec<CliUpdate> {
    thread::scope(|scope| {
        let asked: Vec<_> = find::AGENTS
            .iter()
            .filter_map(|agent| plan_for(agent).map(|(bin, plan)| (*agent, bin, plan)))
            .map(|(agent, bin, plan)| {
                scope.spawn(move || {
                    let current = agents::version(&bin);
                    let (latest, checked_at) = plan.feed.as_ref().map_or((None, None), |feed| latest(feed, fresh));
                    let newer = matches!((&latest, &current), (Some(latest), Some(current)) if is_newer(latest, current));
                    CliUpdate {
                        agent: agent.to_string(),
                        current,
                        latest,
                        newer,
                        kind: plan.kind,
                        can_update: plan.run.is_some(),
                        command: plan.run.as_deref().map(words).or(plan.hint.clone()),
                        via: plan.via.clone(),
                        app: plan.app.clone(),
                        checked_at,
                    }
                })
            })
            .collect();
        asked.into_iter().filter_map(|asked| asked.join().ok()).collect()
    })
}

// ---------------------------------------------------------------------------
// Running an update
// ---------------------------------------------------------------------------

/// What the window hears about an update, as `ruddy:cli-update`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    pub agent: String,
    pub session: u64,
    #[serde(flatten)]
    pub what: What,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum What {
    Started { command: String },
    Line { text: String },
    Ended {
        ok: bool,
        cancelled: bool,
        /// The last thing it said, when it failed.
        message: Option<String>,
        /// The version the command says now.
        version: Option<String>,
    },
}

pub type Sink = Arc<dyn Fn(Event) + Send + Sync>;

struct Running {
    session: u64,
    child: Arc<Mutex<Child>>,
    cancelled: Arc<AtomicBool>,
}

static RUNNING: LazyLock<Mutex<HashMap<String, Running>>> = LazyLock::new(Default::default);
static NEXT_SESSION: AtomicU64 = AtomicU64::new(1);

/// The program to start: a path as given, or a name looked for where a terminal would find it.
fn program(first: &str) -> PathBuf {
    let path = PathBuf::from(first);
    if path.is_absolute() {
        return path;
    }
    agents::find_bin(first).unwrap_or(path)
}

/// Runs `run` as the update of `agent`, telling `sink` what it prints and how it ends. After it,
/// `bin` is asked its version again.
pub fn start(agent: &str, run: &[String], bin: PathBuf, sink: Sink) -> Result<u64, String> {
    let (first, args) = run.split_first().ok_or("There is nothing to run.")?;
    let mut running = RUNNING.lock().unwrap_or_else(|p| p.into_inner());
    if running.contains_key(agent) {
        return Err("That update is already running.".into());
    }
    let session = NEXT_SESSION.fetch_add(1, Ordering::Relaxed);
    let mut child = crate::sys::command(program(first))
        .args(args)
        .env("PATH", agents::child_path())
        // Nothing may wait on a question no one can see.
        .env("NONINTERACTIVE", "1")
        .env("HOMEBREW_NO_ENV_HINTS", "1")
        .env("npm_config_yes", "true")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .own_group()
        .spawn()
        .map_err(|err| format!("Could not start the update: {err}"))?;
    let (stdout, stderr) = (child.stdout.take(), child.stderr.take());
    let child = Arc::new(Mutex::new(child));
    let cancelled = Arc::new(AtomicBool::new(false));
    running.insert(agent.to_string(), Running { session, child: child.clone(), cancelled: cancelled.clone() });
    drop(running);

    let tell = {
        let agent = agent.to_string();
        move |what: What| sink(Event { agent: agent.clone(), session, what })
    };
    tell(What::Started { command: words(run) });

    let last = Arc::new(Mutex::new(None::<String>));
    let (done, drained) = mpsc::channel();
    let mut readers = 0;
    for pipe in [stdout.map(|p| Box::new(p) as Box<dyn Read + Send>), stderr.map(|p| Box::new(p) as Box<dyn Read + Send>)].into_iter().flatten() {
        let (tell, last, done) = (tell.clone(), last.clone(), done.clone());
        readers += 1;
        thread::spawn(move || {
            let mut reader = BufReader::new(pipe);
            let mut line = Vec::new();
            while reader.read_until(b'\n', &mut line).is_ok_and(|read| read > 0) {
                let mut text = crate::signin::clean(&String::from_utf8_lossy(&line));
                if let Some((cut, _)) = text.char_indices().nth(MAX_LINE) {
                    text.truncate(cut);
                    text.push('…');
                }
                line.clear();
                if text.trim().is_empty() {
                    continue;
                }
                *last.lock().unwrap_or_else(|p| p.into_inner()) = Some(text.trim().to_string());
                tell(What::Line { text });
            }
            let _ = done.send(());
        });
    }
    drop(done);

    let agent = agent.to_string();
    thread::spawn(move || {
        let until = Instant::now() + UPDATE_TIMEOUT;
        let mut timed_out = false;
        let status = loop {
            match child.lock().unwrap_or_else(|p| p.into_inner()).try_wait() {
                Ok(Some(status)) => break Some(status),
                Ok(None) if Instant::now() >= until => {
                    timed_out = true;
                    break None;
                }
                Ok(None) => {}
                Err(_) => break None,
            }
            thread::sleep(Duration::from_millis(100));
        };
        // Whatever it started goes with it.
        {
            let mut child = child.lock().unwrap_or_else(|p| p.into_inner());
            crate::sys::end_group(&mut child);
            let _ = child.wait();
        }
        let grace = Instant::now() + Duration::from_millis(1500);
        for _ in 0..readers {
            if drained.recv_timeout(grace.saturating_duration_since(Instant::now())).is_err() {
                break;
            }
        }
        {
            let mut running = RUNNING.lock().unwrap_or_else(|p| p.into_inner());
            if running.get(&agent).is_some_and(|run| run.session == session) {
                running.remove(&agent);
            }
        }
        // The command behind the path may be another now, even where the path's time is not.
        agents::forget_versions();
        let version = agents::version(&bin);
        let ok = status.is_some_and(|status| status.success());
        let cancelled = cancelled.load(Ordering::Relaxed);
        let message = if ok || cancelled {
            None
        } else if timed_out {
            Some("The update took too long and was stopped.".into())
        } else {
            Some(last.lock().unwrap_or_else(|p| p.into_inner()).take().unwrap_or_else(|| "The update stopped with an error.".into()))
        };
        tell(What::Ended { ok, cancelled, message, version });
    });
    Ok(session)
}

/// Stops a running update and what it started. Its `Ended` event says it was cancelled.
pub fn cancel(agent: &str) {
    if let Some(run) = RUNNING.lock().unwrap_or_else(|p| p.into_inner()).get(agent) {
        run.cancelled.store(true, Ordering::Relaxed);
        crate::sys::end_group(&mut run.child.lock().unwrap_or_else(|p| p.into_inner()));
    }
}

/// Updates must not outlive the window that shows them.
pub fn stop_all() {
    for run in RUNNING.lock().unwrap_or_else(|p| p.into_inner()).values() {
        run.cancelled.store(true, Ordering::Relaxed);
        crate::sys::end_group(&mut run.child.lock().unwrap_or_else(|p| p.into_inner()));
    }
}

/// How many of the agent's threads are running now: an update waits for them.
fn running_threads<R: Runtime>(app: &AppHandle<R>, agent: &str) -> usize {
    let state = app.state::<AppState>();
    let store = state.store.lock().unwrap_or_else(|p| p.into_inner());
    store.data.threads.iter().filter(|thread| thread.agent == agent && matches!(thread.status, Status::Working | Status::Waiting)).count()
}

/// Each installed agent's version, the newest out, and how it is updated. Off the main thread,
/// and apart from `agents_status`: the release servers may be slow, or out of reach.
#[tauri::command(async)]
pub fn cli_updates(fresh: Option<bool>) -> Vec<CliUpdate> {
    check(fresh.unwrap_or(false))
}

/// Starts the agent's update, as its install expects. Its progress arrives as `ruddy:cli-update`.
#[tauri::command(async)]
pub fn cli_update<R: Runtime>(app: AppHandle<R>, agent: String) -> Result<u64, String> {
    if !find::AGENTS.contains(&agent.as_str()) {
        return Err("Ruddy does not know that agent.".into());
    }
    let busy = running_threads(&app, &agent);
    if busy > 0 {
        return Err(format!("Waits for {busy} running {}.", if busy == 1 { "thread" } else { "threads" }));
    }
    let (bin, plan) = plan_for(&agent).ok_or("That agent is not installed.")?;
    let run = plan.run.ok_or_else(|| match plan.kind {
        Kind::App => format!("{} updates it.", plan.app.unwrap_or_else(|| "Its app".into())),
        Kind::Custom => "Ruddy does not update a command chosen in Settings.".to_string(),
        _ => "Ruddy cannot tell how this copy was installed, so it leaves it alone.".to_string(),
    })?;
    let sink: Sink = Arc::new(move |event| {
        let _ = app.emit_to("main", "ruddy:cli-update", event);
    });
    start(&agent, &run, bin, sink)
}

#[tauri::command]
pub fn cli_update_cancel(agent: String) {
    cancel(&agent);
}

/// Opens the app that carries the agent's command: it updates it.
#[tauri::command(async)]
pub fn cli_update_open_app(agent: String) -> Result<(), String> {
    match agent.as_str() {
        crate::dsh::ID => crate::dsh::open_app(),
        #[cfg(target_os = "macos")]
        "codex" => {
            let opened = crate::sys::command("/usr/bin/open").args(["-b", "com.openai.codex"]).stdin(Stdio::null()).output();
            match opened {
                Ok(out) if out.status.success() => Ok(()),
                _ => Err("The ChatGPT app did not open.".into()),
            }
        }
        _ => Err("Ruddy has no app to open for that agent.".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(path: &str) -> PathBuf {
        PathBuf::from(path)
    }

    /// Plans for a Mac whose home is /Users/me, where only `present` exists.
    fn mac(agent: &str, found: &str, real: &str, source: Source, present: &[&str]) -> Plan {
        let present: Vec<PathBuf> = present.iter().map(PathBuf::from).collect();
        plan(agent, &p(found), &p(real), source, Some(Path::new("/Users/me")), &|path: &Path| present.iter().any(|known| known == path))
    }

    #[test]
    fn only_a_genuinely_newer_version_is_newer() {
        assert!(is_newer("0.179.0", "0.177.3"));
        assert!(is_newer("2.1.354", "2.1.352"));
        assert!(is_newer("1.10.0", "1.7.0"), "numbers, not letters");
        assert!(is_newer("v2.0.0", "1.99.99"));
        assert!(!is_newer("2.1.352", "2.1.352"));
        assert!(!is_newer("0.177.3", "0.179.0"));
        assert!(!is_newer("1.0", "1.0.0"));
        assert!(is_newer("1.0.1", "1.0"));
        // Pre-releases, as semver orders them.
        assert!(is_newer("0.3.0-rc.4", "0.2.2-rc.5"));
        assert!(is_newer("1.0.0", "1.0.0-rc.1"));
        assert!(!is_newer("1.0.0-rc.1", "1.0.0"));
        assert!(is_newer("1.0.0-rc.10", "1.0.0-rc.9"));
        assert!(is_newer("1.0.0-rc.1", "1.0.0-beta.2"));
        assert!(is_newer("1.0.0-alpha.beta", "1.0.0-alpha.1"), "words come after numbers");
        assert!(is_newer("1.0.0-alpha.1", "1.0.0-alpha"));
        // Builds count for nothing.
        assert!(!is_newer("1.0.0+abc", "1.0.0+def"));
        // Anything that is not a version is not newer.
        for (latest, current) in [("", "1.0.0"), ("latest", "1.0.0"), ("1.0.0", "unknown"), ("1.0.0-", "0.9.0"), ("1..0", "0.1.0")] {
            assert!(!is_newer(latest, current), "{latest} over {current}");
        }
    }

    #[test]
    fn each_server_answer_is_read_for_its_version() {
        let npm = Feed::Npm { package: "@openai/codex".into(), tag: "latest".into() };
        assert_eq!(npm.read(r#"{"name":"@openai/codex","version":"0.179.0"}"#).as_deref(), Some("0.179.0"));
        assert_eq!(npm.url(), "https://registry.npmjs.org/@openai/codex/latest");
        assert_eq!(Feed::Cask("antigravity".into()).read(r#"{"version":"2.42.0,6194469217894400"}"#).as_deref(), Some("2.42.0"));
        assert_eq!(Feed::Formula("node".into()).read(r#"{"versions":{"stable":"25.1.0"}}"#).as_deref(), Some("25.1.0"));
        assert_eq!(Feed::Claude("stable".into()).read("2.1.352\n").as_deref(), Some("2.1.352"));
        assert_eq!(Feed::Claude("latest".into()).url(), "https://downloads.claude.ai/claude-code-releases/latest");
        assert_eq!(Feed::Agy("darwin_arm64".into()).read(r#"{"version":"1.6.1","url":"https://x"}"#).as_deref(), Some("1.6.1"));
        assert_eq!(Feed::Pi.read(r#"{"schemaVersion":1,"version":"1.10.0"}"#).as_deref(), Some("1.10.0"));
        // As grok 2.0.31 answers `update --check --json`.
        let grok = Feed::Grok("/Users/me/.grok/bin/grok".into());
        assert_eq!(grok.read(r#"{"currentVersion":"2.0.31","installedVersion":"2.0.31","latestVersion":"2.0.32","updateAvailable":true}"#).as_deref(), Some("2.0.32"));
        assert_eq!(grok.read(r#"{"error":"offline"}"#), None);
        assert!(GROK_CHECK.contains(&"--check"), "asking never installs");
        // An error page or nonsense is no version.
        assert_eq!(Feed::Claude("latest".into()).read("<html>Not found</html>"), None);
        assert_eq!(npm.read("{}"), None);
        assert_eq!(npm.read("not json"), None);
    }

    #[test]
    fn claudes_channel_comes_from_its_settings() {
        assert_eq!(channel_in(Some(r#"{"autoUpdatesChannel":"stable"}"#)), "stable");
        assert_eq!(channel_in(Some(r#"{"autoUpdatesChannel":"latest"}"#)), "latest");
        assert_eq!(channel_in(Some("{}")), "latest");
        assert_eq!(channel_in(None), "latest");
        assert_eq!(channel_in(Some("broken")), "latest");
    }

    #[test]
    fn native_installs_update_themselves() {
        let claude = mac(
            "claude",
            "/Users/me/.local/bin/claude",
            "/Users/me/.local/share/claude/versions/bundles/2.1.352@ab/claude.app/Contents/MacOS/claude",
            Source::Shell,
            &[],
        );
        assert_eq!(claude.kind, Kind::Native);
        assert_eq!(claude.run, Some(vec!["/Users/me/.local/bin/claude".into(), "update".into()]));
        assert!(matches!(claude.feed, Some(Feed::Claude(_))), "not taken for an app: {claude:?}");
        let old_local = mac("claude", "/Users/me/.claude/local/claude", "/Users/me/.claude/local/node_modules/@anthropic-ai/claude-code/cli.js", Source::Folder, &[]);
        assert_eq!((old_local.kind, words(old_local.run.as_deref().unwrap())), (Kind::Native, "claude update".to_string()), "not a global package");

        let agy = mac("agy", "/Users/me/.local/bin/agy", "/Users/me/.local/bin/agy", Source::Shell, &[]);
        assert_eq!((agy.kind, words(agy.run.as_deref().unwrap())), (Kind::Native, "agy update".to_string()));
        assert!(matches!(agy.feed, Some(Feed::Agy(_))));

        let pi = mac("pi", "/Users/me/.local/bin/pi", "/Users/me/.pi/agent/bin/pi", Source::Shell, &[]);
        assert_eq!((pi.kind, words(pi.run.as_deref().unwrap())), (Kind::Native, "pi update --self".to_string()));
        assert_eq!(pi.feed, Some(Feed::Pi));

        for at in ["/Users/me/.grok/bin/grok", "/Users/me/.local/bin/grok"] {
            let grok = mac("grok", at, "/Users/me/.grok/downloads/agent-host-2.0.31-macos-aarch64", Source::Shell, &[]);
            assert_eq!((grok.kind, grok.run.clone()), (Kind::Native, Some(vec![at.to_string(), "update".into()])));
            assert_eq!((words(grok.run.as_deref().unwrap()).as_str(), grok.via.as_str(), grok.feed), ("grok update", "its own installer", Some(Feed::Grok(p(at)))));
        }
        let windows = plan("grok", &p(r"C:\Users\me\.grok\bin\grok.exe"), &p(r"C:\Users\me\.grok\bin\grok.exe"), Source::Folder, Some(Path::new(r"C:\Users\me")), &|_: &Path| false);
        assert_eq!((windows.kind, words(windows.run.as_deref().unwrap())), (Kind::Native, "grok update".to_string()));
        // A copy put somewhere by hand is never written over, and still says whether a newer one is out.
        let odd = mac("grok", "/srv/bin/grok", "/srv/bin/grok", Source::Shell, &[]);
        assert_eq!((odd.kind, odd.run, odd.feed), (Kind::Unknown, None, Some(Feed::Grok(p("/srv/bin/grok")))));

        let codex = mac("codex", "/Users/me/.local/bin/codex", "/Users/me/.codex/packages/standalone/current/codex", Source::Shell, &[]);
        assert_eq!((codex.kind, words(codex.run.as_deref().unwrap())), (Kind::Native, "codex update".to_string()));
    }

    #[test]
    fn homebrew_casks_and_formulae_are_told_apart() {
        let cask = mac("codex", "/opt/homebrew/bin/codex", "/opt/homebrew/Caskroom/codex/0.177.3/bin/codex", Source::Ruddy, &["/opt/homebrew/bin/brew"]);
        assert_eq!(cask.kind, Kind::BrewCask);
        assert_eq!(cask.run, Some(["/opt/homebrew/bin/brew", "upgrade", "--cask", "codex"].map(String::from).to_vec()));
        assert_eq!(cask.feed, Some(Feed::Cask("codex".into())));
        assert_eq!(words(cask.run.as_deref().unwrap()), "brew upgrade --cask codex");

        let claude = mac("claude", "/usr/local/bin/claude", "/usr/local/Caskroom/claude-code@latest/2.1.353/claude", Source::Folder, &[]);
        assert_eq!(claude.kind, Kind::BrewCask);
        assert_eq!(claude.run, Some(["brew", "upgrade", "--cask", "claude-code@latest"].map(String::from).to_vec()), "brew from PATH when the prefix has none");
        assert_eq!(claude.feed, Some(Feed::Cask("claude-code@latest".into())));

        let dsh = mac("dsh", "/opt/homebrew/bin/dsh", "/opt/homebrew/Caskroom/deepseek-harness/0.2.2/dsh", Source::Shell, &["/opt/homebrew/bin/brew"]);
        assert_eq!(dsh.kind, Kind::BrewCask);

        let formula = mac("codex", "/opt/homebrew/bin/codex", "/opt/homebrew/Cellar/codex/0.170.0/bin/codex", Source::Ruddy, &["/opt/homebrew/bin/brew"]);
        assert_eq!(formula.kind, Kind::BrewFormula);
        assert_eq!(words(formula.run.as_deref().unwrap()), "brew upgrade codex");
        assert_eq!(formula.feed, Some(Feed::Formula("codex".into())));
    }

    #[test]
    fn node_packages_are_updated_by_the_manager_that_installed_them() {
        let npm = mac(
            "codex",
            "/Users/me/.nvm/versions/node/v22.22.0/bin/codex",
            "/Users/me/.nvm/versions/node/v22.22.0/lib/node_modules/@openai/codex/bin/codex.js",
            Source::Shell,
            &["/Users/me/.nvm/versions/node/v22.22.0/bin/npm"],
        );
        assert_eq!(npm.kind, Kind::Npm);
        assert_eq!(npm.run, Some(["/Users/me/.nvm/versions/node/v22.22.0/bin/npm", "install", "-g", "@openai/codex@latest"].map(String::from).to_vec()));
        assert_eq!(npm.feed, Some(Feed::Npm { package: "@openai/codex".into(), tag: "latest".into() }));

        // The program a package keeps for its platform still belongs to the agent's package.
        let vendored = mac(
            "codex",
            "/opt/homebrew/bin/codex",
            "/opt/homebrew/lib/node_modules/@openai/codex/node_modules/@openai/codex-darwin-arm64/vendor/codex",
            Source::Ruddy,
            &[],
        );
        assert_eq!((vendored.kind, words(vendored.run.as_deref().unwrap())), (Kind::Npm, "npm install -g @openai/codex@latest".to_string()));

        let pnpm = mac(
            "pi",
            "/Users/me/Library/pnpm/pi",
            "/Users/me/Library/pnpm/global/5/.pnpm/@earendil-works+pi-coding-agent@1.7.0/node_modules/@earendil-works/pi-coding-agent/dist/cli.js",
            Source::Shell,
            &[],
        );
        assert_eq!((pnpm.kind, words(pnpm.run.as_deref().unwrap())), (Kind::Pnpm, "pnpm add -g @earendil-works/pi-coding-agent@latest".to_string()));
        // pnpm's shims are scripts, not links: the folder says whose they are.
        let shim = mac("claude", "/Users/me/Library/pnpm/claude", "/Users/me/Library/pnpm/claude", Source::Shell, &[]);
        assert_eq!((shim.kind, words(shim.run.as_deref().unwrap())), (Kind::Pnpm, "pnpm add -g @anthropic-ai/claude-code@latest".to_string()));

        let bun = mac(
            "claude",
            "/Users/me/.bun/bin/claude",
            "/Users/me/.bun/install/global/node_modules/@anthropic-ai/claude-code/cli.js",
            Source::Folder,
            &["/Users/me/.bun/bin/bun"],
        );
        assert_eq!(bun.kind, Kind::Bun);
        assert_eq!(bun.run, Some(["/Users/me/.bun/bin/bun", "add", "-g", "@anthropic-ai/claude-code@latest"].map(String::from).to_vec()));

        let windows = plan(
            "codex",
            &p(r"C:\Users\me\AppData\Roaming\npm\codex.cmd"),
            &p(r"C:\Users\me\AppData\Roaming\npm\codex.cmd"),
            Source::Shell,
            Some(Path::new(r"C:\Users\me")),
            &|_: &Path| false,
        );
        assert_eq!((windows.kind, words(windows.run.as_deref().unwrap())), (Kind::Npm, "npm install -g @openai/codex@latest".to_string()));

        let yarn = mac("codex", "/Users/me/.yarn/bin/codex", "/Users/me/.config/yarn/global/node_modules/@openai/codex/bin/codex.js", Source::Shell, &[]);
        assert_eq!((yarn.kind, yarn.run, yarn.hint.as_deref()), (Kind::Unknown, None, Some("yarn global add @openai/codex@latest")));
    }

    #[test]
    fn a_command_inside_an_app_is_left_to_the_app() {
        let codex = mac(
            "codex",
            "/Applications/ChatGPT.app/Contents/Resources/codex-cli/bin/codex",
            "/Applications/ChatGPT.app/Contents/Resources/codex-cli/bin/codex",
            Source::App,
            &[],
        );
        assert_eq!((codex.kind, codex.run.clone(), codex.app.as_deref()), (Kind::App, None, Some("ChatGPT")));
        let dsh_path = "/Applications/DeepSeek Harness.app/Contents/Resources/runtime/cli/bin/dsh";
        let dsh = mac("dsh", dsh_path, dsh_path, Source::App, &[]);
        assert_eq!((dsh.kind, dsh.run.clone(), dsh.hint.clone()), (Kind::App, None, None));
        assert_eq!(dsh.feed, Some(Feed::Cask("deepseek-harness".into())));
        // An app Homebrew installed can be upgraded with it, by hand.
        let brewed = mac("dsh", dsh_path, dsh_path, Source::App, &["/opt/homebrew/Caskroom/deepseek-harness"]);
        assert_eq!((brewed.run, brewed.hint.as_deref()), (None, Some("brew upgrade --cask deepseek-harness")));
        // An app's copy found on the PATH is still the app's.
        let elsewhere = mac("agy", "/usr/local/bin/agy", "/Applications/Antigravity.app/Contents/Resources/bin/agy", Source::Folder, &[]);
        assert_eq!((elsewhere.kind, elsewhere.app.as_deref()), (Kind::App, Some("Antigravity")));
    }

    #[test]
    fn a_chosen_or_unknown_command_is_never_written_over() {
        let chosen = mac("codex", "/Users/me/tools/codex", "/opt/homebrew/Caskroom/codex/0.177.3/bin/codex", Source::Chosen, &[]);
        assert_eq!((chosen.kind, chosen.run.clone()), (Kind::Custom, None));
        assert_eq!(chosen.hint.as_deref(), Some("brew upgrade --cask codex"), "what would update it is shown");
        assert_eq!(chosen.feed, Some(Feed::Cask("codex".into())));
        let mine = mac("pi", "/Users/me/src/pi/bin/pi", "/Users/me/src/pi/bin/pi", Source::Chosen, &[]);
        assert_eq!((mine.kind, mine.run, mine.hint), (Kind::Custom, None, None));
        assert_eq!(mine.feed, Some(Feed::Pi));

        let nix = mac("claude", "/Users/me/.nix-profile/bin/claude", "/nix/store/abc-claude-code-2.1.300/bin/claude", Source::Shell, &[]);
        assert_eq!((nix.kind, nix.run, nix.via.as_str()), (Kind::Unknown, None, "Nix"));
        let odd = mac("dsh", "/srv/bin/dsh", "/srv/bin/dsh", Source::Shell, &[]);
        assert_eq!((odd.kind, odd.run), (Kind::Unknown, None));
        assert!(matches!(odd.feed, Some(Feed::Npm { .. })));
    }

    #[test]
    fn commands_read_as_a_person_types_them() {
        assert_eq!(words(&["/opt/homebrew/bin/brew".into(), "upgrade".into(), "--cask".into(), "codex".into()]), "brew upgrade --cask codex");
        assert_eq!(words(&[r"C:\Program Files\nodejs\npm.cmd".into(), "install".into(), "-g".into(), "x@latest".into()]), "npm install -g x@latest");
        assert_eq!(words(&["pi".into(), "two words".into()]), "pi \"two words\"");
        assert_eq!(node_package("/a/node_modules/.pnpm/x@1/node_modules/plain/bin.js", None).as_deref(), Some("plain"));
        assert_eq!(node_package("/a/lib/node_modules/@s/n/bin.js", None).as_deref(), Some("@s/n"));
        assert_eq!(node_package("/a/bin/x", None), None);
    }

    #[cfg(unix)]
    #[test]
    fn an_update_streams_what_it_prints_and_can_be_cancelled() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("ruddy-cli-update-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let script = |name: &str, body: &str| {
            let path = dir.join(name);
            std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            path
        };
        let collect = || {
            let (sender, receiver) = mpsc::channel();
            let sender = Mutex::new(sender);
            let sink: Sink = Arc::new(move |event: Event| {
                let _ = sender.lock().unwrap().send(event.what);
            });
            (sink, receiver)
        };
        let until_ended = |events: &mpsc::Receiver<What>, mut each: Box<dyn FnMut(&What)>| {
            let mut seen = Vec::new();
            loop {
                let what = events.recv_timeout(Duration::from_secs(10)).expect("the update ends");
                each(&what);
                let ended = matches!(what, What::Ended { .. });
                seen.push(what);
                if ended {
                    return seen;
                }
            }
        };

        let good = script("good", "printf 'Updating\\n'; printf '\\033[32mDone\\033[0m\\n' >&2; exit 0");
        let agent_bin = script("agent", "echo 'agent 9.9.9'");
        let (sink, events) = collect();
        start("test-good", &[good.to_string_lossy().into_owned(), "update".into()], agent_bin.clone(), sink).unwrap();
        let seen = until_ended(&events, Box::new(|_| {}));
        assert_eq!(seen[0], What::Started { command: "good update".into() });
        let lines: Vec<&What> = seen.iter().filter(|what| matches!(what, What::Line { .. })).collect();
        assert_eq!(lines.len(), 2, "{seen:?}");
        assert!(seen.contains(&What::Line { text: "Done".into() }), "colour codes gone: {seen:?}");
        assert_eq!(seen.last(), Some(&What::Ended { ok: true, cancelled: false, message: None, version: Some("9.9.9".into()) }));

        let bad = script("bad", "echo 'npm error code EACCES' >&2; exit 243");
        let (sink, events) = collect();
        start("test-bad", &[bad.to_string_lossy().into_owned()], agent_bin.clone(), sink).unwrap();
        let seen = until_ended(&events, Box::new(|_| {}));
        assert!(matches!(seen.last(), Some(What::Ended { ok: false, cancelled: false, message: Some(m), .. }) if m == "npm error code EACCES"), "{seen:?}");

        let hang = script("hang", "echo waiting; exec sleep 30");
        let (sink, events) = collect();
        start("test-hang", &[hang.to_string_lossy().into_owned()], agent_bin.clone(), sink.clone()).unwrap();
        assert!(start("test-hang", &[hang.to_string_lossy().into_owned()], agent_bin, sink).is_err(), "one at a time");
        let seen = until_ended(&events, Box::new(|what| {
            if matches!(what, What::Line { .. }) {
                cancel("test-hang");
            }
        }));
        assert!(matches!(seen.last(), Some(What::Ended { ok: false, cancelled: true, message: None, .. })), "{seen:?}");
        assert!(!RUNNING.lock().unwrap().contains_key("test-hang"));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Asks the real release servers about this machine's agents. Changes nothing.
    /// `cargo test --lib cli_update::tests::this_machine -- --ignored --nocapture`
    #[test]
    #[ignore = "asks the release servers on the internet"]
    fn this_machine() {
        for update in check(true) {
            println!(
                "{}: {:?} → {:?} newer {} via {} ({:?}) can update {} with {:?}",
                update.agent, update.current, update.latest, update.newer, update.via, update.kind, update.can_update, update.command
            );
            assert!(update.latest.is_some(), "{} has a newest version", update.agent);
        }
    }
}
