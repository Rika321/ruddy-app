//! The Review panel: what has changed in the project's working tree since the
//! last commit. Per project for now; per thread once threads get worktrees.

use crate::{agents, attach};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

const MAX_LINES: usize = 1500;
/// New files of the project's own listed at once. Review's "Show 500 more" asks for more.
pub const NEW_FILES_AT_ONCE: usize = 500;
const MAX_BYTES: u64 = 200_000;
/// How much of the new files is read, in all, to show their lines. Past this the
/// rest are listed without them, so a refresh while an agent works stays quick.
const MAX_NEW_READ: u64 = 12_000_000;
/// Files larger than this are not read to count or show their lines.
const MAX_READ: u64 = 5_000_000;
/// Pictures larger than this are not previewed.
const MAX_IMAGE: u64 = 8_000_000;
/// New files counted in one folder of packages. Past this, counting stops and none are listed.
const MAX_PACKAGE_FILES: usize = 5_000;
/// Package files read to count their lines, in all folders of packages together.
const MAX_PACKAGE_READ: u64 = 16_000_000;
/// Files of one package listed when its row is opened.
const PACKAGE_FILES_AT_ONCE: usize = 500;
/// Media files listed from a folder without git, the newest first. Older ones are counted in `more`.
const MAX_FOLDER_FILES: usize = 10_000;
/// Entries looked at in a folder without git before the walk stops, so a project opened on a
/// whole drive or home folder stays quick.
const MAX_FOLDER_VISITS: usize = 300_000;
/// How long the walk of a folder without git may take before it stops where it is.
const MAX_FOLDER_WALK: std::time::Duration = std::time::Duration::from_secs(3);
/// Lines of each piece of writing sent from a folder without git: enough for its tile. Each
/// refresh while an agent works sends them all again; the viewer reads the rest when opened.
const FOLDER_HEAD_LINES: usize = 40;

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Review {
    pub is_repo: bool,
    /// The branch checked out; None when HEAD is detached or there are no commits yet.
    pub branch: Option<String>,
    pub files: Vec<FileDiff>,
    /// New files of the project's own past the limit, which are not listed.
    pub more: Option<LeftOut>,
    /// Folders of installed packages, each folded into one row after the project's own files.
    pub packages: Vec<PackageFolder>,
    /// Where the branch stands against its remote, for the commit card (`commit.rs`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<crate::commit::BranchState>,
    /// The threads that changed each file, by path (`touched.rs`). Files no thread changed are left out.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub owners: BTreeMap<String, Vec<String>>,
}

/// New files left out of the review, and the folder holding most of them.
#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LeftOut {
    pub count: u32,
    pub folder: Option<String>,
}

/// A folder of installed packages: a Python virtual environment or node_modules.
/// Its new files are counted here and read only when one of its packages is opened.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PackageFolder {
    /// From the project folder, ending in a slash: ".venv/".
    pub path: String,
    /// New files in it. With `capped`, where counting stopped.
    pub files: u32,
    /// More new files than MAX_PACKAGE_FILES: none are listed or read.
    pub capped: bool,
    /// Lines in its new text files; None when there was too much to read.
    pub added: Option<u32>,
    pub packages: Vec<Package>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Package {
    pub name: String,
    pub version: Option<String>,
    pub files: u32,
    pub added: Option<u32>,
}

