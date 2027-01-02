//! Where each agent's command is. After Mallard's CLI discovery: the command you chose in
//! Settings, or else the first one found in Ruddy's own PATH, in your login shell's PATH, in the
//! usual install folders, and last inside the agent's own app.
//!
//! An app opened from the Dock gets a bare PATH (`/usr/bin:/bin:/usr/sbin:/sbin`), so the folders
//! nvm, Homebrew, pnpm or bun add in `~/.zprofile` and `~/.zshrc` are only known to the shell.
//! Ruddy asks it once, the way VS Code, Zed and Mallard do, and keeps the answer until Check again.
//! A command you chose is never swapped for another copy: if it goes, Settings says so.

use serde::Serialize;
use std::collections::BTreeMap;
use std::env;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{mpsc, Condvar, LazyLock, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

/// The agents whose command can be chosen in Settings, by the name of their command.
pub const AGENTS: [&str; 6] = ["claude", "codex", "agy", "grok", "dsh", "pi"];
/// The longest the shell may take to say its PATH. It took 4.3 s on a Mac with nvm and conda.
const SHELL_TIMEOUT: Duration = Duration::from_secs(10);
const SHELL_OUTPUT_LIMIT: usize = 64 * 1024;
const POLL: Duration = Duration::from_millis(10);
/// How long the output may trail the shell's exit, for a pipe a helper it started still holds.
const OUTPUT_GRACE: Duration = Duration::from_millis(250);

/// Which step found the command.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    /// The path chosen in Settings.
    Chosen,
    /// Ruddy's own PATH.
    Ruddy,
    /// The PATH the login shell sets.
    Shell,
    /// One of the usual install folders.
    Folder,
    /// Inside the agent's own app.
    App,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub path: PathBuf,
    pub source: Source,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Missing {
    /// The chosen command is no longer there. Nothing else is run in its place.
    ChosenGone(PathBuf),
    NotFound,
}

/// Where `name` is: the chosen command, or the first found by the steps above.
pub fn command(name: &str) -> Result<Found, Missing> {
    discover(name, chosen(name).as_deref(), &ruddy_dirs(), shell_dirs, &folders(), || app_dirs(name))
}

/// The steps, with the folders handed in so tests can give their own. The shell and the apps are
/// asked only when the steps before them found nothing.
fn discover(
    name: &str,
    chosen: Option<&Path>,
    ruddy: &[PathBuf],
    shell: impl FnOnce() -> Vec<PathBuf>,
    folders: &[PathBuf],
    apps: impl FnOnce() -> Vec<PathBuf>,
) -> Result<Found, Missing> {
    if let Some(chosen) = chosen {
        return if runnable(chosen) {
            Ok(Found { path: chosen.to_path_buf(), source: Source::Chosen })
        } else {
            Err(Missing::ChosenGone(chosen.to_path_buf()))
        };
    }
    let found = |dirs: &[PathBuf], source| find_in(name, dirs).map(|path| Found { path, source });
    found(ruddy, Source::Ruddy)
        .or_else(|| found(&shell(), Source::Shell))
        .or_else(|| found(folders, Source::Folder))
        .or_else(|| found(&apps(), Source::App))
        .ok_or(Missing::NotFound)
}

/// The first runnable `name` in `dirs`, in order. Only absolute folders count, so an empty or
/// relative PATH entry never turns a file in the project into a command.
fn find_in(name: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    let names: Vec<String> = if cfg!(windows) { vec![format!("{name}.exe"), format!("{name}.cmd")] } else { vec![name.to_string()] };
    dirs.iter()
        .filter(|dir| dir.is_absolute())
        // Store apps' aliases: Claude's desktop app puts a `claude.exe` there that is not Claude Code.
        .filter(|dir| !(cfg!(windows) && dir.ends_with(r"Microsoft\WindowsApps")))
        .flat_map(|dir| names.iter().map(move |name| dir.join(name)))
        .find(|path| runnable(path))
}

/// A file that can be run: not a folder, not a link to nothing, with its execute bit set.
pub fn runnable(path: &Path) -> bool {
    path.is_file() && executable(path)
}

#[cfg(unix)]
fn executable(path: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(path) = std::ffi::CString::new(path.as_os_str().as_bytes()) else {
        return false;
    };
    // SAFETY: access only reads the path and checks permissions.
    unsafe { libc::access(path.as_ptr(), libc::X_OK) == 0 }
}

#[cfg(not(unix))]
fn executable(_: &Path) -> bool {
    true
}

/// PATH for what Ruddy starts, so agents and the tools they run find node, git and the rest: the
/// shell's folders first, in the shell's own order, as a terminal would have them.
pub fn search_path() -> OsString {
    let dirs: Vec<PathBuf> = shell_dirs().into_iter().chain(ruddy_dirs()).chain(folders()).collect();
    let dirs = with_resources(unique(dirs));
    env::join_paths(dirs).unwrap_or_else(|_| env::var_os("PATH").unwrap_or_default())
}

/// Codex on Windows runs helpers from a `codex-resources` folder beside its `codex.exe`, and
/// finds them on PATH only (openai/codex#28278): each such folder goes right after Codex's.
fn with_resources(dirs: Vec<PathBuf>) -> Vec<PathBuf> {
    if !cfg!(windows) {
        return dirs;
    }
    let mut out = Vec::new();
    for dir in dirs {
        let resources: Vec<PathBuf> = if dir.join("codex.exe").is_file() {
            [Some(dir.join("codex-resources")), dir.parent().map(|up| up.join("codex-resources"))].into_iter().flatten().filter(|res| res.is_dir()).collect()
        } else {
            Vec::new()
        };
        out.push(dir);
        for res in resources {
            if !out.contains(&res) {
                out.push(res);
            }
        }
    }
    out
}

fn unique(dirs: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut seen = Vec::new();
    for dir in dirs {
        if dir.is_absolute() && !seen.contains(&dir) {
            seen.push(dir);
        }
    }
    seen
}

/// The absolute folders of Ruddy's own PATH.
fn ruddy_dirs() -> Vec<PathBuf> {
    env::var_os("PATH").map(|path| env::split_paths(&path).filter(|dir| dir.is_absolute()).collect()).unwrap_or_default()
}

fn home() -> Option<PathBuf> {
    crate::sys::home_var().map(PathBuf::from)
}

/// The folders the agents' own installers use, and Homebrew's.
#[cfg(not(windows))]
fn folders() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(home) = home() {
        for extra in [".local/bin", ".claude/local", ".grok/bin", ".npm-global/bin", ".bun/bin", ".cargo/bin"] {
            dirs.push(home.join(extra));
        }
    }
    dirs.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
    dirs
}

