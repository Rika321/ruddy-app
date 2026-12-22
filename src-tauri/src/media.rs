//! A project's pictures, videos and sound files, shown as themselves.
//!
//! An agent hands a picture back shrunk for the model, and an animation as one
//! still frame; a video or a sound file it cannot hand back at all. So when a
//! reply names such a file, the window asks here which of the names are media
//! files of the project (`media_find`), and loads each through the `ruddymedia`
//! scheme: `ruddymedia://localhost/<project id>/<path in the project>`.
//!
//! A player asks for a video or a sound piece after piece, so `answer` gives
//! the part asked for, and a long video is never read into memory whole.
//!
//! Only Ruddy's own interface is answered, only for a file inside a folder the
//! user added as a project, and only if it is a picture, a video or a sound.

use crate::sys::RealPath;
use crate::AppState;
use serde::Serialize;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, UNIX_EPOCH};
use tauri::http::{header, Request, Response, StatusCode};
use tauri::{AppHandle, Manager, Runtime};

pub const SCHEME: &str = "ruddymedia";
/// The most that one answer carries of a file asked for in parts. The player asks again for the rest.
const MAX_PART: u64 = 1024 * 1024;
/// A file asked for whole is read into memory, so not beyond this.
const MAX_WHOLE: u64 = 256 * 1024 * 1024;
/// A file as it was at the last commit is read into memory whole, so not beyond this.
const MAX_COMMITTED: u64 = 64 * 1024 * 1024;
/// How many names one question may carry.
const MAX_NAMES: usize = 40;
/// How far a search for a file named without its folder goes.
const MAX_DEPTH: usize = 8;
const MAX_VISITED: usize = 40_000;
/// How long a listing of a project's media is good for. The replies of a thread ask one after another.
const LISTING_AGE: Duration = Duration::from_secs(2);
/// Folders a search does not enter: other people's files, not what the agent made.
const SKIPPED: [&str; 6] = ["node_modules", "target", "venv", "__pycache__", "site-packages", "Pods"];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Image,
    Video,
    Audio,
}

/// A media file of a project that a reply named.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Found {
    /// The name as it was asked for.
    pub name: String,
    /// Where it is in the project, with `/` between folders.
    pub path: String,
    pub kind: Kind,
    pub media_type: &'static str,
    pub bytes: u64,
    /// When it was last written, in milliseconds. A file made again gets a new address by it.
    pub modified: u64,
}

/// What kind of media a file is, by its ending. Only kinds the window can show or play.
pub(crate) fn kind_of(file: &Path) -> Option<(Kind, &'static str)> {
    let ending = file.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
    Some(match ending.as_str() {
        "png" | "apng" => (Kind::Image, "image/png"),
        "jpg" | "jpeg" => (Kind::Image, "image/jpeg"),
        "gif" => (Kind::Image, "image/gif"),
        "webp" => (Kind::Image, "image/webp"),
        "avif" => (Kind::Image, "image/avif"),
        "heic" | "heif" => (Kind::Image, "image/heic"),
        "bmp" => (Kind::Image, "image/bmp"),
        "tif" | "tiff" => (Kind::Image, "image/tiff"),
        "ico" => (Kind::Image, "image/x-icon"),
        // Drawn as a picture, an SVG runs none of its scripts.
        "svg" => (Kind::Image, "image/svg+xml"),
        "mp4" | "m4v" => (Kind::Video, "video/mp4"),
        "mov" => (Kind::Video, "video/quicktime"),
        "webm" => (Kind::Video, "video/webm"),
        "mp3" => (Kind::Audio, "audio/mpeg"),
        "wav" => (Kind::Audio, "audio/wav"),
        "m4a" => (Kind::Audio, "audio/mp4"),
        "aac" => (Kind::Audio, "audio/aac"),
        "flac" => (Kind::Audio, "audio/flac"),
        "ogg" | "oga" | "opus" => (Kind::Audio, "audio/ogg"),
        "aif" | "aiff" => (Kind::Audio, "audio/aiff"),
        "caf" => (Kind::Audio, "audio/x-caf"),
        _ => return None,
    })
}

