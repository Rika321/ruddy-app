//! Files the Page tab draws in Ruddy's own interface: Markdown and code, pictures, players, PDFs.
//!
//! `preview_file` says what a file is and gives a text's words. A picture, a video, a sound or a
//! PDF is loaded through the `ruddyfile` scheme, `ruddyfile://localhost/<the whole path>`, piece
//! after piece where a player asks for pieces. `preview_path` gives the path to open in an app.
//!
//! None of these reads any file it is asked for. A path is followed to the file it stands for, and
//! that file has to be inside a folder the user added as a project, one a reply was found to link
//! to (`links.rs`), or one an agent delivered (`sent_files.rs`). What a message carried is asked
//! for by the message and its place in it, never by a path. Only Ruddy's own interface is answered.

use crate::model::{Attachment, AttachmentKind, Item};
use crate::sys::RealPath;
use crate::{links, media, pictures, AppState};
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use tauri::http::{header, Request, Response, StatusCode};
use tauri::{AppHandle, Manager, Runtime};

pub const SCHEME: &str = "ruddyfile";
/// A text longer than this opens in its app instead: the window draws every line of it.
const MAX_TEXT: u64 = 1024 * 1024;
/// A PDF is handed to the window whole.
const MAX_PDF: u64 = 100 * 1024 * 1024;

/// What the window asks to see.
#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Source {
    Path { path: String },
    /// Something a sent message carried, by its place in the message.
    Attachment { message_id: String, index: usize },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Image,
    Video,
    Audio,
    Pdf,
    Text,
    /// Nothing the window can draw; `refused` says why.
    None,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Refused {
    TooBig,
    Binary,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    /// The whole path, links followed.
    pub path: String,
    pub name: String,
    pub kind: Kind,
    pub media_type: Option<&'static str>,
    pub bytes: u64,
    /// When it was last written, in milliseconds.
    pub modified: u64,
    /// A text's words.
    pub text: Option<String>,
    pub refused: Option<Refused>,
}

// ---- Which files may be shown ----

fn name_of(path: &Path) -> String {
    path.file_name().map_or_else(|| "That file".into(), |name| name.to_string_lossy().into_owned())
}

/// The file a whole path stands for, links followed. A path that climbs (`..`), one that is not
/// whole, a folder and anything that is not a plain file are refused.
fn real_file(path: &str) -> Result<PathBuf, String> {
    let asked = Path::new(path);
    if path.contains('\0') || !asked.is_absolute() || asked.components().any(|step| step == Component::ParentDir) {
        return Err("That is not a path Ruddy can show.".into());
    }
    let file = asked.real_path().map_err(|_| format!("{} is no longer there.", name_of(asked)))?;
    // Asked before it is opened: opening a pipe would wait for someone to write to it.
    if !fs::metadata(&file).is_ok_and(|about| about.is_file()) {
        return Err(format!("{} is not a file.", name_of(asked)));
    }
    Ok(file)
}

/// Whether a file, links already followed, may be shown: it is in a project, a reply links to it,
/// or an agent delivered it. `sent` gives the delivered paths, asked for only if needed.
fn permitted(file: &Path, roots: &[PathBuf], sent: impl FnOnce() -> Vec<String>) -> bool {
    roots.iter().any(|root| root.real_path().is_ok_and(|root| file.starts_with(root)))
        || links::is_known(file)
        || sent().iter().any(|path| Path::new(path).real_path().is_ok_and(|path| path == file))
}

fn allowed(state: &AppState, path: &str) -> Result<PathBuf, String> {
    let file = real_file(path)?;
    let roots: Vec<PathBuf> = {
        let store = state.store.lock().unwrap();
        store.data.projects.iter().map(|project| PathBuf::from(&project.path)).collect()
    };
    let sent = || {
        let store = state.store.lock().unwrap();
        let items = store.data.threads.iter().flat_map(|thread| &thread.items);
        items
            .filter_map(|item| match item {
                Item::Tool { sent_files: Some(paths), .. } => Some(paths),
                _ => None,
            })
            .flatten()
            .cloned()
            .collect()
    };
    if !permitted(&file, &roots, sent) {
        return Err(format!("{} is outside your projects, and nothing in a thread points at it.", name_of(&file)));
    }
    Ok(file)
}

