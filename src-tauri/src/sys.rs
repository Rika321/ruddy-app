//! What differs between macOS and Windows for what Ruddy starts and opens, in one place.
//!
//! On Windows, Ruddy is a windowed program: every console program it starts would get a black
//! console window of its own unless told not to, so what it starts goes through [`command`].

use std::ffi::OsStr;
use std::path::Path;
use std::process::{Child, Command};

/// `CREATE_NO_WINDOW`: a console program started this way gets no console window.
#[cfg(windows)]
const NO_WINDOW: u32 = 0x0800_0000;
/// `CREATE_NEW_PROCESS_GROUP`: Ctrl-C in the terminal Ruddy was started from does not reach it.
#[cfg(windows)]
const NEW_GROUP: u32 = 0x0000_0200;

/// `program`, to be started with no window of its own. On Windows an npm launcher (`codex.cmd`)
/// is started as what it runs, `node` and a script: through `cmd.exe` the arguments would be
/// cmd's to read, and ending the launcher would leave the agent running.
pub fn command(program: impl AsRef<OsStr>) -> Command {
    #[cfg(windows)]
    if let Some(shim::Target { program, script }) = shim::target(Path::new(program.as_ref())) {
        let mut command = Command::new(program);
        command.args(script);
        hide(&mut command);
        return command;
    }
    let mut command = Command::new(program);
    hide(&mut command);
    command
}

/// What an npm, pnpm or Yarn launcher (`.cmd`) on Windows runs.
#[cfg(any(windows, test))]
pub mod shim {
    use std::path::{Path, PathBuf};

    #[derive(Debug, PartialEq)]
    pub struct Target {
        /// `node.exe`, or the program the launcher runs itself.
        pub program: PathBuf,
        /// The script `node` is given.
        pub script: Option<PathBuf>,
    }

    /// What the launcher at `path` runs, if it is one Ruddy can read. None for anything else,
    /// which is then started as it is.
    #[cfg(windows)]
    pub fn target(path: &Path) -> Option<Target> {
        let is_cmd = path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("cmd"));
        if !is_cmd {
            return None;
        }
        let text = std::fs::read_to_string(path).ok()?;
        read(&text, path.parent()?, |name| find_node(name))
    }

    /// `node.exe` on the PATH Ruddy gives its agents.
    #[cfg(windows)]
    fn find_node(name: &str) -> Option<PathBuf> {
        std::env::split_paths(&crate::agents::child_path()).filter(|dir| dir.is_absolute()).map(|dir| dir.join(name)).find(|path| path.is_file())
    }

    /// The launcher's text, read: the line that hands over its arguments (`%*`), its quoted
    /// paths beside the launcher (`%dp0%`, `%~dp0`), and whether that line runs `node`.
    pub fn read(text: &str, dir: &Path, find: impl Fn(&str) -> Option<PathBuf>) -> Option<Target> {
        let line = text.lines().rev().find(|line| line.contains("%*"))?;
        // Only the launchers npm, pnpm and Yarn write: outside its quotes, the line has nothing
        // but their own words. Anything more (a flag, a variable set for it) and the launcher is
        // started as it is, by `cmd`.
        let unquoted: String = line.split('"').step_by(2).collect::<Vec<_>>().join(" ");
        const KNOWN: [&str; 12] = ["endLocal", "&", "goto", "#_undefined_#", "2>NUL", "||", "title", "%COMSPEC%", "node", "%*", "@", "exit"];
        if !unquoted.split_whitespace().all(|word| KNOWN.iter().any(|known| word.eq_ignore_ascii_case(known)) || word == "/b") {
            return None;
        }
        if text.lines().any(|line| {
            let line = line.trim().trim_start_matches('@').to_ascii_lowercase();
            line.starts_with("set ") && !["set dp0=", "set \"_prog=", "set pathext=", "set \"node_path="].iter().any(|known| line.starts_with(known))
        }) {
            return None;
        }
        let beside = |quoted: &str| -> Option<PathBuf> {
            let rest = quoted.strip_prefix("%dp0%").or_else(|| quoted.strip_prefix("%~dp0"))?;
            let rest = rest.trim_start_matches(['\\', '/']);
            Some(rest.split(['\\', '/']).filter(|part| !part.is_empty()).fold(dir.to_path_buf(), |path, part| path.join(part)))
        };
        let quoted: Vec<&str> = line.split('"').skip(1).step_by(2).collect();
        let paths: Vec<PathBuf> = quoted.iter().filter_map(|quoted| beside(quoted)).collect();
        let is_node = |path: &PathBuf| path.file_name().is_some_and(|name| name.eq_ignore_ascii_case("node.exe") || name.eq_ignore_ascii_case("node"));
        let target = paths.iter().find(|path| !is_node(path))?.clone();
        let runs_node = line.contains("%_prog%") || line.contains("node.exe") || line.split_whitespace().any(|word| word == "node");
        let is_script = target.extension().is_some_and(|ext| ["js", "mjs", "cjs"].iter().any(|js| ext.eq_ignore_ascii_case(js)));
        if !runs_node && !is_script {
            return Some(Target { program: target, script: None });
        }
        let node = dir.join("node.exe");
        let program = if node.is_file() { node } else { find("node.exe")? };
        Some(Target { program, script: Some(target) })
    }
}