// ---- Answering for a file, whole or in parts ----

/// The first and last byte a `Range` header asks for, of a file `len` bytes
/// long. `None` if it asks for nothing the file has. Of several ranges only
/// the first is answered, and never more than `MAX_PART` at once.
fn part(range: &str, len: u64) -> Option<(u64, u64)> {
    let asked = range.trim().strip_prefix("bytes=")?.split(',').next()?.trim();
    let (first, last) = asked.split_once('-')?;
    let (first, last) = (first.trim(), last.trim());
    if len == 0 {
        return None;
    }
    let (start, end) = if first.is_empty() {
        // The last so many bytes.
        let count: u64 = last.parse().ok().filter(|count| *count > 0)?;
        (len.saturating_sub(count), len - 1)
    } else {
        let start: u64 = first.parse().ok()?;
        let end = if last.is_empty() { len - 1 } else { last.parse::<u64>().ok()?.min(len - 1) };
        (start, end)
    };
    (start <= end && start < len).then(|| (start, end.min(start + MAX_PART - 1)))
}

fn plain(status: StatusCode) -> Response<Vec<u8>> {
    Response::builder().status(status).body(Vec::new()).unwrap_or_default()
}

/// Answers a request for a file: all of it, or the part a `Range` header asks for.
pub(crate) fn answer(file: &Path, media_type: &str, range: Option<&str>) -> Response<Vec<u8>> {
    let Ok(mut handle) = File::open(file) else {
        return plain(StatusCode::NOT_FOUND);
    };
    let Ok(len) = handle.metadata().map(|about| about.len()) else {
        return plain(StatusCode::NOT_FOUND);
    };
    let builder = Response::builder().header(header::CONTENT_TYPE, media_type).header(header::ACCEPT_RANGES, "bytes");
    let response = match range {
        None if len > MAX_WHOLE => return plain(StatusCode::PAYLOAD_TOO_LARGE),
        None => {
            let mut bytes = Vec::with_capacity(len as usize);
            if handle.read_to_end(&mut bytes).is_err() {
                return plain(StatusCode::NOT_FOUND);
            }
            builder.status(StatusCode::OK).body(bytes)
        }
        Some(range) => match part(range, len) {
            None => builder
                .status(StatusCode::RANGE_NOT_SATISFIABLE)
                .header(header::CONTENT_RANGE, format!("bytes */{len}"))
                .body(Vec::new()),
            Some((start, end)) => {
                let mut bytes = vec![0; (end - start + 1) as usize];
                if handle.seek(SeekFrom::Start(start)).is_err() || handle.read_exact(&mut bytes).is_err() {
                    return plain(StatusCode::NOT_FOUND);
                }
                builder
                    .status(StatusCode::PARTIAL_CONTENT)
                    .header(header::CONTENT_RANGE, format!("bytes {start}-{end}/{len}"))
                    .body(bytes)
            }
        },
    };
    response.unwrap_or_default()
}

/// Answers a request for bytes already read: all of them, or the part a `Range` header asks for.
fn answer_read(bytes: &[u8], media_type: &str, range: Option<&str>) -> Response<Vec<u8>> {
    let len = bytes.len() as u64;
    let builder = Response::builder().header(header::CONTENT_TYPE, media_type).header(header::ACCEPT_RANGES, "bytes");
    let response = match range.map(|range| part(range, len)) {
        None => builder.status(StatusCode::OK).body(bytes.to_vec()),
        Some(None) => builder
            .status(StatusCode::RANGE_NOT_SATISFIABLE)
            .header(header::CONTENT_RANGE, format!("bytes */{len}"))
            .body(Vec::new()),
        Some(Some((start, end))) => builder
            .status(StatusCode::PARTIAL_CONTENT)
            .header(header::CONTENT_RANGE, format!("bytes {start}-{end}/{len}"))
            .body(bytes[start as usize..=end as usize].to_vec()),
    };
    response.unwrap_or_default()
}

