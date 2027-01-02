//! Links in a reply that point at files on this computer. Agents write them as whole
//! paths (`/Users/…/clip.mp4`), as paths in the project (`out/clip.mp4`), as `~/…` or
//! `file://…`, now and then with a line on the end (`main.rs:12`, `#L12`). A click
//! opens the file in the app macOS opens it with, and a folder in Finder. A file that
//! would run, install or import something when opened (an app, a script Terminal would
//! run, an installer), or that no app opens, is only shown in Finder.
//!
//! Paths in code and in plain text are read the same way (Claude Code writes its paths so).
//! Agents often write a path from a folder inside the project (`build/x.mp4` for
//! `jamming-anime/build/x.mp4`): one not found from the project's folder is looked for by its ending.

use crate::sys::RealPath;
use crate::AppState;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, UNIX_EPOCH};
use tauri::{AppHandle, Runtime};

/// A reply that links more files than this is listing them; the rest stay plain links.
const MAX_LINKS: usize = 200;
/// How long the app that opens a file is remembered.
const APP_AGE: Duration = Duration::from_secs(300);
/// How deep, and through how many entries, a search for a path by its ending goes.
const FIND_DEPTH: usize = 8;
const FIND_VISITED: usize = 250_000;
/// How long a listing of a project is used: a reply's links are read at once, the thread's soon after.
const FIND_AGE: Duration = Duration::from_secs(10);
/// Folders a search does not enter: other people's files, not what the agent made.
const SKIPPED: [&str; 6] = ["node_modules", "target", "venv", "__pycache__", "site-packages", "Pods"];

/// Endings of files that do something when opened, whatever opens them: run, install,
/// import, or open another file or address in turn.
const RUNS: &[&str] = &[
    "app", "command", "tool", "terminal", "pkg", "mpkg", "prefpane", "saver", "kext", "dext", "systemextension", "plugin", "bundle", "appex",
    "xpc", "osax", "qlgenerator", "mdimporter", "component", "action", "workflow", "service", "wdgt", "widget", "inputplugin", "shortcut",
    "mobileconfig", "configprofile", "jar", "fileloc", "webloc", "inetloc", "url", "desktop", "keychain", "cer", "crt", "der", "p12", "pfx",
    "p7b", "safariextz", "scptd", "exe",
];

/// Apps that run what they are handed, or install or import it.
const RUNNERS: &[&str] = &[
    "terminal", "iterm", "iterm2", "warp", "ghostty", "kitty", "alacritty", "wezterm", "hyper", "tabby", "python launcher", "jar launcher",
    "installer", "automator installer", "automator application stub", "system settings", "system preferences", "shortcuts", "keychain access",
    "wine", "crossover", "script editor",
];

/// A link to a file, as the window shows it.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LinkFile {
    /// The link as the window asked about it.
    pub href: String,
    /// The whole path it stands for, links followed.
    pub path: String,
    /// The same put shortly: its path in the project, else `~/…`.
    pub shown: String,
    /// `file`, `folder`, or `gone` when nothing is there.
    pub kind: &'static str,
    /// Whether it is inside the thread's project.
    pub in_project: bool,
}

/// Who opens a file a link names. `app` is named only when Ruddy would open the file with it.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LinkApp {
    pub app: Option<String>,
    /// False: a click only shows the file in Finder.
    pub opens: bool,
}

/// What a click did: opened the file (`app`) or showed it in Finder (`finder`).
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Opened {
    pub how: &'static str,
    pub app: Option<String>,
}

/// Every path a link was found to stand for since Ruddy started, every file the Page tab was let
/// show (`preview.rs`), and every file an agent's browser was at (`browser/open.rs`): the only
/// ones it opens or shows.
static KNOWN: Mutex<Option<HashSet<PathBuf>>> = Mutex::new(None);
/// Who opens each file, when it was last asked.
static APPS: Mutex<Option<HashMap<PathBuf, (Instant, LinkApp)>>> = Mutex::new(None);