/// The folders the agents' installers use on Windows: Claude Code's, Grok Build's and Pi's own, WinGet's
/// links, npm's, pnpm's and Bun's, Codex's own, Scoop's, and Node's for the npm launchers.
#[cfg(windows)]
fn folders() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let var = |name: &str| env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from);
    if let Some(home) = home() {
        for extra in [r".local\bin", r".grok\bin", r".pi\agent\bin", r".bun\bin", r"scoop\shims", r".cargo\bin"] {
            dirs.push(home.join(extra));
        }
    }
    if let Some(local) = var("LOCALAPPDATA") {
        for extra in [r"Microsoft\WinGet\Links", r"Programs\OpenAI\Codex\bin", "pnpm", r"pi-node\current"] {
            dirs.push(local.join(extra));
        }
    }
    if let Some(roaming) = var("APPDATA") {
        dirs.push(roaming.join("npm"));
    }
    if let Some(programs) = var("ProgramFiles") {
        dirs.push(programs.join("nodejs"));
    }
    dirs
}

/// The folders inside an agent's own app that hold its command.
#[cfg(windows)]
fn app_dirs(name: &str) -> Vec<PathBuf> {
    match name {
        crate::dsh::ID => crate::dsh::windows_install().map(|dir| dir.join(r"resources\runtime\cli\bin")).into_iter().collect(),
        _ => Vec::new(),
    }
}

/// The folders inside an agent's own app that hold its command.
#[cfg(not(windows))]
fn app_dirs(name: &str) -> Vec<PathBuf> {
    let applications = [Some(PathBuf::from("/Applications")), home().map(|home| home.join("Applications"))];
    match name {
        "codex" => applications.into_iter().flatten().filter_map(|folder| chatgpt_cli_dir(&folder.join(CHATGPT.0))).collect(),
        crate::dsh::ID => applications.into_iter().flatten().map(|folder| crate::dsh::cli_dir(&folder)).collect(),
        _ => Vec::new(),
    }
}

/// OpenAI's ChatGPT app, which carries a Codex of its own: its name, its id and its executable.
#[cfg_attr(windows, allow(dead_code))]
const CHATGPT: (&str, &str, &str) = ("ChatGPT.app", "com.openai.codex", "ChatGPT");

/// The folder of the Codex inside `app`, if `app` is OpenAI's ChatGPT and the Codex stays inside it.
#[cfg_attr(windows, allow(dead_code))]
fn chatgpt_cli_dir(app: &Path) -> Option<PathBuf> {
    let about = fs::symlink_metadata(app).ok()?;
    if !about.is_dir() || about.file_type().is_symlink() {
        return None;
    }
    let info = plist::Value::from_file(app.join("Contents/Info.plist")).ok()?.into_dictionary()?;
    let says = |key: &str| info.get(key).and_then(plist::Value::as_string);
    if says("CFBundleIdentifier") != Some(CHATGPT.1) || says("CFBundleExecutable") != Some(CHATGPT.2) {
        return None;
    }
    let dir = app.join("Contents/Resources/codex-cli/bin");
    let inside = fs::canonicalize(dir.join("codex")).ok()?.starts_with(fs::canonicalize(app).ok()?);
    inside.then_some(dir)
}

