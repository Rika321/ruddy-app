//! The team's long texts (Ruddy's instructions, an agent's line and the start of its briefs) as
//! files a code editor can open. Ruddy writes the text into its data folder, opens it in the
//! editor, and the window reads it back after each save there.

use crate::sys::RealPath;
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;
use tauri::{AppHandle, Manager, Runtime};

/// Code editors looked for, most likely first: the app's name in /Applications and a short name.
const EDITORS: &[(&str, &str)] = &[
    ("Visual Studio Code", "VS Code"),
    ("Cursor", "Cursor"),
    ("Zed", "Zed"),
    ("Sublime Text", "Sublime Text"),
    ("BBEdit", "BBEdit"),
    ("Nova", "Nova"),
];

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Editor {
    /// The app's own name, as in "Open in Visual Studio Code".
    pub name: String,
    /// The name on a button: "VS Code".
    pub short: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TextFile {
    pub path: String,
    pub text: String,
    /// When the file was last written, in milliseconds.
    pub modified: u64,
}

#[cfg(not(windows))]
fn editor_in(folders: &[PathBuf]) -> Option<(Editor, PathBuf)> {
    EDITORS.iter().find_map(|(name, short)| {
        folders.iter().map(|folder| folder.join(format!("{name}.app"))).find(|app| app.is_dir()).map(|app| {
            (Editor { name: (*name).into(), short: (*short).into() }, app)
        })
    })
}

#[cfg(not(windows))]
fn app_folders() -> Vec<PathBuf> {
    let mut folders = vec![PathBuf::from("/Applications")];
    if let Ok(home) = crate::sys::home_text() {
        folders.push(Path::new(&home).join("Applications"));
    }
    folders
}

/// Where Windows programs are installed: for this user, then for everyone.
#[cfg(windows)]
fn app_folders() -> Vec<PathBuf> {
    let mut folders = Vec::new();
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        folders.push(PathBuf::from(local).join("Programs"));
    }
    for name in ["ProgramFiles", "ProgramFiles(x86)"] {
        if let Some(dir) = std::env::var_os(name) {
            folders.push(PathBuf::from(dir));
        }
    }
    folders
}

/// The editors' programs on Windows, by their folder and file in the install folders.
#[cfg(windows)]
const WINDOWS_EDITORS: &[(&str, &str)] = &[
    ("Microsoft VS Code", "Code.exe"),
    ("cursor", "Cursor.exe"),
    ("Zed", "Zed.exe"),
    ("Sublime Text", "sublime_text.exe"),
];

#[cfg(windows)]
fn editor_in(folders: &[PathBuf]) -> Option<(Editor, PathBuf)> {
    EDITORS.iter().zip(WINDOWS_EDITORS).find_map(|((name, short), (dir, exe))| {
        folders.iter().map(|folder| folder.join(dir).join(exe)).find(|program| program.is_file()).map(|program| {
            (Editor { name: (*name).into(), short: (*short).into() }, program)
        })
    })
}

fn folder<R: Runtime>(app: &AppHandle<R>) -> Result<PathBuf, String> {
    Ok(app.path().app_data_dir().map_err(|err| err.to_string())?.join("texts"))
}

/// "Claude Code: start of every brief" as `Claude Code - start of every brief.md`.
fn file_name(name: &str) -> String {
    let mut out: String = name
        .chars()
        .map(|c| if c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.') { c } else { '-' })
        .collect();
    out = out.trim_matches(|c: char| c == '.' || c.is_whitespace()).to_string();
    if out.is_empty() {
        out = "Text".into();
    }
    out.truncate(80);
    format!("{out}.md")
}

fn modified(path: &Path) -> u64 {
    fs::metadata(path)
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|since| since.as_millis() as u64)
        .unwrap_or(0)
}

/// The text a file holds. Editors end a file with a line break; the text has none.
fn text_of(raw: &str) -> String {
    raw.strip_suffix("\r\n").or_else(|| raw.strip_suffix('\n')).unwrap_or(raw).to_string()
}

fn write(path: &Path, text: &str) -> Result<u64, String> {
    let raw = format!("{text}\n");
    if fs::read_to_string(path).ok().as_deref() != Some(raw.as_str()) {
        fs::write(path, raw).map_err(|err| format!("Could not write {}: {err}", path.display()))?;
    }
    Ok(modified(path))
}

/// Only files in Ruddy's own folder of texts are read or written.
fn inside(dir: &Path, path: &str) -> Result<PathBuf, String> {
    let path = PathBuf::from(path);
    let ok = path.parent().zip(dir.real_path().ok()).is_some_and(|(parent, dir)| parent.real_path().ok() == Some(dir))
        && path.extension().is_some_and(|ending| ending == "md");
    if ok {
        Ok(path)
    } else {
        Err("Ruddy keeps its texts in a folder of its own.".into())
    }
}

/// The code editor on this Mac that texts open in, if there is one.
#[tauri::command(async)]
pub fn text_editor() -> Option<Editor> {
    editor_in(&app_folders()).map(|(editor, _)| editor)
}