pub(crate) fn remember(path: &Path) {
    let mut known = KNOWN.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let known = known.get_or_insert_with(HashSet::new);
    if known.len() > 50_000 {
        known.clear();
    }
    known.insert(path.to_path_buf());
}

pub(crate) fn is_known(path: &Path) -> bool {
    KNOWN.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).as_ref().is_some_and(|known| known.contains(path))
}

// ---- Which path a link stands for ----

/// `%20` and the like put back, where they make a whole character. `None` if they do not.
fn decoded(text: &str) -> Option<String> {
    if !text.contains('%') {
        return Some(text.to_string());
    }
    crate::pane::percent_decode(text)
}

/// The link without a line or place on its end: `a.rs:12`, `a.rs:12:4`, `a.md#L3`, `a.md#L3-L9`.
fn without_line(text: &str) -> Option<&str> {
    if let Some(at) = text.rfind("#L") {
        let rest = &text[at + 2..];
        if !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit() || c == '-' || c == 'L' || c == 'C') {
            return Some(&text[..at]);
        }
    }
    let mut end = text;
    for _ in 0..2 {
        match end.rsplit_once(':') {
            Some((before, digits)) if !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()) && !before.is_empty() => end = before,
            _ => break,
        }
    }
    (end.len() < text.len()).then_some(end)
}

/// Spaces no one sees, which agents sometimes leave at a link's ends (U+200B and its kin).
fn unseen(c: char) -> bool {
    c.is_whitespace() || matches!(c, '\u{200b}'..='\u{200d}' | '\u{2060}' | '\u{feff}')
}

/// The ways a link may be read, most likely first: %-codes decoded or not, a line on its end or not.
fn forms(href: &str) -> Vec<String> {
    let mut text = href.trim_matches(unseen);
    // `get`, not slicing: a link may start with letters of several bytes (`./2026下半年.zip`).
    let starts = |text: &str, head: &str| text.get(..head.len()).is_some_and(|start| start.eq_ignore_ascii_case(head));
    let url = starts(text, "file://");
    if url {
        text = &text[7..];
        if starts(text, "localhost") {
            text = &text[9..];
        }
    }
    // `file:///C:/Users/…` on Windows: the slash before the drive is the URL's, not the path's.
    if url && cfg!(windows) && text.len() > 3 && text.starts_with('/') && text.as_bytes()[1].is_ascii_alphabetic() && text.as_bytes()[2] == b':' {
        text = &text[1..];
    }
    let mut written: Vec<String> = Vec::new();
    for form in [decoded(text), (!url).then(|| text.to_string())].into_iter().flatten() {
        // Decoded, an unseen space may show (`%E2%80%8B/Users/…`).
        let form = form.trim_matches(unseen);
        for form in [Some(form), without_line(form)].into_iter().flatten() {
            if !form.is_empty() && !form.contains('\0') && !written.iter().any(|seen| seen == form) {
                written.push(form.to_string());
            }
        }
    }
    written
}

/// A form that stands for a place in the project, not a whole path.
fn in_project_form(form: &str) -> bool {
    !form.starts_with("~/") && !Path::new(form).is_absolute()
}

/// The places a link may stand for, most likely first.
fn candidates(href: &str, root: Option<&Path>, home: &str) -> Vec<PathBuf> {
    forms(href)
        .iter()
        .filter_map(|form| {
            if let Some(rest) = form.strip_prefix("~/").or_else(|| form.strip_prefix("~\\").filter(|_| cfg!(windows))) {
                (!home.is_empty()).then(|| Path::new(home).join(rest))
            } else if Path::new(form).is_absolute() {
                Some(PathBuf::from(form))
            } else {
                root.map(|root| root.join(form.trim_start_matches("./")))
            }
        })
        .collect()
}

/// Every file and folder in a project, as paths from its folder, and where each name is.
/// Hidden folders and those of packages are left out, and the walk stops at a fixed size.
struct Listing {
    paths: Vec<String>,
    by_name: HashMap<String, Vec<usize>>,
}