// ---------------------------------------------------------------------------
// The commands chosen in Settings
// ---------------------------------------------------------------------------

/// The file they are kept in, in Ruddy's data folder. Set once, as the app starts.
static CHOSEN_FILE: OnceLock<PathBuf> = OnceLock::new();
static CHOSEN: LazyLock<Mutex<Option<BTreeMap<String, PathBuf>>>> = LazyLock::new(Default::default);

/// Says where the chosen commands are kept.
pub fn settle(data: &Path) {
    let _ = CHOSEN_FILE.set(data.join("commands.json"));
}

fn all_chosen() -> BTreeMap<String, PathBuf> {
    let mut kept = CHOSEN.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    kept.get_or_insert_with(|| CHOSEN_FILE.get().map(|file| read_kept(file)).unwrap_or_default()).clone()
}

/// The commands kept in `file`. A file that is missing or unreadable keeps none.
fn read_kept(file: &Path) -> BTreeMap<String, PathBuf> {
    fs::read_to_string(file).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
}

/// Writes `all` to `file` in one step: a new file, then renamed over the old one.
fn write_kept(file: &Path, all: &BTreeMap<String, PathBuf>) -> Result<(), String> {
    let text = serde_json::to_string_pretty(all).map_err(|err| err.to_string())?;
    let fresh = file.with_extension("json.new");
    fs::create_dir_all(file.parent().unwrap_or(Path::new(".")))
        .and_then(|()| fs::write(&fresh, text))
        .and_then(|()| fs::rename(&fresh, file))
        .map_err(|err| format!("Ruddy could not keep the command: {err}"))
}

/// The command chosen for `name` in Settings, if any.
pub fn chosen(name: &str) -> Option<PathBuf> {
    all_chosen().remove(name)
}

/// Keeps `path` as the command for `name`, or (None, or nothing typed) goes back to finding it.
/// A path that is not a command Ruddy can run is refused, and what was kept stays.
pub fn choose(name: &str, path: Option<&str>) -> Result<(), String> {
    if !AGENTS.contains(&name) {
        return Err("Ruddy has no command to set for that agent.".into());
    }
    let path = path.map(str::trim).filter(|path| !path.is_empty()).map(|path| checked(path, home().as_deref())).transpose()?;
    let file = CHOSEN_FILE.get().ok_or("Ruddy has nowhere to keep the command yet.")?;
    let mut all = all_chosen();
    match path {
        Some(path) => all.insert(name.to_string(), path),
        None => all.remove(name),
    };
    write_kept(file, &all)?;
    *CHOSEN.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(all);
    Ok(())
}

/// `typed` as a path to keep: `~` stands for the home folder, and the file must be one Ruddy can
/// run. The path is kept as written, not resolved: an installer's link survives its next update.
fn checked(typed: &str, home: Option<&Path>) -> Result<PathBuf, String> {
    let path = match (typed.strip_prefix('~'), home) {
        (Some(""), Some(home)) => home.to_path_buf(),
        (Some(rest), Some(home)) if rest.starts_with('/') => home.join(rest.trim_start_matches('/')),
        _ => PathBuf::from(typed),
    };
    if !path.is_absolute() {
        return Err("Type the whole path, starting with / or ~.".into());
    }
    if path.is_dir() {
        return Err("That is a folder. Choose the command inside it.".into());
    }
    if !path.is_file() {
        return Err("Nothing is at that path.".into());
    }
    if !executable(&path) {
        return Err("That file can’t be run as a command.".into());
    }
    Ok(path)
}

// ---------------------------------------------------------------------------
// The login shell's PATH
// ---------------------------------------------------------------------------

/// Where the shell's answer stands. What it said is kept, failure included: a failed probe is not
/// run again each time the window comes to the front. Check again asks again.
enum Shell {
    NotAsked,
    Asking,
    Said(Vec<PathBuf>),
}

static SHELL: Mutex<Shell> = Mutex::new(Shell::NotAsked);
/// The voice providers' keys the shell's startup files set, asked for along with its PATH. Kept in
/// memory only: never written down, and never handed to what Ruddy starts.
static SHELL_KEYS: Mutex<BTreeMap<String, String>> = Mutex::new(BTreeMap::new());
/// Wakes the looks that wait for the shell's first answer.
static SAID: Condvar = Condvar::new();

fn shell_state() -> std::sync::MutexGuard<'static, Shell> {
    SHELL.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The folders of your login shell's PATH. Empty when a terminal started Ruddy: its PATH is the
/// shell's. The shell is asked once, on a thread of its own (`warm`, as Ruddy starts). A look made
/// before it answers waits for it, except on the main thread: the window does not freeze for it,
/// and such a look goes on with Ruddy's own PATH and the usual folders.
pub fn shell_dirs() -> Vec<PathBuf> {
    if launched_from_terminal() {
        return Vec::new();
    }
    let may_wait = std::thread::current().name() != Some("main");
    let mut state = shell_state();
    loop {
        match &*state {
            Shell::Said(dirs) => return dirs.clone(),
            Shell::NotAsked => {
                *state = Shell::Asking;
                thread::spawn(|| {
                    let dirs = ask_shell().unwrap_or_default();
                    *shell_state() = Shell::Said(dirs);
                    SAID.notify_all();
                });
            }
            Shell::Asking if !may_wait => return Vec::new(),
            Shell::Asking => state = SAID.wait(state).unwrap_or_else(|poisoned| poisoned.into_inner()),
        }
    }
}

