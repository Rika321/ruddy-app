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

/// A path with every link and `..` resolved, as `canonicalize` gives it, but on Windows without
/// the `\\?\` it puts in front, so it reads as the user and the agents write it.
pub trait RealPath {
    fn real_path(&self) -> std::io::Result<std::path::PathBuf>;
}

impl RealPath for Path {
    fn real_path(&self) -> std::io::Result<std::path::PathBuf> {
        dunce::canonicalize(self)
    }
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

/// Puts the PNG file at `path` on the clipboard, where any app can paste it. Best effort: a
/// failure leaves the clipboard as it was.
#[cfg(target_os = "macos")]
pub fn copy_png(path: &Path) {
    let _ = Command::new("/usr/bin/osascript")
        .args(["-e", "on run argv", "-e", "set the clipboard to (read (POSIX file (item 1 of argv)) as «class PNGf»)", "-e", "end run"])
        .arg(path)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
}

/// The clipboard's text on Windows, if it holds text.
#[cfg(windows)]
pub fn paste_text() -> Option<String> {
    use windows_sys::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard};
    use windows_sys::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
    /// `CF_UNICODETEXT`.
    const UNICODE_TEXT: u32 = 13;
    // SAFETY: the clipboard is opened and closed here; the text is copied out while its memory is locked.
    unsafe {
        if IsClipboardFormatAvailable(UNICODE_TEXT) == 0 || OpenClipboard(std::ptr::null_mut()) == 0 {
            return None;
        }
        let mut text = None;
        let data = GetClipboardData(UNICODE_TEXT);
        if !data.is_null() {
            let locked = GlobalLock(data) as *const u16;
            if !locked.is_null() {
                let most = GlobalSize(data) / 2;
                let units = std::slice::from_raw_parts(locked, most);
                let end = units.iter().position(|unit| *unit == 0).unwrap_or(most);
                text = Some(String::from_utf16_lossy(&units[..end]));
                GlobalUnlock(data);
            }
        }
        CloseClipboard();
        text.filter(|text| !text.is_empty())
    }
}

/// The clipboard's count of changes: a new picture on it changes it.
#[cfg(windows)]
pub fn clipboard_count() -> u32 {
    // SAFETY: reads a number.
    unsafe { windows_sys::Win32::System::DataExchange::GetClipboardSequenceNumber() }
}

/// The picture on the clipboard, as PNG bytes: the PNG a snipping tool puts there, or else
/// its bitmap, turned into one.
#[cfg(windows)]
pub fn paste_picture() -> Option<Vec<u8>> {
    use windows_sys::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW};
    use windows_sys::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
    /// `CF_DIB`.
    const DIB: u32 = 8;
    let png_name: Vec<u16> = "PNG".encode_utf16().chain([0]).collect();
    // SAFETY: the clipboard is opened and closed here; each block is copied out while locked.
    unsafe {
        let png = RegisterClipboardFormatW(png_name.as_ptr());
        let format = [png, DIB].into_iter().find(|format| *format != 0 && IsClipboardFormatAvailable(*format) != 0)?;
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return None;
        }
        let mut bytes = None;
        let data = GetClipboardData(format);
        if !data.is_null() {
            let locked = GlobalLock(data) as *const u8;
            if !locked.is_null() {
                bytes = Some(std::slice::from_raw_parts(locked, GlobalSize(data)).to_vec());
                GlobalUnlock(data);
            }
        }
        CloseClipboard();
        let bytes = bytes?;
        if format == png { Some(bytes) } else { dib_to_png(&bytes) }
    }
}

/// A device-independent bitmap (24 or 32 bits a pixel, as the clipboard holds one) as a PNG.
#[cfg(windows)]
pub fn dib_to_png(dib: &[u8]) -> Option<Vec<u8>> {
    let u32_at = |at: usize| dib.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let header = u32_at(0)? as usize;
    let width = i32::from_le_bytes(dib.get(4..8)?.try_into().ok()?);
    let height = i32::from_le_bytes(dib.get(8..12)?.try_into().ok()?);
    let bits = u16::from_le_bytes(dib.get(14..16)?.try_into().ok()?);
    let compression = u32_at(16)?;
    if width <= 0 || height == 0 || !(bits == 24 || bits == 32) || !(compression == 0 || compression == 3) {
        return None;
    }
    // BI_BITFIELDS with the short header: three masks follow it.
    let masks = if compression == 3 && header == 40 { 12 } else { 0 };
    let (width, rows) = (width as usize, height.unsigned_abs() as usize);
    let step = (bits as usize / 8 * width).div_ceil(4) * 4;
    let pixels = dib.get(header + masks..)?;
    if pixels.len() < step * rows {
        return None;
    }
    let has_alpha = bits == 32 && pixels.chunks(4).take(width * rows).any(|px| px.len() == 4 && px[3] != 0);
    let mut rgba = Vec::with_capacity(width * rows * 4);
    for row in 0..rows {
        // Rows go from the bottom up unless the height is negative.
        let from = if height > 0 { rows - 1 - row } else { row };
        let line = &pixels[from * step..from * step + step];
        for x in 0..width {
            let px = &line[x * bits as usize / 8..];
            rgba.extend_from_slice(&[px[2], px[1], px[0], if has_alpha { px[3] } else { 255 }]);
        }
    }
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, width as u32, rows as u32);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().ok()?;
        writer.write_image_data(&rgba).ok()?;
    }
    Some(out)
}