fn listing(root: &Path) -> Listing {
    let mut listing = Listing { paths: Vec::new(), by_name: HashMap::new() };
    let mut visited = 0;
    let mut folders = vec![(root.to_path_buf(), 0)];
    while let Some((folder, depth)) = folders.pop() {
        let Ok(entries) = fs::read_dir(&folder) else { continue };
        for entry in entries.flatten() {
            visited += 1;
            if visited > FIND_VISITED {
                return listing;
            }
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            if name.starts_with('.') {
                continue;
            }
            let Ok(kind) = entry.file_type() else { continue };
            let path = entry.path();
            // A link to a folder is not followed: it may lead back up.
            if kind.is_dir() && depth < FIND_DEPTH && !SKIPPED.contains(&name) {
                folders.push((path.clone(), depth + 1));
            }
            let Some(relative) = path.strip_prefix(root).ok().and_then(|path| path.to_str()) else { continue };
            listing.by_name.entry(name.to_string()).or_default().push(listing.paths.len());
            listing.paths.push(relative.to_string());
        }
    }
    listing
}

/// The project's listing, made again once it is a few seconds old.
fn recent_listing(root: &Path) -> Arc<Listing> {
    static KEPT: Mutex<Option<HashMap<PathBuf, (Instant, Arc<Listing>)>>> = Mutex::new(None);
    {
        let mut kept = KEPT.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let kept = kept.get_or_insert_with(HashMap::new);
        kept.retain(|_, (at, _)| at.elapsed() < FIND_AGE);
        if let Some((_, listing)) = kept.get(root) {
            return listing.clone();
        }
    }
    let made = Arc::new(listing(root));
    let mut kept = KEPT.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    kept.get_or_insert_with(HashMap::new).insert(root.to_path_buf(), (Instant::now(), made.clone()));
    made
}

/// What may be looked for by its ending: a path of two parts or more that stays in the
/// project. One name alone (`x.mp4`) is not: too many files share a name.
fn ending_of(form: &str) -> Option<(&str, &str)> {
    let tail = form.trim_start_matches("./").trim_end_matches('/');
    let (_, name) = tail.rsplit_once('/')?;
    let fair = !name.is_empty() && tail.split('/').all(|part| !part.is_empty() && part != "." && part != "..");
    fair.then_some((tail, name))
}

/// A path written from a folder inside the project (`build/x.mp4` for `sub/build/x.mp4`):
/// the newest file or folder whose path ends so.
fn by_ending(root: &Path, form: &str, listing: &Listing) -> Option<PathBuf> {
    let (tail, name) = ending_of(form)?;
    let ending = format!("/{tail}");
    let written = |place: &PathBuf| {
        fs::metadata(place).and_then(|about| about.modified()).ok().and_then(|at| at.duration_since(UNIX_EPOCH).ok()).unwrap_or_default()
    };
    listing
        .by_name
        .get(name)?
        .iter()
        .map(|&at| &listing.paths[at])
        .filter(|path| path.ends_with(&ending))
        .map(|path| root.join(path))
        .max_by_key(written)
}

/// What a link names, if it names a file: the first of its places where something is,
/// else the first place, as gone.
fn resolve(href: &str, root: Option<&Path>, home: &str) -> Option<LinkFile> {
    let places = candidates(href, root, home);
    let root = root.and_then(|root| root.real_path().ok());
    let there = |place: &Path| {
        let meta = fs::metadata(place).ok()?;
        Some((place.real_path().ok()?, meta.is_dir()))
    };
    let found = places.iter().find_map(|place| there(place)).or_else(|| {
        // Not there from the project's folder: perhaps written from a folder inside it.
        let root = root.as_deref()?;
        let forms: Vec<String> = forms(href).into_iter().filter(|form| in_project_form(form) && ending_of(form).is_some()).collect();
        if forms.is_empty() {
            return None;
        }
        let listing = recent_listing(root);
        forms.iter().find_map(|form| by_ending(root, form, &listing)).and_then(|place| there(&place))
    });
    let (path, kind) = match found {
        Some((path, folder)) => (path, if folder { "folder" } else { "file" }),
        None => (places.first()?.clone(), "gone"),
    };
    let in_project = root.as_ref().is_some_and(|root| path.starts_with(root) && path != *root);
    let shown = match root.as_ref().and_then(|root| path.strip_prefix(root).ok()).filter(|rest| !rest.as_os_str().is_empty()) {
        Some(rest) => rest.to_string_lossy().into_owned(),
        None => crate::agents::short_path(&path),
    };
    Some(LinkFile { href: href.to_string(), path: path.to_string_lossy().into_owned(), shown, kind, in_project })
}