/// An API key from the environment: Ruddy's own, or else what the login shell sets, which an app
/// opened from the Dock does not have. Waits for the shell's answer, as `shell_dirs` does.
pub fn env_key(name: &str) -> Option<String> {
    let set = |value: String| Some(value.trim().to_string()).filter(|value| !value.is_empty());
    if let Some(own) = env::var(name).ok().and_then(set) {
        return Some(own);
    }
    if launched_from_terminal() {
        return None;
    }
    let _ = shell_dirs();
    shell_keys().get(name).cloned()
}

fn shell_keys() -> std::sync::MutexGuard<'static, BTreeMap<String, String>> {
    SHELL_KEYS.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(not(windows))]
fn ask_shell() -> Result<Vec<PathBuf>, String> {
    let shell = login_shell().ok_or("no login shell")?;
    let (dirs, keys) = probe(&shell, &home().ok_or("no home folder")?)?;
    *shell_keys() = keys;
    Ok(dirs)
}

/// On Windows there is no login shell to ask: the PATH Windows keeps for this user and for the
/// computer is read instead, as it is now. Ruddy's own was copied when it started, and misses
/// an agent installed since.
#[cfg(windows)]
fn ask_shell() -> Result<Vec<PathBuf>, String> {
    use windows_registry::{CURRENT_USER, LOCAL_MACHINE};
    let read = |key: &windows_registry::Key, path: &str| key.open(path).and_then(|key| key.get_string("Path")).ok();
    // Keys set since Ruddy started, the user's before the computer's.
    let key_of = |name: &str| {
        let from = |key: &windows_registry::Key, path: &str| key.open(path).and_then(|key| key.get_string(name)).ok();
        from(CURRENT_USER, "Environment")
            .or_else(|| from(LOCAL_MACHINE, r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment"))
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
    };
    *shell_keys() = crate::voice::ENV_KEYS.iter().filter_map(|name| Some((name.to_string(), key_of(name)?))).collect();
    // The computer's first, then the user's: the order Windows builds a PATH in.
    let system = read(LOCAL_MACHINE, r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment");
    let user = read(CURRENT_USER, "Environment");
    let dirs: Vec<PathBuf> = [system, user]
        .into_iter()
        .flatten()
        .flat_map(|path| expanded(&path).split(';').map(str::trim).filter(|dir| !dir.is_empty()).map(PathBuf::from).collect::<Vec<_>>())
        .filter(|dir| dir.is_absolute())
        .collect();
    if dirs.is_empty() {
        return Err("Windows keeps no PATH".into());
    }
    Ok(dirs)
}

/// `%NAME%` in a PATH Windows keeps, as this process's variables have it. A name it does not
/// have is left as written.
#[cfg_attr(not(windows), allow(dead_code))]
fn expanded(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        match after.find('%') {
            Some(end) if end > 0 => {
                let name = &after[..end];
                match env::var(name) {
                    Ok(value) => out.push_str(&value),
                    Err(_) => {
                        out.push('%');
                        out.push_str(name);
                        out.push('%');
                    }
                }
                rest = &after[end + 1..];
            }
            _ => {
                out.push('%');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Asks the shell ahead of the first look, as Ruddy starts.
pub fn warm() {
    let _ = shell_dirs();
}

/// Asks the shell again, for Check again. Looks meanwhile go on with what it said before; a shell
/// that fails this time leaves the last answer in place.
pub fn ask_shell_again() {
    if launched_from_terminal() {
        return;
    }
    let fresh = ask_shell();
    let mut state = shell_state();
    match (fresh, &*state) {
        (Ok(dirs), _) => *state = Shell::Said(dirs),
        (Err(_), Shell::Said(_)) => {}
        (Err(_), _) => *state = Shell::Said(Vec::new()),
    }
    drop(state);
    SAID.notify_all();
}

/// A terminal's shell exports SHLVL of one or more; launchd, the Dock and `open` export none.
fn launched_from_terminal() -> bool {
    // On Windows what Windows keeps is read, not a shell: it is never in the way.
    !cfg!(windows) && shell_level_says_terminal(env::var_os("SHLVL").as_deref())
}

fn shell_level_says_terminal(level: Option<&OsStr>) -> bool {
    level.and_then(OsStr::to_str).and_then(|level| level.trim().parse::<u32>().ok()).is_some_and(|level| level > 0)
}

/// SHELL, or the account's own login shell when the launch left SHELL out.
#[cfg_attr(windows, allow(dead_code))]
fn login_shell() -> Option<PathBuf> {
    env::var_os("SHELL").map(PathBuf::from).filter(|shell| shell.is_absolute()).or_else(account_shell)
}

#[cfg(unix)]
fn account_shell() -> Option<PathBuf> {
    use std::os::unix::ffi::OsStrExt;
    let mut buffer = vec![0u8; 16 * 1024];
    // SAFETY: passwd and result are out-parameters; the buffer outlives the call and the copy.
    unsafe {
        let mut passwd: libc::passwd = std::mem::zeroed();
        let mut result: *mut libc::passwd = std::ptr::null_mut();
        let status = libc::getpwuid_r(libc::getuid(), &mut passwd, buffer.as_mut_ptr().cast(), buffer.len(), &mut result);
        if status != 0 || result.is_null() || passwd.pw_shell.is_null() {
            return None;
        }
        let shell = PathBuf::from(OsStr::from_bytes(std::ffi::CStr::from_ptr(passwd.pw_shell).to_bytes()));
        shell.is_absolute().then_some(shell)
    }
}

#[cfg(not(unix))]
#[allow(dead_code)]
fn account_shell() -> Option<PathBuf> {
    None
}

/// Runs `shell -i -l -c` in `home` and reads back only its PATH, between two copies of a random
/// mark so nothing the startup files print can pass for it, and after it the voice providers' keys
/// between marks of their own. Bash and zsh only: their flags are known.
#[cfg_attr(windows, allow(dead_code))]
fn probe(shell: &Path, home: &Path) -> Result<(Vec<PathBuf>, BTreeMap<String, String>), String> {
    let known = shell.file_name().and_then(OsStr::to_str).is_some_and(|name| matches!(name, "zsh" | "bash"));
    if !known {
        return Err(format!("{} is not a shell Ruddy knows", shell.display()));
    }
    let mark = uuid::Uuid::new_v4().simple().to_string();
    let key_mark = uuid::Uuid::new_v4().simple().to_string();
    // Only the keys' names are on the command line; the shell fills them in as it prints.
    let keys: String = crate::voice::ENV_KEYS.iter().map(|name| format!(" \"${{{name}-}}\" '{key_mark}'")).collect();
    let mut command = crate::sys::command(shell);
    command
        .args(["-i", "-l", "-c", &format!("printf '%s' '{mark}' \"$PATH\" '{mark}' '{key_mark}'{keys}")])
        .current_dir(home)
        .env("RUDDY_RESOLVING_ENVIRONMENT", "1");
    let (_, said) = run(&mut command, SHELL_TIMEOUT, SHELL_OUTPUT_LIMIT)?;
    Ok((marked_path(&said, &mark)?, marked_keys(&said, &key_mark)))
}

/// The keys between the marks, in the order they were asked for. None set, or an answer that does
/// not have them all, is no keys.
#[cfg_attr(windows, allow(dead_code))]
fn marked_keys(said: &[u8], mark: &str) -> BTreeMap<String, String> {
    let said = String::from_utf8_lossy(said);
    let parts: Vec<&str> = said.split(mark).collect();
    if parts.len() != crate::voice::ENV_KEYS.len() + 2 {
        return BTreeMap::new();
    }
    crate::voice::ENV_KEYS
        .iter()
        .zip(&parts[1..])
        .map(|(name, value)| (name.to_string(), value.trim().to_string()))
        .filter(|(_, value)| !value.is_empty())
        .collect()
}

/// The one block between two marks, as absolute folders.
#[cfg_attr(windows, allow(dead_code))]
fn marked_path(said: &[u8], mark: &str) -> Result<Vec<PathBuf>, String> {
    let said = String::from_utf8_lossy(said);
    let mut parts = said.split(mark);
    let (Some(_), Some(path), Some(_), None) = (parts.next(), parts.next(), parts.next(), parts.next()) else {
        return Err("the shell did not say its PATH".into());
    };
    let dirs: Vec<PathBuf> = env::split_paths(path).filter(|dir| dir.is_absolute()).collect();
    if dirs.is_empty() {
        return Err("the shell's PATH has no folders".into());
    }
    Ok(dirs)
}

/// Runs `command` with no input, for at most `timeout`, and returns how it ended and what it
/// printed, up to `limit` bytes. It runs in a process group of its own: on a timeout the whole
/// group goes, and so does a helper it started that still holds the output once it has ended.
pub fn run(command: &mut Command, timeout: Duration, limit: usize) -> Result<(ExitStatus, Vec<u8>), String> {
    command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    crate::sys::own_group(command);
    let mut until = Instant::now() + timeout;
    let mut child = command.spawn().map_err(|err| format!("it did not start ({err})"))?;
    let Some(mut out) = child.stdout.take() else {
        end(&mut child);
        return Err("could not read what it printed".into());
    };
    let (said, heard) = mpsc::channel();
    thread::spawn(move || {
        let mut chunk = [0u8; 8192];
        while let Ok(read @ 1..) = out.read(&mut chunk) {
            if said.send(chunk[..read].to_vec()).is_err() {
                break;
            }
        }
    });
    let mut bytes = Vec::new();
    let mut status = None;
    let mut closed = false;
    loop {
        if status.is_none() {
            match child.try_wait() {
                Ok(Some(ended)) => {
                    status = Some(ended);
                    until = Instant::now() + OUTPUT_GRACE;
                }
                Ok(None) => {}
                Err(err) => {
                    end(&mut child);
                    return Err(err.to_string());
                }
            }
        }
        if let (true, Some(status)) = (closed, status) {
            return Ok((status, bytes));
        }
        let now = Instant::now();
        if now >= until {
            let Some(status) = status else {
                end(&mut child);
                return Err(format!("it gave no answer in {} s", timeout.as_secs()));
            };
            // It has ended, but something it started still holds its output: that goes too.
            stop_group(&child);
            return Ok((status, bytes));
        }
        if closed {
            thread::sleep(POLL);
            continue;
        }
        match heard.recv_timeout(POLL.min(until - now)) {
            Ok(chunk) => {
                bytes.extend(chunk);
                if bytes.len() > limit {
                    end(&mut child);
                    return Err("it printed too much".into());
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => closed = true,
        }
    }
}

/// Ends `child` and everything in its process group.
fn end(child: &mut Child) {
    stop_group(child);
    let _ = child.kill();
    let _ = child.wait();
}

fn stop_group(child: &Child) {
    #[cfg(unix)]
    if let Ok(group) = libc::pid_t::try_from(child.id()) {
        // SAFETY: signals the group this child leads; it was started in a group of its own.
        unsafe {
            libc::killpg(group, libc::SIGKILL);
        }
    }
    // Windows has no groups to signal: what is below it goes.
    #[cfg(windows)]
    crate::strays::end_below(child.id());
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn folder() -> PathBuf {
        let dir = env::temp_dir().join(format!("ruddy-find-{}", uuid::Uuid::new_v4().simple()));
        fs::create_dir_all(&dir).unwrap();
        fs::canonicalize(dir).unwrap()
    }

    fn script(path: &Path, body: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[test]
    fn the_agents_own_installers_folders_are_looked_in() {
        assert_eq!(AGENTS, ["claude", "codex", "agy", "grok", "dsh", "pi"]);
        let home = home().unwrap();
        for own in [".local/bin", ".grok/bin"] {
            assert!(super::folders().contains(&home.join(own)), "{own}");
        }
    }

    #[test]
    fn each_step_is_asked_in_order_and_the_shell_only_when_needed() {
        let root = folder();
        let [ruddy, shell, usual, app] = ["ruddy", "shell", "usual", "App.app/bin"].map(|dir| root.join(dir));
        for dir in [&ruddy, &shell, &usual, &app] {
            script(&dir.join("agent"), "true");
        }
        let asked = std::cell::Cell::new(0);
        let look = |chosen: Option<&Path>| {
            discover(
                "agent",
                chosen,
                &[ruddy.clone()],
                || {
                    asked.set(asked.get() + 1);
                    vec![shell.clone()]
                },
                &[usual.clone()],
                || vec![app.clone()],
            )
        };
        for (dir, source, shell_asked) in
            [(&ruddy, Source::Ruddy, 0), (&shell, Source::Shell, 1), (&usual, Source::Folder, 2), (&app, Source::App, 3)]
        {
            assert_eq!(look(None), Ok(Found { path: dir.join("agent"), source }));
            assert_eq!(asked.get(), shell_asked, "the shell is asked only once Ruddy's PATH has no {dir:?}");
            fs::remove_file(dir.join("agent")).unwrap();
        }
        assert_eq!(look(None), Err(Missing::NotFound));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn a_chosen_command_wins_and_is_never_swapped_for_another() {
        let root = folder();
        let elsewhere = root.join("elsewhere");
        script(&elsewhere.join("agent"), "true");
        let chosen = root.join("mine/agent");
        script(&chosen, "true");
        let look = |chosen: &Path| discover("agent", Some(chosen), &[elsewhere.clone()], || panic!("no shell for a chosen one"), &[], Vec::new);
        assert_eq!(look(&chosen), Ok(Found { path: chosen.clone(), source: Source::Chosen }));
        fs::remove_file(&chosen).unwrap();
        // Gone: Ruddy says so, though another copy is right there.
        assert_eq!(look(&chosen), Err(Missing::ChosenGone(chosen.clone())));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn only_runnable_files_in_absolute_folders_count() {
        let root = folder();
        let plain = root.join("plain");
        fs::create_dir_all(&plain).unwrap();
        fs::write(plain.join("agent"), "not a program").unwrap();
        let link = root.join("link");
        fs::create_dir_all(&link).unwrap();
        // Like ~/.local/bin/codex on a Mac whose Codex.app was renamed.
        std::os::unix::fs::symlink(root.join("gone/agent"), link.join("agent")).unwrap();
        let good = root.join("good");
        script(&good.join("agent"), "true");
        let dirs = [PathBuf::from("good"), plain.clone(), link.clone(), good.clone()];
        assert_eq!(find_in("agent", &dirs), Some(good.join("agent")));
        assert_eq!(find_in("agent", &dirs[..3]), None);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn a_typed_path_is_checked_before_it_is_kept() {
        let root = folder();
        let tool = root.join("bin/dsh");
        script(&tool, "true");
        let plain = root.join("bin/notes.txt");
        fs::write(&plain, "words").unwrap();
        assert_eq!(checked(tool.to_str().unwrap(), None), Ok(tool.clone()));
        assert_eq!(checked("~/bin/dsh", Some(&root)), Ok(tool.clone()));
        assert!(checked("bin/dsh", Some(&root)).unwrap_err().contains("whole path"));
        assert!(checked(root.join("bin").to_str().unwrap(), None).unwrap_err().contains("folder"));
        assert!(checked(root.join("bin/none").to_str().unwrap(), None).unwrap_err().contains("Nothing"));
        assert!(checked(plain.to_str().unwrap(), None).unwrap_err().contains("can’t be run"));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn chosen_commands_are_kept_in_a_file_of_their_own() {
        let root = folder();
        let file = root.join("data/commands.json");
        assert!(read_kept(&file).is_empty(), "nothing kept yet");
        let all = BTreeMap::from([("codex".to_string(), PathBuf::from("/opt/codex/bin/codex"))]);
        write_kept(&file, &all).unwrap();
        assert_eq!(read_kept(&file), all);
        assert!(!file.with_extension("json.new").exists());
        write_kept(&file, &BTreeMap::new()).unwrap();
        assert!(read_kept(&file).is_empty());
        fs::write(&file, "not json").unwrap();
        assert!(read_kept(&file).is_empty(), "a broken file keeps none");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn the_shells_path_is_read_between_the_marks_only() {
        let dirs = marked_path(b"Welcome!\nMARK/a/bin:relative::/usr/binMARK", "MARK").unwrap();
        assert_eq!(dirs, [PathBuf::from("/a/bin"), PathBuf::from("/usr/bin")]);
        for said in [&b"no marks"[..], b"MARK/usr/bin", b"MARK/a MARK/b MARK", b"MARKrelative:bin MARK"] {
            assert!(marked_path(said, "MARK").is_err(), "{}", String::from_utf8_lossy(said));
        }
    }

    #[test]
    fn keys_are_read_only_from_a_whole_answer() {
        let keys = marked_keys(b"noise MAR PATH KEYsk-1KEYKEY g KEYKEY", "KEY");
        assert_eq!(keys, BTreeMap::from([("OPENAI_API_KEY".into(), "sk-1".into()), ("GEMINI_API_KEY".into(), "g".into())]));
        assert!(marked_keys(b"KEYsk-1KEY", "KEY").is_empty());
        assert!(marked_keys(b"", "KEY").is_empty());
    }

    #[test]
    fn a_shell_level_means_a_terminal_started_ruddy() {
        for (level, terminal) in [(Some("1"), true), (Some(" 3 "), true), (Some("0"), false), (Some(""), false), (Some("x"), false), (None, false)] {
            assert_eq!(shell_level_says_terminal(level.map(OsStr::new)), terminal, "{level:?}");
        }
    }

    #[test]
    fn a_stand_in_shell_is_asked_for_its_path() {
        let root = folder();
        let home = root.join("home");
        fs::create_dir_all(&home).unwrap();
        // Startup noise, then the probe's own command under the stand-in's PATH.
        let zsh = root.join("zsh");
        script(
            &zsh,
            &format!(
                "echo 'Last login: today'\n\
                 test \"$1 $2 $3\" = '-i -l -c' || exit 9\n\
                 test \"$PWD\" = '{}' || exit 8\n\
                 test \"$RUDDY_RESOLVING_ENVIRONMENT\" = 1 || exit 7\n\
                 unset OPENAI_API_KEY GEMINI_API_KEY SILICONFLOW_API_KEY\n\
                 GROQ_API_KEY=' from-the-shell ' PATH='/stand/in/bin:rel::/usr/bin' exec /bin/sh -c \"$4\"",
                home.display()
            ),
        );
        let (dirs, keys) = probe(&zsh, &home).unwrap();
        assert_eq!(dirs, [PathBuf::from("/stand/in/bin"), PathBuf::from("/usr/bin")]);
        assert_eq!(keys, BTreeMap::from([("GROQ_API_KEY".to_string(), "from-the-shell".to_string())]));
        let fish = root.join("fish");
        script(&fish, "echo nothing");
        assert!(probe(&fish, &home).unwrap_err().contains("not a shell Ruddy knows"));
        let bash = root.join("bash");
        script(&bash, "echo 'no marks here'");
        assert!(probe(&bash, &home).is_err());
        let _ = fs::remove_dir_all(root);
    }

    /// Whether the process numbered in `file` has gone, waiting up to two seconds for it.
    fn gone(file: &Path) -> bool {
        let read = fs::read_to_string(file).unwrap_or_default();
        let pid: libc::pid_t = read.trim().parse().unwrap_or_else(|_| panic!("no process id in {}: {read:?}", file.display()));
        let until = Instant::now() + Duration::from_secs(2);
        // SAFETY: signal 0 only asks whether the process is still there.
        while unsafe { libc::kill(pid, 0) } == 0 {
            if Instant::now() > until {
                return false;
            }
            thread::sleep(Duration::from_millis(20));
        }
        true
    }

    #[test]
    fn a_shell_that_hangs_is_stopped_with_what_it_started() {
        let root = folder();
        let pid_file = root.join("helper.pid");
        let bash = root.join("bash");
        script(&bash, &format!("sleep 60 & echo $! > '{}'\nsleep 60", pid_file.display()));
        // Long enough for the stand-in to start its helper on a busy machine; far short of its sleep.
        let started = Instant::now();
        assert!(run(&mut crate::sys::command(&bash), Duration::from_millis(1500), 1024).unwrap_err().contains("no answer in"));
        assert!(started.elapsed() < Duration::from_secs(5));
        assert!(gone(&pid_file), "the helper went with the shell");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn a_shell_that_ends_is_not_held_up_by_a_helper_left_holding_its_output() {
        let root = folder();
        let pid_file = root.join("helper.pid");
        let bash = root.join("bash");
        script(&bash, &format!("sleep 60 & echo $! > '{}'\nprintf 'said'", pid_file.display()));
        let started = Instant::now();
        let (status, said) = run(&mut crate::sys::command(&bash), Duration::from_secs(10), 1024).unwrap();
        assert!(status.success());
        assert_eq!(said, b"said");
        assert!(started.elapsed() < Duration::from_secs(3), "{:?}", started.elapsed());
        assert!(gone(&pid_file), "the helper was stopped");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn too_much_output_is_refused() {
        let root = folder();
        let chatty = root.join("chatty");
        script(&chatty, "head -c 5000 /dev/zero");
        assert!(run(&mut crate::sys::command(&chatty), Duration::from_secs(5), 1024).unwrap_err().contains("too much"));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn codex_is_taken_from_chatgpt_only_when_it_is_openais_app() {
        let root = folder();
        let app = root.join("ChatGPT.app");
        script(&app.join("Contents/Resources/codex-cli/bin/codex"), "true");
        let info = |id: &str| {
            format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\"><dict>\
                 <key>CFBundleIdentifier</key><string>{id}</string>\
                 <key>CFBundleExecutable</key><string>ChatGPT</string></dict></plist>"
            )
        };
        fs::write(app.join("Contents/Info.plist"), info("com.openai.codex")).unwrap();
        assert_eq!(chatgpt_cli_dir(&app), Some(app.join("Contents/Resources/codex-cli/bin")));
        fs::write(app.join("Contents/Info.plist"), info("com.example.lookalike")).unwrap();
        assert_eq!(chatgpt_cli_dir(&app), None);
        // A Codex that leads out of the app is not the app's own.
        fs::write(app.join("Contents/Info.plist"), info("com.openai.codex")).unwrap();
        let outside = root.join("outside/codex");
        script(&outside, "true");
        fs::remove_file(app.join("Contents/Resources/codex-cli/bin/codex")).unwrap();
        std::os::unix::fs::symlink(&outside, app.join("Contents/Resources/codex-cli/bin/codex")).unwrap();
        assert_eq!(chatgpt_cli_dir(&app), None);
        let _ = fs::remove_dir_all(root);
    }

    /// The window's thread goes on while the real login shell is asked; other threads wait for it.
    /// Run it as an app opened from the Dock would be: `env -i HOME=$HOME SHELL=$SHELL <test binary>`.
    #[test]
    #[ignore = "runs the login shell of the account running the tests, outside a terminal"]
    fn the_main_thread_never_waits_for_the_shell() {
        assert!(!launched_from_terminal(), "run it without SHLVL, as the Dock launches apps");
        let started = Instant::now();
        let at_once = thread::Builder::new().name("main".into()).spawn(shell_dirs).unwrap().join().unwrap();
        let waited = started.elapsed();
        assert!(at_once.is_empty() && waited < Duration::from_millis(200), "{waited:?}");
        let dirs = shell_dirs();
        println!("main thread went on after {waited:?}; the shell said {} folders after {:?}", dirs.len(), started.elapsed());
        assert!(!dirs.is_empty());
    }

    /// Asks this account's real login shell. Prints local folders, so it only runs when asked.
    #[test]
    #[ignore = "runs the login shell of the account running the tests"]
    fn this_macs_shell_says_its_path() {
        let shell = login_shell().expect("a login shell");
        let (dirs, keys) = probe(&shell, &home().unwrap()).unwrap();
        println!("{} folders: {dirs:?}, {} voice keys", dirs.len(), keys.len());
        assert!(!dirs.is_empty());
    }
}