/// The new files of one package, for its opened row.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PackageFiles {
    pub files: Vec<FileDiff>,
    /// Files of the package left out past PACKAGE_FILES_AT_ONCE.
    pub more: u32,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum FileStatus {
    #[default]
    Modified,
    Added,
    Deleted,
    Renamed,
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileDiff {
    pub path: String,
    /// Where the file was before it was renamed.
    pub old_path: Option<String>,
    pub status: FileStatus,
    /// Not text, so there are no lines to show; a picture may still be previewed.
    pub binary: bool,
    pub added: u32,
    pub removed: u32,
    /// Why there are no lines to show, e.g. a file too large to read.
    pub note: Option<String>,
    pub truncated: bool,
    /// How many lines the file has now, so the unchanged lines after the last
    /// change can be offered. None when it is gone, binary or too large.
    pub lines_now: Option<u32>,
    pub lines: Vec<DiffLine>,
    /// When the file last changed, in milliseconds since the epoch. Only in a folder without
    /// git, where Review lists the folder's media by time.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub modified: Option<u64>,
    /// The file's modified time and size, "<ms>-<bytes>", in a repository. A picture, song or
    /// video changed again has no new lines to tell it apart, so the page puts this in its
    /// address: a new copy is read, not the one WebKit kept.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stamp: Option<String>,
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum LineKind {
    Ctx,
    Add,
    Del,
    /// A jump between two parts of the file.
    Gap,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffLine {
    pub kind: LineKind,
    /// The line's number before the change; None for an added line or a gap.
    pub old: Option<u32>,
    /// Its number now; None for a removed line or a gap.
    pub new: Option<u32>,
    pub text: String,
}

impl FileDiff {
    fn push(&mut self, kind: LineKind, old: Option<u32>, new: Option<u32>, text: &str) {
        if self.lines.len() >= MAX_LINES {
            self.truncated = true;
            return;
        }
        self.lines.push(DiffLine {
            kind,
            old,
            new,
            text: text.to_string(),
        });
    }
}

pub(crate) fn git_command(dir: &str, args: &[&str]) -> Option<Vec<u8>> {
    let output = crate::sys::command("git")
        .args(["-c", "core.quotepath=off"])
        .args(args)
        .current_dir(dir)
        .env("PATH", agents::child_path())
        .output()
        .ok()?;
    output.status.success().then_some(output.stdout)
}

pub(crate) fn git(dir: &str, args: &[&str]) -> Option<String> {
    git_command(dir, args).map(|out| String::from_utf8_lossy(&out).into_owned())
}

/// What one review may hold. Tests make these small.
struct Limits {
    /// New files of the project's own that are listed.
    own: usize,
    /// Bytes of new files read to show their lines.
    new_read: u64,
    /// New files counted in one folder of packages.
    package_files: usize,
    /// Bytes of package files read to count their lines.
    package_read: u64,
    /// Media files listed from a folder without git.
    folder_files: usize,
    /// Entries looked at in a folder without git.
    folder_visits: usize,
}

/// What has changed since the last commit: every edited file, and up to `own` new
/// files of the project's own. New files in folders of installed packages are not
/// listed one by one but counted per folder and per package.
pub fn review(dir: &str, own: usize) -> Review {
    review_with(
        dir,
        &Limits {
            own,
            new_read: MAX_NEW_READ,
            package_files: MAX_PACKAGE_FILES,
            package_read: MAX_PACKAGE_READ,
            folder_files: MAX_FOLDER_FILES,
            folder_visits: MAX_FOLDER_VISITS,
        },
    )
}

fn review_with(dir: &str, limits: &Limits) -> Review {
    let inside = git(dir, &["rev-parse", "--is-inside-work-tree"]);
    if inside.as_deref().map(str::trim) != Some("true") {
        return folder_review(dir, limits);
    }
    // A repository with no commits has no HEAD to compare against.
    let has_head = git(dir, &["rev-parse", "--verify", "-q", "HEAD"]).is_some();
    let base: &[&str] = if has_head { &["HEAD"] } else { &["--cached"] };
    // --relative: paths from the project folder, as `ls-files` gives them below, and
    // only changes inside it when the folder is part of a larger repository.
    let mut args = vec!["diff", "--no-color", "--no-ext-diff", "--find-renames", "--relative", "-U3"];
    args.extend_from_slice(base);
    let mut files = parse_diff(&git(dir, &args).unwrap_or_default());
    for file in &mut files {
        if file.status != FileStatus::Deleted && !file.binary {
            file.lines_now = count_lines(&Path::new(dir).join(&file.path));
        }
    }

    // New files: the project's own are listed, up to the limit; those in folders of
    // installed packages are counted per folder, as git doesn't ignore them either.
    let untracked = git(dir, &["ls-files", "--others", "--exclude-standard"]).unwrap_or_default();
    let root = Path::new(dir);
    let mut venvs = HashMap::new();
    let mut own: Vec<&str> = Vec::new();
    // Each folder of packages: its path, its first files (up to the limit) and how many it has.
    let mut found: Vec<(&str, Vec<&str>, usize)> = Vec::new();
    for path in untracked.lines().filter(|l| !l.is_empty()) {
        let Some(folder) = package_root(root, path, &mut venvs) else {
            own.push(path);
            continue;
        };
        let at = match found.iter().position(|(known, _, _)| *known == folder) {
            Some(at) => at,
            None => {
                found.push((folder, Vec::new(), 0));
                found.len() - 1
            }
        };
        let (_, paths, count) = &mut found[at];
        *count += 1;
        if paths.len() < limits.package_files {
            paths.push(path);
        }
    }
    let mut budget = limits.new_read;
    let listed = own.len().min(limits.own);
    for path in &own[..listed] {
        files.push(new_file(dir, path, &mut budget));
    }
    let more = left_out(&own[listed..]);
    for file in &mut files {
        if file.status != FileStatus::Deleted {
            file.stamp = stamp(&root.join(&file.path));
        }
    }
    found.sort_by(|a, b| a.0.cmp(b.0));
    let mut read = limits.package_read;
    let packages = found
        .iter()
        .map(|(folder, paths, count)| package_folder(root, folder, paths, *count, limits.package_files, &mut read))
        .collect();

    let branch = git(dir, &["rev-parse", "--abbrev-ref", "HEAD"])
        .map(|name| name.trim().to_string())
        .filter(|name| !name.is_empty() && name != "HEAD");
    Review {
        is_repo: true,
        branch,
        files,
        more,
        packages,
        state: None,
        owners: BTreeMap::new(),
    }
}

/// "<modified ms>-<size>" of a file on disk; None when it cannot be read.
fn stamp(path: &Path) -> Option<String> {
    let meta = fs::metadata(path).ok()?;
    let at = meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis();
    Some(format!("{at}-{}", meta.len()))
}

/// What a file on a gallery shelf is, by its ending, as `src/lib/gallery.ts` shelves it.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Shelf {
    Media,
    Writing,
}

fn shelf_of(name: &str) -> Option<Shelf> {
    let ending = name.rsplit_once('.')?.1.to_ascii_lowercase();
    Some(match ending.as_str() {
        // Pictures (diff.ts isPicture), sound and video (playable.ts playableKind).
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "avif" | "bmp" | "ico" => Shelf::Media,
        "mp3" | "wav" | "m4a" | "aac" | "flac" | "ogg" | "oga" | "opus" | "aif" | "aiff" | "caf" => Shelf::Media,
        "mp4" | "m4v" | "mov" | "webm" => Shelf::Media,
        "md" | "mdx" | "markdown" | "txt" | "fountain" | "srt" | "vtt" => Shelf::Writing,
        _ => return None,
    })
}

/// A folder without git: there is no diff, so Review shows the folder's own pictures, sound,
/// video and writing, each with when it last changed, the newest first. Hidden files and
/// folders, folders of installed packages and symlinks are passed over; media is only looked
/// at, not read. Past `folder_files` the oldest are left out and counted in `more`.
fn folder_review(dir: &str, limits: &Limits) -> Review {
    let root = Path::new(dir);
    let started = std::time::Instant::now();
    let mut found: Vec<(String, Shelf, u64)> = Vec::new();
    let mut folders: Vec<PathBuf> = vec![PathBuf::new()];
    let mut visits = 0usize;
    'walk: while let Some(folder) = folders.pop() {
        let Ok(entries) = fs::read_dir(root.join(&folder)) else { continue };
        for entry in entries.flatten() {
            visits += 1;
            if visits > limits.folder_visits || started.elapsed() > MAX_FOLDER_WALK {
                break 'walk;
            }
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            if name.starts_with('.') {
                continue;
            }
            // Not followed: a symlink's type is a symlink, neither a folder nor a file.
            let Ok(kind) = entry.file_type() else { continue };
            let path = folder.join(name);
            if kind.is_dir() {
                let packages = matches!(name, "node_modules" | "__pycache__" | "site-packages")
                    || root.join(&path).join("pyvenv.cfg").is_file();
                if !packages {
                    folders.push(path);
                }
                continue;
            }
            if !kind.is_file() {
                continue;
            }
            let Some(shelf) = shelf_of(name) else { continue };
            let Ok(meta) = entry.metadata() else { continue };
            let modified = meta
                .modified()
                .ok()
                .and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |since| since.as_millis() as u64);
            let Some(relative) = path.to_str() else { continue };
            found.push((relative.replace('\\', "/"), shelf, modified));
        }
    }
    // The newest first; of two as new, by path, so the list doesn't shuffle between refreshes.
    found.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.0.cmp(&b.0)));
    let listed = found.len().min(limits.folder_files);
    let left: Vec<&str> = found[listed..].iter().map(|(path, _, _)| path.as_str()).collect();
    let more = left_out(&left);
    let mut budget = limits.new_read;
    let files = found[..listed]
        .iter()
        .map(|(path, shelf, modified)| {
            let mut file = match shelf {
                Shelf::Writing => {
                    // Read whole, to count its lines, but only its first lines go to the window.
                    let mut file = new_file(dir, path, &mut budget);
                    if file.lines.len() > FOLDER_HEAD_LINES {
                        file.lines.truncate(FOLDER_HEAD_LINES);
                        file.truncated = false;
                    }
                    file
                }
                Shelf::Media => FileDiff {
                    path: path.clone(),
                    status: FileStatus::Added,
                    binary: true,
                    ..Default::default()
                },
            };
            file.modified = Some(*modified);
            file
        })
        .collect();
    Review {
        is_repo: false,
        files,
        more,
        ..Default::default()
    }
}