/// A program in Windows' own folder, by its whole path: never one a project folder or PATH
/// puts first.
#[cfg(windows)]
pub fn system32(program: &str) -> std::path::PathBuf {
    let root = std::env::var_os("SystemRoot").filter(|root| !root.is_empty()).unwrap_or_else(|| "C:\\Windows".into());
    Path::new(&root).join("System32").join(program)
}

/// A menu item with its keys. On macOS the menu takes the keys. On Windows they are only written
/// beside the name: the window reads them itself (WebView2 keeps keys from the menu), and a
/// key the menu took too would act twice.
pub fn menu_item(id: &str, text: &str, keys: Option<&str>) -> tauri::menu::MenuItemBuilder {
    use tauri::menu::MenuItemBuilder;
    match keys {
        Some(keys) if cfg!(windows) => MenuItemBuilder::with_id(id, menu_text(text, Some(keys))),
        Some(keys) => MenuItemBuilder::with_id(id, text).accelerator(keys),
        None => MenuItemBuilder::with_id(id, text),
    }
}

/// An item's name as the menu shows it: on Windows with its keys after a tab, as Windows writes them.
pub fn menu_text(text: &str, keys: Option<&str>) -> String {
    match keys {
        Some(keys) if cfg!(windows) => format!("{text}\t{}", keys.replace("CmdOrCtrl", "Ctrl")),
        _ => text.to_string(),
    }
}

/// The menu item a key pressed with Ctrl stands for on Windows, by its virtual-key code: the
/// same keys as `menuKeyOf` in src/lib/platform.ts, which reads them in Ruddy's own view.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn menu_key(key: u32, ctrl: bool, shift: bool, alt: bool) -> Option<&'static str> {
    if !ctrl {
        return None;
    }
    match (shift, alt, key) {
        (false, false, 0x4E) => Some("new-thread"),    // N
        (false, false, 0x42) => Some("sidebar"),       // B
        (false, false, 0xBA) => Some("side-chat"),     // ;
        (false, false, 0x4C) => Some("usage"),         // L
        (false, false, 0xBC) => Some("settings"),      // ,
        (false, false, 0xBE) => Some("stop"),          // .
        (true, false, 0x55) => Some("unread-thread"),  // U
        (false, true, 0x41) => Some("archive-thread"), // A
        _ => None,
    }
}

/// Ruddy's keys in a Page tab view. The view has the keyboard while a page is clicked, and on
/// Windows no menu takes the keys first, so they are read here before the page sees them.
#[cfg(windows)]
pub fn pass_menu_keys<R: tauri::Runtime>(view: &tauri::Webview<R>) {
    use tauri::{Emitter, Manager};
    use webview2_com::AcceleratorKeyPressedEventHandler;
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_KEY_EVENT_KIND, COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN, COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN,
    };
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL, VK_MENU, VK_SHIFT};
    let app = view.app_handle().clone();
    let _ = view.with_webview(move |inner| {
        let handler = AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else { return Ok(()) };
            let mut kind = COREWEBVIEW2_KEY_EVENT_KIND::default();
            let mut key = 0u32;
            // SAFETY: both are written by WebView2 during the call.
            unsafe {
                args.KeyEventKind(&mut kind)?;
                args.VirtualKey(&mut key)?;
            }
            if kind != COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN && kind != COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN {
                return Ok(());
            }
            // SAFETY: GetKeyState only reads this thread's keyboard state.
            let down = |key: u16| unsafe { GetKeyState(key as i32) } < 0;
            if let Some(id) = menu_key(key, down(VK_CONTROL), down(VK_SHIFT), down(VK_MENU)) {
                // SAFETY: a plain setter on the event's own arguments.
                unsafe { args.SetHandled(true)? };
                let _ = app.emit_to("main", "ruddy:menu", id);
            }
            Ok(())
        }));
        let mut token = 0i64;
        // SAFETY: the controller is the view's own, and WebView2 keeps the handler while the view lives.
        let _ = unsafe { inner.controller().add_AcceleratorKeyPressed(&handler, &mut token) };
    });
}