/// A media file of the project at `root` as it was at the last commit: the
/// Before side of a changed file in the Review panel. A player asks for it
/// piece after piece, so the last one read is kept, by the id git gives it.
fn committed(root: &Path, relative: &str) -> Option<(Arc<Vec<u8>>, &'static str)> {
    static KEPT: Mutex<Option<(String, Arc<Vec<u8>>)>> = Mutex::new(None);
    let (_, media_type) = kind_of(Path::new(relative))?;
    // A path down into the project: nothing above it, nothing standing on its own.
    if !Path::new(relative).components().all(|step| matches!(step, Component::Normal(_))) {
        return None;
    }
    let dir = root.to_str()?;
    // "./" reads the path from the project folder, like the review's paths.
    let spec = format!("HEAD:./{relative}");
    let id = crate::git::git(dir, &["rev-parse", "--verify", "-q", &spec])?.trim().to_string();
    if let Some((of, bytes)) = KEPT.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).as_ref() {
        if *of == id {
            return Some((bytes.clone(), media_type));
        }
    }
    let size: u64 = crate::git::git(dir, &["cat-file", "-s", &id])?.trim().parse().ok()?;
    if size > MAX_COMMITTED {
        return None;
    }
    let bytes = Arc::new(crate::git::git_command(dir, &["cat-file", "blob", &id])?);
    *KEPT.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some((id, bytes.clone()));
    Some((bytes, media_type))
}

/// True when the address asks for the file as it was at the last commit: `?before`.
fn asks_before(request: &Request<Vec<u8>>) -> bool {
    request.uri().query().is_some_and(|query| query.split('&').any(|pair| pair == "before" || pair.starts_with("before=")))
}

/// The `Range` header of a request, if it has one.
fn range_of(request: &Request<Vec<u8>>) -> Option<&str> {
    request.headers().get(header::RANGE).and_then(|range| range.to_str().ok())
}

// ---- Which file a name stands for ----

/// A media file inside `root`, which must already be in its canonical form, by
/// its path there. Anything that resolves outside the folder is refused.
fn inside(root: &Path, relative: &str) -> Option<(PathBuf, Kind, &'static str)> {
    if relative.is_empty() || relative.contains('\0') {
        return None;
    }
    let file = root.join(relative).real_path().ok()?;
    if !file.starts_with(root) || !file.is_file() {
        return None;
    }
    let (kind, media_type) = kind_of(&file)?;
    Some((file, kind, media_type))
}

fn describe(root: &Path, name: &str, file: &Path, kind: Kind, media_type: &'static str) -> Option<Found> {
    let about = fs::metadata(file).ok()?;
    let path = file.strip_prefix(root).ok()?.to_str()?.replace('\\', "/");
    Some(Found {
        name: name.to_string(),
        path,
        kind,
        media_type,
        bytes: about.len(),
        modified: modified(&about),
    })
}

pub(crate) fn modified(about: &fs::Metadata) -> u64 {
    about
        .modified()
        .ok()
        .and_then(|at| at.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |since| since.as_millis() as u64)
}

type Listing = Vec<(String, u64)>;

/// The listing of a project, made again only if the last one is of another project or old.
fn recent_listing(root: &Path) -> Arc<Listing> {
    static KEPT: Mutex<Option<(PathBuf, Instant, Arc<Listing>)>> = Mutex::new(None);
    let mut kept = KEPT.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some((of, at, list)) = kept.as_ref() {
        if of == root && at.elapsed() < LISTING_AGE {
            return list.clone();
        }
    }
    let list = Arc::new(listing(root));
    *kept = Some((root.to_path_buf(), Instant::now(), list.clone()));
    list
}

