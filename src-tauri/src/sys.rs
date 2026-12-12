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

/// `program`, to be started with no window of its own.
pub fn command(program: impl AsRef<OsStr>) -> Command {
    let mut command = Command::new(program);
    hide(&mut command);
    command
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