/// Writes the text into a file of its own and opens it in the code editor, else in the Mac's
/// editor for plain text.
#[tauri::command(async)]
pub fn text_open<R: Runtime>(app: AppHandle<R>, name: String, text: String) -> Result<TextFile, String> {
    let dir = folder(&app)?;
    fs::create_dir_all(&dir).map_err(|err| format!("Could not make {}: {err}", dir.display()))?;
    let path = dir.join(file_name(&name));
    let modified = write(&path, &text)?;
    open_in_editor(&path)?;
    Ok(TextFile { path: path.to_string_lossy().into_owned(), text, modified })
}

#[cfg(not(windows))]
fn open_in_editor(path: &Path) -> Result<(), String> {
    let mut open = crate::sys::command("/usr/bin/open");
    match editor_in(&app_folders()) {
        Some((_, bundle)) => open.arg("-a").arg(bundle),
        None => open.arg("-t"),
    };
    let status = open.arg(path).status().map_err(|err| format!("Could not open the editor: {err}"))?;
    if !status.success() {
        return Err("The editor did not open.".into());
    }
    Ok(())
}

/// On Windows the editor's program is started with the file; with none, Notepad opens it.
#[cfg(windows)]
fn open_in_editor(path: &Path) -> Result<(), String> {
    let program = editor_in(&app_folders()).map(|(_, program)| program).unwrap_or_else(|| crate::sys::system32("notepad.exe"));
    crate::sys::command(program).arg(path).spawn().map(|_| ()).map_err(|err| format!("Could not open the editor: {err}"))
}

/// The text as it is in its file now.
#[tauri::command(async)]
pub fn text_read<R: Runtime>(app: AppHandle<R>, path: String) -> Result<TextFile, String> {
    let path = inside(&folder(&app)?, &path)?;
    let raw = fs::read_to_string(&path).map_err(|_| "The file is no longer there.".to_string())?;
    Ok(TextFile { modified: modified(&path), text: text_of(&raw), path: path.to_string_lossy().into_owned() })
}

/// Writes what was changed in Ruddy into the file, so the editor shows it too.
#[tauri::command(async)]
pub fn text_write<R: Runtime>(app: AppHandle<R>, path: String, text: String) -> Result<u64, String> {
    let path = inside(&folder(&app)?, &path)?;
    write(&path, &text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ruddy-texts-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_name_becomes_a_plain_file_name() {
        assert_eq!(file_name("Ruddy instructions"), "Ruddy instructions.md");
        assert_eq!(file_name("Claude Code: start of every brief"), "Claude Code- start of every brief.md");
        assert_eq!(file_name("../../etc/passwd"), "-..-etc-passwd.md");
        assert_eq!(file_name(" .. "), "Text.md");
    }

    #[test]
    fn the_last_line_break_is_the_files_not_the_texts() {
        assert_eq!(text_of("one\ntwo\n"), "one\ntwo");
        assert_eq!(text_of("one\r\n"), "one");
        assert_eq!(text_of("one\n\n"), "one\n");
        assert_eq!(text_of("one"), "one");
    }

    #[test]
    fn a_text_written_again_unchanged_leaves_the_file_alone() {
        let dir = scratch("write");
        let path = dir.join("a.md");
        let first = write(&path, "hello").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "hello\n");
        std::thread::sleep(std::time::Duration::from_millis(20));
        assert_eq!(write(&path, "hello").unwrap(), first);
        write(&path, "hello again").unwrap();
        assert_eq!(text_of(&fs::read_to_string(&path).unwrap()), "hello again");
    }

    #[test]
    fn only_texts_in_the_folder_are_read_or_written() {
        let dir = scratch("inside");
        fs::write(dir.join("a.md"), "x").unwrap();
        assert!(inside(&dir, &dir.join("a.md").to_string_lossy()).is_ok());
        assert!(inside(&dir, &dir.join("new.md").to_string_lossy()).is_ok());
        assert!(inside(&dir, &dir.join("a.txt").to_string_lossy()).is_err());
        assert!(inside(&dir, &dir.join("../a.md").to_string_lossy()).is_err());
        assert!(inside(&dir, "/etc/hosts").is_err());
        let deeper = dir.join("in");
        fs::create_dir_all(&deeper).unwrap();
        assert!(inside(&dir, &deeper.join("a.md").to_string_lossy()).is_err());
    }

    // Its stand-in is a shell script, or its paths are Unix paths.
    #[cfg(unix)]
    #[test]
    fn an_editor_is_found_by_its_app() {
        let dir = scratch("apps");
        assert_eq!(editor_in(&[dir.clone()]), None);
        fs::create_dir_all(dir.join("Zed.app")).unwrap();
        fs::create_dir_all(dir.join("Visual Studio Code.app")).unwrap();
        let (editor, app) = editor_in(&[dir.clone()]).unwrap();
        assert_eq!(editor.short, "VS Code");
        assert_eq!(app, dir.join("Visual Studio Code.app"));
    }
}