/// Every changed file the review would show, by path from `dir`: edited, removed and new,
/// leaving out folders of installed packages. None outside a repository.
pub fn changed_paths(dir: &str) -> Option<Vec<String>> {
    let has_head = git(dir, &["rev-parse", "--verify", "-q", "HEAD"]).is_some();
    let base = if has_head { "HEAD" } else { "--cached" };
    let edited = git(dir, &["diff", "--name-only", "-z", "--no-renames", "--relative", base])?;
    let mut paths: Vec<String> = edited.split('\0').filter(|p| !p.is_empty()).map(str::to_string).collect();
    let untracked = git(dir, &["ls-files", "-z", "--others", "--exclude-standard"]).unwrap_or_default();
    let root = Path::new(dir);
    let mut venvs = HashMap::new();
    for path in untracked.split('\0').filter(|p| !p.is_empty()) {
        if package_root(root, path, &mut venvs).is_none() {
            paths.push(path.to_string());
        }
    }
    Some(paths)
}

/// How many new files were left out, and the folder holding more than half of them.
fn left_out(paths: &[&str]) -> Option<LeftOut> {
    if paths.is_empty() {
        return None;
    }
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for path in paths {
        let folder = path.rsplit_once('/').map_or("", |(folder, _)| folder);
        *counts.entry(folder).or_default() += 1;
    }
    // The fullest folder; of two as full, the one first by name, so the line doesn't flicker.
    let (folder, most) = counts.into_iter().max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(a.0)))?;
    Some(LeftOut {
        count: paths.len() as u32,
        folder: (most * 2 > paths.len() && !folder.is_empty()).then(|| folder.to_string()),
    })
}

/// The folder of installed packages a new file is in, if any: `node_modules`,
/// `.pnpm-store`, `.tox`, or a Python virtual environment (`.venv`, or any folder
/// holding a `pyvenv.cfg`). The outermost one counts. `venvs` remembers which
/// folders were looked into.
fn package_root<'a>(dir: &Path, path: &'a str, venvs: &mut HashMap<String, bool>) -> Option<&'a str> {
    let mut start = 0;
    while let Some(slash) = path[start..].find('/') {
        let end = start + slash;
        let prefix = &path[..end];
        let found = match &path[start..end] {
            "node_modules" | ".pnpm-store" | ".tox" | ".venv" => true,
            _ => match venvs.get(prefix) {
                Some(&known) => known,
                None => {
                    let known = dir.join(prefix).join("pyvenv.cfg").is_file();
                    venvs.insert(prefix.to_string(), known);
                    known
                }
            },
        };
        if found {
            return Some(prefix);
        }
        start = end + 1;
    }
    None
}

/// One folder of packages: its new files counted per package, and their lines when
/// there is little enough to read.
fn package_folder(dir: &Path, folder: &str, paths: &[&str], count: usize, cap: usize, read: &mut u64) -> PackageFolder {
    if count > cap {
        return PackageFolder {
            path: format!("{folder}/"),
            files: cap as u32,
            capped: true,
            added: None,
            packages: Vec::new(),
        };
    }
    let owners = record_owners(dir, paths);
    // The lines are counted for all of the folder or none of it, so its numbers add up.
    let sizes: Vec<u64> = paths.iter().map(|p| fs::metadata(dir.join(p)).map_or(0, |m| m.len())).collect();
    let to_read: u64 = sizes.iter().filter(|&&size| size <= MAX_BYTES).sum();
    let counting = to_read <= *read;
    if counting {
        *read -= to_read;
    }
    let mut packages: Vec<Package> = Vec::new();
    let mut keys: HashMap<String, usize> = HashMap::new();
    let mut total = 0;
    for (path, size) in paths.iter().zip(&sizes) {
        let (name, version) = package_of(folder, path, &owners);
        let at = *keys.entry(package_key(&name)).or_insert_with(|| {
            packages.push(Package {
                name,
                version: None,
                files: 0,
                added: counting.then_some(0),
            });
            packages.len() - 1
        });
        let package = &mut packages[at];
        package.files += 1;
        if package.version.is_none() {
            package.version = version;
        }
        if counting {
            let lines = count_new_lines(&dir.join(path), *size);
            total += lines;
            if let Some(added) = package.added.as_mut() {
                *added += lines;
            }
        }
    }
    if folder.rsplit('/').next() == Some("node_modules") {
        for package in packages.iter_mut().filter(|p| p.version.is_none()) {
            package.version = node_version(dir, folder, &package.name);
        }
    }
    packages.sort_by_key(|p| p.name.to_lowercase());
    PackageFolder {
        path: format!("{folder}/"),
        files: count as u32,
        capped: false,
        added: counting.then_some(total),
        packages,
    }
}

/// The package a new file in a folder of packages belongs to, with its version when
/// known. A Python package's RECORD names its files (`owners`), a `cffi-2.0.0.dist-info`
/// folder names its version, node_modules has a folder per package (two for a scope),
/// and anything else goes by the first folder under the folder of packages.
fn package_of(folder: &str, path: &str, owners: &HashMap<String, (String, Option<String>)>) -> (String, Option<String>) {
    if let Some(owner) = owners.get(path) {
        return owner.clone();
    }
    let rest = path.strip_prefix(folder).map_or(path, |rest| rest.trim_start_matches('/'));
    let parts: Vec<&str> = rest.split('/').collect();
    if let Some(at) = parts.iter().position(|p| *p == "site-packages" || *p == "dist-packages") {
        if let Some(top) = parts.get(at + 1) {
            if let Some(stem) = top.strip_suffix(".dist-info").or_else(|| top.strip_suffix(".egg-info")) {
                return name_and_version(stem);
            }
            if at + 2 == parts.len() {
                // A module on its own, like six.py or _cffi_backend.cpython-39-darwin.so.
                let stem = top.split('.').next().filter(|s| !s.is_empty()).unwrap_or(top);
                return (stem.to_string(), None);
            }
            return (top.to_string(), None);
        }
    }
    let node = folder.rsplit('/').next() == Some("node_modules");
    if node && parts.len() > 2 && parts[0].starts_with('@') {
        return (format!("{}/{}", parts[0], parts[1]), None);
    }
    (parts[0].to_string(), None)
}