/// No window of its own for a command made elsewhere. Nothing changes on macOS.
pub fn hide(command: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(NO_WINDOW);
    }
    command
}

/// A group of its own, so that it and what it starts can be ended together ([`end_group`]):
/// a process group on macOS; on Windows a new process group, with no window.
pub fn own_group(command: &mut Command) -> &mut Command {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(NO_WINDOW | NEW_GROUP);
    }
    command
}

/// The same as methods, for a command being built: `.own_group()`, `.no_window()`.
pub trait Start {
    /// See [`own_group`].
    fn own_group(&mut self) -> &mut Self;
    /// See [`hide`].
    #[allow(dead_code)]
    fn no_window(&mut self) -> &mut Self;
}

impl Start for Command {
    fn own_group(&mut self) -> &mut Self {
        own_group(self)
    }

    fn no_window(&mut self) -> &mut Self {
        hide(self)
    }
}

/// Ends `child` and what it started: on macOS its process group (it was started in one of its
/// own), on Windows every process below it. Then `child` itself.
pub fn end_group(child: &mut Child) {
    // Once it has been waited for, its number may be another's: only its own exit is left to see.
    if matches!(child.try_wait(), Ok(None)) {
        #[cfg(unix)]
        if let Ok(group) = libc::pid_t::try_from(child.id()) {
            // SAFETY: signals the group this child leads; it was started in a group of its own.
            unsafe {
                libc::killpg(group, libc::SIGKILL);
            }
        }
        #[cfg(windows)]
        crate::strays::end_below(child.id());
    }
    let _ = child.kill();
}

/// The home folder's variable: HOME, or on Windows USERPROFILE, where the agents keep their
/// folders (`.claude`, `.codex`) there.
pub fn home_var() -> Option<std::ffi::OsString> {
    #[cfg(windows)]
    let home = std::env::var_os("USERPROFILE");
    #[cfg(not(windows))]
    let home = std::env::var_os("HOME");
    home.filter(|home| !home.is_empty())
}

/// The same as text.
pub fn home_text() -> Result<String, std::env::VarError> {
    home_var().ok_or(std::env::VarError::NotPresent)?.into_string().map_err(std::env::VarError::NotUnicode)
}

/// Opens a web page in the user's browser.
pub fn open_url(url: &str) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        use std::process::Stdio;
        let status = Command::new("/usr/bin/open")
            .arg(url)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(|err| err.to_string())?;
        if status.success() { Ok(()) } else { Err(format!("open said {status}")) }
    }
    #[cfg(not(target_os = "macos"))]
    {
        tauri_plugin_opener::open_url(url, None::<&str>).map_err(|err| err.to_string())
    }
}