/// What shows files in their folders, by name.
pub const FILES: &str = if cfg!(windows) { "File Explorer" } else { "Finder" };

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    const NPM: &str = "@ECHO off\r\nGOTO start\r\n:find_dp0\r\nSET dp0=%~dp0\r\nEXIT /b\r\n:start\r\nSETLOCAL\r\nCALL :find_dp0\r\n\r\nIF EXIST \"%dp0%\\node.exe\" (\r\n  SET \"_prog=%dp0%\\node.exe\"\r\n) ELSE (\r\n  SET \"_prog=node\"\r\n  SET PATHEXT=%PATHEXT:;.JS;=;%\r\n)\r\n\r\nendLocal & goto #_undefined_# 2>NUL || title %COMSPEC% & \"%_prog%\"  \"%dp0%\\node_modules\\@openai\\codex\\bin\\codex.js\" %*\r\n";
    const PNPM: &str = "@SETLOCAL\r\n@IF NOT DEFINED NODE_PATH (\r\n  @SET \"NODE_PATH=x\"\r\n)\r\n@IF EXIST \"%~dp0\\node.exe\" (\r\n  \"%~dp0\\node.exe\"  \"%~dp0\\..\\pi\\dist\\cli.js\" %*\r\n) ELSE (\r\n  @SET PATHEXT=%PATHEXT:;.JS;=;%\r\n  node  \"%~dp0\\..\\pi\\dist\\cli.js\" %*\r\n)\r\n";
    const NATIVE: &str = "@ECHO off\r\nGOTO start\r\n:find_dp0\r\nSET dp0=%~dp0\r\nEXIT /b\r\n:start\r\nSETLOCAL\r\nCALL :find_dp0\r\n\"%dp0%\\node_modules\\tool\\bin\\tool.exe\"   %*\r\n";

    #[cfg(windows)]
    #[test]
    fn a_bitmap_from_the_clipboard_becomes_a_png() {
        // Two pixels wide, two high, 24 bits, bottom row first: blue, green / red, white.
        let mut dib = Vec::new();
        dib.extend(40u32.to_le_bytes());
        dib.extend(2i32.to_le_bytes());
        dib.extend(2i32.to_le_bytes());
        dib.extend(1u16.to_le_bytes());
        dib.extend(24u16.to_le_bytes());
        dib.extend([0u8; 24]);
        dib.extend([255, 0, 0, 0, 255, 0, 0, 0]);
        dib.extend([0, 0, 255, 255, 255, 255, 0, 0]);
        let png = dib_to_png(&dib).unwrap();
        assert!(png.starts_with(b"\x89PNG"));
        let decoder = png::Decoder::new(std::io::Cursor::new(png));
        let mut reader = decoder.read_info().unwrap();
        let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
        reader.next_frame(&mut pixels).unwrap();
        assert_eq!(&pixels[..8], &[255, 0, 0, 255, 255, 255, 255, 255]);
        assert_eq!(&pixels[8..], &[0, 0, 255, 255, 0, 255, 0, 255]);
        assert_eq!(dib_to_png(&dib[..30]), None);
    }

    #[test]
    fn ctrl_keys_stand_for_the_same_menu_items_as_in_the_window() {
        assert_eq!(menu_key(0x4E, true, false, false), Some("new-thread"));
        assert_eq!(menu_key(0x4E, false, false, false), None);
        assert_eq!(menu_key(0x4E, true, true, false), None);
        assert_eq!(menu_key(0xBC, true, false, false), Some("settings"));
        assert_eq!(menu_key(0x55, true, true, false), Some("unread-thread"));
        assert_eq!(menu_key(0x41, true, false, true), Some("archive-thread"));
        assert_eq!(menu_key(0x43, true, false, false), None);
    }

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
    fn windows_menu_key_maps_ctrl_l_to_usage() {
        assert_eq!(menu_key(0x4C, true, false, false), Some("usage"));
        assert_eq!(menu_key(0x4C, true, true, false), None);
        assert_eq!(menu_key(0x4C, true, false, true), None);
        assert_eq!(menu_key(0x4C, false, false, false), None);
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
        let mut reader = std::io::BufReader::new(child.stdout.take().unwrap());
        // PowerShell may put an empty line out first.
        let below: u32 = loop {
            let mut line = String::new();
            assert!(std::io::BufRead::read_line(&mut reader, &mut line).unwrap() > 0, "no number");
            if let Ok(number) = line.trim().parse() {
                break number;
            }
        };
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