// ---- Whether to open it ----

fn ending(path: &Path) -> Option<String> {
    path.extension().and_then(|ending| ending.to_str()).map(|ending| ending.to_ascii_lowercase())
}

/// A file someone may run: anyone may execute it.
fn executable(meta: &fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.is_file() && meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        let _ = meta;
        false
    }
}

/// Whether Ruddy opens the file with `app` (its name, as macOS gave it) or only shows it
/// in Finder. `alias`: a Finder alias, which opens whatever it points at.
fn decide(path: &Path, meta: &fs::Metadata, app: Option<String>, alias: bool) -> LinkApp {
    let ending = ending(path);
    if meta.is_dir() && ending.is_none() {
        return LinkApp { app: Some(crate::sys::FILES.into()), opens: true };
    }
    let runs = alias
        || ending.as_deref().is_some_and(|ending| RUNS.contains(&ending))
        || (ending.is_none() && executable(meta))
        || app.as_deref().is_some_and(|app| RUNNERS.contains(&app.to_lowercase().as_str()));
    match app {
        Some(app) if !runs => LinkApp { app: Some(app), opens: true },
        _ => LinkApp { app: None, opens: false },
    }
}

/// The app macOS opens the file with, by name, and whether the file is a Finder alias.
/// Asked of AppKit through JavaScript for Automation, which needs no crate; given up
/// after a few seconds.
fn ask_macos(path: &Path) -> (Option<String>, bool) {
    if !cfg!(target_os = "macos") {
        return (None, false);
    }
    const ASK: &str = "function run(argv) { ObjC.import('AppKit'); const url = $.NSURL.fileURLWithPath(argv[0]); \
        const alias = Ref(); url.getResourceValueForKeyError(alias, $.NSURLIsAliasFileKey, null); \
        const app = $.NSWorkspace.sharedWorkspace.URLForApplicationToOpenURL(url); \
        return (alias[0] && ObjC.unwrap(alias[0]) ? 'alias' : 'plain') + '\\n' + (app.isNil() ? '' : ObjC.unwrap(app.path)); }";
    let Ok(mut child) = crate::sys::command("/usr/bin/osascript")
        .args(["-l", "JavaScript", "-e", ASK])
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    else {
        return (None, false);
    };
    let patience = Instant::now() + Duration::from_secs(3);
    while matches!(child.try_wait(), Ok(None)) {
        if Instant::now() > patience {
            let _ = child.kill();
            let _ = child.wait();
            return (None, false);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let mut out = String::new();
    if child.stdout.take().map(|mut stdout| stdout.read_to_string(&mut out)).is_none() {
        return (None, false);
    }
    let (kind, bundle) = out.trim_end().split_once('\n').unwrap_or((out.trim(), ""));
    (app_name(bundle.trim()), kind == "alias")
}

/// `/Applications/QuickTime Player.app` as `QuickTime Player`.
fn app_name(bundle: &str) -> Option<String> {
    let name = Path::new(bundle).file_stem()?.to_str()?.trim();
    (!name.is_empty()).then(|| name.to_string())
}

/// Who opens a file Ruddy knows of, asked again only after a while.
pub(crate) fn app_for(path: &Path) -> Result<(LinkApp, fs::Metadata), String> {
    if !is_known(path) {
        return Err("Ruddy opens only the files that replies link to.".into());
    }
    let meta = fs::metadata(path).map_err(|_| format!("{} is no longer there.", name_of(path)))?;
    {
        let apps = APPS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some((at, app)) = apps.as_ref().and_then(|apps| apps.get(path)) {
            if at.elapsed() < APP_AGE {
                return Ok((app.clone(), meta));
            }
        }
    }
    let plain_folder = meta.is_dir() && ending(path).is_none();
    let (app, alias) = if plain_folder { (None, false) } else { ask_macos(path) };
    let app = decide(path, &meta, app, alias);
    let mut apps = APPS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let apps = apps.get_or_insert_with(HashMap::new);
    if apps.len() > 5_000 {
        apps.clear();
    }
    apps.insert(path.to_path_buf(), (Instant::now(), app.clone()));
    Ok((app, meta))
}

pub(crate) fn name_of(path: &Path) -> String {
    path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_else(|| "That file".into())
}

// ---- What the window can ask for ----

fn root_of(state: &AppState, project_id: Option<&str>) -> Option<PathBuf> {
    let project_id = project_id?;
    let store = state.store.lock().unwrap();
    store.data.projects.iter().find(|project| project.id == project_id).map(|project| PathBuf::from(&project.path))
}

/// Reads the links and remembers what they name, so a click may open it. With `in_project_only`, one
/// that leads out of the project, once every link and `..` is followed, is left out and not remembered.
fn about(hrefs: &[String], root: Option<&Path>, home: &str, in_project_only: bool) -> Vec<LinkFile> {
    hrefs
        .iter()
        .take(MAX_LINKS)
        .filter_map(|href| {
            let file = resolve(href, root, home)?;
            if in_project_only && !file.in_project {
                return None;
            }
            if file.kind != "gone" {
                remember(Path::new(&file.path));
            }
            Some(file)
        })
        .collect()
}

/// What each link names: the file or folder it stands for, or that nothing is there.
/// Paths in the project are taken from the project's folder. Links that are addresses are left out.
/// `in_project_only` is for the links of a file being read, which anyone may have written: they
/// must not make a file outside the project one that Ruddy opens.
#[tauri::command(async)]
pub fn links_about(state: tauri::State<AppState>, project_id: Option<String>, hrefs: Vec<String>, in_project_only: Option<bool>) -> Vec<LinkFile> {
    let root = root_of(&state, project_id.as_deref());
    let home = crate::sys::home_text().unwrap_or_default();
    about(&hrefs, root.as_deref(), &home, in_project_only.unwrap_or(false))
}

/// Which app a click on the link would open the file with, if Ruddy would open it at all.
#[tauri::command(async)]
pub fn link_app(path: String) -> Result<LinkApp, String> {
    app_for(Path::new(&path)).map(|(app, _)| app)
}

/// Opens the file a link names in its app, a folder in Finder; a file that would run, or
/// that no app opens, is shown in Finder instead.
#[tauri::command(async)]
pub fn link_open<R: Runtime>(app: AppHandle<R>, path: String) -> Result<Opened, String> {
    use tauri_plugin_opener::OpenerExt;
    let path = PathBuf::from(path);
    let (with, _) = app_for(&path)?;
    if with.opens {
        app.opener().open_path(path.to_string_lossy(), None::<&str>).map_err(|err| format!("Could not open {}: {err}", name_of(&path)))?;
        return Ok(Opened { how: "app", app: with.app });
    }
    app.opener().reveal_item_in_dir(&path).map_err(|err| format!("Could not show {} in {}: {err}", name_of(&path), crate::sys::FILES))?;
    Ok(Opened { how: "finder", app: None })
}

/// Shows the file or folder a link names in Finder.
#[tauri::command(async)]
pub fn link_reveal<R: Runtime>(app: AppHandle<R>, path: String) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    let path = PathBuf::from(path);
    if !is_known(&path) {
        return Err("Ruddy shows only the files that replies link to.".into());
    }
    app.opener().reveal_item_in_dir(&path).map_err(|err| format!("Could not show {} in {}: {err}", name_of(&path), crate::sys::FILES))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ruddy-links-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("out/clips")).unwrap();
        fs::write(dir.join("out/clips/wreck and drop.mp4"), b"x").unwrap();
        fs::write(dir.join("main.rs"), b"fn main() {}").unwrap();
        fs::write(dir.join("中文.mp4"), b"x").unwrap();
        dir.real_path().unwrap()
    }

    fn at(root: &Path, href: &str) -> LinkFile {
        resolve(href, Some(root), "/Users/nobody").unwrap()
    }

    // Its stand-in is a shell script, or its paths are Unix paths.
    #[cfg(unix)]
    #[test]
    fn a_link_stands_for_a_whole_path_a_path_in_the_project_or_a_file_url() {
        let root = scratch("forms");
        let whole = root.join("out/clips/wreck and drop.mp4");
        for href in [
            whole.to_string_lossy().into_owned(),
            whole.to_string_lossy().replace(' ', "%20"),
            "out/clips/wreck%20and%20drop.mp4".into(),
            "./out/clips/wreck and drop.mp4".into(),
            format!("file://{}", whole.to_string_lossy().replace(' ', "%20")),
            format!("file://localhost{}", whole.to_string_lossy().replace(' ', "%20")),
        ] {
            let file = at(&root, &href);
            assert_eq!((file.path.as_str(), file.kind, file.in_project), (whole.to_str().unwrap(), "file", true), "{href}");
            assert_eq!(file.shown, "out/clips/wreck and drop.mp4");
        }
        // Markdown writes letters outside ASCII as %-codes in a link; written out, they work too.
        assert_eq!(at(&root, "%E4%B8%AD%E6%96%87.mp4").kind, "file");
        assert_eq!(at(&root, "中文.mp4").kind, "file");
        assert_eq!(at(&root, "./中文.mp4").kind, "file");
        assert_eq!(at(&root, "file:///中文.mp4").kind, "gone");
        assert_eq!(at(&root, "out/clips").kind, "folder");
        // An unseen space before the path, as Codex once wrote it, written out or %-coded.
        let unseen = format!("\u{200b}{}", whole.to_string_lossy());
        assert_eq!(at(&root, &unseen).kind, "file");
        assert_eq!(at(&root, &format!("%E2%80%8B{}", whole.to_string_lossy().replace(' ', "%20"))).kind, "file");
        assert_eq!(at(&root, "\u{feff}./中文.mp4\u{200b}").kind, "file");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_line_on_the_end_is_left_off_only_when_the_whole_link_is_not_a_file() {
        let root = scratch("lines");
        for href in ["main.rs:12", "main.rs:12:4", "main.rs#L12", "main.rs#L12-L20"] {
            let file = at(&root, href);
            assert_eq!((file.kind, file.shown.as_str()), ("file", "main.rs"), "{href}");
        }
        // Windows has no ':' in file names: there it names a stream of the file "odd".
        if cfg!(unix) {
            fs::write(root.join("odd:12"), b"x").unwrap();
            assert_eq!(at(&root, "odd:12").shown, "odd:12");
        }
        assert_eq!(without_line("a.rs"), None);
        assert_eq!(without_line(":12"), None);
        fs::remove_dir_all(root).unwrap();
    }

    // Its stand-in is a shell script, or its paths are Unix paths.
    #[cfg(unix)]
    #[test]
    fn a_missing_file_is_gone_and_a_file_outside_the_project_is_not_in_it() {
        let root = scratch("gone");
        let gone = at(&root, "build/t37h/t02_k5202.mp4");
        assert_eq!((gone.kind, gone.in_project), ("gone", true));
        assert_eq!(gone.path, root.join("build/t37h/t02_k5202.mp4").to_string_lossy());
        let other = scratch("other");
        let outside = at(&root, &other.join("main.rs").to_string_lossy());
        assert_eq!((outside.kind, outside.in_project), ("file", false));
        assert_eq!(at(&root, "../").in_project, false);
        // Without a project, a path in one stands for nothing; a whole path still does.
        assert_eq!(resolve("main.rs", None, ""), None);
        assert_eq!(resolve(&root.join("main.rs").to_string_lossy(), None, "").unwrap().kind, "file");
        assert_eq!(resolve("~/x.mp4", Some(&root), "/Users/nobody").unwrap().path, "/Users/nobody/x.mp4");
        fs::remove_dir_all(root).unwrap();
        fs::remove_dir_all(other).unwrap();
    }

    // Its stand-in is a shell script, or its paths are Unix paths.
    #[cfg(unix)]
    #[test]
    fn a_path_written_from_a_folder_inside_the_project_is_found_by_its_ending() {
        let root = scratch("ending");
        fs::create_dir_all(root.join("jamming-anime/build/end_eggs")).unwrap();
        fs::create_dir_all(root.join("jamming-anime/procedural")).unwrap();
        fs::write(root.join("jamming-anime/build/end_eggs/part9.mp4"), b"x").unwrap();
        let file = at(&root, "build/end_eggs/part9.mp4");
        assert_eq!((file.kind, file.shown.as_str(), file.in_project), ("file", "jamming-anime/build/end_eggs/part9.mp4", true));
        assert_eq!(at(&root, "./build/end_eggs/part9.mp4:12").shown, "jamming-anime/build/end_eggs/part9.mp4");
        assert_eq!(at(&root, "end_eggs/part9.mp4").kind, "file");
        assert_eq!(at(&root, "anime/procedural/").kind, "gone", "a part of a folder's name is no ending");
        assert_eq!(at(&root, "jamming-anime/procedural/").kind, "folder");
        // One name alone is not looked for, nor a whole path, nor one that climbs out.
        assert_eq!(at(&root, "part9.mp4").kind, "gone");
        assert_eq!(at(&root, "/elsewhere/build/end_eggs/part9.mp4").kind, "gone");
        assert_eq!(at(&root, "../build/end_eggs/part9.mp4").kind, "gone");
        assert_eq!(at(&root, "build//part9.mp4").kind, "gone");
        fs::remove_dir_all(root).unwrap();
    }

    // Its stand-in is a shell script, or its paths are Unix paths.
    #[cfg(unix)]
    #[test]
    fn of_files_with_the_same_ending_the_newest_is_taken_and_packages_are_left_out() {
        let root = scratch("newest");
        for (folder, age) in [("a", 3000), ("b", 60), ("node_modules/c", 0), (".hidden", 0)] {
            let keys = root.join(folder).join("keys");
            fs::create_dir_all(&keys).unwrap();
            let file = fs::File::create(keys.join("h02.png")).unwrap();
            file.set_modified(std::time::SystemTime::now() - Duration::from_secs(age)).unwrap();
        }
        assert_eq!(at(&root, "keys/h02.png").shown, "b/keys/h02.png");
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_link_through_a_symbolic_link_stands_for_what_it_points_at() {
        let root = scratch("symlink");
        std::os::unix::fs::symlink(root.join("main.rs"), root.join("latest.rs")).unwrap();
        assert_eq!(at(&root, "latest.rs").path, root.join("main.rs").to_string_lossy());
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn files_that_would_run_install_or_import_are_only_shown() {
        let root = scratch("runs");
        let meta = |name: &str| fs::metadata(root.join(name)).unwrap();
        fs::write(root.join("render_all.command"), b"echo").unwrap();
        fs::write(root.join("Setup.PKG"), b"x").unwrap();
        fs::write(root.join("run"), b"echo").unwrap();
        fs::write(root.join("notes"), b"words").unwrap();
        fs::create_dir_all(root.join("Tool.app/Contents")).unwrap();
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(root.join("run"), fs::Permissions::from_mode(0o755)).unwrap();
        let opens = |name: &str, app: Option<&str>| decide(&root.join(name), &meta(name), app.map(String::from), false);
        let shown = LinkApp { app: None, opens: false };
        assert_eq!(opens("out/clips/wreck and drop.mp4", Some("QuickTime Player")), LinkApp { app: Some("QuickTime Player".into()), opens: true });
        assert_eq!(opens("out/clips", None), LinkApp { app: Some("Finder".into()), opens: true });
        assert_eq!(opens("render_all.command", Some("Terminal")), shown);
        assert_eq!(opens("render_all.command", Some("Visual Studio Code")), shown);
        assert_eq!(opens("Setup.PKG", Some("Installer")), shown);
        assert_eq!(opens("Tool.app", Some("Tool")), shown);
        assert_eq!(opens("run", Some("Visual Studio Code")), shown);
        assert_eq!(opens("notes", Some("TextEdit")).opens, true);
        assert_eq!(opens("main.rs", Some("iTerm2")), shown);
        assert_eq!(opens("main.rs", None), shown);
        assert_eq!(decide(&root.join("main.rs"), &meta("main.rs"), Some("Xcode".into()), true), shown);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn only_files_a_link_was_found_to_name_are_opened() {
        let root = scratch("known");
        let file = root.join("main.rs");
        assert!(app_for(&file).is_err());
        remember(&file);
        assert!(is_known(&file));
        fs::remove_dir_all(root).unwrap();
        assert!(app_for(&file).unwrap_err().contains("no longer there"));
    }

    #[cfg(unix)]
    #[test]
    fn a_read_document_s_links_out_of_the_project_are_neither_told_of_nor_remembered() {
        let dir = scratch("document");
        let (root, home) = (dir.join("project"), dir.join("home"));
        fs::create_dir_all(root.join("docs")).unwrap();
        fs::create_dir_all(home.join(".ssh")).unwrap();
        fs::write(root.join("docs/guide.md"), b"x").unwrap();
        let key = home.join(".ssh/id_rsa");
        fs::write(&key, b"x").unwrap();
        std::os::unix::fs::symlink(&key, root.join("docs/license")).unwrap();
        std::os::unix::fs::symlink(&home, root.join("docs/home")).unwrap();
        let docs = root.join("docs").to_string_lossy().into_owned();
        let out: Vec<String> = [
            "~/.ssh/id_rsa".into(),
            key.to_string_lossy().into_owned(),
            format!("file://{}", key.to_string_lossy()),
            format!("{docs}/../../home/.ssh/id_rsa"),
            format!("{docs}/%2e%2e/%2e%2e/home/.ssh/id_rsa"),
            "../home/.ssh/id_rsa".into(),
            "docs/license".into(),
            "docs/home/.ssh/id_rsa".into(),
            "docs/home".into(),
            format!("{docs}/../../../../../../../../../../../../etc/passwd"),
        ]
        .into();
        let home_text = home.to_string_lossy().into_owned();
        assert_eq!(about(&out, Some(&root), &home_text, true), vec![]);
        // With no project, nothing is in it.
        assert_eq!(about(&out, None, &home_text, true), vec![]);
        for path in [key.as_path(), home.as_path(), Path::new("/etc/passwd"), Path::new("/private/etc/passwd")] {
            assert!(!is_known(path), "{path:?}");
        }
        // Its links to the project's own files work, by any way there.
        let guide = root.join("docs/guide.md");
        let found = about(&[format!("{docs}/../docs/guide.md")], Some(&root), &home_text, true);
        assert_eq!((found.len(), found[0].path.as_str(), found[0].in_project), (1, guide.to_str().unwrap(), true));
        assert!(is_known(&guide));
        // A reply's link to the same file outside is still found, and may be opened.
        assert_eq!(about(&out[..1], Some(&root), &home_text, false)[0].path, key.to_string_lossy());
        assert!(is_known(&key));
        fs::remove_dir_all(dir).unwrap();
    }

    /// Asks this Mac which app opens a video, a folder and a script. Run by hand: the answers are this Mac's.
    #[test]
    #[ignore]
    fn this_macs_apps() {
        let root = scratch("mac");
        fs::write(root.join("render_all.command"), b"echo").unwrap();
        for name in ["out/clips/wreck and drop.mp4", "main.rs", "render_all.command", "out/clips"] {
            remember(&root.join(name));
            let started = Instant::now();
            let (app, _) = app_for(&root.join(name)).unwrap();
            eprintln!("{name}: {app:?} in {:?}", started.elapsed());
        }
        let (video, _) = app_for(&root.join("out/clips/wreck and drop.mp4")).unwrap();
        assert!(video.opens && video.app.is_some());
        assert!(!app_for(&root.join("render_all.command")).unwrap().0.opens);
        fs::remove_dir_all(root).unwrap();
    }
}