/// What a sent message carried in one place.
fn carried(state: &AppState, message_id: &str, index: usize) -> Result<Attachment, String> {
    let found = crate::attachments_of(state, message_id)?.into_iter().nth(index);
    found.ok_or_else(|| "What this message carried is no longer kept.".into())
}

// ---- What a file is ----

/// A text file's words, or why the window does not draw them.
fn words(file: &Path, len: u64) -> Result<Result<String, Refused>, String> {
    if len > MAX_TEXT {
        return Ok(Err(Refused::TooBig));
    }
    let mut bytes = Vec::with_capacity(len as usize);
    // Never more than the limit, though the file may be growing.
    File::open(file)
        .and_then(|open| open.take(MAX_TEXT + 1).read_to_end(&mut bytes))
        .map_err(|_| format!("{} could not be read.", name_of(file)))?;
    if bytes.len() as u64 > MAX_TEXT {
        return Ok(Err(Refused::TooBig));
    }
    if bytes.contains(&0) {
        return Ok(Err(Refused::Binary));
    }
    let text = String::from_utf8(bytes).unwrap_or_else(|err| String::from_utf8_lossy(err.as_bytes()).into_owned());
    // A log cut in the middle of a letter is still text; bytes that are mostly not letters are not.
    if text.matches('\u{fffd}').count() * 50 > text.chars().count() {
        return Ok(Err(Refused::Binary));
    }
    Ok(Ok(text.strip_prefix('\u{feff}').map(str::to_string).unwrap_or(text)))
}

/// What the window plays or draws from the file itself, by its ending: media, and PDFs.
fn loaded_kind(file: &Path) -> Option<(Kind, &'static str)> {
    if file.extension().is_some_and(|ending| ending.eq_ignore_ascii_case("pdf")) {
        return Some((Kind::Pdf, "application/pdf"));
    }
    media::kind_of(file).map(|(kind, media_type)| {
        let kind = match kind {
            media::Kind::Image => Kind::Image,
            media::Kind::Video => Kind::Video,
            media::Kind::Audio => Kind::Audio,
        };
        (kind, media_type)
    })
}

/// Whether the file starts as a PDF does. The mark may come after a little else.
fn is_pdf(file: &Path) -> bool {
    let mut head = Vec::with_capacity(1024);
    File::open(file).and_then(|open| open.take(1024).read_to_end(&mut head)).is_ok() && head.windows(5).any(|part| part == b"%PDF-")
}

/// What a file is, for a file that may be shown.
fn look(file: &Path) -> Result<Preview, String> {
    let about = fs::metadata(file).map_err(|_| format!("{} is no longer there.", name_of(file)))?;
    let mut preview = Preview {
        path: file.to_string_lossy().into_owned(),
        name: name_of(file),
        kind: Kind::None,
        media_type: None,
        bytes: about.len(),
        modified: media::modified(&about),
        text: None,
        refused: None,
    };
    match loaded_kind(file) {
        Some((Kind::Pdf, _)) if about.len() > MAX_PDF => preview.refused = Some(Refused::TooBig),
        Some((Kind::Pdf, _)) if !is_pdf(file) => preview.refused = Some(Refused::Binary),
        Some((kind, media_type)) => {
            preview.kind = kind;
            preview.media_type = Some(media_type);
        }
        None => match words(file, about.len())? {
            Ok(text) => {
                preview.kind = Kind::Text;
                preview.text = Some(text);
            }
            Err(why) => preview.refused = Some(why),
        },
    }
    Ok(preview)
}

// ---- A file for what a message carried inline ----