/// Opens a file or folder in the app the system gives it.
pub fn open_path(path: &Path) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let status = Command::new("/usr/bin/open").arg(path).status().map_err(|err| err.to_string())?;
        if status.success() { Ok(()) } else { Err(format!("open said {status}")) }
    }
    #[cfg(not(target_os = "macos"))]
    {
        tauri_plugin_opener::open_path(path, None::<&str>).map_err(|err| err.to_string())
    }
}

/// Shows a file in its folder: the Finder on macOS, File Explorer on Windows.
pub fn reveal(path: &Path) -> Result<(), String> {
    tauri_plugin_opener::reveal_item_in_dir(path).map_err(|err| err.to_string())
}

/// Puts `text` on the clipboard.
pub fn copy(text: &str) -> Result<(), String> {
    use std::io::Write;
    use std::process::Stdio;
    #[cfg(target_os = "macos")]
    let mut child = Command::new("/usr/bin/pbcopy").env("LANG", "en_US.UTF-8").stdin(Stdio::piped()).spawn().map_err(|err| err.to_string())?;
    // `clip` reads UTF-16 when the text starts with its byte order mark.
    #[cfg(windows)]
    let mut child = command(system32("clip.exe")).stdin(Stdio::piped()).spawn().map_err(|err| err.to_string())?;
    #[cfg(not(any(target_os = "macos", windows)))]
    let mut child = Command::new("xclip").args(["-selection", "clipboard"]).stdin(Stdio::piped()).spawn().map_err(|err| err.to_string())?;
    if let Some(mut input) = child.stdin.take() {
        #[cfg(windows)]
        let bytes: Vec<u8> = [0xFFFEu16].into_iter().chain(text.encode_utf16()).flat_map(u16::to_le_bytes).collect();
        #[cfg(not(windows))]
        let bytes = text.as_bytes().to_vec();
        input.write_all(&bytes).map_err(|err| err.to_string())?;
    }
    child.wait().map_err(|err| err.to_string())?;
    Ok(())
}

/// A program in Windows' own folder, by its whole path: never one a project folder or PATH
/// puts first.
#[cfg(windows)]
pub fn system32(program: &str) -> std::path::PathBuf {
    let root = std::env::var_os("SystemRoot").filter(|root| !root.is_empty()).unwrap_or_else(|| "C:\\Windows".into());
    Path::new(&root).join("System32").join(program)
}