/// "cffi-2.0.0" → ("cffi", "2.0.0"); "setuptools-65.5.0-py3.9" → ("setuptools", "65.5.0").
fn name_and_version(stem: &str) -> (String, Option<String>) {
    let split = stem
        .char_indices()
        .find(|&(at, c)| c == '-' && stem[at + 1..].starts_with(|d: char| d.is_ascii_digit()));
    match split {
        Some((at, _)) => {
            let version = &stem[at + 1..];
            let version = version.split_once("-py").map_or(version, |(version, _)| version);
            (stem[..at].to_string(), Some(version.to_string()))
        }
        None => (stem.to_string(), None),
    }
}

/// Packages are the same when their names differ only in case, `-`, `_` or `.`.
fn package_key(name: &str) -> String {
    name.to_lowercase().replace(['-', '.'], "_")
}

/// Which package each file belongs to, from the RECORD files of newly installed Python
/// packages: cairosvg's names "cairosvg/__init__.py" and "../../../bin/cairosvg".
fn record_owners(dir: &Path, paths: &[&str]) -> HashMap<String, (String, Option<String>)> {
    let mut owners = HashMap::new();
    for record in paths.iter().filter(|p| p.ends_with(".dist-info/RECORD")) {
        let Some((info, _)) = record.rsplit_once('/') else { continue };
        let Some((site, info_name)) = info.rsplit_once('/') else { continue };
        let owner = name_and_version(info_name.trim_end_matches(".dist-info"));
        let Some(text) = read_small(&dir.join(record), 2_000_000) else { continue };
        for line in text.lines() {
            // CSV: "path,hash,size", the path quoted when it holds a comma.
            let listed = match line.strip_prefix('"') {
                Some(quoted) => quoted.split('"').next().unwrap_or(""),
                None => line.split(',').next().unwrap_or(""),
            };
            if listed.is_empty() {
                continue;
            }
            if let Some(full) = join_relative(site, listed) {
                owners.insert(full, owner.clone());
            }
        }
    }
    owners
}

/// `base` joined with a relative path, `..` taken out:
/// (".venv/lib/python3.9/site-packages", "../../../bin/x") → ".venv/bin/x".
fn join_relative(base: &str, relative: &str) -> Option<String> {
    let mut parts: Vec<&str> = base.split('/').filter(|p| !p.is_empty()).collect();
    for part in relative.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            _ => parts.push(part),
        }
    }
    Some(parts.join("/"))
}

/// A small text file, or None when it is missing, too large or not text.
fn read_small(path: &Path, max: u64) -> Option<String> {
    if fs::metadata(path).ok()?.len() > max {
        return None;
    }
    fs::read_to_string(path).ok()
}

/// A package's version, from node_modules/<name>/package.json.
fn node_version(dir: &Path, folder: &str, name: &str) -> Option<String> {
    let text = read_small(&dir.join(folder).join(name).join("package.json"), 1_000_000)?;
    let json: serde_json::Value = serde_json::from_str(&text).ok()?;
    json.get("version")?.as_str().map(str::to_string)
}

/// Lines of a new file as Review would show them: none when it is not text or too large.
fn count_new_lines(path: &Path, size: u64) -> u32 {
    if size > MAX_BYTES {
        return 0;
    }
    let Ok(bytes) = fs::read(path) else { return 0 };
    let head = &bytes[..bytes.len().min(8000)];
    let garbled = matches!(std::str::from_utf8(head), Err(e) if e.error_len().is_some());
    if head.contains(&0) || garbled {
        return 0;
    }
    std::str::from_utf8(&bytes).map_or(0, |text| text.lines().count() as u32)
}

/// The new files of one package in a folder of packages, for its opened row in Review.
pub fn package_files(dir: &str, folder: &str, name: &str) -> Result<PackageFiles, String> {
    let folder = folder.trim_end_matches('/');
    inside(dir, folder)?;
    // A literal path, so a folder named with * or [ isn't read as a pattern.
    let spec = format!(":(literal){folder}");
    let listed = git(dir, &["ls-files", "--others", "--exclude-standard", "--", &spec])
        .ok_or("Could not list the new files.")?;
    let paths: Vec<&str> = listed.lines().filter(|l| !l.is_empty()).collect();
    let owners = record_owners(Path::new(dir), &paths);
    let key = package_key(name);
    let mut mine: Vec<&str> = paths
        .iter()
        .copied()
        .filter(|path| package_key(&package_of(folder, path, &owners).0) == key)
        .collect();
    mine.sort_unstable();
    let more = mine.len().saturating_sub(PACKAGE_FILES_AT_ONCE) as u32;
    let mut budget = MAX_NEW_READ;
    let files = mine
        .iter()
        .take(PACKAGE_FILES_AT_ONCE)
        .map(|path| new_file(dir, path, &mut budget))
        .collect();
    Ok(PackageFiles { files, more })
}

fn count_lines(path: &Path) -> Option<u32> {
    let size = fs::metadata(path).ok()?.len();
    if size > MAX_READ {
        return None;
    }
    let text = String::from_utf8(fs::read(path).ok()?).ok()?;
    Some(text.lines().count() as u32)
}

/// A new file with all its lines as added ones. `budget` is how much more may be read.
fn new_file(dir: &str, path: &str, budget: &mut u64) -> FileDiff {
    let mut file = FileDiff {
        path: path.to_string(),
        status: FileStatus::Added,
        ..Default::default()
    };
    let full = Path::new(dir).join(path);
    let Ok(meta) = fs::metadata(&full) else {
        file.note = Some("This file could not be read.".into());
        return file;
    };
    // Sniff the start, so a large picture still counts as binary and can be previewed.
    let mut head = Vec::new();
    if let Ok(opened) = fs::File::open(&full) {
        let _ = opened.take(8000).read_to_end(&mut head);
    }
    // A character cut in two at the end of the sample is not a sign of binary.
    let garbled = matches!(std::str::from_utf8(&head), Err(e) if e.error_len().is_some());
    if head.contains(&0) || garbled {
        file.binary = true;
        return file;
    }
    if meta.len() > MAX_BYTES {
        file.note = Some("This new file is too large to show.".into());
        return file;
    }
    if meta.len() > *budget {
        file.note = Some("Not shown, to keep the review quick: there are many large new files.".into());
        return file;
    }
    *budget -= meta.len();
    match fs::read(&full).ok().and_then(|bytes| String::from_utf8(bytes).ok()) {
        Some(text) => {
            let mut count = 0;
            for (index, line) in text.lines().enumerate() {
                file.added += 1;
                count += 1;
                file.push(LineKind::Add, None, Some(index as u32 + 1), line);
            }
            file.lines_now = Some(count);
        }
        None => file.binary = true,
    }
    file
}