/// The project's media files, each with when it was written: what a name
/// without its folder is looked up in. Hidden folders and the folders of
/// installed packages are left out, and the walk stops at a fixed size.
fn listing(root: &Path) -> Listing {
    let mut found = Vec::new();
    let mut visited = 0;
    let mut folders = vec![(root.to_path_buf(), 0)];
    while let Some((folder, depth)) = folders.pop() {
        let Ok(entries) = fs::read_dir(&folder) else { continue };
        for entry in entries.flatten() {
            visited += 1;
            if visited > MAX_VISITED {
                return found;
            }
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            let Ok(file_type) = entry.file_type() else { continue };
            if file_type.is_dir() {
                if depth < MAX_DEPTH && !name.starts_with('.') && !SKIPPED.contains(&name) {
                    folders.push((entry.path(), depth + 1));
                }
            } else if file_type.is_file() && kind_of(Path::new(name)).is_some() {
                let path = entry.path();
                let Some(relative) = path.strip_prefix(root).ok().and_then(|p| p.to_str()) else { continue };
                let written = entry.metadata().map_or(0, |about| modified(&about));
                found.push((relative.replace('\\', "/"), written));
            }
        }
    }
    found
}

/// Which of the names are media files of the project at `root`. A name is a
/// path in the project, a whole path that lies in it, or just the end of one
/// (`clip.mp4` for `out/clip.mp4`); of several files that end so, the one
/// written last is meant.
pub fn find(root: &Path, names: &[String]) -> Vec<Found> {
    find_in(root, names, |root| Arc::new(listing(root)))
}

/// As `find`, with the project's listing from `list` if a name has to be searched for.
fn find_in(root: &Path, names: &[String], list: impl Fn(&Path) -> Arc<Listing>) -> Vec<Found> {
    let Ok(root) = root.real_path() else {
        return Vec::new();
    };
    let home = crate::sys::home_text().unwrap_or_default();
    let mut listed: Option<Arc<Listing>> = None;
    let mut found = Vec::new();
    for name in names.iter().take(MAX_NAMES) {
        let asked = name.trim();
        let asked = asked.strip_prefix("file://").unwrap_or(asked);
        if kind_of(Path::new(asked)).is_none() {
            continue;
        }
        let whole = match asked.strip_prefix("~/") {
            Some(rest) if !home.is_empty() => format!("{home}/{rest}"),
            _ => asked.to_string(),
        };
        // `inside` takes a whole path as it is: joining one to the root gives the path itself.
        let direct = inside(&root, whole.strip_prefix("./").unwrap_or(&whole));
        let hit = direct.or_else(|| {
            if Path::new(&whole).is_absolute() {
                return None;
            }
            let tail = whole.trim_start_matches("./").trim_start_matches('/');
            let ending = format!("/{tail}");
            listed
                .get_or_insert_with(|| list(&root))
                .iter()
                .filter(|(path, _)| path == tail || path.ends_with(&ending))
                .max_by_key(|(_, written)| *written)
                .and_then(|(path, _)| inside(&root, path))
        });
        if let Some((file, kind, media_type)) = hit {
            found.extend(describe(&root, name, &file, kind, media_type));
        }
    }
    found
}

// ---- What the window can ask for ----

fn root_of(state: &AppState, project_id: &str) -> Option<PathBuf> {
    let store = state.store.lock().unwrap();
    store.data.projects.iter().find(|project| project.id == project_id).map(|project| PathBuf::from(&project.path))
}

/// Which of the names in a reply are media files of the project.
#[tauri::command(async)]
pub fn media_find(state: tauri::State<AppState>, project_id: String, names: Vec<String>) -> Vec<Found> {
    match root_of(&state, &project_id) {
        Some(root) => find_in(&root, &names, recent_listing),
        None => Vec::new(),
    }
}