/// The modifier key's name as menus and tooltips show it: ⌘ on macOS, Ctrl elsewhere.
#[allow(dead_code)]
pub const MOD: &str = if cfg!(target_os = "macos") { "⌘" } else { "Ctrl+" };

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    const NPM: &str = "@ECHO off\r\nGOTO start\r\n:find_dp0\r\nSET dp0=%~dp0\r\nEXIT /b\r\n:start\r\nSETLOCAL\r\nCALL :find_dp0\r\n\r\nIF EXIST \"%dp0%\\node.exe\" (\r\n  SET \"_prog=%dp0%\\node.exe\"\r\n) ELSE (\r\n  SET \"_prog=node\"\r\n  SET PATHEXT=%PATHEXT:;.JS;=;%\r\n)\r\n\r\nendLocal & goto #_undefined_# 2>NUL || title %COMSPEC% & \"%_prog%\"  \"%dp0%\\node_modules\\@openai\\codex\\bin\\codex.js\" %*\r\n";
    const PNPM: &str = "@SETLOCAL\r\n@IF NOT DEFINED NODE_PATH (\r\n  @SET \"NODE_PATH=x\"\r\n)\r\n@IF EXIST \"%~dp0\\node.exe\" (\r\n  \"%~dp0\\node.exe\"  \"%~dp0\\..\\pi\\dist\\cli.js\" %*\r\n) ELSE (\r\n  @SET PATHEXT=%PATHEXT:;.JS;=;%\r\n  node  \"%~dp0\\..\\pi\\dist\\cli.js\" %*\r\n)\r\n";
    const NATIVE: &str = "@ECHO off\r\nGOTO start\r\n:find_dp0\r\nSET dp0=%~dp0\r\nEXIT /b\r\n:start\r\nSETLOCAL\r\nCALL :find_dp0\r\n\"%dp0%\\node_modules\\tool\\bin\\tool.exe\"   %*\r\n";

    #[test]
    fn an_npm_launcher_runs_node_and_its_script() {
        let dir = Path::new("/npm");
        let node = || Some(PathBuf::from("/nodejs/node.exe"));
        let found = shim::read(NPM, dir, |_| node()).unwrap();
        assert_eq!(found.program, PathBuf::from("/nodejs/node.exe"));
        assert_eq!(found.script, Some(dir.join("node_modules").join("@openai").join("codex").join("bin").join("codex.js")));
        let found = shim::read(PNPM, dir, |_| node()).unwrap();
        assert_eq!(found.script, Some(dir.join("..").join("pi").join("dist").join("cli.js")));
        let found = shim::read(NATIVE, dir, |_| None).unwrap();
        assert_eq!(found, shim::Target { program: dir.join("node_modules").join("tool").join("bin").join("tool.exe"), script: None });
        // With no node to be found, the launcher is started as it is.
        assert_eq!(shim::read(NPM, dir, |_| None), None);
        assert_eq!(shim::read("@echo hello\r\n", dir, |_| node()), None);
        // A launcher that sets more up, or gives more than its arguments, runs as it is.
        let electron = "@echo off\r\nset ELECTRON_RUN_AS_NODE=1\r\n\"%~dp0..\\app.exe\" \"%~dp0..\\cli.js\" %*\r\n";
        assert_eq!(shim::read(electron, dir, |_| node()), None);
        let flagged = "@echo off\r\n\"%~dp0..\\app.exe\" --expose-internals \"%~dp0..\\cli.js\" %*\r\n";
        assert_eq!(shim::read(flagged, dir, |_| node()), None);
    }

    #[test]
    fn a_hidden_command_still_runs() {
        #[cfg(windows)]
        let out = command(system32("cmd.exe")).args(["/d", "/c", "echo here"]).output().unwrap();
        #[cfg(unix)]
        let out = command("/bin/echo").arg("here").output().unwrap();
        assert!(out.status.success());
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "here");
    }

    #[test]
    fn ending_a_group_ends_what_it_started() {
        use std::process::Stdio;
        use std::time::{Duration, Instant};
        // A shell that starts a long wait and says its number, then waits itself.
        #[cfg(windows)]
        let mut shell = {
            let mut c = command(system32("WindowsPowerShell\\v1.0\\powershell.exe"));
            c.args(["-NoProfile", "-Command", "$p = Start-Process -PassThru -NoNewWindow ping -ArgumentList '-n','300','127.0.0.1'; Write-Output $p.Id; Start-Sleep 300"]);
            c
        };
        #[cfg(unix)]
        let mut shell = {
            let mut c = Command::new("/bin/sh");
            c.args(["-c", "sleep 300 & echo $!; wait"]);
            c
        };
        own_group(&mut shell).stdout(Stdio::piped()).stderr(Stdio::null());
        let mut child = shell.spawn().unwrap();
        let mut line = String::new();
        std::io::BufRead::read_line(&mut std::io::BufReader::new(child.stdout.take().unwrap()), &mut line).unwrap();
        let below: u32 = line.trim().parse().unwrap_or_else(|_| panic!("no number: {line:?}"));
        end_group(&mut child);
        let _ = child.wait();
        let until = Instant::now() + Duration::from_secs(10);
        while running(below) {
            assert!(Instant::now() < until, "what the shell started is still running");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn running(pid: u32) -> bool {
        #[cfg(unix)]
        {
            // A zombie still answers: ask ps for its state.
            let out = Command::new("/bin/ps").args(["-o", "stat=", "-p", &pid.to_string()]).output().unwrap();
            let state = String::from_utf8_lossy(&out.stdout);
            !state.trim().is_empty() && !state.trim().starts_with('Z')
        }
        #[cfg(windows)]
        {
            crate::strays::alive(pid)
        }
    }
}