pub fn parse_diff(text: &str) -> Vec<FileDiff> {
    let mut files: Vec<FileDiff> = Vec::new();
    let mut in_hunk = false;
    let (mut old_no, mut new_no) = (0u32, 0u32);

    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("diff --git ") {
            // "a/src/x.rs b/src/x.rs"
            let path = rest.rsplit_once(" b/").map_or(rest, |(_, path)| path);
            files.push(FileDiff {
                path: path.to_string(),
                ..Default::default()
            });
            in_hunk = false;
            continue;
        }
        let Some(file) = files.last_mut() else { continue };

        if let Some(rest) = line.strip_prefix("@@ -") {
            // "41,6 +41,7 @@ fn decide("
            let mut parts = rest.split(' ');
            let start = |part: Option<&str>| -> u32 {
                part.and_then(|p| p.trim_start_matches('+').split(',').next())
                    .and_then(|n| n.parse().ok())
                    .unwrap_or(1)
            };
            old_no = start(parts.next());
            new_no = start(parts.next());
            if !file.lines.is_empty() {
                file.push(LineKind::Gap, None, None, "");
            }
            in_hunk = true;
            continue;
        }
        if !in_hunk {
            if line.starts_with("Binary files ") || line.starts_with("GIT binary patch") {
                file.binary = true;
            } else if line.starts_with("new file mode") {
                file.status = FileStatus::Added;
            } else if line.starts_with("deleted file mode") {
                file.status = FileStatus::Deleted;
            } else if let Some(path) = line.strip_prefix("rename from ") {
                file.old_path = Some(path.to_string());
                file.status = FileStatus::Renamed;
            } else if let Some(path) = line.strip_prefix("rename to ") {
                file.path = path.to_string();
                file.status = FileStatus::Renamed;
            }
            continue;
        }

        let mark = line.chars().next().unwrap_or(' ');
        let body = &line[mark.len_utf8().min(line.len())..];
        match mark {
            '+' => {
                file.added += 1;
                file.push(LineKind::Add, None, Some(new_no), body);
                new_no += 1;
            }
            '-' => {
                file.removed += 1;
                file.push(LineKind::Del, Some(old_no), None, body);
                old_no += 1;
            }
            // "\ No newline at end of file"
            '\\' => {}
            _ => {
                file.push(LineKind::Ctx, Some(old_no), Some(new_no), body);
                old_no += 1;
                new_no += 1;
            }
        }
    }
    files
}

/// A path the project's own files may be read from: relative, with no `..`.
fn inside(dir: &str, path: &str) -> Result<PathBuf, String> {
    let relative = Path::new(path);
    let plain = relative
        .components()
        .all(|part| matches!(part, Component::Normal(_) | Component::CurDir));
    if path.is_empty() || !plain {
        return Err("That file is not inside the project.".into());
    }
    Ok(Path::new(dir).join(relative))
}

/// Lines `start..=end` (counting from 1) of a file as it is now, for the
/// unchanged lines the diff leaves out.
pub fn lines(dir: &str, path: &str, start: u32, end: u32) -> Result<Vec<String>, String> {
    let full = inside(dir, path)?;
    let size = fs::metadata(&full).map_err(|_| "That file is gone.")?.len();
    if size > MAX_READ {
        return Err("That file is too large to show.".into());
    }
    let bytes = fs::read(&full).map_err(|_| "That file could not be read.")?;
    let text = String::from_utf8(bytes).map_err(|_| "That file is not text.")?;
    let start = start.max(1);
    if end < start {
        return Ok(Vec::new());
    }
    let count = (end - start) as usize + 1;
    Ok(text.lines().skip(start as usize - 1).take(count).map(str::to_string).collect())
}

fn image_type(path: &str) -> Option<&'static str> {
    let ext = Path::new(path).extension()?.to_str()?.to_ascii_lowercase();
    Some(match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "avif" => "image/avif",
        "bmp" => "image/bmp",
        "ico" => "image/x-icon",
        _ => return None,
    })
}