/// Answers a `ruddymedia` request: `/<project id>/<path in the project>`,
/// where `root_of` gives the folder of a project Ruddy knows. With `?before`,
/// the file as it was at the last commit.
fn serve(root_of: impl Fn(&str) -> Option<PathBuf>, request: &Request<Vec<u8>>) -> Response<Vec<u8>> {
    let asked = crate::pane::percent_decode(request.uri().path().trim_start_matches('/')).and_then(|path| {
        let (project, relative) = path.split_once('/')?;
        let root = root_of(project)?.real_path().ok()?;
        // A path in the project, never one that stands on its own.
        (!Path::new(relative).is_absolute()).then(|| (root, relative.to_string()))
    });
    let Some((root, relative)) = asked else {
        return plain(StatusCode::NOT_FOUND);
    };
    let mut response = if asks_before(request) {
        let Some((bytes, media_type)) = committed(&root, &relative) else {
            return plain(StatusCode::NOT_FOUND);
        };
        answer_read(&bytes, media_type, range_of(request))
    } else {
        let Some((file, _, media_type)) = inside(&root, &relative) else {
            return plain(StatusCode::NOT_FOUND);
        };
        answer(&file, media_type, range_of(request))
    };
    let headers = response.headers_mut();
    // The agent may make the file again; its address changes with it, but nothing is kept.
    headers.insert(header::CACHE_CONTROL, header::HeaderValue::from_static("no-store"));
    headers.insert(header::X_CONTENT_TYPE_OPTIONS, header::HeaderValue::from_static("nosniff"));
    // The window reads a picture again to copy it.
    headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, header::HeaderValue::from_static("*"));
    response
}