/// What a message carried inline has no file of its own, so it is put in one, to open in an app.
/// One made before is left as it is: an app may have it open.
fn copy_out(dir: &Path, message_id: &str, index: usize, carried: &Attachment) -> Result<PathBuf, String> {
    let bytes = match carried.kind {
        AttachmentKind::Image | AttachmentKind::Pdf => pictures::decode(&carried.data).ok_or("It could not be read back.")?,
        AttachmentKind::Text => carried.data.clone().into_bytes(),
        AttachmentKind::File => return Err("It is a file already.".into()),
    };
    let mut name = Path::new(&carried.name).file_name().map_or_else(|| "Attachment".into(), |name| name.to_string_lossy().into_owned());
    if Path::new(&name).extension().is_none() {
        name.push_str(match carried.media_type.as_str() {
            "image/png" => ".png",
            "image/jpeg" => ".jpg",
            "image/gif" => ".gif",
            "image/webp" => ".webp",
            "application/pdf" => ".pdf",
            _ => ".txt",
        });
    }
    let message: String = message_id.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
    let folder = dir.join(format!("{message}-{index}"));
    let path = folder.join(name);
    let write = || {
        fs::create_dir_all(&folder)?;
        if !path.exists() {
            fs::write(&path, &bytes)?;
        }
        path.real_path()
    };
    write().map_err(|err| format!("Could not make a file of it to open: {err}"))
}

// ---- What the window can ask for ----

/// What a file is, and a text's words.
#[tauri::command(async)]
pub fn preview_file(state: tauri::State<AppState>, source: Source) -> Result<Preview, String> {
    let file = match source {
        Source::Path { path } => allowed(&state, &path)?,
        Source::Attachment { message_id, index } => {
            let carried = carried(&state, &message_id, index)?;
            if carried.kind != AttachmentKind::File {
                return Err("It was sent inside the message, not as a file.".into());
            }
            real_file(&carried.data)?
        }
    };
    let preview = look(&file)?;
    // From here the scheme may load it, and links.rs open it or show it in Finder.
    links::remember(&file);
    Ok(preview)
}

/// The path to open in an app (`link_open`) or show in Finder (`link_reveal`). Whether an app may
/// open it stays for links.rs to say.
#[tauri::command(async)]
pub fn preview_path(state: tauri::State<AppState>, source: Source) -> Result<String, String> {
    let file = match source {
        Source::Path { path } => allowed(&state, &path)?,
        Source::Attachment { message_id, index } => {
            let carried = carried(&state, &message_id, index)?;
            match carried.kind {
                AttachmentKind::File => real_file(&carried.data)?,
                _ => copy_out(&std::env::temp_dir().join("ruddy-preview"), &message_id, index, &carried)?,
            }
        }
    };
    links::remember(&file);
    Ok(file.to_string_lossy().into_owned())
}

fn plain(status: StatusCode) -> Response<Vec<u8>> {
    Response::builder().status(status).body(Vec::new()).unwrap_or_default()
}

/// Answers a `ruddyfile` request from the view called `view`, for a file `allowed` lets through.
/// Media and PDFs only: never a page, which could run scripts in Ruddy's own window.
fn serve(view: &str, allowed: impl Fn(&str) -> Result<PathBuf, String>, request: &Request<Vec<u8>>) -> Response<Vec<u8>> {
    if view != "main" {
        return plain(StatusCode::FORBIDDEN);
    }
    let path = request.uri().path();
    let asked = crate::pane::percent_decode(path.strip_prefix('/').unwrap_or(path));
    let Some(file) = asked.and_then(|path| allowed(&path).ok()) else {
        return plain(StatusCode::NOT_FOUND);
    };
    let Some((kind, media_type)) = loaded_kind(&file) else {
        return plain(StatusCode::NOT_FOUND);
    };
    let range = request.headers().get(header::RANGE).and_then(|range| range.to_str().ok());
    let mut response = if kind == Kind::Pdf {
        if fs::metadata(&file).map_or(0, |about| about.len()) > MAX_PDF {
            return plain(StatusCode::PAYLOAD_TOO_LARGE);
        }
        // Whole, whatever part was asked for: WebKit's PDF view takes that for an answer, and
        // could not go on from a part cut shorter than the one it wanted.
        media::answer(&file, media_type, None)
    } else {
        media::answer(&file, media_type, range)
    };
    let headers = response.headers_mut();
    if kind == Kind::Pdf {
        headers.remove(header::ACCEPT_RANGES);
    }
    headers.insert(header::CACHE_CONTROL, header::HeaderValue::from_static("no-store"));
    headers.insert(header::X_CONTENT_TYPE_OPTIONS, header::HeaderValue::from_static("nosniff"));
    // The window reads a picture again to copy it.
    headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, header::HeaderValue::from_static("*"));
    response
}