/// A picture from the project as a data URL: as it is now, or as it was at the
/// last commit (`before`), for previews in the Review panel.
pub fn image(dir: &str, path: &str, before: bool) -> Result<String, String> {
    let media = image_type(path).ok_or("Only pictures can be previewed.")?;
    let full = inside(dir, path)?;
    let bytes = if before {
        // "./" reads the path from the project folder, like the diff's paths.
        let spec = format!("HEAD:./{path}");
        git_command(dir, &["show", &spec]).ok_or("This picture is not in the last commit.")?
    } else {
        let size = fs::metadata(&full).map_err(|_| "That picture is gone.")?.len();
        if size > MAX_IMAGE {
            return Err("This picture is too large to preview.".into());
        }
        fs::read(&full).map_err(|_| "That picture could not be read.")?
    };
    if bytes.len() as u64 > MAX_IMAGE {
        return Err("This picture is too large to preview.".into());
    }
    Ok(format!("data:{media};base64,{}", attach::base64(&bytes)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIFF: &str = "\
diff --git a/router/rules.rs b/router/rules.rs
index 1111111..2222222 100644
--- a/router/rules.rs
+++ b/router/rules.rs
@@ -41,3 +41,4 @@ fn decide() {
 let last = cards.most_recent()?;
-const WINDOW_MIN: u64 = 5;
+let window_min = cfg.resume_window_min;
+log::debug!(\"resume window read from config\");
 let recent = last.idle() < window;
@@ -90,2 +91,2 @@ fn human() {
 a
-b
+c
diff --git a/logo.png b/logo.png
index 3333333..4444444 100644
Binary files a/logo.png and b/logo.png differ
diff --git a/docs/new.md b/docs/new.md
new file mode 100644
index 0000000..5555555
--- /dev/null
+++ b/docs/new.md
@@ -0,0 +1,2 @@
+# New
+text
diff --git a/old.txt b/old.txt
deleted file mode 100644
index 6666666..0000000
--- a/old.txt
+++ /dev/null
@@ -1 +0,0 @@
-gone
diff --git a/src/a.rs b/src/b.rs
similarity index 90%
rename from src/a.rs
rename to src/b.rs
index 7777777..8888888 100644
--- a/src/a.rs
+++ b/src/b.rs
@@ -1,2 +1,2 @@
-fn a() {}
+fn b() {}
 fn c() {}
";

    #[test]
    fn parses_files_counts_and_line_numbers() {
        let files = parse_diff(DIFF);
        assert_eq!(files.len(), 5);

        let rules = &files[0];
        assert_eq!(rules.path, "router/rules.rs");
        assert_eq!(rules.status, FileStatus::Modified);
        assert_eq!((rules.added, rules.removed), (3, 2));
        let numbered: Vec<(&LineKind, Option<u32>, Option<u32>)> =
            rules.lines.iter().map(|l| (&l.kind, l.old, l.new)).collect();
        assert_eq!(
            numbered,
            vec![
                (&LineKind::Ctx, Some(41), Some(41)),
                (&LineKind::Del, Some(42), None),
                (&LineKind::Add, None, Some(42)),
                (&LineKind::Add, None, Some(43)),
                (&LineKind::Ctx, Some(43), Some(44)),
                (&LineKind::Gap, None, None),
                (&LineKind::Ctx, Some(90), Some(91)),
                (&LineKind::Del, Some(91), None),
                (&LineKind::Add, None, Some(92)),
            ]
        );
        assert_eq!(rules.lines[2].text, "let window_min = cfg.resume_window_min;");

        assert_eq!(files[1].path, "logo.png");
        assert!(files[1].binary);
        assert!(files[1].lines.is_empty());
    }

    #[test]
    fn reads_new_deleted_and_renamed_files() {
        let files = parse_diff(DIFF);
        assert_eq!((files[2].path.as_str(), files[2].status), ("docs/new.md", FileStatus::Added));
        assert_eq!(files[2].added, 2);
        assert_eq!((files[3].path.as_str(), files[3].status), ("old.txt", FileStatus::Deleted));
        assert_eq!(files[3].removed, 1);
        let renamed = &files[4];
        assert_eq!(renamed.status, FileStatus::Renamed);
        assert_eq!(renamed.path, "src/b.rs");
        assert_eq!(renamed.old_path.as_deref(), Some("src/a.rs"));
        assert_eq!((renamed.added, renamed.removed), (1, 1));
    }

    #[test]
    fn reads_only_inside_the_project() {
        let dir = std::env::temp_dir().join(format!("ruddy-git-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("notes.txt"), "one\ntwo\nthree\nfour\n").unwrap();
        let root = dir.to_str().unwrap();

        assert_eq!(lines(root, "notes.txt", 2, 3).unwrap(), vec!["two", "three"]);
        assert_eq!(lines(root, "notes.txt", 4, 9).unwrap(), vec!["four"]);
        assert!(lines(root, "../notes.txt", 1, 2).is_err());
        assert!(lines(root, "/etc/hosts", 1, 2).is_err());
        assert!(image(root, "notes.txt", false).is_err());

        fs::write(dir.join("dot.png"), [0x89, b'P', b'N', b'G']).unwrap();
        assert_eq!(image(root, "dot.png", false).unwrap(), "data:image/png;base64,iVBORw==");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn reviews_a_real_repository() {
        let dir = std::env::temp_dir().join(format!("ruddy-review-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("docs")).unwrap();
        let root = dir.to_str().unwrap();
        let run = |args: &[&str]| assert!(git(root, args).is_some(), "git {args:?} failed");
        run(&["init", "-q", "-b", "main"]);
        run(&["config", "user.email", "test@example.com"]);
        run(&["config", "user.name", "Test"]);
        fs::write(dir.join("docs/a.md"), "one\ntwo\nthree\n").unwrap();
        fs::write(dir.join("keep.txt"), "a\nb\nc\nd\ne\nf\ng\nh\n").unwrap();
        fs::write(dir.join("gone.txt"), "bye\n").unwrap();
        fs::write(dir.join("logo.png"), [0x89, b'P', b'N', b'G', 0, 1]).unwrap();
        run(&["add", "."]);
        run(&["commit", "-q", "-m", "first"]);

        fs::write(dir.join("keep.txt"), "a\nb\nc\nd\nE\nf\ng\nh\n").unwrap();
        fs::remove_file(dir.join("gone.txt")).unwrap();
        run(&["mv", "docs/a.md", "docs/b.md"]);
        fs::write(dir.join("new.png"), [0x89, b'P', b'N', b'G', 0, 2]).unwrap();
        fs::write(dir.join("new.txt"), "x\ny\n").unwrap();

        let review = review(root, NEW_FILES_AT_ONCE);
        assert!(review.is_repo);
        assert_eq!(review.branch.as_deref(), Some("main"));
        let find = |path: &str| review.files.iter().find(|f| f.path == path).unwrap_or_else(|| panic!("no {path}"));

        let keep = find("keep.txt");
        assert_eq!((keep.status, keep.added, keep.removed, keep.lines_now), (FileStatus::Modified, 1, 1, Some(8)));
        assert_eq!(find("gone.txt").status, FileStatus::Deleted);
        let moved = find("docs/b.md");
        assert_eq!((moved.status, moved.old_path.as_deref()), (FileStatus::Renamed, Some("docs/a.md")));
        let picture = find("new.png");
        assert_eq!((picture.status, picture.binary), (FileStatus::Added, true));
        let text = find("new.txt");
        assert_eq!((text.status, text.added, text.lines_now), (FileStatus::Added, 2, Some(2)));
        assert_eq!(lines(root, "keep.txt", 1, 3).unwrap(), vec!["a", "b", "c"]);
        assert!(image(root, "logo.png", true).unwrap().starts_with("data:image/png;base64,"));
        assert!(review.more.is_none() && review.packages.is_empty());
        fs::remove_dir_all(&dir).unwrap();
    }

    /// A repository with one commit, in a fresh folder.
    fn repo(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let root = dir.to_str().unwrap();
        for args in [
            &["init", "-q", "-b", "main"][..],
            &["config", "user.email", "test@example.com"],
            &["config", "user.name", "Test"],
        ] {
            assert!(git(root, args).is_some(), "git {args:?} failed");
        }
        fs::write(dir.join("README.md"), "hi\n").unwrap();
        assert!(git(root, &["add", "."]).is_some());
        assert!(git(root, &["commit", "-q", "-m", "first"]).is_some());
        dir
    }

    fn put(dir: &Path, path: &str, contents: impl AsRef<[u8]>) {
        let full = dir.join(path);
        fs::create_dir_all(full.parent().unwrap()).unwrap();
        fs::write(full, contents).unwrap();
    }

    #[test]
    fn a_song_changed_again_gets_a_new_stamp() {
        let dir = repo("ruddy-stamp");
        let root = dir.to_str().unwrap();
        put(&dir, "song.mp3", [0u8, 1, 2, 3]);
        assert!(git(root, &["add", "."]).is_some());
        assert!(git(root, &["commit", "-q", "-m", "song"]).is_some());
        let stamp_of = |path: &str| {
            let review = review(root, 50);
            review.files.iter().find(|f| f.path == path).and_then(|f| f.stamp.clone())
        };
        put(&dir, "song.mp3", [9u8, 9, 9, 9, 9]);
        put(&dir, "clip.mp4", [1u8, 2]);
        let first = stamp_of("song.mp3").expect("a changed song has a stamp");
        assert!(stamp_of("clip.mp4").is_some(), "a new video has a stamp");
        // Changed again: the same lines (none), another size and time.
        put(&dir, "song.mp3", [7u8; 12]);
        let second = stamp_of("song.mp3").unwrap();
        assert_ne!(first, second);
        fs::remove_file(dir.join("song.mp3")).unwrap();
        assert_eq!(stamp_of("song.mp3"), None, "a deleted file has none");
        let _ = fs::remove_dir_all(&dir);
    }

    fn owned(name: &str, version: Option<&str>) -> (String, Option<String>) {
        (name.to_string(), version.map(str::to_string))
    }

    #[test]
    fn finds_folders_of_installed_packages() {
        let dir = std::env::temp_dir().join(format!("ruddy-package-roots-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        put(&dir, "tools/env/pyvenv.cfg", "home = /usr/bin\n");
        let mut venvs = HashMap::new();
        let mut root = |path: &str| package_root(&dir, path, &mut venvs).map(str::to_string);
        assert_eq!(root(".venv/lib/python3.9/site-packages/six.py").as_deref(), Some(".venv"));
        assert_eq!(root("tools/env/bin/python").as_deref(), Some("tools/env"));
        assert_eq!(root("web/node_modules/react/node_modules/x/index.js").as_deref(), Some("web/node_modules"));
        assert_eq!(root(".tox/py39/lib/a.py").as_deref(), Some(".tox"));
        assert_eq!(root("src/main.rs"), None);
        assert_eq!(root("tools/run.py"), None);
        // Only folders count: a file named node_modules is the project's own.
        assert_eq!(root("docs/node_modules"), None);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn names_packages_and_their_versions() {
        let owners = HashMap::new();
        let of = |folder: &str, path: &str| package_of(folder, path, &owners);
        let site = ".venv/lib/python3.9/site-packages";
        assert_eq!(of(".venv", &format!("{site}/cffi-2.0.0.dist-info/RECORD")), owned("cffi", Some("2.0.0")));
        assert_eq!(of(".venv", &format!("{site}/cairosvg/css.py")), owned("cairosvg", None));
        assert_eq!(of(".venv", &format!("{site}/_cffi_backend.cpython-39-darwin.so")), owned("_cffi_backend", None));
        assert_eq!(of(".venv", ".venv/bin/cairosvg"), owned("bin", None));
        assert_eq!(of("web/node_modules", "web/node_modules/@types/node/index.d.ts"), owned("@types/node", None));
        assert_eq!(of("node_modules", "node_modules/left-pad/index.js"), owned("left-pad", None));
        assert_eq!(of("node_modules", "node_modules/.package-lock.json"), owned(".package-lock.json", None));
        assert_eq!(name_and_version("setuptools-65.5.0-py3.9"), owned("setuptools", Some("65.5.0")));
        assert_eq!(name_and_version("zope.interface-6.0"), owned("zope.interface", Some("6.0")));
        assert_eq!(name_and_version("plain"), owned("plain", None));
        assert_eq!(package_key("Zope.Interface"), package_key("zope_interface"));
        assert_eq!(join_relative(site, "../../../bin/cairosvg").as_deref(), Some(".venv/bin/cairosvg"));
        assert_eq!(join_relative("a", "../../x"), None);
    }

    #[test]
    fn folds_installed_packages_and_lists_the_rest() {
        let dir = repo("ruddy-review-packages");
        let root = dir.to_str().unwrap();
        let site = ".venv/lib/python3.9/site-packages";
        put(&dir, "collie/hunt.py", "a\nb\nc\n");
        put(&dir, "collie/hunt.gif", [b'G', b'I', b'F', 0, 1]);
        put(&dir, &format!("{site}/cairosvg/__init__.py"), "x\ny\n");
        put(
            &dir,
            &format!("{site}/cairosvg-2.8.2.dist-info/RECORD"),
            "cairosvg/__init__.py,sha256=a,4\n../../../bin/cairosvg,sha256=b,9\ncairosvg-2.8.2.dist-info/RECORD,,\n",
        );
        put(&dir, ".venv/bin/cairosvg", "#!python\n");
        put(&dir, &format!("{site}/_cffi_backend.cpython-39-darwin.so"), [0x7f, b'E', 0, 0]);
        put(
            &dir,
            &format!("{site}/cffi-2.0.0.dist-info/RECORD"),
            "_cffi_backend.cpython-39-darwin.so,sha256=c,4\ncffi-2.0.0.dist-info/RECORD,,\n",
        );
        put(&dir, "node_modules/left-pad/package.json", "{\"name\":\"left-pad\",\"version\":\"1.3.0\"}\n");
        put(&dir, "node_modules/left-pad/index.js", "module.exports = 1;\n");

        let review = review(root, NEW_FILES_AT_ONCE);
        let own: Vec<&str> = review.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(own, vec!["collie/hunt.gif", "collie/hunt.py"]);
        assert_eq!(review.more, None);
        assert_eq!(review.packages.len(), 2);

        let venv = &review.packages[0];
        assert_eq!((venv.path.as_str(), venv.files, venv.capped, venv.added), (".venv/", 5, false, Some(8)));
        let summary: Vec<(&str, Option<&str>, u32, Option<u32>)> = venv
            .packages
            .iter()
            .map(|p| (p.name.as_str(), p.version.as_deref(), p.files, p.added))
            .collect();
        // The RECORDs put the script in bin/ under cairosvg and the .so under cffi.
        assert_eq!(summary, vec![("cairosvg", Some("2.8.2"), 3, Some(6)), ("cffi", Some("2.0.0"), 2, Some(2))]);

        let node = &review.packages[1];
        assert_eq!((node.path.as_str(), node.files, node.added), ("node_modules/", 2, Some(2)));
        assert_eq!(node.packages[0].name, "left-pad");
        assert_eq!(node.packages[0].version.as_deref(), Some("1.3.0"));

        let opened = package_files(root, ".venv/", "cairosvg").unwrap();
        let paths: Vec<&str> = opened.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(
            paths,
            vec![
                ".venv/bin/cairosvg".to_string(),
                format!("{site}/cairosvg-2.8.2.dist-info/RECORD"),
                format!("{site}/cairosvg/__init__.py"),
            ]
        );
        assert_eq!(opened.more, 0);
        assert!(opened.files.iter().all(|f| f.status == FileStatus::Added));
        assert_eq!(opened.files[2].added, 2);
        assert!(package_files(root, "../elsewhere", "x").is_err());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn says_how_many_new_files_are_left_out() {
        let dir = repo("ruddy-review-limits");
        let root = dir.to_str().unwrap();
        put(&dir, "a.txt", "1\n");
        put(&dir, "b.txt", "22\n");
        for n in 1..=4 {
            put(&dir, &format!("frames/f{n}.png"), [0x89, b'P', 0]);
            put(&dir, &format!("node_modules/m{n}/index.js"), "x\n");
        }
        let limits = Limits {
            own: 2,
            new_read: 2,
            package_files: 3,
            package_read: MAX_PACKAGE_READ,
            folder_files: MAX_FOLDER_FILES,
            folder_visits: MAX_FOLDER_VISITS,
        };
        let review = review_with(root, &limits);
        let own: Vec<&str> = review.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(own, vec!["a.txt", "b.txt"]);
        // Only two bytes may be read: a.txt fits, b.txt is listed without its lines.
        assert_eq!(review.files[0].added, 1);
        assert!(review.files[1].lines.is_empty() && review.files[1].note.is_some());
        assert_eq!(
            review.more,
            Some(LeftOut {
                count: 4,
                folder: Some("frames".into())
            })
        );
        let node = &review.packages[0];
        assert_eq!((node.files, node.capped, node.added), (3, true, None));
        assert!(node.packages.is_empty());
        assert_eq!(left_out(&["a/1", "b/2"]).unwrap().folder, None);
        fs::remove_dir_all(&dir).unwrap();
    }

    /// Sets when a file last changed: `minutes` after a fixed moment.
    fn touch(dir: &Path, path: &str, minutes: u64) {
        let at = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_800_000_000 + minutes * 60);
        fs::File::options().write(true).open(dir.join(path)).unwrap().set_modified(at).unwrap();
    }

    #[test]
    fn lists_the_media_of_a_folder_without_git() {
        let dir = std::env::temp_dir().join(format!("ruddy-no-git-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        put(&dir, "shots/j01.png", [0x89, b'P', b'N', b'G', 0, 1]);
        put(&dir, "shots/j02.JPG", [0xff, 0xd8, 0]);
        put(&dir, "sound/rain.wav", b"RIFF\0\0");
        put(&dir, "cut.mp4", [0, 0, 0, 0x18]);
        let story: Vec<String> = (1..=50).map(|n| format!("line {n}")).collect();
        put(&dir, "story.md", story.join("\n"));
        put(&dir, "make.py", "print(1)\n");
        put(&dir, "notes.json", "{}\n");
        put(&dir, ".hidden.png", [0x89]);
        put(&dir, ".cache/frame.png", [0x89]);
        put(&dir, "node_modules/pkg/logo.png", [0x89]);
        put(&dir, "env/pyvenv.cfg", "home = /usr/bin\n");
        put(&dir, "env/lib/icon.png", [0x89]);
        for (path, minutes) in [("shots/j01.png", 3), ("shots/j02.JPG", 5), ("sound/rain.wav", 1), ("cut.mp4", 4), ("story.md", 2)] {
            touch(&dir, path, minutes);
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(dir.join("shots"), dir.join("linked")).unwrap();
        let root = dir.to_str().unwrap();

        let review = review(root, NEW_FILES_AT_ONCE);
        assert!(!review.is_repo);
        let listed: Vec<(&str, Option<u64>)> = review.files.iter().map(|f| (f.path.as_str(), f.modified)).collect();
        let at = |minutes: u64| Some((1_800_000_000 + minutes * 60) * 1000);
        assert_eq!(
            listed,
            vec![
                ("shots/j02.JPG", at(5)),
                ("cut.mp4", at(4)),
                ("shots/j01.png", at(3)),
                ("story.md", at(2)),
                ("sound/rain.wav", at(1)),
            ]
        );
        assert!(review.files.iter().all(|f| f.status == FileStatus::Added));
        assert!(review.files.iter().filter(|f| f.path != "story.md").all(|f| f.binary && f.lines.is_empty()));
        // Only the first lines of writing are sent, with how many it has; the rest is read when opened.
        let story = &review.files[3];
        assert_eq!((story.binary, story.lines_now, story.truncated), (false, Some(50), false));
        assert_eq!(story.lines.len(), FOLDER_HEAD_LINES);
        assert_eq!((story.lines[0].text.as_str(), story.lines[39].new), ("line 1", Some(40)));
        assert!(review.more.is_none() && review.packages.is_empty() && review.branch.is_none());

        // The files of such a folder are read as in a repository, never from before.
        assert_eq!(lines(root, "story.md", 41, 200).unwrap().len(), 10);
        assert_eq!(lines(root, "story.md", 50, 50).unwrap(), vec!["line 50"]);
        assert!(image(root, "shots/j01.png", false).unwrap().starts_with("data:image/png;base64,"));
        assert!(image(root, "shots/j01.png", true).is_err());

        // The when goes out with the file, and is left out where there is none.
        let json = serde_json::to_string(&review.files[0]).unwrap();
        assert!(json.contains(&format!("\"modified\":{}", at(5).unwrap())), "{json}");
        assert!(!serde_json::to_string(&FileDiff::default()).unwrap().contains("\"modified\":"));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn keeps_the_newest_media_of_a_large_folder_without_git() {
        let dir = std::env::temp_dir().join(format!("ruddy-no-git-cap-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        for n in 1..=5 {
            put(&dir, &format!("frames/f{n}.png"), [0x89]);
            touch(&dir, &format!("frames/f{n}.png"), n);
        }
        put(&dir, "a.png", [0x89]);
        touch(&dir, "a.png", 0);
        let limits = Limits {
            own: NEW_FILES_AT_ONCE,
            new_read: MAX_NEW_READ,
            package_files: MAX_PACKAGE_FILES,
            package_read: MAX_PACKAGE_READ,
            folder_files: 2,
            folder_visits: MAX_FOLDER_VISITS,
        };
        let review = review_with(dir.to_str().unwrap(), &limits);
        let listed: Vec<&str> = review.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(listed, vec!["frames/f5.png", "frames/f4.png"]);
        assert_eq!(
            review.more,
            Some(LeftOut {
                count: 4,
                folder: Some("frames".into())
            })
        );
        // The walk stops after so many entries, and gives what it found.
        let few = Limits { folder_visits: 1, ..limits };
        assert!(review_with(dir.to_str().unwrap(), &few).files.len() <= 1);
        fs::remove_dir_all(&dir).unwrap();
    }
}