/// Answers the window's request for a project's media file. `webview` is the
/// view that asked: the pages in the Page tab get nothing.
pub fn respond<R: Runtime>(app: &AppHandle<R>, webview: &str, request: &Request<Vec<u8>>) -> Response<Vec<u8>> {
    if webview != "main" {
        return plain(StatusCode::FORBIDDEN);
    }
    match app.try_state::<AppState>() {
        Some(state) => serve(|project| root_of(&state, project), request),
        None => plain(StatusCode::NOT_FOUND),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project() -> (PathBuf, PathBuf) {
        let base = std::env::temp_dir().join(format!("ruddy-media-{}", uuid::Uuid::new_v4()));
        let root = base.join("work");
        fs::create_dir_all(root.join("out/old")).unwrap();
        fs::create_dir_all(root.join("node_modules/pkg")).unwrap();
        fs::create_dir_all(root.join(".cache")).unwrap();
        fs::write(root.join("poster.png"), b"\x89PNG....").unwrap();
        fs::write(root.join("out/dive.gif"), b"GIF89a-new").unwrap();
        fs::write(root.join("out/my clip.mp4"), (0..=255u8).cycle().take(3000).collect::<Vec<u8>>()).unwrap();
        fs::write(root.join("out/voice.wav"), b"RIFF").unwrap();
        fs::write(root.join("out/notes.md"), b"# no").unwrap();
        fs::write(root.join("node_modules/pkg/dive.gif"), b"GIF89a-theirs").unwrap();
        fs::write(root.join(".cache/dive.gif"), b"GIF89a-hidden").unwrap();
        fs::write(base.join("secret.png"), b"\x89PNG-outside").unwrap();
        (base, root)
    }

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|name| name.to_string()).collect()
    }

    #[test]
    fn a_part_is_what_the_header_asks_for_and_no_more_than_one_piece() {
        assert_eq!(part("bytes=0-1", 3000), Some((0, 1)));
        assert_eq!(part("bytes=100-", 3000), Some((100, 2999)));
        assert_eq!(part("bytes=-500", 3000), Some((2500, 2999)));
        assert_eq!(part("bytes=2990-9999", 3000), Some((2990, 2999)));
        assert_eq!(part("bytes=0-99, 200-299", 3000), Some((0, 99)));
        assert_eq!(part("bytes=0-", 5 * MAX_PART), Some((0, MAX_PART - 1)));
        assert_eq!(part("bytes=7-99999999", 5 * MAX_PART), Some((7, MAX_PART + 6)));
        for bad in ["bytes=3000-", "bytes=9-3", "bytes=-0", "bytes=a-b", "lines=1-2", "bytes=5"] {
            assert_eq!(part(bad, 3000), None, "{bad}");
        }
        assert_eq!(part("bytes=0-", 0), None);
    }

    #[test]
    fn a_file_is_answered_whole_or_in_the_part_asked_for() {
        let (base, root) = project();
        let clip = root.join("out/my clip.mp4");

        let whole = answer(&clip, "video/mp4", None);
        assert_eq!(whole.status(), StatusCode::OK);
        assert_eq!(whole.headers()[header::ACCEPT_RANGES], "bytes");
        assert_eq!(whole.body().len(), 3000);

        let some = answer(&clip, "video/mp4", Some("bytes=256-259"));
        assert_eq!(some.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(some.headers()[header::CONTENT_RANGE], "bytes 256-259/3000");
        assert_eq!(some.headers()[header::CONTENT_TYPE], "video/mp4");
        assert_eq!(some.body(), &[0, 1, 2, 3]);

        let end = answer(&clip, "video/mp4", Some("bytes=2998-"));
        assert_eq!(end.headers()[header::CONTENT_RANGE], "bytes 2998-2999/3000");
        assert_eq!(end.body().len(), 2);

        let beyond = answer(&clip, "video/mp4", Some("bytes=3000-"));
        assert_eq!(beyond.status(), StatusCode::RANGE_NOT_SATISFIABLE);
        assert_eq!(beyond.headers()[header::CONTENT_RANGE], "bytes */3000");

        assert_eq!(answer(&root.join("gone.mp4"), "video/mp4", None).status(), StatusCode::NOT_FOUND);
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn names_are_found_by_path_by_whole_path_and_by_their_end() {
        let (base, root) = project();
        let whole = root.real_path().unwrap().join("out/voice.wav");
        let asked = names(&[
            "poster.png",
            "./out/dive.gif",
            "my clip.mp4",
            whole.to_str().unwrap(),
            "out/notes.md",
            "missing.png",
            "../secret.png",
            base.join("secret.png").to_str().unwrap(),
        ]);
        let found = find(&root, &asked);
        let got: Vec<(&str, &str, Kind)> = found.iter().map(|f| (f.name.as_str(), f.path.as_str(), f.kind)).collect();
        assert_eq!(
            got,
            [
                ("poster.png", "poster.png", Kind::Image),
                ("./out/dive.gif", "out/dive.gif", Kind::Image),
                ("my clip.mp4", "out/my clip.mp4", Kind::Video),
                (whole.to_str().unwrap(), "out/voice.wav", Kind::Audio),
            ]
        );
        assert_eq!((found[2].bytes, found[2].media_type), (3000, "video/mp4"));
        assert!(found[2].modified > 0);
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn a_bare_name_means_the_agents_own_newest_file() {
        let (base, root) = project();
        // Installed packages and hidden folders are not searched.
        assert_eq!(find(&root, &names(&["dive.gif"]))[0].path, "out/dive.gif");
        // Of two that end the same, the one written last.
        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::write(root.join("out/old/dive.gif"), b"GIF89a-newer").unwrap();
        assert_eq!(find(&root, &names(&["dive.gif"]))[0].path, "out/old/dive.gif");
        assert_eq!(find(&root, &names(&["old/dive.gif"]))[0].path, "out/old/dive.gif");
        // A path that is there as written wins over a search.
        assert_eq!(find(&root, &names(&["out/dive.gif"]))[0].path, "out/dive.gif");
        // The end of a name is not the end of a path.
        assert!(find(&root, &names(&["ive.gif"])).is_empty());
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn a_request_is_answered_only_for_media_inside_a_known_project() {
        let (base, root) = project();
        let known = |id: &str| (id == "p1").then(|| root.clone());
        let ask = |path: &str, range: Option<&str>| {
            let mut request = Request::builder().uri(format!("{SCHEME}://localhost/{path}"));
            if let Some(range) = range {
                request = request.header(header::RANGE, range);
            }
            serve(known, &request.body(Vec::new()).unwrap())
        };

        // As the window writes an address: the whole path as one encoded part.
        let clip = ask("p1%2Fout%2Fmy%20clip.mp4?v=17", Some("bytes=0-9"));
        assert_eq!(clip.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(clip.headers()[header::CONTENT_RANGE], "bytes 0-9/3000");
        assert_eq!(clip.headers()[header::CACHE_CONTROL], "no-store");
        let gif = ask("p1/out/dive.gif", None);
        assert_eq!((gif.status(), gif.body().as_slice()), (StatusCode::OK, &b"GIF89a-new"[..]));
        assert_eq!(gif.headers()[header::CONTENT_TYPE], "image/gif");

        let outside = base.join("secret.png");
        for refused in [
            "p1/out/notes.md".to_string(),
            "p1/..%2Fsecret.png".to_string(),
            format!("p1/{}", outside.to_str().unwrap()),
            "p2/poster.png".to_string(),
            "p1/missing.png".to_string(),
            "p1".to_string(),
            "p1/".to_string(),
        ] {
            assert_eq!(ask(&refused, None).status(), StatusCode::NOT_FOUND, "{refused}");
        }
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn before_is_the_file_as_it_was_at_the_last_commit() {
        let (base, root) = project();
        let dir = root.to_str().unwrap();
        for args in [
            &["init", "-q", "-b", "main"][..],
            &["config", "user.email", "test@example.com"],
            &["config", "user.name", "Test"],
            &["add", "."],
            &["commit", "-q", "-m", "first"],
        ] {
            assert!(crate::git::git(dir, args).is_some(), "git {args:?} failed");
        }
        fs::write(root.join("out/voice.wav"), b"RIFF-now").unwrap();
        fs::remove_file(root.join("poster.png")).unwrap();
        fs::write(root.join("out/new.mp3"), b"ID3-new").unwrap();
        let known = |id: &str| (id == "p1").then(|| root.clone());
        let ask = |path: &str, range: Option<&str>| {
            let mut request = Request::builder().uri(format!("{SCHEME}://localhost/{path}"));
            if let Some(range) = range {
                request = request.header(header::RANGE, range);
            }
            serve(known, &request.body(Vec::new()).unwrap())
        };

        let then = ask("p1%2Fout%2Fvoice.wav?v=3&before", None);
        assert_eq!((then.status(), then.body().as_slice()), (StatusCode::OK, &b"RIFF"[..]));
        assert_eq!(then.headers()[header::CONTENT_TYPE], "audio/wav");
        let now = ask("p1%2Fout%2Fvoice.wav?v=3", None);
        assert_eq!(now.body().as_slice(), b"RIFF-now");
        // Asked again in parts, as a player does: the kept copy answers.
        let piece = ask("p1/out/voice.wav?before", Some("bytes=1-2"));
        assert_eq!((piece.status(), piece.body().as_slice()), (StatusCode::PARTIAL_CONTENT, &b"IF"[..]));
        assert_eq!(piece.headers()[header::CONTENT_RANGE], "bytes 1-2/4");
        assert_eq!(ask("p1/out/voice.wav?before", Some("bytes=9-")).status(), StatusCode::RANGE_NOT_SATISFIABLE);
        // A deleted file still has its Before.
        let gone = ask("p1/poster.png?before", None);
        assert_eq!((gone.status(), gone.body().as_slice()), (StatusCode::OK, &b"\x89PNG...."[..]));

        for refused in [
            // Not in the last commit.
            "p1/out/new.mp3?before",
            // Not media.
            "p1/out/notes.md?before",
            // Above the project, or standing on its own.
            "p1/out/..%2F..%2Fsecret.png?before",
            "p1/.%2Fpos%2F..%2Fposter.png?before",
            "p2/poster.png?before",
        ] {
            assert_eq!(ask(refused, None).status(), StatusCode::NOT_FOUND, "{refused}");
        }
        let _ = fs::remove_dir_all(base);
    }
}