/// Answers the window's request for a file. `webview` is the view that asked: the pages in the
/// Page tab get nothing.
pub fn respond<R: Runtime>(app: &AppHandle<R>, webview: &str, request: &Request<Vec<u8>>) -> Response<Vec<u8>> {
    match app.try_state::<AppState>() {
        Some(state) => serve(webview, |path| allowed(&state, path), request),
        None => plain(StatusCode::NOT_FOUND),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A project beside files that are not in it.
    fn place(name: &str) -> (PathBuf, PathBuf) {
        let base = std::env::temp_dir().join(format!("ruddy-preview-{name}-{}", uuid::Uuid::new_v4()));
        let root = base.join("work");
        fs::create_dir_all(root.join("out")).unwrap();
        fs::write(root.join("notes.md"), "# Notes").unwrap();
        fs::write(root.join("page.html"), "<script>1</script>").unwrap();
        fs::write(root.join("out/my clip.mp4"), [7u8; 3000]).unwrap();
        fs::write(root.join("out/two.pdf"), b"%PDF-1.4 two pages").unwrap();
        fs::write(base.join("secret.txt"), "secret").unwrap();
        let base = base.real_path().unwrap();
        (base.clone(), base.join("work"))
    }

    fn text(path: &Path) -> String {
        path.to_str().unwrap().to_string()
    }

    fn may(path: &str, roots: &[PathBuf], sent: &[String]) -> bool {
        real_file(path).is_ok_and(|file| permitted(&file, roots, || sent.to_vec()))
    }

    #[test]
    fn a_file_is_shown_only_from_a_project_a_link_or_a_delivery() {
        let (base, root) = place("allowed");
        let roots = [root.clone()];
        let secret = text(&base.join("secret.txt"));
        assert!(may(&text(&root.join("notes.md")), &roots, &[]));
        assert!(!may(&text(&root.join("notes.md")), &[], &[]), "no project, no file");
        assert!(!may(&secret, &roots, &[]));
        // A project's name is not the start of another folder's.
        fs::create_dir_all(base.join("workshop")).unwrap();
        fs::write(base.join("workshop/x.md"), "x").unwrap();
        assert!(!may(&text(&base.join("workshop/x.md")), &roots, &[]));
        // Delivered by an agent, then found in a link.
        assert!(may(&secret, &roots, &[secret.clone()]));
        assert!(!may(&secret, &roots, &[text(&base.join("other.txt"))]));
        links::remember(Path::new(&secret));
        assert!(may(&secret, &[], &[]));
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn paths_that_climb_folders_and_odd_paths_are_refused_everywhere() {
        let (base, root) = place("odd");
        let roots = [root.clone()];
        for refused in [
            // Even when it comes back into the project.
            text(&root) + "/../secret.txt",
            text(&root) + "/out/../notes.md",
            text(&root) + "/notes.md\0.png",
            text(&root.join("out")),
            text(&root),
            "notes.md".into(),
            "./notes.md".into(),
            "~/notes.md".into(),
            "file:///etc/hosts".into(),
            String::new(),
            text(&root.join("missing.md")),
        ] {
            assert!(real_file(&refused).is_err(), "{refused:?}");
            assert!(!may(&refused, &roots, &[refused.clone()]), "{refused:?}");
        }
        let _ = fs::remove_dir_all(base);
    }

    #[cfg(unix)]
    #[test]
    fn a_symbolic_link_out_of_the_project_does_not_escape() {
        use std::os::unix::fs::symlink;
        let (base, root) = place("symlink");
        let roots = [root.clone()];
        symlink(base.join("secret.txt"), root.join("notes.txt")).unwrap();
        symlink(&base, root.join("up")).unwrap();
        symlink(root.join("notes.md"), root.join("latest.md")).unwrap();
        assert!(!may(&text(&root.join("notes.txt")), &roots, &[]));
        assert!(!may(&text(&root.join("up/secret.txt")), &roots, &[]));
        assert!(may(&text(&root.join("latest.md")), &roots, &[]), "one that stays inside is fine");
        // A pipe is no file: reading one would wait forever.
        let pipe = root.join("pipe");
        assert!(std::process::Command::new("mkfifo").arg(&pipe).status().unwrap().success());
        assert!(real_file(&text(&pipe)).is_err());
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn the_scheme_gives_media_and_pdfs_to_the_main_view_and_nothing_else() {
        let (base, root) = place("scheme");
        fs::write(base.join("outside.png"), b"\x89PNG").unwrap();
        let roots = [root.clone()];
        let ask = |view: &str, path: &str, range: Option<&str>| {
            let encoded: String = path.bytes().map(|b| if b.is_ascii_alphanumeric() || b == b'.' { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
            let mut request = Request::builder().uri(format!("{SCHEME}://localhost/{encoded}?v=1"));
            if let Some(range) = range {
                request = request.header(header::RANGE, range);
            }
            let allowed = |path: &str| real_file(path).and_then(|file| if permitted(&file, &roots, Vec::new) { Ok(file) } else { Err("no".into()) });
            serve(view, allowed, &request.body(Vec::new()).unwrap())
        };
        let clip = text(&root.join("out/my clip.mp4"));
        let piece = ask("main", &clip, Some("bytes=0-9"));
        assert_eq!((piece.status(), piece.body().len()), (StatusCode::PARTIAL_CONTENT, 10));
        assert_eq!(piece.headers()[header::CONTENT_RANGE], "bytes 0-9/3000");
        assert_eq!(piece.headers()[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
        // A PDF comes whole, and says so.
        let pdf = ask("main", &text(&root.join("out/two.pdf")), Some("bytes=0-3"));
        assert_eq!((pdf.status(), pdf.body().as_slice()), (StatusCode::OK, &b"%PDF-1.4 two pages"[..]));
        assert_eq!(pdf.headers()[header::CONTENT_TYPE], "application/pdf");
        assert!(!pdf.headers().contains_key(header::ACCEPT_RANGES));
        // The pages in the Page tab, and their pop-ups, get nothing.
        for view in ["page-local", "page-artifact", "page-popup-0", ""] {
            assert_eq!(ask(view, &clip, None).status(), StatusCode::FORBIDDEN, "{view}");
        }
        for refused in [
            // Text goes by the command; a page would run in Ruddy's own origin.
            text(&root.join("notes.md")),
            text(&root.join("page.html")),
            text(&base.join("outside.png")),
            text(&root) + "/../outside.png",
            text(&root.join("out")),
            "out/two.pdf".into(),
        ] {
            assert_eq!(ask("main", &refused, None).status(), StatusCode::NOT_FOUND, "{refused}");
        }
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn a_file_is_told_by_what_it_is() {
        let (base, root) = place("look");
        let notes = look(&root.join("notes.md")).unwrap();
        assert_eq!((notes.kind, notes.text.as_deref(), notes.name.as_str()), (Kind::Text, Some("# Notes"), "notes.md"));
        let clip = look(&root.join("out/my clip.mp4")).unwrap();
        assert_eq!((clip.kind, clip.media_type, clip.bytes, clip.text), (Kind::Video, Some("video/mp4"), 3000, None));
        assert_eq!(look(&root.join("out/two.pdf")).unwrap().kind, Kind::Pdf);

        let told = |name: &str, bytes: &[u8]| {
            fs::write(root.join(name), bytes).unwrap();
            let preview = look(&root.join(name)).unwrap();
            (preview.kind, preview.refused, preview.text)
        };
        assert_eq!(told("fake.PDF", b"<html>"), (Kind::None, Some(Refused::Binary), None));
        assert_eq!(told("data.json", b"{\0}"), (Kind::None, Some(Refused::Binary), None));
        assert_eq!(told("gbk.txt", &[0xd6, 0xd0, 0xce, 0xc4]), (Kind::None, Some(Refused::Binary), None));
        assert_eq!(told("bom.txt", "\u{feff}hi".as_bytes()), (Kind::Text, None, Some("hi".into())));
        assert_eq!(told("empty.log", b""), (Kind::Text, None, Some(String::new())));
        // A log cut in the middle of a letter is still read.
        let cut = [&[b'a'; 200][..], &"中".as_bytes()[..2]].concat();
        assert_eq!(told("cut.log", &cut).0, Kind::Text);
        assert_eq!(told("full.log", &vec![b'a'; MAX_TEXT as usize]).0, Kind::Text);
        assert_eq!(told("long.log", &vec![b'a'; MAX_TEXT as usize + 1]), (Kind::None, Some(Refused::TooBig), None));
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn what_was_sent_inline_becomes_a_file_in_a_folder_of_its_own() {
        let (base, _) = place("copy");
        let base_out = base.join("out");
        let sent = |kind, name: &str, media_type: &str, data: &str| Attachment {
            kind,
            name: name.into(),
            media_type: media_type.into(),
            data: data.into(),
            detail: String::new(),
            thumb: None,
        };
        let paste = copy_out(&base_out, "m-1", 0, &sent(AttachmentKind::Text, "Pasted text", "text/plain", "words")).unwrap();
        assert_eq!((paste.strip_prefix(&base_out).unwrap(), fs::read(&paste).unwrap()), (Path::new("m-1-0/Pasted text.txt"), b"words".to_vec()));
        let pdf = copy_out(&base_out, "m-1", 1, &sent(AttachmentKind::Pdf, "two.pdf", "application/pdf", &crate::attach::base64(b"%PDF-"))).unwrap();
        assert_eq!(fs::read(&pdf).unwrap(), b"%PDF-");
        // Neither the message's id nor the file's name leads out of the folder.
        let sly = copy_out(&base_out, "../../m", 2, &sent(AttachmentKind::Text, "../../../evil.sh", "text/plain", "x")).unwrap();
        assert_eq!(sly.strip_prefix(&base_out).unwrap(), Path::new("m-2/evil.sh"));
        // One an app may have changed is not written over.
        fs::write(&paste, "edited").unwrap();
        copy_out(&base_out, "m-1", 0, &sent(AttachmentKind::Text, "Pasted text", "text/plain", "words")).unwrap();
        assert_eq!(fs::read(&paste).unwrap(), b"edited");
        assert!(copy_out(&base_out, "m-1", 3, &sent(AttachmentKind::Pdf, "bad.pdf", "application/pdf", "not base64")).is_err());
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn the_window_names_a_path_or_a_place_in_a_message() {
        let of = |json| serde_json::from_value::<Source>(json).unwrap();
        assert!(matches!(of(serde_json::json!({ "kind": "path", "path": "/a.md" })), Source::Path { path } if path == "/a.md"));
        let carried = serde_json::json!({ "kind": "attachment", "messageId": "m", "index": 2 });
        assert!(matches!(of(carried), Source::Attachment { message_id, index: 2 } if message_id == "m"));
    }
}
